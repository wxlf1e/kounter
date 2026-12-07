//! Native Rust Auto-Generate Pipeline (1:1 port of `resolve_blueprint_rects`,
//! `build_tlgp_outputs`, and `_compile_markdown` from `tlgp_auto_generate.py`).

use super::optimizer::{
    bounds_arr, optimize_component_items, optimize_section_hierarchy, resolve_abs_path, val_i64,
    MAX_UNITS_PER_COMPONENT, MIN_STATIC_COMPONENT_UNITS,
};
use super::renderer::{build_verify_contact_sheet, render_annotated_crop};
use crate::standalone::docx_compiler::compile_processed_sections_to_docx;
use crate::standalone::scaffold::load_rgb_image;
use anyhow::{anyhow, bail, Result};
use image::RgbImage;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn parse_pad4(v: Option<&Value>) -> [i64; 4] {
    match v {
        Some(Value::Number(_)) => {
            let p = val_i64(v, 0);
            [p, p, p, p]
        }
        Some(Value::Array(arr)) if arr.len() >= 4 => [
            val_i64(arr.first(), 0),
            val_i64(arr.get(1), 0),
            val_i64(arr.get(2), 0),
            val_i64(arr.get(3), 0),
        ],
        _ => [0, 0, 0, 0],
    }
}

/// Resolve declarative `captureRef`, `cropRef`, `cropPad`, and `rectRef` references
/// from `captured_dom_rects.json` so blueprints never require manual pixel transcription.
pub fn resolve_blueprint_rects(blueprint: &Value, captured_rects: Option<&Value>) -> Result<Value> {
    let Some(cap_map) = captured_rects.and_then(Value::as_object) else {
        return Ok(blueprint.clone());
    };
    if cap_map.is_empty() {
        return Ok(blueprint.clone());
    }

    let mut bp = blueprint.clone();
    let Some(sections) = bp.get_mut("sections").and_then(Value::as_array_mut) else {
        return Ok(bp);
    };

    for sec in sections.iter_mut() {
        let Some(sec_obj) = sec.as_object_mut() else { continue };
        let cap_id = sec_obj
            .get("captureRef")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cap = if cap_id.is_empty() {
            None
        } else {
            cap_map.get(&cap_id)
        };

        if let Some(cap_val) = cap {
            let has_src = sec_obj
                .get("sourceImage")
                .and_then(Value::as_str)
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            if !has_src {
                if let Some(img) = cap_val.get("image").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    sec_obj.insert("sourceImage".into(), Value::String(img.to_string()));
                }
            }
            let has_crop = bounds_arr(sec_obj.get("crop")).is_some();
            if !has_crop {
                if let Some(crop_ref) = sec_obj
                    .get("cropRef")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                {
                    let base_crop = cap_val
                        .get("rects")
                        .and_then(|r| r.get(&crop_ref))
                        .and_then(|v| bounds_arr(Some(v)))
                        .ok_or_else(|| {
                            anyhow!("Missing cropRef '{crop_ref}' in capture '{cap_id}'")
                        })?;
                    let pad = parse_pad4(sec_obj.get("cropPad"));
                    sec_obj.insert(
                        "crop".into(),
                        json!([
                            (base_crop[0] - pad[0]).max(0),
                            (base_crop[1] - pad[1]).max(0),
                            base_crop[2] + pad[2],
                            base_crop[3] + pad[3],
                        ]),
                    );
                }
            }
        }

        if let Some(slices) = sec_obj.get_mut("imageSlices").and_then(Value::as_array_mut) {
            for sl in slices.iter_mut() {
                let Some(sl_obj) = sl.as_object_mut() else { continue };
                let sl_cap_id = sl_obj
                    .get("captureRef")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| cap_id.clone());
                if let Some(sl_cap) = cap_map.get(&sl_cap_id) {
                    let has_src = sl_obj
                        .get("sourceImage")
                        .and_then(Value::as_str)
                        .map(|s| !s.is_empty())
                        .unwrap_or(false);
                    if !has_src {
                        if let Some(img) = sl_cap.get("image").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                            sl_obj.insert("sourceImage".into(), Value::String(img.to_string()));
                        }
                    }
                    if bounds_arr(sl_obj.get("crop")).is_none() {
                        if let Some(crop_ref) = sl_obj
                            .get("cropRef")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                        {
                            let b_crop = sl_cap
                                .get("rects")
                                .and_then(|r| r.get(&crop_ref))
                                .and_then(|v| bounds_arr(Some(v)))
                                .ok_or_else(|| {
                                    anyhow!(
                                        "Missing slice cropRef '{crop_ref}' in capture '{sl_cap_id}'"
                                    )
                                })?;
                            let pad = parse_pad4(sl_obj.get("cropPad"));
                            sl_obj.insert(
                                "crop".into(),
                                json!([
                                    (b_crop[0] - pad[0]).max(0),
                                    (b_crop[1] - pad[1]).max(0),
                                    b_crop[2] + pad[2],
                                    b_crop[3] + pad[3],
                                ]),
                            );
                        }
                    }
                }
            }
        }

        let rects_obj = cap.and_then(|c| c.get("rects")).and_then(Value::as_object);
        if let Some(items) = sec_obj.get_mut("items").and_then(Value::as_array_mut) {
            for it in items.iter_mut() {
                let Some(it_obj) = it.as_object_mut() else { continue };
                if bounds_arr(it_obj.get("bounds")).is_none() {
                    if let Some(ref_key) = it_obj
                        .get("rectRef")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                    {
                        let raw_val = if let Some((c_key, r_key)) = ref_key.split_once('.') {
                            cap_map
                                .get(c_key)
                                .and_then(|c| c.get("rects"))
                                .and_then(|r| r.get(r_key))
                        } else {
                            rects_obj.and_then(|r| r.get(&ref_key))
                        };
                        let val = bounds_arr(raw_val).ok_or_else(|| {
                            anyhow!("Missing rectRef '{ref_key}' in capture '{cap_id}'")
                        })?;
                        let trim = parse_pad4(it_obj.get("rectTrim"));
                        it_obj.insert(
                            "bounds".into(),
                            json!([
                                val[0] + trim[0],
                                val[1] + trim[1],
                                val[2] - trim[2],
                                val[3] - trim[3],
                            ]),
                        );
                    }
                }
            }
        }
    }

    Ok(bp)
}

struct SectionRecord {
    sec_id: String,
    is_screen: bool,
    description: String,
    change_summary: String,
    interactions: Vec<Value>,
    source_path: PathBuf,
    crop: Option<[i64; 4]>,
    norm_items: Vec<Value>,
    slice_slug: String,
    annotated_png_path: PathBuf,
    raw_png_path: PathBuf,
    boxes_meta: Vec<Value>,
}

fn find_child_section_for_item<'a>(
    parent_sec_id: &str,
    parent_is_screen: bool,
    item: &Value,
    slice_src_path: &Path,
    section_records: &'a HashMap<String, SectionRecord>,
    nested_section_ids: &HashSet<String>,
) -> Option<&'a SectionRecord> {
    let ref_id = item
        .get("refSectionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !ref_id.is_empty() && ref_id != parent_sec_id && !nested_section_ids.contains(ref_id) {
        if let Some(cand) = section_records.get(ref_id) {
            if !cand.is_screen && cand.source_path == slice_src_path && !cand.norm_items.is_empty() {
                return Some(cand);
            }
        }
    }

    let ct_lower = item
        .get("controlType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if !parent_is_screen && ct_lower != "component" {
        return None;
    }
    let pb = bounds_arr(item.get("bounds"))?;
    let pad = 24;
    let (ex1, ey1, ex2, ey2) = (pb[0] - pad, pb[1] - pad, pb[2] + pad, pb[3] + pad);

    let mut best_rec: Option<&SectionRecord> = None;
    let mut best_score: (f64, usize) = (0.0, 0);

    for cand in section_records.values() {
        if cand.sec_id == parent_sec_id || nested_section_ids.contains(&cand.sec_id) {
            continue;
        }
        if cand.is_screen || cand.source_path != slice_src_path || cand.norm_items.is_empty() {
            continue;
        }
        let mut inside = 0usize;
        for cit in &cand.norm_items {
            let Some(cb) = bounds_arr(cit.get("bounds")) else { continue };
            let cx_mid = (cb[0] + cb[2]) as f64 / 2.0;
            let cy_mid = (cb[1] + cb[3]) as f64 / 2.0;
            if (ex1 as f64) <= cx_mid
                && cx_mid <= (ex2 as f64)
                && (ey1 as f64) <= cy_mid
                && cy_mid <= (ey2 as f64)
            {
                inside += 1;
            }
        }
        let ratio = inside as f64 / cand.norm_items.len() as f64;
        if ratio < 0.6 {
            continue;
        }
        if let Some(cc) = cand.crop {
            let ox = (pb[2].min(cc[2]) - pb[0].max(cc[0])).max(0);
            let oy = (pb[3].min(cc[3]) - pb[1].max(cc[1])).max(0);
            if ox <= 0 || oy <= 0 {
                continue;
            }
        }
        let score = (ratio, cand.norm_items.len());
        if score.0 > best_score.0 || (score.0 == best_score.0 && score.1 > best_score.1) {
            best_score = score;
            best_rec = Some(cand);
        }
    }
    best_rec
}

fn compile_markdown(
    module_title: &str,
    sections: &[Value],
    budget_report: &[Value],
    out_dir: &Path,
    md_path: &Path,
    doc_mode: &str,
    base_ref: &str,
) -> Result<()> {
    let mut lines: Vec<String> = vec![format!("# {module_title}"), String::new()];
    if doc_mode == "upgrade" {
        lines.push(format!(
            "> **Chế độ:** TLGP Nâng cấp (chỉ bao gồm phần thêm mới & thay đổi so với nhánh `{base_ref}` — bỏ qua toàn bộ thành phần cũ không đổi)."
        ));
        lines.push(String::new());
    }
    lines.push("## Tóm tắt phân bổ đơn vị (Quy tắc tối đa hóa ≤ 20 đơn vị/Component)".into());
    lines.push(String::new());
    lines.push("| Component / Màn hình | Phân loại | Số đơn vị | Divider | Ghi chú tối ưu |".into());
    lines.push("|---|---|---:|---:|---|".into());
    for b in budget_report {
        let notes: Vec<&str> = b
            .get("notes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let note_s = if notes.is_empty() {
            "Đạt chuẩn ≤ 20".to_string()
        } else {
            notes.join("; ")
        };
        let ct_label = if b.get("changeType").and_then(Value::as_str) == Some("new") {
            "Thêm mới"
        } else {
            "Nâng cấp (Delta)"
        };
        let title = b.get("title").and_then(Value::as_str).unwrap_or("");
        let units = b.get("units").and_then(Value::as_u64).unwrap_or(0);
        let max_u = b.get("maxUnits").and_then(Value::as_u64).unwrap_or(20);
        let divs = b.get("dividersIncluded").and_then(Value::as_u64).unwrap_or(0);
        lines.push(format!(
            "| {title} | {ct_label} | **{units}/{max_u}** | {divs} | {note_s} |"
        ));
    }
    lines.push(String::new());

    for sec in sections {
        let title = sec.get("title").and_then(Value::as_str).unwrap_or("");
        let desc = sec.get("description").and_then(Value::as_str).unwrap_or("");
        lines.push(format!("## {title}"));
        lines.push("### Thông tin chung về chức năng".into());
        lines.push(format!("**Vai trò nghiệp vụ:** {desc}"));
        if let Some(cs) = sec.get("changeSummary").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            lines.push(format!("**Phạm vi nâng cấp:** {cs}"));
        }
        lines.push(String::new());
        lines.push("### Mô tả các thành phần trên màn hình".into());
        if let Some(imgs) = sec.get("annotatedImages").and_then(Value::as_array) {
            for rel_v in imgs {
                if let Some(rel_img) = rel_v.as_str() {
                    let abs_p = out_dir.join(rel_img);
                    let canon = abs_p.canonicalize().unwrap_or(abs_p);
                    lines.push(format!("![{title}]({})", canon.display()));
                }
            }
        }
        lines.push(String::new());
        lines.push("| STT | Tên | Loại Control | Bắt buộc | Độ dài tối đa | Chỉnh sửa | Mô tả |".into());
        lines.push("|---:|---|---|:---:|:---:|:---:|---|".into());
        if let Some(items) = sec.get("items").and_then(Value::as_array) {
            for (idx, it) in items.iter().enumerate() {
                let req = if it.get("required").and_then(Value::as_bool).unwrap_or(false) {
                    "Có"
                } else {
                    "Không"
                };
                let edt = if it.get("editable").and_then(Value::as_bool).unwrap_or(false) {
                    "Có"
                } else {
                    "Không"
                };
                let ml = match it.get("maxLength") {
                    None | Some(Value::Null) => String::new(),
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => other.to_string(),
                };
                let lbl = it.get("label").and_then(Value::as_str).unwrap_or("");
                let ct = it.get("controlType").and_then(Value::as_str).unwrap_or("");
                let idesc = it
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .replace('|', "\\|");
                lines.push(format!(
                    "| {} | {lbl} | {ct} | {req} | {ml} | {edt} | {idesc} |",
                    idx + 1
                ));
            }
        }
        lines.push(String::new());
        lines.push("### Xử lý luồng sự kiện tương tác".into());
        lines.push("| Hành động của tác nhân | Phản ứng của hệ thống |".into());
        lines.push("|---|---|".into());
        if let Some(inters) = sec.get("interactions").and_then(Value::as_array) {
            for it in inters {
                let a = it
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .replace('|', "\\|");
                let r = it
                    .get("reaction")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .replace('|', "\\|");
                lines.push(format!("| {a} | {r} |"));
            }
        }
        lines.push(String::new());
    }

    std::fs::write(md_path, lines.join("\n"))?;
    Ok(())
}

/// Run unit optimization, render annotated PNGs, reverse-sync `editable/` workspaces,
/// and generate `spec.json`, `.docx`, `TLGP_preview.md`, and `_verify_grid.png`.
pub fn build_tlgp_outputs(
    blueprint_in: &Value,
    out_dir: &Path,
    captured_rects: Option<&Value>,
) -> Result<Value> {
    let blueprint_resolved = resolve_blueprint_rects(blueprint_in, captured_rects)?;
    let max_units = val_i64(blueprint_resolved.get("maxUnits"), MAX_UNITS_PER_COMPONENT as i64)
        .max(1) as usize;
    let min_comp_units = val_i64(
        blueprint_resolved.get("minComponentUnits"),
        MIN_STATIC_COMPONENT_UNITS as i64,
    )
    .max(1) as usize;
    let blueprint = optimize_section_hierarchy(&blueprint_resolved, max_units, min_comp_units);

    std::fs::create_dir_all(out_dir)?;
    let ann_dir = out_dir.join("annotated");
    let raw_dir = out_dir.join("raw");
    let editable_root = out_dir.join("editable");
    if ann_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&ann_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.extension().and_then(|e| e.to_str()) == Some("png") {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
    std::fs::create_dir_all(&ann_dir)?;
    std::fs::create_dir_all(&raw_dir)?;
    if editable_root.exists() {
        std::fs::remove_dir_all(&editable_root)?;
    }
    std::fs::create_dir_all(&editable_root)?;

    let default_source_image: Option<PathBuf> = blueprint
        .get("sourceImage")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(resolve_abs_path);

    let mut img_cache: HashMap<PathBuf, RgbImage> = HashMap::new();
    let resolve_source_path = |raw: Option<&str>| -> Result<PathBuf> {
        if let Some(s) = raw.filter(|x| !x.is_empty()) {
            return Ok(resolve_abs_path(s));
        }
        default_source_image
            .clone()
            .ok_or_else(|| anyhow!("Missing sourceImage on section and blueprint"))
    };

    let module_title = blueprint
        .get("moduleTitle")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Phân hệ")
        .to_string();
    let section_title = blueprint
        .get("sectionTitle")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let section_prefix = blueprint
        .get("sectionPrefix")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1.4")
        .to_string();
    let doc_mode = blueprint
        .get("docMode")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "full".to_string());
    let base_ref = blueprint
        .get("baseRef")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("master")
        .to_string();

    let raw_sections = blueprint
        .get("sections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut processed_sections: Vec<Value> = Vec::new();
    let mut budget_report: Vec<Value> = Vec::new();
    let mut editable_items: Vec<Value> = Vec::new();
    let mut section_records: HashMap<String, SectionRecord> = HashMap::new();
    let mut nested_section_ids: HashSet<String> = HashSet::new();

    for (sec_idx, sec) in raw_sections.iter().enumerate() {
        let sec_id = sec
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("sec_{}", sec_idx + 1));
        let sec_title = sec
            .get("title")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Section '{sec_id}' thiếu trường 'title'"))?
            .trim()
            .to_string();
        let is_screen = sec.get("isScreen").and_then(Value::as_bool).unwrap_or(false);
        let sec_change_type = sec
            .get("changeType")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let sec_change_summary = sec
            .get("changeSummary")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let sec_desc = sec
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let sec_interactions = sec
            .get("interactions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let sec_apis = sec
            .get("apis")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let raw_items = sec
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let (opt_items, opt_notes) = optimize_component_items(&raw_items, max_units);
        let mut norm_items: Vec<Value> = Vec::with_capacity(opt_items.len());
        for mut it in opt_items {
            if let Some(obj) = it.as_object_mut() {
                let req = obj.get("required").and_then(Value::as_bool).unwrap_or(false);
                let edt = obj.get("editable").and_then(Value::as_bool).unwrap_or(false);
                obj.insert("required".into(), Value::Bool(req));
                obj.insert("editable".into(), Value::Bool(edt));
                if matches!(obj.get("maxLength"), None | Some(Value::Null))
                    || obj.get("maxLength").and_then(Value::as_str) == Some("")
                {
                    obj.insert("maxLength".into(), Value::Null);
                }
                let mut desc_s = obj
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if doc_mode == "upgrade" {
                    let it_ct = obj
                        .get("changeType")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_lowercase();
                    if it_ct == "added" && !desc_s.starts_with("[Thêm mới]") {
                        desc_s = if desc_s.is_empty() {
                            "[Thêm mới]".to_string()
                        } else {
                            format!("[Thêm mới] {desc_s}")
                        };
                    } else if it_ct == "modified" && !desc_s.starts_with("[Nâng cấp]") {
                        desc_s = if desc_s.is_empty() {
                            "[Nâng cấp]".to_string()
                        } else {
                            format!("[Nâng cấp] {desc_s}")
                        };
                    }
                }
                obj.insert("description".into(), Value::String(desc_s));
            }
            norm_items.push(it);
        }

        let sec_src_path = resolve_source_path(sec.get("sourceImage").and_then(Value::as_str))?;
        if !img_cache.contains_key(&sec_src_path) {
            img_cache.insert(sec_src_path.clone(), load_rgb_image(&sec_src_path)?);
        }

        let img_slices: Vec<Value> = match sec.get("imageSlices").and_then(Value::as_array) {
            Some(arr) if !arr.is_empty() => arr.clone(),
            _ => {
                let crop_val = sec
                    .get("crop")
                    .cloned()
                    .ok_or_else(|| anyhow!("Section '{sec_id}' thiếu 'crop' hoặc 'imageSlices'"))?;
                let all_indices: Vec<Value> = (0..norm_items.len()).map(|i| json!(i)).collect();
                vec![json!({ "crop": crop_val, "itemIndices": all_indices })]
            }
        };

        let mut annotated_files: Vec<String> = Vec::new();
        let mut running_stt = 1usize;

        for (slice_idx, sl) in img_slices.iter().enumerate() {
            let sl_items: Vec<Value> = sl
                .get("itemIndices")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().map(|u| u as usize))
                        .filter_map(|i| norm_items.get(i).cloned())
                        .collect()
                })
                .unwrap_or_default();

            let slice_slug = if img_slices.len() > 1 {
                format!("{:02}_{}_part{}", sec_idx + 1, sec_id, slice_idx + 1)
            } else {
                format!("{:02}_{}", sec_idx + 1, sec_id)
            };
            let fname = format!("{slice_slug}.png");
            let out_png = ann_dir.join(&fname);

            let slice_src_path = match sl.get("sourceImage").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                Some(p) => resolve_source_path(Some(p))?,
                None => sec_src_path.clone(),
            };
            if !img_cache.contains_key(&slice_src_path) {
                img_cache.insert(slice_src_path.clone(), load_rgb_image(&slice_src_path)?);
            }
            let crop_rect = bounds_arr(sl.get("crop"))
                .ok_or_else(|| anyhow!("Slice {slice_slug} thiếu crop [x1,y1,x2,y2]"))?;

            let render_meta = render_annotated_crop(
                &img_cache[&slice_src_path],
                crop_rect,
                &sl_items,
                &out_png,
                running_stt,
                1600,
                true,
            )?;
            running_stt += sl_items.len();
            annotated_files.push(format!("annotated/{fname}"));

            if let Some(meta) = render_meta {
                let slice_dir = editable_root.join(&slice_slug);
                std::fs::create_dir_all(slice_dir.join("raw"))?;
                std::fs::create_dir_all(slice_dir.join("annotated"))?;
                let src_png = slice_dir.join("source.png");
                meta.raw_image.save_with_format(&src_png, image::ImageFormat::Png)?;
                std::fs::copy(&src_png, slice_dir.join("raw").join("root.png"))?;
                std::fs::copy(&out_png, slice_dir.join("annotated").join("root_1.png"))?;

                let cw = meta.width;
                let ch = meta.height;
                let (crop_ox, crop_oy) = meta.crop_origin;
                let crop_scale = meta.scale;
                let rec_boxes = meta.boxes;
                let slice_title = if img_slices.len() > 1 {
                    format!("{sec_title} (Phần {}/{})", slice_idx + 1, img_slices.len())
                } else {
                    sec_title.clone()
                };

                let mut root_comp_ids: Vec<String> = Vec::new();
                let mut ws_components = Map::new();
                let mut slice_spec_nodes: Vec<Value> = Vec::new();

                for (bi, it) in sl_items.iter().enumerate() {
                    let box_info = rec_boxes.get(bi);
                    let cid = format!("auto_{slice_slug}_{}", bi + 1);
                    root_comp_ids.push(cid.clone());
                    let p_bounds = box_info
                        .and_then(|b| b.get("bounds"))
                        .cloned()
                        .unwrap_or_else(|| json!({ "x": 0, "y": 0, "w": 40, "h": 24 }));
                    let num_s = box_info
                        .and_then(|b| b.get("number"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| (bi + 1).to_string());
                    let lbl = it
                        .get("label")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("Thành phần {}", bi + 1));

                    let mut ws_comp = json!({
                        "id": cid,
                        "number": num_s,
                        "label": lbl,
                        "parentId": Value::Null,
                        "childrenIds": [],
                        "bounds": p_bounds,
                        "style": {
                            "pillCorner": box_info.and_then(|b| b.get("pillCorner")).and_then(Value::as_str).unwrap_or("top_left"),
                            "badgePosition": box_info.and_then(|b| b.get("badgePosition")).and_then(Value::as_str).unwrap_or("top_left"),
                            "badgePlacement": box_info.and_then(|b| b.get("badgePlacement")).and_then(Value::as_str).unwrap_or("inside"),
                        },
                    });

                    let mut p_spec_node = json!({
                        "id": cid,
                        "label": lbl,
                        "controlType": it.get("controlType").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("Text"),
                        "required": it.get("required").and_then(Value::as_bool).unwrap_or(false),
                        "maxLength": it.get("maxLength").cloned().unwrap_or(Value::Null),
                        "editable": it.get("editable").and_then(Value::as_bool).unwrap_or(false),
                        "description": it.get("description").and_then(Value::as_str).unwrap_or(""),
                        "childrenIds": [],
                        "annotatedImages": [],
                        "interactions": [],
                        "apis": [],
                    });

                    let matched_child = find_child_section_for_item(
                        &sec_id,
                        is_screen,
                        it,
                        &slice_src_path,
                        &section_records,
                        &nested_section_ids,
                    )
                    .map(|r| r.sec_id.clone());

                    if let Some(child_sec_id) = matched_child {
                        nested_section_ids.insert(child_sec_id.clone());
                        let child_rec = &section_records[&child_sec_id];
                        let px = val_i64(p_bounds.get("x"), 0);
                        let py = val_i64(p_bounds.get("y"), 0);
                        let pw = val_i64(p_bounds.get("w"), 40).max(4);
                        let ph = val_i64(p_bounds.get("h"), 24).max(4);

                        let mut child_cids: Vec<String> = Vec::new();
                        let mut child_spec_nodes: Vec<Value> = Vec::new();

                        for (ci, cit) in child_rec.norm_items.iter().enumerate() {
                            let Some([cbx1, cby1, cbx2, cby2]) = bounds_arr(cit.get("bounds")) else {
                                continue;
                            };
                            let rx1 = ((cbx1 - crop_ox) as f64 * crop_scale).round() as i64;
                            let ry1 = ((cby1 - crop_oy) as f64 * crop_scale).round() as i64;
                            let rx2 = ((cbx2 - crop_ox) as f64 * crop_scale).round() as i64;
                            let ry2 = ((cby2 - crop_oy) as f64 * crop_scale).round() as i64;
                            let cw_box = (rx2 - rx1).max(4).min(pw).max(4);
                            let ch_box = (ry2 - ry1).max(4).min(ph).max(4);
                            let cx_box = rx1.min(px + pw - cw_box).max(px);
                            let cy_box = ry1.min(py + ph - ch_box).max(py);

                            let cbox_info = child_rec.boxes_meta.get(ci);
                            let child_cid = format!("{cid}_c{}", ci + 1);
                            child_cids.push(child_cid.clone());
                            let clbl = cit
                                .get("label")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .unwrap_or_else(|| format!("Thành phần {}", ci + 1));

                            ws_components.insert(
                                child_cid.clone(),
                                json!({
                                    "id": child_cid,
                                    "number": (ci + 1).to_string(),
                                    "label": clbl,
                                    "parentId": cid,
                                    "childrenIds": [],
                                    "bounds": { "x": cx_box, "y": cy_box, "w": cw_box, "h": ch_box },
                                    "style": {
                                        "pillCorner": cbox_info.and_then(|b| b.get("pillCorner")).and_then(Value::as_str).unwrap_or("top_left"),
                                        "badgePosition": cbox_info.and_then(|b| b.get("badgePosition")).and_then(Value::as_str).unwrap_or("top_left"),
                                        "badgePlacement": cbox_info.and_then(|b| b.get("badgePlacement")).and_then(Value::as_str).unwrap_or("inside"),
                                    },
                                }),
                            );
                            child_spec_nodes.push(json!({
                                "id": child_cid,
                                "label": clbl,
                                "controlType": cit.get("controlType").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("Text"),
                                "required": cit.get("required").and_then(Value::as_bool).unwrap_or(false),
                                "maxLength": cit.get("maxLength").cloned().unwrap_or(Value::Null),
                                "editable": cit.get("editable").and_then(Value::as_bool).unwrap_or(false),
                                "description": cit.get("description").and_then(Value::as_str).unwrap_or(""),
                                "childrenIds": [],
                                "annotatedImages": [],
                                "interactions": [],
                                "apis": [],
                            }));
                        }

                        if !child_cids.is_empty() {
                            if let Some(wc_obj) = ws_comp.as_object_mut() {
                                wc_obj.insert("childrenIds".into(), json!(child_cids));
                            }
                            let comp_img_name = format!("comp_{}.png", child_rec.slice_slug);
                            if let Some(p_obj) = p_spec_node.as_object_mut() {
                                if child_rec.annotated_png_path.is_file() {
                                    let _ = std::fs::copy(
                                        &child_rec.annotated_png_path,
                                        slice_dir.join("annotated").join(&comp_img_name),
                                    );
                                    p_obj.insert(
                                        "annotatedImages".into(),
                                        json!([format!("annotated/{comp_img_name}")]),
                                    );
                                }
                                if child_rec.raw_png_path.is_file() {
                                    let _ = std::fs::copy(
                                        &child_rec.raw_png_path,
                                        slice_dir.join("raw").join(&comp_img_name),
                                    );
                                    p_obj.insert(
                                        "rawImage".into(),
                                        json!(format!("raw/{comp_img_name}")),
                                    );
                                }
                                p_obj.insert("controlType".into(), json!("Component"));
                                p_obj.insert("childrenIds".into(), json!(child_cids));
                                if !child_rec.description.is_empty() {
                                    p_obj.insert("description".into(), json!(child_rec.description));
                                }
                                p_obj.insert("interactions".into(), Value::Array(child_rec.interactions.clone()));
                                p_obj.insert("apis".into(), json!([]));
                                if !child_rec.change_summary.is_empty() {
                                    p_obj.insert("changeSummary".into(), json!(child_rec.change_summary));
                                }
                            }
                            ws_components.insert(cid, ws_comp);
                            slice_spec_nodes.push(p_spec_node);
                            slice_spec_nodes.extend(child_spec_nodes);
                        } else {
                            ws_components.insert(cid, ws_comp);
                            slice_spec_nodes.push(p_spec_node);
                        }
                    } else {
                        ws_components.insert(cid, ws_comp);
                        slice_spec_nodes.push(p_spec_node);
                    }
                }

                let box_count = ws_components.len();
                let ws_obj = json!({
                    "version": 1,
                    "workspaceId": slice_slug,
                    "revision": 1,
                    "readOnly": false,
                    "screen": {
                        "name": slice_title,
                        "description": sec_desc,
                    },
                    "image": {
                        "filename": "source.png",
                        "width": cw,
                        "height": ch,
                    },
                    "renderStyle": {
                        "strokeWidth": 2.0,
                        "badgeSize": "sm",
                        "defaultPosition": "top_left",
                        "badgePlacement": "inside",
                    },
                    "cutLines": [],
                    "rootComponents": root_comp_ids,
                    "components": ws_components,
                });
                std::fs::write(
                    slice_dir.join("workspace.json"),
                    serde_json::to_string_pretty(&ws_obj)?,
                )?;

                let mut root_spec_node = json!({
                    "id": "root",
                    "label": slice_title,
                    "controlType": if is_screen { "Screen" } else { "Component" },
                    "required": false,
                    "maxLength": Value::Null,
                    "editable": false,
                    "description": sec_desc,
                    "screenLocation": sec.get("screenLocation").and_then(Value::as_str).unwrap_or(""),
                    "childrenIds": root_comp_ids,
                    "rawImage": "raw/root.png",
                    "annotatedImages": ["annotated/root_1.png"],
                    "interactions": if slice_idx == 0 { sec_interactions.clone() } else { Vec::new() },
                    "apis": [],
                });
                if !sec_change_summary.is_empty() {
                    if let Some(ro) = root_spec_node.as_object_mut() {
                        ro.insert("changeSummary".into(), json!(sec_change_summary));
                    }
                }
                let mut all_slice_nodes = Vec::with_capacity(1 + slice_spec_nodes.len());
                all_slice_nodes.push(root_spec_node);
                all_slice_nodes.extend(slice_spec_nodes);
                let slice_spec_obj = json!({
                    "sectionPrefix": section_prefix,
                    "sectionTitle": section_title,
                    "moduleTitle": module_title,
                    "docMode": doc_mode,
                    "rootId": "root",
                    "nodes": all_slice_nodes,
                });
                std::fs::write(
                    slice_dir.join("spec.json"),
                    serde_json::to_string_pretty(&slice_spec_obj)?,
                )?;

                editable_items.push(json!({
                    "slug": slice_slug,
                    "title": slice_title,
                    "sectionId": sec_id,
                    "isScreen": is_screen,
                    "width": cw,
                    "height": ch,
                    "boxCount": box_count,
                    "annotatedName": fname,
                }));

                if img_slices.len() == 1 && !is_screen {
                    section_records.insert(
                        sec_id.clone(),
                        SectionRecord {
                            sec_id: sec_id.clone(),
                            is_screen,
                            description: sec_desc.clone(),
                            change_summary: sec_change_summary.clone(),
                            interactions: sec_interactions.clone(),
                            source_path: slice_src_path,
                            crop: Some(crop_rect),
                            norm_items: norm_items.clone(),
                            slice_slug,
                            annotated_png_path: out_png,
                            raw_png_path: src_png,
                            boxes_meta: rec_boxes,
                        },
                    );
                }
            }
        }

        let dividers_included = norm_items
            .iter()
            .filter(|x| {
                x.get("controlType")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .eq_ignore_ascii_case("divider")
            })
            .count();
        let mut all_notes: Vec<String> = sec
            .get("_hierarchyNotes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        all_notes.extend(opt_notes);

        let budget_ct = if !sec_change_type.is_empty() {
            sec_change_type.clone()
        } else if doc_mode == "full" {
            "new".to_string()
        } else {
            "modified".to_string()
        };
        budget_report.push(json!({
            "title": sec_title,
            "changeType": budget_ct,
            "units": norm_items.len(),
            "maxUnits": max_units,
            "dividersIncluded": dividers_included,
            "notes": all_notes,
        }));

        processed_sections.push(json!({
            "id": sec_id,
            "title": sec_title,
            "isScreen": is_screen,
            "changeType": sec_change_type,
            "changeSummary": sec_change_summary,
            "description": sec_desc,
            "annotatedImages": annotated_files,
            "items": norm_items,
            "interactions": sec_interactions,
            "apis": sec_apis,
        }));
    }

    if processed_sections.is_empty() {
        bail!("Blueprint không có section nào để sinh TLGP.");
    }

    // Remove redundant flat editable directories for nested sub-components
    if !nested_section_ids.is_empty() {
        let mut kept = Vec::new();
        for ei in editable_items {
            let sid = ei.get("sectionId").and_then(Value::as_str).unwrap_or("");
            if nested_section_ids.contains(sid) {
                let slug = ei.get("slug").and_then(Value::as_str).unwrap_or("");
                if !slug.is_empty() {
                    let stale = editable_root.join(slug);
                    if stale.is_dir() && stale != editable_root {
                        let _ = std::fs::remove_dir_all(stale);
                    }
                }
            } else {
                kept.push(ei);
            }
        }
        editable_items = kept;
    }

    let editable_index_path = editable_root.join("editable_index.json");
    std::fs::write(
        &editable_index_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "moduleTitle": module_title,
            "sectionTitle": section_title,
            "sectionPrefix": section_prefix,
            "docMode": doc_mode,
            "items": editable_items,
        }))?,
    )?;

    // Build top-level spec.json compatible with gdocs_push & docx_compiler
    let comp_ids: HashSet<String> = processed_sections
        .iter()
        .filter(|s| !s.get("isScreen").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let screen_idx = processed_sections
        .iter()
        .position(|s| s.get("isScreen").and_then(Value::as_bool).unwrap_or(false))
        .unwrap_or(processed_sections.len() - 1);

    let mut spec_nodes: Vec<Value> = Vec::new();
    for (idx, sec) in processed_sections.iter().enumerate() {
        let node_id = if idx == screen_idx {
            "root".to_string()
        } else {
            sec["id"].as_str().unwrap_or("").to_string()
        };
        let mut child_ids: Vec<String> = Vec::new();
        if let Some(items) = sec.get("items").and_then(Value::as_array) {
            for (i_idx, it) in items.iter().enumerate() {
                let ref_sec = it.get("refSectionId").and_then(Value::as_str).unwrap_or("");
                if !ref_sec.is_empty() && comp_ids.contains(ref_sec) {
                    child_ids.push(ref_sec.to_string());
                } else {
                    let leaf_id = format!("{node_id}_item_{}", i_idx + 1);
                    child_ids.push(leaf_id.clone());
                    spec_nodes.push(json!({
                        "id": leaf_id,
                        "label": it.get("label").and_then(Value::as_str).unwrap_or(""),
                        "controlType": it.get("controlType").and_then(Value::as_str).unwrap_or(""),
                        "required": it.get("required").and_then(Value::as_bool).unwrap_or(false),
                        "maxLength": it.get("maxLength").cloned().unwrap_or(Value::Null),
                        "editable": it.get("editable").and_then(Value::as_bool).unwrap_or(false),
                        "description": it.get("description").and_then(Value::as_str).unwrap_or(""),
                        "childrenIds": [],
                        "annotatedImages": [],
                        "interactions": [],
                        "apis": [],
                    }));
                }
            }
        }
        let mut node_obj = json!({
            "id": node_id,
            "label": sec.get("title").and_then(Value::as_str).unwrap_or(""),
            "controlType": if node_id == "root" { "Screen" } else { "Component" },
            "required": false,
            "maxLength": Value::Null,
            "editable": false,
            "description": sec.get("description").and_then(Value::as_str).unwrap_or(""),
            "childrenIds": child_ids,
            "annotatedImages": sec.get("annotatedImages").cloned().unwrap_or_else(|| json!([])),
            "interactions": sec.get("interactions").cloned().unwrap_or_else(|| json!([])),
            "apis": [],
        });
        if let Some(cs) = sec.get("changeSummary").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            if let Some(no) = node_obj.as_object_mut() {
                no.insert("changeSummary".into(), json!(cs));
            }
        }
        spec_nodes.push(node_obj);
    }

    let mut spec_map = Map::new();
    spec_map.insert("sectionPrefix".into(), json!(section_prefix));
    spec_map.insert("moduleTitle".into(), json!(module_title));
    spec_map.insert("docMode".into(), json!(doc_mode));
    spec_map.insert("rootId".into(), json!("root"));
    spec_map.insert("nodes".into(), Value::Array(spec_nodes));
    if doc_mode == "upgrade" {
        spec_map.insert("baseRef".into(), json!(base_ref));
    }
    let spec_path = out_dir.join("spec.json");
    std::fs::write(&spec_path, serde_json::to_string_pretty(&Value::Object(spec_map))?)?;

    // Build Word (.docx) natively via Rust OOXML compiler
    let output_name = blueprint
        .get("outputName")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("TLGP_Output");
    let docx_path = out_dir.join(format!("{output_name}.docx"));
    compile_processed_sections_to_docx(
        &module_title,
        &processed_sections,
        out_dir,
        &docx_path,
        &section_prefix,
    )?;

    // Build Markdown preview
    let md_path = out_dir.join("TLGP_preview.md");
    compile_markdown(
        &module_title,
        &processed_sections,
        &budget_report,
        out_dir,
        &md_path,
        &doc_mode,
        &base_ref,
    )?;

    // Build 1-shot Contact Sheet `_verify_grid.png`
    let grid_path = out_dir.join("_verify_grid.png");
    let has_grid = build_verify_contact_sheet(&processed_sections, out_dir, &grid_path)?;

    Ok(json!({
        "ok": true,
        "engine": "rust",
        "docMode": doc_mode,
        "outDir": out_dir.to_string_lossy().to_string(),
        "specPath": spec_path.to_string_lossy().to_string(),
        "docxPath": docx_path.to_string_lossy().to_string(),
        "markdownPath": md_path.to_string_lossy().to_string(),
        "verifyGridPath": if has_grid { grid_path.to_string_lossy().to_string() } else { String::new() },
        "editableDir": editable_root.to_string_lossy().to_string(),
        "editableCount": editable_items.len(),
        "budget": budget_report,
    }))
}
