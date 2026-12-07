//! 2-Phase Smart Component Granularity & Coalescing Optimizer (1:1 port of `tlgp_auto_generate.py`).
//!
//! - `optimize_component_items`: strictly enforces `<= max_units` (default 20) by dropping
//!   priority-3 Dividers first, merging `mergeGroup` pairs next, dropping priority-2 decorative
//!   items third, and trimming tail as a last resort.
//! - `optimize_section_hierarchy`:
//!   * Phase 1: Exact 0/1 Knapsack static inlining into parent Screen
//!   * Phase 2: Spatially adjacent static sibling coalescing (respecting protected barriers)
//!   * Bonus cleanup pass: inline any remaining tiny static components into freed slots.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const MAX_UNITS_PER_COMPONENT: usize = 20;
pub const MIN_STATIC_COMPONENT_UNITS: usize = 8;

static PROTECTED_STATE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(popup|modal|dialog|drawer|dropdown|menu|tooltip|popover|bulk|alert|confirm|sheet|sidebar|overlay|expanded)").unwrap()
});
static COMP_PREFIX_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^\s*component\s+").unwrap());

pub fn val_i64(v: Option<&Value>, default: i64) -> i64 {
    v.and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
        .unwrap_or(default)
}

pub fn bounds_arr(v: Option<&Value>) -> Option<[i64; 4]> {
    let arr = v?.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    Some([
        val_i64(arr.first(), 0),
        val_i64(arr.get(1), 0),
        val_i64(arr.get(2), 0),
        val_i64(arr.get(3), 0),
    ])
}

pub fn union_bounds(a: [i64; 4], b: [i64; 4]) -> [i64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

pub fn bounds_to_json(b: [i64; 4]) -> Value {
    json!([b[0], b[1], b[2], b[3]])
}

/// Maximize item count while strictly enforcing `len(items) <= max_units`.
pub fn optimize_component_items(items: &[Value], max_units: usize) -> (Vec<Value>, Vec<String>) {
    let mut notes: Vec<String> = Vec::new();
    let mut cur: Vec<Value> = items.to_vec();

    if cur.len() <= max_units {
        return (cur, notes);
    }

    // Pass 1: drop lowest-priority Dividers one by one from the end
    while cur.len() > max_units {
        let div_idx = (0..cur.len()).rev().find(|&i| {
            let prio = val_i64(cur[i].get("priority"), 1);
            let ct = cur[i]
                .get("controlType")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            prio >= 3 || ct == "divider"
        });
        let Some(idx) = div_idx else { break };
        let removed = cur.remove(idx);
        let lbl = removed.get("label").and_then(Value::as_str).unwrap_or("");
        notes.push(format!(
            "Dropped low-priority Divider '{lbl}' to stay <= {max_units}"
        ));
    }

    // Pass 2: merge mergeGroup pairs (e.g. Label + Input -> single TextField)
    if cur.len() > max_units {
        let mut seen_groups: Vec<String> = Vec::new();
        for it in &cur {
            let mg = it
                .get("mergeGroup")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if !mg.is_empty() && !seen_groups.contains(&mg) {
                seen_groups.push(mg);
            }
        }
        for mg in seen_groups {
            if cur.len() <= max_units {
                break;
            }
            let member_indices: Vec<usize> = cur
                .iter()
                .enumerate()
                .filter_map(|(i, it)| {
                    let g = it.get("mergeGroup").and_then(Value::as_str).unwrap_or("").trim();
                    if g == mg { Some(i) } else { None }
                })
                .collect();
            if member_indices.len() < 2 {
                continue;
            }
            let primary_idx = member_indices
                .iter()
                .copied()
                .find(|&i| {
                    let ct = cur[i]
                        .get("controlType")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase();
                    matches!(
                        ct.as_str(),
                        "textfield" | "tabbar" | "checkbox" | "select" | "datepicker"
                    )
                })
                .unwrap_or(*member_indices.last().unwrap());

            let mut merged = cur[primary_idx].clone();
            if let Some(mut box_acc) = bounds_arr(cur[primary_idx].get("bounds")) {
                for &mi in &member_indices {
                    if mi != primary_idx {
                        if let Some(ob) = bounds_arr(cur[mi].get("bounds")) {
                            box_acc = union_bounds(box_acc, ob);
                        }
                    }
                }
                if let Some(obj) = merged.as_object_mut() {
                    obj.insert("bounds".into(), bounds_to_json(box_acc));
                }
            }
            let first_pos = member_indices[0];
            let drop_set: HashSet<usize> = member_indices.iter().copied().collect();
            let member_len = member_indices.len();
            let merged_ct = merged
                .get("controlType")
                .and_then(Value::as_str)
                .unwrap_or("None")
                .to_string();

            cur = cur
                .into_iter()
                .enumerate()
                .filter_map(|(i, it)| if drop_set.contains(&i) { None } else { Some(it) })
                .collect();
            cur.insert(first_pos, merged);
            notes.push(format!(
                "Merged group '{mg}' ({member_len} -> 1 {merged_ct}) to stay <= {max_units}"
            ));
        }
    }

    // Pass 3: drop priority 2 decorative items if still over limit
    while cur.len() > max_units {
        let p2_idx = (0..cur.len())
            .rev()
            .find(|&i| val_i64(cur[i].get("priority"), 1) == 2);
        let Some(idx) = p2_idx else { break };
        let removed = cur.remove(idx);
        let lbl = removed.get("label").and_then(Value::as_str).unwrap_or("");
        notes.push(format!(
            "Dropped secondary item '{lbl}' to stay <= {max_units}"
        ));
    }

    if cur.len() > max_units {
        cur.truncate(max_units);
        notes.push(format!(
            "Trimmed tail items to strictly cap at {max_units} units"
        ));
    }

    (cur, notes)
}

fn dedup_interactions(left: &[Value], right: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for it in left.iter().chain(right.iter()) {
        if !it.is_object() {
            continue;
        }
        let a = it
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let r = it
            .get("reaction")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if a.is_empty() && r.is_empty() {
            continue;
        }
        if seen.insert((a, r)) {
            out.push(it.clone());
        }
    }
    out
}

fn strip_component_prefix(title: &str) -> String {
    COMP_PREFIX_RE.replace(title.trim(), "").trim().to_string()
}

fn merge_component_titles(title_a: &str, title_b: &str) -> String {
    let ca = strip_component_prefix(title_a);
    let cb = strip_component_prefix(title_b);
    if cb.is_empty() || ca.to_lowercase().contains(&cb.to_lowercase()) {
        return if !ca.is_empty() {
            format!("Component {ca}")
        } else if !title_a.is_empty() {
            title_a.to_string()
        } else {
            title_b.to_string()
        };
    }
    if ca.is_empty() || cb.to_lowercase().contains(&ca.to_lowercase()) {
        return format!("Component {cb}");
    }
    format!("Component {ca} & {cb}")
}

pub fn resolve_abs_path(raw: &str) -> PathBuf {
    let p = Path::new(raw);
    p.canonicalize().unwrap_or_else(|_| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(p)
        }
    })
}

fn resolve_sec_source_path(sec: &Value, default_src: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(raw) = sec
        .get("sourceImage")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return Some(resolve_abs_path(raw));
    }
    default_src.cloned()
}

fn same_capture_state(sec_a: &Value, sec_b: &Value, default_src: Option<&PathBuf>) -> bool {
    let pa = resolve_sec_source_path(sec_a, default_src);
    let pb = resolve_sec_source_path(sec_b, default_src);
    if pa.is_none() || pa != pb {
        return false;
    }
    let ca = sec_a
        .get("captureRef")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let cb = sec_b
        .get("captureRef")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !ca.is_empty() && !cb.is_empty() && ca != cb {
        return false;
    }
    true
}

fn is_protected_state_section(
    sec: &Value,
    parent_sec: Option<&Value>,
    default_src: Option<&PathBuf>,
) -> bool {
    if sec.get("isScreen").and_then(Value::as_bool).unwrap_or(false) {
        return true;
    }
    if sec.get("hasExpandedState").and_then(Value::as_bool).unwrap_or(false)
        || sec.get("standalone").and_then(Value::as_bool).unwrap_or(false)
        || sec.get("preserveComponent").and_then(Value::as_bool).unwrap_or(false)
    {
        return true;
    }
    if sec
        .get("imageSlices")
        .and_then(Value::as_array)
        .map(|a| a.len() > 1)
        .unwrap_or(false)
    {
        return true;
    }
    if let Some(parent) = parent_sec {
        if !same_capture_state(sec, parent, default_src) {
            return true;
        }
    }
    let id_s = sec.get("id").and_then(Value::as_str).unwrap_or("");
    let title_s = sec.get("title").and_then(Value::as_str).unwrap_or("");
    let name_blob = format!("{id_s} {title_s}");
    if PROTECTED_STATE_RE.is_match(&name_blob) {
        return true;
    }
    if let Some(items) = sec.get("items").and_then(Value::as_array) {
        for it in items {
            let has_ref = it
                .get("refSectionId")
                .and_then(Value::as_str)
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            let is_comp = it
                .get("controlType")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("component");
            if has_ref || is_comp {
                return true;
            }
        }
    }
    false
}

fn is_crowded_on_parent(
    child_sec: &Value,
    parent_sec: &Value,
    min_comp_units: usize,
    max_width: i64,
) -> bool {
    let Some(c_items) = child_sec.get("items").and_then(Value::as_array) else {
        return false;
    };
    if c_items.len() < min_comp_units {
        return false;
    }
    let Some(p_crop) = bounds_arr(parent_sec.get("crop")) else {
        return false;
    };
    let pw = (p_crop[2] - p_crop[0]).max(1) as f64;
    let scale = (max_width as f64 / pw).min(1.0);
    let mut micro_count = 0usize;
    for it in c_items {
        let Some(b) = bounds_arr(it.get("bounds")) else {
            continue;
        };
        let bw = (b[2] - b[0]) as f64 * scale;
        let bh = (b[3] - b[1]) as f64 * scale;
        if bw < 22.0 || bh < 18.0 {
            micro_count += 1;
        }
    }
    (micro_count as f64 / c_items.len() as f64) > 0.30
}

fn match_parent_item_to_child_id(
    parent_sec: &Value,
    item: &Value,
    sections: &[Value],
    sec_index: &HashMap<String, usize>,
    default_src: Option<&PathBuf>,
    used_ids: &HashSet<String>,
) -> Option<String> {
    let ref_id = item
        .get("refSectionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !ref_id.is_empty() && !used_ids.contains(ref_id) {
        if let Some(&idx) = sec_index.get(ref_id) {
            let cand = &sections[idx];
            if !cand.get("isScreen").and_then(Value::as_bool).unwrap_or(false)
                && same_capture_state(cand, parent_sec, default_src)
            {
                return Some(ref_id.to_string());
            }
        }
    }

    let ct_lower = item
        .get("controlType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let parent_is_screen = parent_sec
        .get("isScreen")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !parent_is_screen && ct_lower != "component" {
        return None;
    }
    let pb = bounds_arr(item.get("bounds"))?;
    let pad = 24;
    let (ex1, ey1, ex2, ey2) = (pb[0] - pad, pb[1] - pad, pb[2] + pad, pb[3] + pad);

    let mut best_id: Option<String> = None;
    let mut best_score: (f64, usize) = (0.0, 0);

    for cand in sections {
        let cid = cand.get("id").and_then(Value::as_str).unwrap_or("");
        if cid.is_empty()
            || used_ids.contains(cid)
            || cand.get("isScreen").and_then(Value::as_bool).unwrap_or(false)
        {
            continue;
        }
        if !same_capture_state(cand, parent_sec, default_src) {
            continue;
        }
        let Some(c_items) = cand.get("items").and_then(Value::as_array) else {
            continue;
        };
        if c_items.is_empty() {
            continue;
        }
        let mut inside = 0usize;
        for cit in c_items {
            let Some(cb) = bounds_arr(cit.get("bounds")) else {
                continue;
            };
            let cx = (cb[0] + cb[2]) as f64 / 2.0;
            let cy = (cb[1] + cb[3]) as f64 / 2.0;
            if (ex1 as f64) <= cx && cx <= (ex2 as f64) && (ey1 as f64) <= cy && cy <= (ey2 as f64) {
                inside += 1;
            }
        }
        let ratio = inside as f64 / c_items.len() as f64;
        if ratio < 0.6 {
            continue;
        }
        if let Some(cc) = bounds_arr(cand.get("crop")) {
            let ox = (pb[2].min(cc[2]) - pb[0].max(cc[0])).max(0);
            let oy = (pb[3].min(cc[3]) - pb[1].max(cc[1])).max(0);
            if ox <= 0 || oy <= 0 {
                continue;
            }
        }
        let score = (ratio, c_items.len());
        if score.0 > best_score.0 || (score.0 == best_score.0 && score.1 > best_score.1) {
            best_score = score;
            best_id = Some(cid.to_string());
        }
    }
    best_id
}

fn run_inline_pass(
    screen_idx: usize,
    sections: &mut [Value],
    sec_index: &HashMap<String, usize>,
    default_src: Option<&PathBuf>,
    dissolved_ids: &mut HashSet<String>,
    max_units: usize,
    min_comp_units: usize,
    tiny_only: bool,
) -> bool {
    let screen_snapshot = sections[screen_idx].clone();
    let p_items = screen_snapshot
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if p_items.is_empty() {
        return false;
    }

    let mut used_match_ids: HashSet<String> = HashSet::new();
    let mut cands: Vec<(usize, String, usize, bool)> = Vec::new();
    for (p_idx, p_it) in p_items.iter().enumerate() {
        let Some(cid) = match_parent_item_to_child_id(
            &screen_snapshot,
            p_it,
            sections,
            sec_index,
            default_src,
            &used_match_ids,
        ) else {
            continue;
        };
        if dissolved_ids.contains(&cid) {
            continue;
        }
        used_match_ids.insert(cid.clone());
        let child = &sections[sec_index[&cid]];
        if is_protected_state_section(child, Some(&screen_snapshot), default_src) {
            continue;
        }
        let clen = child
            .get("items")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if clen == 0 {
            continue;
        }
        let is_tiny = clen < min_comp_units;
        if tiny_only && !is_tiny {
            continue;
        }
        if !is_tiny && is_crowded_on_parent(child, &screen_snapshot, min_comp_units, 1600) {
            continue;
        }
        cands.push((p_idx, cid, clen, is_tiny));
    }

    if cands.is_empty() {
        return false;
    }

    let base_n = p_items.len() as isize;
    let mut chosen_indices: Vec<usize> = Vec::new();
    if cands.len() <= 18 {
        let mut best_mask: usize = 0;
        let mut best_key: (isize, isize) = (-1, -1);
        for mask in 1usize..(1usize << cands.len()) {
            let mut delta_sum: isize = 0;
            let mut tiny_cnt: isize = 0;
            let mut sel_cnt: isize = 0;
            let mut idx_pen: isize = 0;
            for (bit, &(p_idx, _, clen, is_tiny)) in cands.iter().enumerate() {
                if (mask >> bit) & 1 != 0 {
                    delta_sum += (clen as isize) - 1;
                    if is_tiny {
                        tiny_cnt += 1;
                    }
                    sel_cnt += 1;
                    idx_pen += p_idx as isize;
                }
            }
            let total_u = base_n + delta_sum;
            if total_u > max_units as isize {
                continue;
            }
            let score = tiny_cnt * 1000 + total_u * 10 + sel_cnt * 5;
            let key = (score, -idx_pen);
            if key > best_key {
                best_key = key;
                best_mask = mask;
            }
        }
        for bit in 0..cands.len() {
            if (best_mask >> bit) & 1 != 0 {
                chosen_indices.push(bit);
            }
        }
    } else {
        let mut order: Vec<usize> = (0..cands.len()).collect();
        order.sort_by_key(|&b| (!cands[b].3, cands[b].2, cands[b].0));
        let mut cur_u = base_n;
        for bit in order {
            let delta = (cands[bit].2 as isize) - 1;
            if cur_u + delta <= max_units as isize {
                cur_u += delta;
                chosen_indices.push(bit);
            }
        }
    }

    if chosen_indices.is_empty() {
        return false;
    }

    let chosen_map: HashMap<usize, String> = chosen_indices
        .into_iter()
        .map(|b| (cands[b].0, cands[b].1.clone()))
        .collect();

    let mut new_items: Vec<Value> = Vec::new();
    let mut merged_interactions = screen_snapshot
        .get("interactions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut h_notes: Vec<Value> = screen_snapshot
        .get("_hierarchyNotes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    for (p_idx, p_it) in p_items.into_iter().enumerate() {
        let Some(cid) = chosen_map.get(&p_idx) else {
            new_items.push(p_it);
            continue;
        };
        let child = &sections[sec_index[cid]];
        let child_items = child
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let child_inters = child
            .get("interactions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let child_title = child
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(cid.as_str());
        let child_len = child_items.len();
        new_items.extend(child_items);
        merged_interactions = dedup_interactions(&merged_interactions, &child_inters);
        h_notes.push(Value::String(format!(
            "Gộp trực tiếp '{child_title}' ({child_len} đơn vị tĩnh) vào màn hình chính"
        )));
        dissolved_ids.insert(cid.clone());
    }

    if let Some(obj) = sections[screen_idx].as_object_mut() {
        obj.insert("items".into(), Value::Array(new_items));
        obj.insert("interactions".into(), Value::Array(merged_interactions));
        obj.insert("_hierarchyNotes".into(), Value::Array(h_notes));
    }
    true
}

fn rebuild_index(sections: &[Value]) -> HashMap<String, usize> {
    sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.get("id").and_then(Value::as_str).map(|id| (id.to_string(), i)))
        .collect()
}

/// 2-Phase Smart Component Granularity & Coalescing Optimizer.
pub fn optimize_section_hierarchy(
    blueprint: &Value,
    max_units: usize,
    min_comp_units: usize,
) -> Value {
    if blueprint.get("autoOptimizeHierarchy") == Some(&Value::Bool(false)) {
        return blueprint.clone();
    }
    let mut bp = blueprint.clone();
    let mut sections = bp
        .get("sections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if sections.len() < 2 {
        return bp;
    }

    let default_src = bp
        .get("sourceImage")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(resolve_abs_path);

    for (idx, sec) in sections.iter_mut().enumerate() {
        if let Some(obj) = sec.as_object_mut() {
            let has_id = obj
                .get("id")
                .and_then(Value::as_str)
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            if !has_id {
                obj.insert("id".into(), Value::String(format!("sec_{}", idx + 1)));
            }
            let raw_items = obj
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let (opt_items, _) = optimize_component_items(&raw_items, max_units);
            obj.insert("items".into(), Value::Array(opt_items));
        }
    }

    // Phase 1: Exact 0/1 Knapsack Static Inlining
    let mut sec_index = rebuild_index(&sections);
    let mut dissolved_ids: HashSet<String> = HashSet::new();
    let screen_indices: Vec<usize> = sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            if s.get("isScreen").and_then(Value::as_bool).unwrap_or(false) {
                Some(i)
            } else {
                None
            }
        })
        .collect();
    for s_idx in screen_indices {
        run_inline_pass(
            s_idx,
            &mut sections,
            &sec_index,
            default_src.as_ref(),
            &mut dissolved_ids,
            max_units,
            min_comp_units,
            false,
        );
    }
    if !dissolved_ids.is_empty() {
        sections.retain(|s| {
            let id = s.get("id").and_then(Value::as_str).unwrap_or("");
            !dissolved_ids.contains(id)
        });
        sec_index = rebuild_index(&sections);
    }

    // Phase 2: Coalesce spatially adjacent small static siblings
    let mut merged_removed_ids: HashSet<String> = HashSet::new();
    loop {
        let mut did_merge = false;

        let mut screens_by_src: HashMap<PathBuf, Vec<usize>> = HashMap::new();
        for (i, s) in sections.iter().enumerate() {
            if s.get("isScreen").and_then(Value::as_bool).unwrap_or(false) {
                if let Some(sp) = resolve_sec_source_path(s, default_src.as_ref()) {
                    screens_by_src.entry(sp).or_default().push(i);
                }
            }
        }

        // Preserve insertion order of groups just like Python dict!
        let mut group_order: Vec<(PathBuf, String)> = Vec::new();
        let mut groups: HashMap<(PathBuf, String), Vec<usize>> = HashMap::new();
        for (i, s) in sections.iter().enumerate() {
            let sid = s.get("id").and_then(Value::as_str).unwrap_or("");
            if merged_removed_ids.contains(sid)
                || s.get("isScreen").and_then(Value::as_bool).unwrap_or(false)
            {
                continue;
            }
            let Some(sp) = resolve_sec_source_path(s, default_src.as_ref()) else {
                continue;
            };
            let parent_ref = screens_by_src
                .get(&sp)
                .and_then(|v| v.first())
                .map(|&pi| &sections[pi]);
            if is_protected_state_section(s, parent_ref, default_src.as_ref()) {
                continue;
            }
            if bounds_arr(s.get("crop")).is_none() {
                continue;
            }
            let cref = s
                .get("captureRef")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let gkey = (sp, cref);
            if !groups.contains_key(&gkey) {
                group_order.push(gkey.clone());
            }
            groups.entry(gkey).or_default().push(i);
        }

        for gkey in group_order {
            let mut members = groups.remove(&gkey).unwrap_or_default();
            if members.len() < 2 {
                continue;
            }
            members.sort_by_key(|&idx| {
                let c = bounds_arr(sections[idx].get("crop")).unwrap_or([0, 0, 0, 0]);
                (c[1], c[0])
            });
            let sp = &gkey.0;
            let parent_ref = screens_by_src
                .get(sp)
                .and_then(|v| v.first())
                .map(|&pi| &sections[pi]);
            let member_ids: HashSet<String> = members
                .iter()
                .filter_map(|&mi| sections[mi].get("id").and_then(Value::as_str).map(str::to_string))
                .collect();

            let mut barrier_ys: Vec<f64> = Vec::new();
            if let Some(pref) = parent_ref {
                let mut used_tmp: HashSet<String> = HashSet::new();
                if let Some(p_items) = pref.get("items").and_then(Value::as_array) {
                    for pit in p_items {
                        if let Some(mcid) = match_parent_item_to_child_id(
                            pref,
                            pit,
                            &sections,
                            &sec_index,
                            default_src.as_ref(),
                            &used_tmp,
                        ) {
                            if member_ids.contains(&mcid) {
                                used_tmp.insert(mcid);
                                continue;
                            }
                        }
                        if let Some(pb) = bounds_arr(pit.get("bounds")) {
                            barrier_ys.push((pb[1] + pb[3]) as f64 / 2.0);
                        }
                    }
                }
            }

            let mut best_pair: Option<(usize, usize)> = None;
            let mut best_pair_score: (i64, i64) = (-1, -1);
            for i in 0..(members.len() - 1) {
                let ia = members[i];
                let ib = members[i + 1];
                let la = sections[ia]
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                let lb = sections[ib]
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                if la >= min_comp_units && lb >= min_comp_units {
                    continue;
                }
                if la + lb > max_units {
                    continue;
                }
                let ca = bounds_arr(sections[ia].get("crop")).unwrap_or([0, 0, 0, 0]);
                let cb = bounds_arr(sections[ib].get("crop")).unwrap_or([0, 0, 0, 0]);
                let v_gap = (cb[1] - ca[3]).max(0);
                let v_overlap = ca[3].min(cb[3]) - ca[1].max(cb[1]);
                let h_gap = if cb[0] >= ca[0] {
                    (cb[0] - ca[2]).max(0)
                } else {
                    (ca[0] - cb[2]).max(0)
                };
                let spatially_adj = (v_gap <= 220) || (v_overlap > 0 && h_gap <= 220);
                if !spatially_adj {
                    continue;
                }
                if barrier_ys
                    .iter()
                    .any(|&by| (ca[3] as f64) < by && by < (cb[1] as f64))
                {
                    continue;
                }
                let both_tiny: i64 = if la < min_comp_units && lb < min_comp_units { 1 } else { 0 };
                let pscore = (both_tiny * 100 + (la + lb) as i64, -v_gap);
                if pscore > best_pair_score {
                    best_pair_score = pscore;
                    best_pair = Some((ia, ib));
                }
            }

            if let Some((ia, ib)) = best_pair {
                let sec_a = sections[ia].clone();
                let sec_b = sections[ib].clone();
                let aid = sec_a.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let bid = sec_b.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let items_a = sec_a.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                let items_b = sec_b.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                let la = items_a.len();
                let lb = items_b.len();
                let orig_title_a = sec_a.get("title").and_then(Value::as_str).unwrap_or(&aid).to_string();
                let orig_title_b = sec_b.get("title").and_then(Value::as_str).unwrap_or(&bid).to_string();
                let new_title = merge_component_titles(&orig_title_a, &orig_title_b);
                let ca = bounds_arr(sec_a.get("crop")).unwrap_or([0, 0, 0, 0]);
                let cb = bounds_arr(sec_b.get("crop")).unwrap_or([0, 0, 0, 0]);
                let new_crop = union_bounds(ca, cb);
                let da = sec_a.get("description").and_then(Value::as_str).unwrap_or("").trim();
                let db = sec_b.get("description").and_then(Value::as_str).unwrap_or("").trim();
                let new_desc = [da, db]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");

                let mut combined_items = items_a;
                combined_items.extend(items_b);
                let inter_a = sec_a.get("interactions").and_then(Value::as_array).cloned().unwrap_or_default();
                let inter_b = sec_b.get("interactions").and_then(Value::as_array).cloned().unwrap_or_default();
                let combined_inters = dedup_interactions(&inter_a, &inter_b);
                let mut combined_notes = sec_a
                    .get("_hierarchyNotes")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if let Some(nb) = sec_b.get("_hierarchyNotes").and_then(Value::as_array) {
                    combined_notes.extend(nb.iter().cloned());
                }
                combined_notes.push(Value::String(format!(
                    "Gộp khối tĩnh nhỏ '{orig_title_a}' ({la}) + '{orig_title_b}' ({lb}) -> {} đơn vị",
                    la + lb
                )));

                if let Some(obj) = sections[ia].as_object_mut() {
                    obj.insert("title".into(), Value::String(new_title.clone()));
                    obj.insert("crop".into(), bounds_to_json(new_crop));
                    obj.insert("items".into(), Value::Array(combined_items));
                    obj.insert("description".into(), Value::String(new_desc.clone()));
                    obj.insert("interactions".into(), Value::Array(combined_inters));
                    obj.insert("_hierarchyNotes".into(), Value::Array(combined_notes));
                }
                merged_removed_ids.insert(bid.clone());

                // Coalesce parent screen Component boxes referencing A and B into 1
                if let Some(scr_idxs) = screens_by_src.get(sp) {
                    for &s_idx in scr_idxs {
                        let scr_snap = sections[s_idx].clone();
                        let s_items = scr_snap
                            .get("items")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        let mut idx_a: Option<usize> = None;
                        let mut idx_b: Option<usize> = None;
                        let mut used_u: HashSet<String> = HashSet::new();
                        for (pi, pit) in s_items.iter().enumerate() {
                            let mcid = match_parent_item_to_child_id(
                                &scr_snap,
                                pit,
                                &sections,
                                &sec_index,
                                default_src.as_ref(),
                                &used_u,
                            );
                            if mcid.as_deref() == Some(aid.as_str()) && idx_a.is_none() {
                                idx_a = Some(pi);
                                used_u.insert(aid.clone());
                            } else if mcid.as_deref() == Some(bid.as_str()) && idx_b.is_none() {
                                idx_b = Some(pi);
                                used_u.insert(bid.clone());
                            }
                        }
                        if let (Some(pa), Some(pb)) = (idx_a, idx_b) {
                            let mut unified = s_items[pa].clone();
                            if let Some(u_obj) = unified.as_object_mut() {
                                u_obj.insert("label".into(), Value::String(strip_component_prefix(&new_title)));
                                u_obj.insert("controlType".into(), Value::String("Component".into()));
                                u_obj.insert("refSectionId".into(), Value::String(aid.clone()));
                                if !new_desc.is_empty() {
                                    u_obj.insert("description".into(), Value::String(new_desc.clone()));
                                }
                                if let (Some(ba), Some(bb)) = (
                                    bounds_arr(s_items[pa].get("bounds")),
                                    bounds_arr(s_items[pb].get("bounds")),
                                ) {
                                    u_obj.insert("bounds".into(), bounds_to_json(union_bounds(ba, bb)));
                                }
                            }
                            let first_i = pa.min(pb);
                            let mut next_items: Vec<Value> = s_items
                                .into_iter()
                                .enumerate()
                                .filter_map(|(pi, it)| if pi == pa || pi == pb { None } else { Some(it) })
                                .collect();
                            next_items.insert(first_i, unified);
                            if let Some(s_obj) = sections[s_idx].as_object_mut() {
                                s_obj.insert("items".into(), Value::Array(next_items));
                            }
                        }
                    }
                }

                sections.retain(|s| s.get("id").and_then(Value::as_str) != Some(bid.as_str()));
                sec_index = rebuild_index(&sections);
                did_merge = true;
                break;
            }
        }

        if !did_merge {
            break;
        }
    }

    // Bonus Cleanup Pass: inline any still-tiny static components into freed slots
    let mut post_dissolved: HashSet<String> = HashSet::new();
    let post_screen_idxs: Vec<usize> = sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            if s.get("isScreen").and_then(Value::as_bool).unwrap_or(false) {
                Some(i)
            } else {
                None
            }
        })
        .collect();
    for s_idx in post_screen_idxs {
        run_inline_pass(
            s_idx,
            &mut sections,
            &sec_index,
            default_src.as_ref(),
            &mut post_dissolved,
            max_units,
            min_comp_units,
            true,
        );
    }
    if !post_dissolved.is_empty() {
        sections.retain(|s| {
            let id = s.get("id").and_then(Value::as_str).unwrap_or("");
            !post_dissolved.contains(id)
        });
    }

    if let Some(bp_obj) = bp.as_object_mut() {
        bp_obj.insert("sections".into(), Value::Array(sections));
    }
    bp
}
