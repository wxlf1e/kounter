//! UTF-16 DocBlockBuilder and Step A / Step B Google Docs batch request generators.
//!
//! Direct 1:1 port of `DocBlockBuilder`, `populate_builder_from_specs`,
//! `build_step_a_requests`, and `build_step_b_requests` from `tlgp_gdocs_push.py`.

use super::plan::InsertionPlan;
use super::util::{
    format_prefixed_title, heading_font_pt, json_usize, paragraph_text, rgb_color,
    strip_leading_numbering, tab_loc, tab_range, u16len, BLACK, BODY_FONT_PT, BORDER_GRAY,
    FONT_FAMILY, HEADER_BG, INTERACTION_HEADERS, MUTED_GRAY, PLACEHOLDER_FONT_PT, TABLE_FONT_PT,
    UI_HEADERS,
};
use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

static NON_ALNUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[^A-Za-z0-9]").unwrap());

#[derive(Debug, Clone)]
pub struct TableSpec {
    pub offset: usize,
    pub rows: Vec<Vec<String>>,
    pub font_size_pt: f64,
    pub center_col0: bool,
}

#[derive(Debug, Clone)]
pub struct ImageSlotSpec {
    pub marker: String,
    pub image_paths: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DocBlockBuilder {
    pub tab_id: String,
    pub start_tag: String,
    pub end_tag: String,
    pub parts: Vec<String>,
    pub cursor: usize,
    pub heading_spans: Vec<(usize, usize, u8)>,
    pub bold_spans: Vec<(usize, usize)>,
    pub italic_muted_spans: Vec<(usize, usize)>,
    pub tables: Vec<TableSpec>,
    pub image_slots: Vec<ImageSlotSpec>,
}

impl DocBlockBuilder {
    pub fn new(tab_id: impl Into<String>, start_tag: impl Into<String>, end_tag: impl Into<String>) -> Self {
        Self {
            tab_id: tab_id.into(),
            start_tag: start_tag.into(),
            end_tag: end_tag.into(),
            parts: Vec::new(),
            cursor: 0,
            heading_spans: Vec::new(),
            bold_spans: Vec::new(),
            italic_muted_spans: Vec::new(),
            tables: Vec::new(),
            image_slots: Vec::new(),
        }
    }

    fn emit(&mut self, text: &str) -> (usize, usize) {
        let clean = text.replace("\r\n", "\n").replace('\r', "\n");
        let s = self.cursor;
        self.cursor += u16len(&clean);
        self.parts.push(clean);
        (s, self.cursor)
    }

    pub fn add_line(&mut self, text: &str) -> (usize, usize) {
        self.emit(&format!("{text}\n"))
    }

    pub fn add_heading(&mut self, level: u8, text: &str) {
        let (s, e) = self.add_line(text);
        self.heading_spans.push((s, e, level));
    }

    pub fn add_labeled_line(&mut self, label: &str, value: &str) {
        let prefix = format!("{label}: ");
        let (ls, _) = self.emit(&prefix);
        self.bold_spans.push((ls, ls + u16len(label) + 1));
        self.emit(&format!("{value}\n"));
    }

    pub fn add_placeholder(&mut self, text: &str) {
        let (s, e) = self.add_line(text);
        self.italic_muted_spans.push((s, e.saturating_sub(1)));
    }

    pub fn add_table(&mut self, rows: Vec<Vec<String>>, font_size_pt: f64, center_col0: bool) {
        let (s, _) = self.add_line("");
        self.tables.push(TableSpec {
            offset: s,
            rows,
            font_size_pt,
            center_col0,
        });
    }

    pub fn add_image_slot(&mut self, marker: String, image_paths: Vec<String>) {
        self.add_line(&marker);
        self.image_slots.push(ImageSlotSpec {
            marker,
            image_paths,
        });
    }

    pub fn full_text(&self) -> String {
        self.parts.concat()
    }
}

fn value_as_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(other) => other.to_string(),
    }
}

fn value_id_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Traverse `spec.json` nodes in exact `doc_builder.py` post-order DFS.
pub fn collect_dfs_components(
    spec: &Value,
) -> (Vec<Value>, Option<Value>, HashMap<String, Value>) {
    let nodes = spec
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes_map: HashMap<String, Value> = HashMap::new();
    for n in &nodes {
        if n.is_object() {
            if let Some(id_val) = n.get("id").filter(|v| !v.is_null()) {
                nodes_map.insert(value_id_string(id_val), n.clone());
            }
        }
    }
    let root_id = spec
        .get("rootId")
        .and_then(|v| if v.is_null() { None } else { Some(value_id_string(v)) })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "root".to_string());

    let mut dfs_order: Vec<String> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();

    fn dfs(
        node_id: &str,
        root_id: &str,
        nodes_map: &HashMap<String, Value>,
        visited: &mut HashSet<String>,
        dfs_order: &mut Vec<String>,
    ) {
        if visited.contains(node_id) {
            return;
        }
        visited.insert(node_id.to_string());
        let Some(node) = nodes_map.get(node_id) else {
            return;
        };
        if let Some(cids) = node.get("childrenIds").and_then(Value::as_array) {
            for cid in cids {
                let child_id = value_id_string(cid);
                let has_children = nodes_map
                    .get(&child_id)
                    .and_then(|c| c.get("childrenIds"))
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                if has_children {
                    dfs(&child_id, root_id, nodes_map, visited, dfs_order);
                }
            }
        }
        if node_id != root_id {
            dfs_order.push(node_id.to_string());
        }
    }

    dfs(&root_id, &root_id, &nodes_map, &mut visited, &mut dfs_order);

    for n in &nodes {
        let Some(id_val) = n.get("id").filter(|v| !v.is_null()) else {
            continue;
        };
        let nid = value_id_string(id_val);
        let has_children = n
            .get("childrenIds")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if nid != root_id && !visited.contains(&nid) && has_children {
            dfs(&nid, &root_id, &nodes_map, &mut visited, &mut dfs_order);
        }
    }

    let sub_components: Vec<Value> = dfs_order
        .iter()
        .filter_map(|cid| nodes_map.get(cid).cloned())
        .collect();
    let screen_node = nodes_map.get(&root_id).cloned();
    (sub_components, screen_node, nodes_map)
}

/// Resolve existing annotated PNG paths for a component or screen node.
pub fn resolve_images(node: &Value, spec_dir: &Path) -> Vec<String> {
    let mut resolved = Vec::new();
    let Some(arr) = node.get("annotatedImages").and_then(Value::as_array) else {
        return resolved;
    };
    for rel in arr {
        let rel_s = value_as_string(Some(rel)).trim().to_string();
        if rel_s.is_empty() {
            continue;
        }
        let p = Path::new(&rel_s);
        let cand = if p.is_absolute() {
            p.to_path_buf()
        } else {
            spec_dir.join(p)
        };
        if cand.is_file() {
            let abs = cand.canonicalize().unwrap_or(cand);
            resolved.push(abs.to_string_lossy().into_owned());
        }
    }
    resolved
}

pub fn parse_bool(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n
            .as_i64()
            .map(|x| x != 0)
            .or_else(|| n.as_f64().map(|x| x != 0.0))
            .unwrap_or(false),
        Some(Value::String(s)) => {
            matches!(
                s.trim().to_lowercase().as_str(),
                "true" | "1" | "yes" | "có" | "co" | "y"
            )
        }
        _ => false,
    }
}

pub fn fmt_opt_bool(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "Không".to_string(),
        other => {
            if parse_bool(other) {
                "Có".to_string()
            } else {
                "Không".to_string()
            }
        }
    }
}

pub fn build_ui_rows(children_ids: &[Value], nodes_map: &HashMap<String, Value>) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = vec![UI_HEADERS.iter().map(|s| s.to_string()).collect()];
    for (idx, cid) in children_ids.iter().enumerate() {
        let cid_str = value_id_string(cid);
        let Some(child) = nodes_map.get(&cid_str) else {
            rows.push(vec![
                (idx + 1).to_string(),
                format!("Node {cid_str}"),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ]);
            continue;
        };
        let has_children = child
            .get("childrenIds")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let control_type = if has_children {
            "Component".to_string()
        } else {
            value_as_string(child.get("controlType"))
        };
        let max_len = match child.get("maxLength") {
            None | Some(Value::Null) => String::new(),
            other => value_as_string(other),
        };
        rows.push(vec![
            (idx + 1).to_string(),
            value_as_string(child.get("label")),
            control_type,
            fmt_opt_bool(child.get("required")),
            max_len,
            fmt_opt_bool(child.get("editable")),
            value_as_string(child.get("description")),
        ]);
    }
    rows
}

/// Populate Headings, Descriptions, Image Slots, and Tables across 1 or more specs.
pub fn populate_builder_from_specs(
    builder: &mut DocBlockBuilder,
    spec_paths: &[PathBuf],
    plan: &InsertionPlan,
    section_prefix: &str,
    section_title: &str,
    module_title: &str,
    number_headings: bool,
) -> Result<usize> {
    let start_tag = builder.start_tag.clone();
    builder.add_line(&start_tag);

    let clean_section = strip_leading_numbering(section_title);
    let clean_module = if !plan.resolved_module_title.is_empty() {
        plan.resolved_module_title.clone()
    } else {
        strip_leading_numbering(module_title)
    };
    let prefix = {
        let p = section_prefix.trim();
        if p.is_empty() { "1.4" } else { p }
    };

    if plan.emit_top_h2 {
        let h2_text = if number_headings {
            format!("{prefix} {clean_section}").trim().to_string()
        } else if !clean_section.is_empty() {
            clean_section
        } else {
            prefix.to_string()
        };
        builder.add_heading(2, &h2_text);
    }

    let explicit_number = plan.explicit_module_number.trim().to_string();
    let native_number = if number_headings || !explicit_number.is_empty() {
        String::new()
    } else {
        plan.native_module_number.trim().to_string()
    };
    let has_explicit = !explicit_number.is_empty();
    let number_h3 = number_headings || has_explicit;
    // Children (H4/H5) carry numbers derived from the module's explicit or native number.
    let number_children = number_headings || has_explicit || !native_number.is_empty();

    let comp_base = if !clean_module.is_empty() {
        let base = if has_explicit {
            explicit_number.clone()
        } else if !native_number.is_empty() {
            native_number.clone()
        } else {
            format!("{prefix}.{}", plan.next_module_index)
        };
        let h3_text = if number_h3 {
            format!("{base} {clean_module}")
        } else {
            clean_module
        };
        builder.add_heading(3, &h3_text);
        base
    } else if has_explicit {
        explicit_number
    } else {
        prefix.to_string()
    };

    let mut section_counter = 0usize;
    let mut img_slot_counter = 0usize;

    for sp in spec_paths {
        let raw_txt = std::fs::read_to_string(sp)
            .map_err(|e| anyhow!("Không đọc được spec.json {}: {e}", sp.display()))?;
        let spec_raw: Value = serde_json::from_str(&raw_txt)
            .map_err(|e| anyhow!("spec.json không hợp lệ {}: {e}", sp.display()))?;
        let spec_dir = sp.parent().unwrap_or_else(|| Path::new("."));
        let (sub_components, screen_node, nodes_map) = collect_dfs_components(&spec_raw);

        let mut ordered_sections: Vec<(Value, String)> = sub_components
            .into_iter()
            .map(|comp| {
                let title = format_prefixed_title(&value_as_string(comp.get("label")), "Component");
                (comp, title)
            })
            .collect();
        if let Some(screen) = screen_node {
            let title = format_prefixed_title(&value_as_string(screen.get("label")), "Màn hình");
            ordered_sections.push((screen, title));
        }

        for (node, base_title) in ordered_sections {
            section_counter += 1;
            let display_idx = plan.start_section_offset + section_counter;
            let num = format!("{comp_base}.{display_idx}");
            let h4_text = if number_children {
                format!("{num} {base_title}")
            } else {
                base_title
            };
            builder.add_heading(4, &h4_text);

            // Part 1: Thông tin chung về chức năng
            let h5_1 = if number_children {
                format!("{num}.1 Thông tin chung về chức năng:")
            } else {
                "Thông tin chung về chức năng".to_string()
            };
            builder.add_heading(5, &h5_1);
            builder.add_labeled_line(
                "Vai trò nghiệp vụ",
                value_as_string(node.get("description")).trim(),
            );
            let change_summary = value_as_string(node.get("changeSummary")).trim().to_string();
            if !change_summary.is_empty() {
                builder.add_labeled_line("Phạm vi nâng cấp", &change_summary);
            }
            let node_loc = value_as_string(node.get("screenLocation")).trim().to_string();
            let explicit_loc = if !node_loc.is_empty() {
                node_loc
            } else {
                value_as_string(spec_raw.get("screenLocation")).trim().to_string()
            };
            if !explicit_loc.is_empty() {
                builder.add_labeled_line("Vị trí màn hình", &explicit_loc);
            }

            // Part 2: Mô tả các thành phần trên màn hình
            let h5_2 = if number_children {
                format!("{num}.2 Mô tả các thành phần trên màn hình:")
            } else {
                "Mô tả các thành phần trên màn hình".to_string()
            };
            builder.add_heading(5, &h5_2);

            let img_paths = resolve_images(&node, spec_dir);
            if !img_paths.is_empty() {
                img_slot_counter += 1;
                let cleaned_tag = NON_ALNUM_RE.replace_all(&builder.start_tag, "");
                let tag_token = if cleaned_tag.len() > 8 {
                    &cleaned_tag[cleaned_tag.len() - 8..]
                } else {
                    &cleaned_tag
                };
                let marker = format!("[[TLGP_IMG_{tag_token}_{img_slot_counter}]]");
                builder.add_image_slot(marker, img_paths);
            } else {
                builder.add_placeholder("[Placeholder: Input ảnh minh họa màn hình tại đây]");
            }

            if let Some(children_ids) = node.get("childrenIds").and_then(Value::as_array) {
                if !children_ids.is_empty() {
                    builder.add_table(build_ui_rows(children_ids, &nodes_map), TABLE_FONT_PT, true);
                }
            }

            // Part 3: Xử lý luồng sự kiện tương tác
            let h5_3 = if number_children {
                format!("{num}.3 Xử lý luồng sự kiện tương tác:")
            } else {
                "Xử lý luồng sự kiện tương tác".to_string()
            };
            builder.add_heading(5, &h5_3);

            let interactions: Vec<(String, String)> = node
                .get("interactions")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| {
                            if !it.is_object() {
                                return None;
                            }
                            let act = value_as_string(it.get("action"));
                            let react = value_as_string(it.get("reaction"));
                            if act.trim().is_empty() && react.trim().is_empty() {
                                None
                            } else {
                                Some((act, react))
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();

            if !interactions.is_empty() {
                let mut inter_rows: Vec<Vec<String>> =
                    vec![INTERACTION_HEADERS.iter().map(|s| s.to_string()).collect()];
                for (act, react) in interactions {
                    inter_rows.push(vec![act, react]);
                }
                builder.add_table(inter_rows, TABLE_FONT_PT, false);
            } else {
                builder.add_placeholder("(Không có luồng sự kiện tương tác)");
            }
        }
    }

    let end_tag = builder.end_tag.clone();
    builder.add_line(&end_tag);
    Ok(section_counter)
}

pub fn non_heading_spans(builder: &DocBlockBuilder) -> Vec<(usize, usize)> {
    let mut heading_ranges: Vec<(usize, usize)> = builder
        .heading_spans
        .iter()
        .map(|&(hs, he, _)| (hs, he))
        .collect();
    heading_ranges.sort();
    let mut spans = Vec::new();
    let mut cur_pos = 0usize;
    for (hs, he) in heading_ranges {
        if hs > cur_pos {
            spans.push((cur_pos, hs));
        }
        cur_pos = cur_pos.max(he);
    }
    if cur_pos < builder.cursor {
        spans.push((cur_pos, builder.cursor));
    }
    spans
}

pub fn build_tabbed_heading_text(builder: &DocBlockBuilder, base_nest: usize) -> String {
    let raw = builder.full_text();
    let heading_by_start: HashMap<usize, u8> = builder
        .heading_spans
        .iter()
        .map(|&(hs, _, lvl)| (hs, lvl))
        .collect();
    let mut out = String::with_capacity(raw.len() + builder.heading_spans.len() * 4);
    let mut pos = 0usize;
    for line in raw.split_inclusive('\n') {
        if let Some(&lvl) = heading_by_start.get(&pos) {
            if lvl > 1 {
                let tab_count = (lvl as usize - 1).saturating_sub(base_nest);
                for _ in 0..tab_count {
                    out.push('\t');
                }
            }
            out.push_str(line);
        } else if line.starts_with('\t') {
            let lead_tabs = line.bytes().take_while(|&b| b == b'\t').count();
            for _ in 0..lead_tabs {
                out.push(' ');
            }
            out.push_str(&line[lead_tabs..]);
        } else {
            out.push_str(line);
        }
        pos += u16len(line);
    }
    out
}

/// Build Step A raw Google Docs API requests wrapped for `gdocs mutate batch`.
pub fn build_step_a_requests(
    builder: &DocBlockBuilder,
    plan: &InsertionPlan,
    auto_number_bullets: bool,
) -> Vec<Value> {
    let tab_id = builder.tab_id.as_str();
    let mut reqs: Vec<Value> = Vec::new();

    if plan.delete_end > plan.insert_at {
        reqs.push(json!({
            "deleteContentRange": {
                "range": tab_range(plan.insert_at, plan.delete_end, tab_id)
            }
        }));
    }

    let mut raw_text = if auto_number_bullets {
        build_tabbed_heading_text(builder, plan.bullet_base_nest)
    } else {
        builder.full_text()
    };
    let base = if plan.prepend_newline {
        raw_text = format!("\n{raw_text}");
        plan.insert_at + 1
    } else {
        plan.insert_at
    };

    reqs.push(json!({
        "insertText": {
            "location": tab_loc(plan.insert_at, tab_id),
            "text": raw_text,
        }
    }));

    let body_spans = non_heading_spans(builder);
    if auto_number_bullets {
        let inserted_len = u16len(&raw_text) - usize::from(plan.prepend_newline);
        let start_tag_len = if plan.skip_start_tag_bullet {
            u16len(&format!("{}\n", builder.start_tag))
        } else {
            0
        };
        let bullets_start = base + start_tag_len;
        if bullets_start < base + inserted_len {
            let brng = tab_range(bullets_start, base + inserted_len, tab_id);
            reqs.push(json!({
                "deleteParagraphBullets": { "range": brng.clone() }
            }));
            reqs.push(json!({
                "updateParagraphStyle": {
                    "range": brng.clone(),
                    "paragraphStyle": {
                        "indentStart": { "magnitude": 0, "unit": "PT" },
                        "indentFirstLine": { "magnitude": 0, "unit": "PT" },
                    },
                    "fields": "indentStart,indentFirstLine",
                }
            }));
            reqs.push(json!({
                "createParagraphBullets": {
                    "range": brng,
                    "bulletPreset": "NUMBERED_DECIMAL_NESTED",
                }
            }));
        }
    }

    let content_start = base;
    let content_end = base + builder.cursor;
    let full_rng = tab_range(content_start, content_end, tab_id);

    if auto_number_bullets {
        for &(ns, ne) in &body_spans {
            reqs.push(json!({
                "deleteParagraphBullets": {
                    "range": tab_range(base + ns, base + ne, tab_id)
                }
            }));
        }
    } else {
        reqs.push(json!({
            "deleteParagraphBullets": { "range": full_rng.clone() }
        }));
    }

    reqs.push(json!({
        "updateParagraphStyle": {
            "range": full_rng.clone(),
            "paragraphStyle": {
                "namedStyleType": "NORMAL_TEXT",
                "spaceAbove": { "magnitude": 2, "unit": "PT" },
                "spaceBelow": { "magnitude": 3, "unit": "PT" },
            },
            "fields": "namedStyleType,spaceAbove,spaceBelow",
        }
    }));
    reqs.push(json!({
        "updateTextStyle": {
            "range": full_rng,
            "textStyle": {
                "fontSize": { "magnitude": BODY_FONT_PT, "unit": "PT" },
                "weightedFontFamily": { "fontFamily": FONT_FAMILY, "weight": 400 },
                "bold": false,
                "italic": false,
                "foregroundColor": rgb_color(BLACK),
            },
            "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
        }
    }));

    for &(hs, he, lvl) in &builder.heading_spans {
        let abs_s = base + hs;
        let abs_e = base + he;
        let (space_above, space_below) = match lvl {
            2 => (14, 6),
            3 => (12, 6),
            4 => (12, 4),
            5 => (8, 4),
            _ => (8, 4),
        };
        let (first_pt, start_pt) = if auto_number_bullets {
            match lvl {
                2 => (24.0_f64, 28.0_f64),
                3 => (36.0, 40.0),
                4 => (48.0, 52.0),
                5 => (54.0, 58.0),
                _ => (48.0, 52.0),
            }
        } else {
            (0.0, 0.0)
        };
        reqs.push(json!({
            "updateParagraphStyle": {
                "range": tab_range(abs_s, abs_e, tab_id),
                "paragraphStyle": {
                    "namedStyleType": format!("HEADING_{lvl}"),
                    "spaceAbove": { "magnitude": space_above, "unit": "PT" },
                    "spaceBelow": { "magnitude": space_below, "unit": "PT" },
                    "indentFirstLine": { "magnitude": first_pt, "unit": "PT" },
                    "indentStart": { "magnitude": start_pt, "unit": "PT" },
                    "keepWithNext": true,
                },
                "fields": "namedStyleType,spaceAbove,spaceBelow,indentFirstLine,indentStart,keepWithNext",
            }
        }));
        reqs.push(json!({
            "updateTextStyle": {
                "range": tab_range(abs_s, abs_e.saturating_sub(1), tab_id),
                "textStyle": {
                    "fontSize": { "magnitude": heading_font_pt(lvl), "unit": "PT" },
                    "weightedFontFamily": { "fontFamily": FONT_FAMILY, "weight": 700 },
                    "bold": true,
                    "italic": false,
                    "foregroundColor": rgb_color(BLACK),
                },
                "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
            }
        }));
    }

    push_body_tail(&mut reqs, builder, &body_spans, base, tab_id);

    reqs.into_iter()
        .map(|r| json!({ "op": "raw", "raw_request": r }))
        .collect()
}

/// Body indents, bold/italic spans and table skeletons — identical for every Step A variant.
fn push_body_tail(
    reqs: &mut Vec<Value>,
    builder: &DocBlockBuilder,
    body_spans: &[(usize, usize)],
    base: usize,
    tab_id: &str,
) {
    for &(ns, ne) in body_spans {
        reqs.push(json!({
            "updateParagraphStyle": {
                "range": tab_range(base + ns, base + ne, tab_id),
                "paragraphStyle": {
                    "indentStart": { "magnitude": 0, "unit": "PT" },
                    "indentFirstLine": { "magnitude": 0, "unit": "PT" },
                },
                "fields": "indentStart,indentFirstLine",
            }
        }));
    }

    for &(bs, be) in &builder.bold_spans {
        if be > bs {
            reqs.push(json!({
                "updateTextStyle": {
                    "range": tab_range(base + bs, base + be, tab_id),
                    "textStyle": { "bold": true },
                    "fields": "bold",
                }
            }));
        }
    }

    for &(ps, pe) in &builder.italic_muted_spans {
        if pe > ps {
            reqs.push(json!({
                "updateTextStyle": {
                    "range": tab_range(base + ps, base + pe, tab_id),
                    "textStyle": {
                        "italic": true,
                        "fontSize": { "magnitude": PLACEHOLDER_FONT_PT, "unit": "PT" },
                        "foregroundColor": rgb_color(MUTED_GRAY),
                    },
                    "fields": "italic,fontSize,foregroundColor",
                }
            }));
        }
    }

    let mut tables_desc: Vec<&TableSpec> = builder.tables.iter().collect();
    tables_desc.sort_by(|a, b| b.offset.cmp(&a.offset));
    for ts in tables_desc {
        let rows = ts.rows.len();
        let cols = ts.rows.first().map(|r| r.len()).unwrap_or(0);
        if rows > 0 && cols > 0 {
            reqs.push(json!({
                "insertTable": {
                    "rows": rows,
                    "columns": cols,
                    "location": tab_loc(base + ts.offset, tab_id),
                }
            }));
        }
    }
}

/// Step A when the module heading joins the original document's own numbered list.
///
/// The block is inserted at the start of the native list paragraph that follows it, so every
/// inserted paragraph inherits that list. Bullets are then removed from everything except the
/// module HEADING_3, which keeps the document's native auto-number (e.g. 1.3.5). No new list is
/// created, so numbering never restarts at 1. `anchor_indent` = (indentStart, indentFirstLine)
/// of that native paragraph, re-applied to the module heading.
pub fn build_step_a_requests_native(
    builder: &DocBlockBuilder,
    plan: &InsertionPlan,
    anchor_indent: Option<(Value, Value)>,
) -> Vec<Value> {
    let Some(&(h3_start, h3_end, _)) = builder.heading_spans.iter().find(|&&(_, _, lvl)| lvl == 3)
    else {
        return build_step_a_requests(builder, plan, false);
    };
    let tab_id = builder.tab_id.as_str();
    let mut reqs: Vec<Value> = Vec::new();

    if plan.delete_end > plan.insert_at {
        reqs.push(json!({
            "deleteContentRange": {
                "range": tab_range(plan.insert_at, plan.delete_end, tab_id)
            }
        }));
    }

    let base = plan.insert_at;
    reqs.push(json!({
        "insertText": {
            "location": tab_loc(base, tab_id),
            "text": builder.full_text(),
        }
    }));

    if h3_start > 0 {
        reqs.push(json!({
            "deleteParagraphBullets": { "range": tab_range(base, base + h3_start, tab_id) }
        }));
    }
    if builder.cursor > h3_end {
        reqs.push(json!({
            "deleteParagraphBullets": {
                "range": tab_range(base + h3_end, base + builder.cursor, tab_id)
            }
        }));
    }

    let full_rng = tab_range(base, base + builder.cursor, tab_id);
    reqs.push(json!({
        "updateParagraphStyle": {
            "range": full_rng.clone(),
            "paragraphStyle": {
                "namedStyleType": "NORMAL_TEXT",
                "spaceAbove": { "magnitude": 2, "unit": "PT" },
                "spaceBelow": { "magnitude": 3, "unit": "PT" },
            },
            "fields": "namedStyleType,spaceAbove,spaceBelow",
        }
    }));
    reqs.push(json!({
        "updateTextStyle": {
            "range": full_rng,
            "textStyle": {
                "fontSize": { "magnitude": BODY_FONT_PT, "unit": "PT" },
                "weightedFontFamily": { "fontFamily": FONT_FAMILY, "weight": 400 },
                "bold": false,
                "italic": false,
                "foregroundColor": rgb_color(BLACK),
            },
            "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
        }
    }));

    for &(hs, he, lvl) in &builder.heading_spans {
        let abs_s = base + hs;
        let abs_e = base + he;
        let (space_above, space_below) = match lvl {
            2 => (14, 6),
            3 => (12, 6),
            4 => (12, 4),
            5 => (8, 4),
            _ => (8, 4),
        };
        let zero = json!({ "magnitude": 0, "unit": "PT" });
        let indents = if hs == h3_start {
            anchor_indent.clone()
        } else {
            Some((zero.clone(), zero))
        };
        let mut para_style = json!({
            "namedStyleType": format!("HEADING_{lvl}"),
            "spaceAbove": { "magnitude": space_above, "unit": "PT" },
            "spaceBelow": { "magnitude": space_below, "unit": "PT" },
            "keepWithNext": true,
        });
        let mut fields = vec!["namedStyleType", "spaceAbove", "spaceBelow", "keepWithNext"];
        if let Some((start, first)) = indents {
            para_style["indentStart"] = start;
            para_style["indentFirstLine"] = first;
            fields.push("indentStart");
            fields.push("indentFirstLine");
        }
        reqs.push(json!({
            "updateParagraphStyle": {
                "range": tab_range(abs_s, abs_e, tab_id),
                "paragraphStyle": para_style,
                "fields": fields.join(","),
            }
        }));
        reqs.push(json!({
            "updateTextStyle": {
                "range": tab_range(abs_s, abs_e.saturating_sub(1), tab_id),
                "textStyle": {
                    "fontSize": { "magnitude": heading_font_pt(lvl), "unit": "PT" },
                    "weightedFontFamily": { "fontFamily": FONT_FAMILY, "weight": 700 },
                    "bold": true,
                    "italic": false,
                    "foregroundColor": rgb_color(BLACK),
                },
                "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
            }
        }));
    }

    let body_spans = non_heading_spans(builder);
    push_body_tail(&mut reqs, builder, &body_spans, base, tab_id);

    reqs.into_iter()
        .map(|r| json!({ "op": "raw", "raw_request": r }))
        .collect()
}

/// Locate newly inserted tables between START/END markers and fill cells in reverse index order.
pub fn build_step_b_requests(content: &[Value], builder: &DocBlockBuilder) -> Result<Vec<Value>> {
    let tab_id = builder.tab_id.as_str();
    let mut start_el: Option<&Value> = None;
    let mut end_el: Option<&Value> = None;
    let mut found_tables: Vec<&Value> = Vec::new();

    let mut in_zone = false;
    for el in content {
        let txt = paragraph_text(el);
        if txt.contains(&builder.start_tag) {
            start_el = Some(el);
            in_zone = true;
            continue;
        }
        if in_zone && txt.contains(&builder.end_tag) {
            end_el = Some(el);
            break;
        }
        if in_zone && el.get("table").is_some() {
            found_tables.push(el);
        }
    }

    let (Some(start_el), Some(end_el)) = (start_el, end_el) else {
        bail!(
            "Không tìm thấy vùng marker START/END sau Step A khi đồng bộ bảng trên Google Docs."
        );
    };
    if found_tables.len() != builder.tables.len() {
        bail!(
            "Số bảng tìm thấy ({}) không khớp số bảng cần điền ({}).",
            found_tables.len(),
            builder.tables.len()
        );
    }

    let mut cell_writes: Vec<(usize, String, bool, f64, bool)> = Vec::new();
    let mut table_style_reqs: Vec<Value> = Vec::new();

    let border_spec = json!({
        "color": rgb_color(BORDER_GRAY),
        "width": { "magnitude": 0.75, "unit": "PT" },
        "dashStyle": "SOLID",
    });

    for (tbl_el, spec) in found_tables.iter().zip(builder.tables.iter()) {
        let tbl_start = json_usize(tbl_el.get("startIndex"), 0);
        let t_rows = tbl_el
            .get("table")
            .and_then(|t| t.get("tableRows"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let row_count = spec.rows.len();
        let col_count = spec.rows.first().map(|r| r.len()).unwrap_or(0);

        table_style_reqs.push(json!({
            "updateTableCellStyle": {
                "tableRange": {
                    "tableCellLocation": {
                        "tableStartLocation": tab_loc(tbl_start, tab_id),
                        "rowIndex": 0,
                        "columnIndex": 0,
                    },
                    "rowSpan": row_count,
                    "columnSpan": col_count,
                },
                "tableCellStyle": {
                    "borderTop": border_spec.clone(),
                    "borderBottom": border_spec.clone(),
                    "borderLeft": border_spec.clone(),
                    "borderRight": border_spec.clone(),
                    "paddingTop": { "magnitude": 4.5, "unit": "PT" },
                    "paddingBottom": { "magnitude": 4.5, "unit": "PT" },
                    "paddingLeft": { "magnitude": 5.5, "unit": "PT" },
                    "paddingRight": { "magnitude": 5.5, "unit": "PT" },
                },
                "fields": "borderTop,borderBottom,borderLeft,borderRight,paddingTop,paddingBottom,paddingLeft,paddingRight",
            }
        }));

        if row_count > 0 {
            table_style_reqs.push(json!({
                "updateTableCellStyle": {
                    "tableRange": {
                        "tableCellLocation": {
                            "tableStartLocation": tab_loc(tbl_start, tab_id),
                            "rowIndex": 0,
                            "columnIndex": 0,
                        },
                        "rowSpan": 1,
                        "columnSpan": col_count,
                    },
                    "tableCellStyle": { "backgroundColor": rgb_color(HEADER_BG) },
                    "fields": "backgroundColor",
                }
            }));
        }

        for (r_idx, row_vals) in spec.rows.iter().enumerate() {
            let Some(t_row) = t_rows.get(r_idx) else {
                continue;
            };
            let Some(t_cells) = t_row.get("tableCells").and_then(Value::as_array) else {
                continue;
            };
            for (c_idx, val) in row_vals.iter().enumerate() {
                let Some(cell) = t_cells.get(c_idx) else {
                    continue;
                };
                let Some(first_c) = cell
                    .get("content")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                else {
                    continue;
                };
                let c_start = json_usize(first_c.get("startIndex"), 0);
                let is_hdr = r_idx == 0;
                let is_center = is_hdr || (spec.center_col0 && c_idx == 0);
                cell_writes.push((c_start, val.clone(), is_hdr, spec.font_size_pt, is_center));
            }
        }
    }

    let mut reqs: Vec<Value> = Vec::new();

    // 1. Delete END tag first (highest index above all tables); guard against deleting doc's final newline.
    let max_body_end = content
        .iter()
        .map(|el| json_usize(el.get("endIndex"), 2))
        .max()
        .unwrap_or(2);
    let end_start = json_usize(end_el.get("startIndex"), 0);
    let end_stop = json_usize(end_el.get("endIndex"), 0).min(max_body_end.saturating_sub(1).max(1));
    if end_stop > end_start {
        reqs.push(json!({
            "deleteContentRange": {
                "range": tab_range(end_start, end_stop, tab_id)
            }
        }));
    }

    // 2. Apply table cell styles BEFORE deleting START tag so tableStartLocation never shifts.
    reqs.extend(table_style_reqs);

    // 3. Populate & style every cell strictly in descending UTF-16 startIndex order.
    cell_writes.sort_by(|a, b| b.0.cmp(&a.0));
    for (c_start, raw_val, is_hdr, font_pt, is_center) in cell_writes {
        let val = raw_val.replace("\r\n", "\n").replace('\r', "\n");
        let val_len = u16len(&val);
        if !val.is_empty() {
            reqs.push(json!({
                "insertText": {
                    "location": tab_loc(c_start, tab_id),
                    "text": val,
                }
            }));
            reqs.push(json!({
                "updateTextStyle": {
                    "range": tab_range(c_start, c_start + val_len, tab_id),
                    "textStyle": {
                        "fontSize": { "magnitude": font_pt, "unit": "PT" },
                        "weightedFontFamily": {
                            "fontFamily": FONT_FAMILY,
                            "weight": if is_hdr { 700 } else { 400 },
                        },
                        "bold": is_hdr,
                        "italic": false,
                        "foregroundColor": rgb_color(BLACK),
                    },
                    "fields": "fontSize,weightedFontFamily,bold,italic,foregroundColor",
                }
            }));
        }
        if is_center {
            reqs.push(json!({
                "updateParagraphStyle": {
                    "range": tab_range(c_start, c_start + val_len + 1, tab_id),
                    "paragraphStyle": {
                        "alignment": "CENTER",
                        "spaceAbove": { "magnitude": 2, "unit": "PT" },
                        "spaceBelow": { "magnitude": 2, "unit": "PT" },
                    },
                    "fields": "alignment,spaceAbove,spaceBelow",
                }
            }));
        } else {
            reqs.push(json!({
                "updateParagraphStyle": {
                    "range": tab_range(c_start, c_start + val_len + 1, tab_id),
                    "paragraphStyle": {
                        "spaceAbove": { "magnitude": 2, "unit": "PT" },
                        "spaceBelow": { "magnitude": 2, "unit": "PT" },
                    },
                    "fields": "spaceAbove,spaceBelow",
                }
            }));
        }
    }

    // 4. Delete START tag last.
    reqs.push(json!({
        "deleteContentRange": {
            "range": tab_range(
                json_usize(start_el.get("startIndex"), 0),
                json_usize(start_el.get("endIndex"), 0),
                tab_id,
            )
        }
    }));

    Ok(reqs
        .into_iter()
        .map(|r| json!({ "op": "raw", "raw_request": r }))
        .collect())
}

/// Compute fixed column widths (in PT) matching the Python `.docx` generator proportions
/// (`tlgp_standalone_engine.py`: 7-col `[0.45, 1.35, 0.85, 0.65, 0.75, 0.65, 1.93]` in,
/// 2-col `[2.5, 4.13]` in) scaled to the target Google Doc's full usable page width.
pub fn compute_python_table_col_widths_pt(col_count: usize, target_width_pt: f64) -> Vec<f64> {
    let total = target_width_pt.clamp(420.0, 540.0);
    if col_count == 7 {
        // Proportions tuned so every header ("STT", "Loại Control", "Bắt buộc", "Độ dài tối đa",
        // "Chỉnh sửa") fits cleanly without vertical squishing while matching Python's full width.
        let weights = [34.0, 94.0, 60.0, 48.0, 54.0, 48.0, 128.0];
        let wsum: f64 = weights.iter().sum();
        let mut cols: Vec<f64> = weights
            .iter()
            .map(|w| ((w / wsum) * total * 2.0).round() / 2.0)
            .collect();
        let diff = total - cols.iter().sum::<f64>();
        if let Some(last) = cols.last_mut() {
            *last = (*last + diff).max(80.0);
        }
        return cols;
    }
    if col_count == 2 {
        // Exact Python interaction table ratio: 2.5" / (2.5" + 4.13")
        let left = ((2.5 / 6.63) * total * 2.0).round() / 2.0;
        let right = (total - left).max(160.0);
        return vec![left, right];
    }
    if col_count == 0 {
        return Vec::new();
    }
    let each = ((total / col_count as f64) * 2.0).round() / 2.0;
    vec![each; col_count]
}

/// Build `updateTableColumnProperties` batch ops for every newly inserted table between
/// START/END markers so every table spans 100% of the page width with exact Python column ratios
/// (replacing the slow, narrow-column `gdocs mutate auto-fit-tables` loop).
pub fn build_table_column_width_requests(
    content: &[Value],
    builder: &DocBlockBuilder,
    target_width_pt: f64,
) -> Vec<Value> {
    let tab_id = builder.tab_id.as_str();
    let mut found_tables: Vec<&Value> = Vec::new();
    let mut in_zone = false;
    for el in content {
        let txt = paragraph_text(el);
        if txt.contains(&builder.start_tag) {
            in_zone = true;
            continue;
        }
        if in_zone && txt.contains(&builder.end_tag) {
            break;
        }
        if in_zone && el.get("table").is_some() {
            found_tables.push(el);
        }
    }
    if found_tables.len() != builder.tables.len() {
        return Vec::new();
    }
    let mut reqs: Vec<Value> = Vec::new();
    for (tbl_el, spec) in found_tables.iter().zip(builder.tables.iter()) {
        let tbl_start = json_usize(tbl_el.get("startIndex"), 0);
        let col_count = spec.rows.first().map(|r| r.len()).unwrap_or(0);
        if tbl_start == 0 || col_count == 0 {
            continue;
        }
        let widths = compute_python_table_col_widths_pt(col_count, target_width_pt);
        for (c_idx, w_pt) in widths.into_iter().enumerate() {
            reqs.push(json!({
                "op": "raw",
                "raw_request": {
                    "updateTableColumnProperties": {
                        "tableStartLocation": tab_loc(tbl_start, tab_id),
                        "columnIndices": [c_idx],
                        "tableColumnProperties": {
                            "widthType": "FIXED_WIDTH",
                            "width": { "magnitude": w_pt, "unit": "PT" },
                        },
                        "fields": "widthType,width",
                    }
                }
            }));
        }
    }
    reqs
}
