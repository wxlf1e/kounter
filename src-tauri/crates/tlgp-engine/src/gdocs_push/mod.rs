//! Deterministic TLGP -> Google Docs publisher (native Rust port of `tlgp_gdocs_push.py`).

pub mod builder;
pub mod plan;
pub mod safety;
pub mod util;

use anyhow::{anyhow, bail, Result};
use builder::{
    build_step_a_requests, build_step_a_requests_native, build_step_b_requests,
    build_table_column_width_requests, populate_builder_from_specs, DocBlockBuilder,
};
use chrono::Local;
use once_cell::sync::Lazy;
use plan::{
    native_list_anchor, native_list_module_number, plan_insertion_zone,
    preceding_text_numbered_module, InsertionPlan,
};
use rand::Rng;
use regex::Regex;
use safety::{
    acquire_doc_lock, delete_paragraphs_by_markers, extract_text_in_range,
    find_in_flight_markers, find_inserted_table_numbers, find_overlapping_open_comments,
    parse_doc_locks, rollback_pure_insert, sanitize_leftover_img_markers, LOCK_TTL_SECONDS,
    LOCK_WAIT_TIMEOUT_SECONDS,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use util::{extract_body_elements, prepare_image_for_upload, resolve_gdocs_bin, run_gdocs};
use uuid::Uuid;

static DOCS_URL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"https://docs\.google\.com/\S+").unwrap());
static TAB_PARAM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]tab=([A-Za-z0-9._-]+)").unwrap());

fn sanitize_tab_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(cap) = TAB_PARAM_RE.captures(trimmed).and_then(|c| c.get(1)) {
        return cap.as_str().to_string();
    }
    if trimmed.contains("://") || trimmed.contains("docs.google.com") || trimmed.contains('/') {
        return String::new();
    }
    trimmed.split('#').next().unwrap_or("").trim().to_string()
}

#[derive(Debug, Clone)]
pub struct PushOptions {
    pub doc_id: String,
    pub tab: String,
    pub mode: String,
    pub section_prefix: String,
    pub section_title: String,
    pub module_title: String,
    pub stop_heading: String,
    pub number_headings: bool,
    pub specs: Vec<PathBuf>,
    pub gdocs_bin: String,
    pub dry_run: bool,
    pub mock_body_file: Option<PathBuf>,
    pub create_backup: bool,
    pub allow_overwrite_comments: bool,
    pub no_lock: bool,
    pub lock_timeout: f64,
}

impl Default for PushOptions {
    fn default() -> Self {
        Self {
            doc_id: String::new(),
            tab: String::new(),
            mode: "upsert_module".to_string(),
            section_prefix: "1.4".to_string(),
            section_title: String::new(),
            module_title: String::new(),
            stop_heading: String::new(),
            number_headings: false,
            specs: Vec::new(),
            gdocs_bin: String::new(),
            dry_run: false,
            mock_body_file: None,
            create_backup: false,
            allow_overwrite_comments: false,
            no_lock: false,
            lock_timeout: LOCK_WAIT_TIMEOUT_SECONDS,
        }
    }
}

fn build_args(base: &[&str], tab_flags: &[String], tail: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    out.extend_from_slice(tab_flags);
    out.extend(tail.iter().map(|s| s.to_string()));
    out
}

/// Google Docs API cannot refresh a table of contents, so the user must click ↻ once.
pub const TOC_REFRESH_NOTICE: &str = "Google Docs không cho phép tự cập nhật mục lục qua API — \
    mở tài liệu, bấm vào mục lục rồi bấm ↻ (Cập nhật mục lục) để mục lục có phân hệ mới.";

fn doc_has_toc(content: &[Value]) -> bool {
    content.iter().any(|el| el.get("tableOfContents").is_some())
}

/// Extract the first readable entry inside `tableOfContents` (before the tab + page number)
/// so Chrome CDP can locate and refresh the TOC via Google Docs Find (`Cmd/Ctrl+F`).
fn toc_first_entry_text(content: &[Value]) -> String {
    for el in content {
        let Some(toc_items) = el
            .get("tableOfContents")
            .and_then(|t| t.get("content"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in toc_items {
            let raw = util::paragraph_text(item);
            let before_tab = raw.split('\t').next().unwrap_or("").trim();
            let clean = util::strip_leading_numbering(before_tab);
            let candidate = if clean.chars().count() >= 3 {
                clean
            } else {
                before_tab.to_string()
            };
            let trimmed: String = candidate.trim().chars().take(60).collect();
            if trimmed.chars().count() >= 3 {
                return trimmed;
            }
        }
    }
    String::new()
}

/// Decide how the inserted module should be numbered based on the document's existing structure:
/// 1. If the immediately preceding sibling H3 uses explicit text numbering (e.g. `1.4.4 Phân hệ ...`
///    without a native bullet), continue that sequence (`1.4.5`, or `1.4.4.19` when appending H4s)
///    instead of joining a mismatched native list on `Chi tiết các nghiệp vụ ảnh hưởng`.
/// 2. Otherwise, if the document numbers its sibling modules with a native list, join that list.
fn apply_native_numbering(content: &[Value], plan: &mut InsertionPlan, number_headings: bool) {
    if number_headings {
        return;
    }
    if let Some((explicit_num, offset)) = preceding_text_numbered_module(content, plan) {
        plan.explicit_module_number = explicit_num;
        plan.start_section_offset = offset;
        plan.native_module_number.clear();
        return;
    }
    if let Some(num) = native_list_module_number(content, plan) {
        plan.native_module_number = num;
    }
}

fn resolved_module_number(plan: &InsertionPlan) -> &str {
    if !plan.explicit_module_number.is_empty() {
        plan.explicit_module_number.as_str()
    } else {
        plan.native_module_number.as_str()
    }
}

/// Read the document's usable page width in PT (`pageSize.width - marginLeft - marginRight`),
/// falling back to `466.0` PT (standard A4 with Viettel TLGP margins = 9317 dxa).
fn usable_page_width_pt(raw_dump: &Value) -> f64 {
    let style = raw_dump
        .get("documentStyle")
        .or_else(|| raw_dump.pointer("/document/documentStyle"));
    let Some(st) = style else {
        return 466.0;
    };
    let page_w = st.pointer("/pageSize/width/magnitude").and_then(Value::as_f64);
    let left = st.pointer("/marginLeft/magnitude").and_then(Value::as_f64);
    let right = st.pointer("/marginRight/magnitude").and_then(Value::as_f64);
    match (page_w, left, right) {
        (Some(w), Some(l), Some(r)) if w - l - r >= 360.0 => (w - l - r).clamp(420.0, 540.0),
        _ => 466.0,
    }
}

fn native_anchor_indent(content: &[Value], plan: &InsertionPlan) -> Option<(Value, Value)> {
    let style = native_list_anchor(content, plan)?
        .get("paragraph")?
        .get("paragraphStyle")?;
    let start = style.get("indentStart")?.clone();
    let first = style.get("indentFirstLine")?.clone();
    Some((start, first))
}

fn step_a_for_plan(
    content: &[Value],
    builder: &DocBlockBuilder,
    plan: &InsertionPlan,
    auto_number_bullets: bool,
) -> Vec<Value> {
    if plan.native_module_number.is_empty() {
        build_step_a_requests(builder, plan, auto_number_bullets)
    } else {
        build_step_a_requests_native(builder, plan, native_anchor_indent(content, plan))
    }
}

/// Publish 1+ TLGP `spec.json` files + annotated PNGs to a Google Doc with zero index drift.
pub fn push_to_google_doc(opts: &PushOptions) -> Result<Value> {
    let mut spec_paths: Vec<PathBuf> = Vec::with_capacity(opts.specs.len());
    for sp in &opts.specs {
        let abs = sp.canonicalize().unwrap_or_else(|_| sp.clone());
        if !abs.is_file() {
            bail!("Không tìm thấy spec.json: {}", abs.display());
        }
        spec_paths.push(abs);
    }

    let gdocs_bin = if opts.dry_run && opts.mock_body_file.is_some() {
        String::new()
    } else {
        resolve_gdocs_bin(&opts.gdocs_bin)?
    };
    let tab_id = sanitize_tab_id(&opts.tab);
    let tab_flags: Vec<String> = if tab_id.is_empty() {
        Vec::new()
    } else {
        vec!["--tab".to_string(), tab_id.clone()]
    };

    let mut effective_module_title = opts.module_title.trim().to_string();
    if effective_module_title.is_empty() {
        if let Some(first_sp) = spec_paths.first() {
            if let Ok(raw) = std::fs::read_to_string(first_sp) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    if let Some(mt) = val.get("moduleTitle").and_then(Value::as_str) {
                        effective_module_title = mt.trim().to_string();
                    }
                }
            }
        }
    }

    if opts.dry_run {
        let (raw_body, comments_raw) = if let Some(mock_path) = &opts.mock_body_file {
            let txt = std::fs::read_to_string(mock_path)
                .map_err(|e| anyhow!("Không đọc được mock_body_file {}: {e}", mock_path.display()))?;
            let parsed: Value = serde_json::from_str(&txt)?;
            (parsed, json!([]))
        } else {
            let info_args = vec![
                "readonly".to_string(),
                "info".to_string(),
                opts.doc_id.clone(),
                "--json".to_string(),
            ];
            run_gdocs(&gdocs_bin, &info_args, true, false)?;
            let dump_args = build_args(&["readonly", "dump-body", &opts.doc_id], &tab_flags, &["--json"]);
            let body = run_gdocs(&gdocs_bin, &dump_args, true, false)?.unwrap_or(Value::Null);
            let cm_args = vec![
                "readonly".to_string(),
                "list-comments".to_string(),
                opts.doc_id.clone(),
                "--json".to_string(),
            ];
            let comments = run_gdocs(&gdocs_bin, &cm_args, true, true)?.unwrap_or_else(|| json!([]));
            (body, comments)
        };

        let content = extract_body_elements(&raw_body);
        let (active_locks, _) = parse_doc_locks(&content, None);
        let in_flight = find_in_flight_markers(&content);
        let mut plan = plan_insertion_zone(
            &content,
            &opts.mode,
            &opts.section_prefix,
            &opts.section_title,
            &effective_module_title,
            &opts.stop_heading,
        );
        apply_native_numbering(&content, &mut plan, opts.number_headings);
        let del_text = extract_text_in_range(&content, plan.insert_at, plan.delete_end);
        let overlapping_comments = find_overlapping_open_comments(&comments_raw, &del_text);

        let run_tag = Uuid::new_v4().simple().to_string()[..10].to_uppercase();
        let mut builder = DocBlockBuilder::new(
            &tab_id,
            format!("[[TLGP_START_{run_tag}]]"),
            format!("[[TLGP_END_{run_tag}]]"),
        );
        let section_count = populate_builder_from_specs(
            &mut builder,
            &spec_paths,
            &plan,
            &opts.section_prefix,
            &opts.section_title,
            &effective_module_title,
            opts.number_headings,
        )?;
        let auto_number_bullets = (!opts.number_headings)
            && plan.anchor_has_numbered_bullet
            && plan.native_module_number.is_empty()
            && plan.explicit_module_number.is_empty();
        let step_a_ops = step_a_for_plan(&content, &builder, &plan, auto_number_bullets);

        return Ok(json!({
            "ok": true,
            "dryRun": true,
            "docId": opts.doc_id,
            "tabId": tab_id,
            "sectionCount": section_count,
            "tableCount": builder.tables.len(),
            "imageSlotCount": builder.image_slots.len(),
            "autoNumberBullets": auto_number_bullets,
            "nativeModuleNumber": resolved_module_number(&plan),
            "explicitModuleNumber": plan.explicit_module_number,
            "startSectionOffset": plan.start_section_offset,
            "tocNeedsRefresh": doc_has_toc(&content),
            "tocSearchText": toc_first_entry_text(&content),
            "activeLocks": active_locks,
            "inFlightMarkers": in_flight,
            "overlappingComments": overlapping_comments,
            "plan": {
                "insertAt": plan.insert_at,
                "deleteEnd": plan.delete_end,
                "emitTopH2": plan.emit_top_h2,
                "nextModuleIndex": plan.next_module_index,
                "anchorHeading": plan.anchor_heading_text,
                "nextHeading": plan.next_heading_text,
                "stopHeading": plan.stop_heading_text,
                "matchedModule": plan.matched_module_text,
                "resolvedModuleTitle": plan.resolved_module_title,
                "anchorHasNumberedBullet": plan.anchor_has_numbered_bullet,
                "anchorListId": plan.anchor_list_id,
                "skipStartTagBullet": plan.skip_start_tag_bullet,
                "bulletBaseNest": plan.bullet_base_nest,
                "actionTaken": plan.action_taken,
            },
            "stepAOpsCount": step_a_ops.len(),
            "stepAOpsPreview": step_a_ops,
        }));
    }

    // Live push path
    let info_args = vec![
        "readonly".to_string(),
        "info".to_string(),
        opts.doc_id.clone(),
        "--json".to_string(),
    ];
    let doc_info = run_gdocs(&gdocs_bin, &info_args, true, false)?.unwrap_or_else(|| json!({}));
    let doc_title = doc_info
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let pre_push_rev = doc_info
        .get("revisionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut backup_doc_id = String::new();
    let mut backup_web_url = String::new();
    if opts.create_backup {
        let stamp = Local::now().format("%Y-%m-%d %H-%M").to_string();
        let base_title = if doc_title.is_empty() {
            opts.doc_id.as_str()
        } else {
            doc_title.as_str()
        };
        let backup_title = format!("{base_title} [Backup {stamp}]");
        let copy_args = vec![
            "mutate".to_string(),
            "copy".to_string(),
            opts.doc_id.clone(),
            backup_title,
            "--json".to_string(),
        ];
        if let Some(backup_res) = run_gdocs(&gdocs_bin, &copy_args, true, false)? {
            if let Some(obj) = backup_res.as_object() {
                backup_doc_id = obj
                    .get("documentId")
                    .or_else(|| obj.get("id"))
                    .or_else(|| obj.get("docId"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !backup_doc_id.is_empty() {
                    backup_web_url =
                        format!("https://docs.google.com/document/d/{backup_doc_id}/edit");
                }
            }
        }
    }

    let tmp_dir = tempfile::Builder::new()
        .prefix("tlgp-gdocs-")
        .tempdir()?;
    let tmp = tmp_dir.path();

    let (lock_text, content, waited_cycles) = if !opts.no_lock {
        acquire_doc_lock(
            &gdocs_bin,
            &opts.doc_id,
            &tab_id,
            &tab_flags,
            tmp,
            opts.lock_timeout,
            LOCK_TTL_SECONDS,
        )?
    } else {
        let dump_args =
            build_args(&["readonly", "dump-body", &opts.doc_id], &tab_flags, &["--json"]);
        let raw_body = run_gdocs(&gdocs_bin, &dump_args, true, false)?.unwrap_or(Value::Null);
        (String::new(), extract_body_elements(&raw_body), 0)
    };

    let mut step_a_applied = false;
    let mut step_b_applied = false;
    let mut uploaded_images = 0usize;
    let mut fitted_tables: Vec<usize> = Vec::new();
    let mut plan_opt: Option<InsertionPlan> = None;
    let mut builder_opt: Option<DocBlockBuilder> = None;
    let mut remaining_img_markers: Vec<String> = Vec::new();
    let mut section_count = 0usize;

    let push_res: Result<()> = (|| {
        let mut plan = plan_insertion_zone(
            &content,
            &opts.mode,
            &opts.section_prefix,
            &opts.section_title,
            &effective_module_title,
            &opts.stop_heading,
        );
        apply_native_numbering(&content, &mut plan, opts.number_headings);
        plan_opt = Some(plan.clone());

        if plan.delete_end > plan.insert_at && !opts.allow_overwrite_comments {
            let cm_args = vec![
                "readonly".to_string(),
                "list-comments".to_string(),
                opts.doc_id.clone(),
                "--json".to_string(),
            ];
            let comments_raw =
                run_gdocs(&gdocs_bin, &cm_args, true, true)?.unwrap_or_else(|| json!([]));
            let del_text = extract_text_in_range(&content, plan.insert_at, plan.delete_end);
            let overlaps = find_overlapping_open_comments(&comments_raw, &del_text);
            if !overlaps.is_empty() {
                let preview: Vec<String> = overlaps
                    .iter()
                    .take(3)
                    .map(|c| {
                        let author = c["author"].as_str().unwrap_or("");
                        let quote: String = c["quote"].as_str().unwrap_or("").chars().take(60).collect();
                        format!("{author}: \"{quote}\"")
                    })
                    .collect();
                bail!(
                    "Phát hiện {} bình luận chưa đóng (open comment) trong vùng sắp ghi đè ({}). \
                    Đã dừng an toàn để không làm mất comment nhận xét của sếp/reviewer — \
                    hãy xử lý/resolve comment đó trước hoặc bật tùy chọn cho phép ghi đè comment.",
                    overlaps.len(),
                    preview.join("; ")
                );
            }
        }

        let run_tag = Uuid::new_v4().simple().to_string()[..10].to_uppercase();
        let mut builder = DocBlockBuilder::new(
            &tab_id,
            format!("[[TLGP_START_{run_tag}]]"),
            format!("[[TLGP_END_{run_tag}]]"),
        );
        section_count = populate_builder_from_specs(
            &mut builder,
            &spec_paths,
            &plan,
            &opts.section_prefix,
            &opts.section_title,
            &effective_module_title,
            opts.number_headings,
        )?;
        remaining_img_markers = builder
            .image_slots
            .iter()
            .map(|s| s.marker.clone())
            .collect();
        let auto_number_bullets = (!opts.number_headings)
            && plan.anchor_has_numbered_bullet
            && plan.native_module_number.is_empty()
            && plan.explicit_module_number.is_empty();
        let step_a_ops = step_a_for_plan(&content, &builder, &plan, auto_number_bullets);
        builder_opt = Some(builder);
        let builder_ref = builder_opt.as_ref().unwrap();

        let step_a_file = tmp.join("step_a.json");
        std::fs::write(&step_a_file, serde_json::to_string(&step_a_ops)?)?;
        let step_a_str = step_a_file.to_string_lossy().into_owned();
        let step_a_args = build_args(
            &["mutate", "batch", &opts.doc_id],
            &tab_flags,
            &["-f", &step_a_str],
        );
        run_gdocs(&gdocs_bin, &step_a_args, false, false)?;
        step_a_applied = true;

        let dump_a_args =
            build_args(&["readonly", "dump-body", &opts.doc_id], &tab_flags, &["--json"]);
        let body_after_a = run_gdocs(&gdocs_bin, &dump_a_args, true, false)?.unwrap_or(Value::Null);
        let content_after_a = extract_body_elements(&body_after_a);
        let inserted_table_nums = find_inserted_table_numbers(&content_after_a, builder_ref);
        let usable_w_pt = usable_page_width_pt(&body_after_a);
        let mut step_b_ops =
            build_table_column_width_requests(&content_after_a, builder_ref, usable_w_pt);
        step_b_ops.extend(build_step_b_requests(&content_after_a, builder_ref)?);
        let step_b_file = tmp.join("step_b.json");
        std::fs::write(&step_b_file, serde_json::to_string(&step_b_ops)?)?;
        let step_b_str = step_b_file.to_string_lossy().into_owned();
        let step_b_args = build_args(
            &["mutate", "batch", &opts.doc_id],
            &tab_flags,
            &["-f", &step_b_str],
        );
        run_gdocs(&gdocs_bin, &step_b_args, false, false)?;
        step_b_applied = true;
        fitted_tables = inserted_table_nums;

        let mut delete_markers: Vec<String> = Vec::new();
        for (slot_idx, slot) in builder_ref.image_slots.iter().enumerate() {
            for (img_idx, img_path) in slot.image_paths.iter().rev().enumerate() {
                if uploaded_images > 0 {
                    let jitter: f64 = rand::rng().random_range(0.0..0.5);
                    thread::sleep(Duration::from_secs_f64(1.5 + jitter));
                }
                let upload_path =
                    prepare_image_for_upload(img_path, tmp, slot_idx * 10 + img_idx);
                let img_args = build_args(
                    &[
                        "mutate",
                        "insert-image-from-file",
                        &opts.doc_id,
                        &upload_path,
                        "--after",
                        &slot.marker,
                    ],
                    &tab_flags,
                    &[],
                );
                run_gdocs(&gdocs_bin, &img_args, false, false)?;
                uploaded_images += 1;
            }
            delete_markers.push(slot.marker.clone());
            remaining_img_markers.retain(|m| m != &slot.marker);
        }

        if !delete_markers.is_empty() {
            delete_paragraphs_by_markers(
                &gdocs_bin,
                &opts.doc_id,
                &tab_flags,
                &delete_markers,
                tmp,
                "delete_img_markers.json",
            );
        }
        Ok(())
    })();

    if push_res.is_err() {
        if step_a_applied && !step_b_applied {
            if let (Some(plan), Some(builder)) = (&plan_opt, &builder_opt) {
                if plan.delete_end == plan.insert_at {
                    rollback_pure_insert(&gdocs_bin, &opts.doc_id, &tab_id, &tab_flags, builder, tmp);
                }
            }
        } else if step_b_applied && !remaining_img_markers.is_empty() {
            sanitize_leftover_img_markers(
                &gdocs_bin,
                &opts.doc_id,
                &tab_flags,
                &remaining_img_markers,
                tmp,
            );
        }
    }

    if !lock_text.is_empty() {
        delete_paragraphs_by_markers(
            &gdocs_bin,
            &opts.doc_id,
            &tab_flags,
            &[lock_text],
            tmp,
            "release_doc_lock.json",
        );
    }

    push_res?;

    let toc_args = build_args(&["readonly", "toc", &opts.doc_id], &tab_flags, &["--json"]);
    let toc = run_gdocs(&gdocs_bin, &toc_args, true, true)?.unwrap_or_else(|| json!([]));

    let mut url_args = build_args(&["readonly", "get-url", &opts.doc_id], &tab_flags, &[]);
    if let Some(plan) = &plan_opt {
        if !plan.resolved_module_title.is_empty() {
            url_args.push("--heading".to_string());
            url_args.push(plan.resolved_module_title.clone());
        }
    }
    let raw_url = run_gdocs(&gdocs_bin, &url_args, false, true)?
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();

    let web_url = if raw_url.contains("http") {
        raw_url
            .lines()
            .find_map(|line| {
                if line.contains("https://docs.google.com/") {
                    DOCS_URL_RE.find(line).map(|m| m.as_str().to_string())
                } else {
                    None
                }
            })
            .unwrap_or(raw_url)
    } else if tab_id.is_empty() {
        format!("https://docs.google.com/document/d/{}/edit", opts.doc_id)
    } else {
        format!(
            "https://docs.google.com/document/d/{}/edit?tab={}",
            opts.doc_id, tab_id
        )
    };

    let plan_ref = plan_opt.as_ref();
    let table_count = builder_opt.as_ref().map(|b| b.tables.len()).unwrap_or(0);
    let toc_needs_refresh = doc_has_toc(&content);
    let toc_search_text = if toc_needs_refresh {
        toc_first_entry_text(&content)
    } else {
        String::new()
    };

    Ok(json!({
        "ok": true,
        "docId": opts.doc_id,
        "tabId": tab_id,
        "docTitle": doc_title,
        "webUrl": web_url,
        "mode": opts.mode,
        "actionTaken": plan_ref.map(|p| p.action_taken.as_str()).unwrap_or(""),
        "resolvedModuleTitle": plan_ref.map(|p| p.resolved_module_title.as_str()).unwrap_or(""),
        "stopHeading": plan_ref.map(|p| p.stop_heading_text.as_str()).unwrap_or(""),
        "matchedModule": plan_ref.map(|p| p.matched_module_text.as_str()).unwrap_or(""),
        "sectionCount": section_count,
        "tableCount": table_count,
        "fittedTableNumbers": fitted_tables,
        "uploadedImages": uploaded_images,
        "prePushRevisionId": pre_push_rev,
        "backupDocId": backup_doc_id,
        "backupWebUrl": backup_web_url,
        "lockWaitedCycles": waited_cycles,
        "toc": toc,
        "nativeModuleNumber": plan_ref.map(resolved_module_number).unwrap_or(""),
        "explicitModuleNumber": plan_ref.map(|p| p.explicit_module_number.as_str()).unwrap_or(""),
        "tocNeedsRefresh": toc_needs_refresh,
        "tocSearchText": toc_search_text,
        "tocNotice": if toc_needs_refresh { TOC_REFRESH_NOTICE } else { "" },
    }))
}
