//! Boundary-aware insertion planner for Viettel TLGP Google Docs templates.
//!
//! Direct 1:1 port of `plan_insertion_zone` and helpers from `tlgp_gdocs_push.py`.

use super::util::{
    heading_level_of, is_stop_heading, json_i64, json_usize, normalize_heading_compare,
    normalize_module_key, paragraph_nonempty_at, paragraph_text, strip_leading_numbering,
};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertionPlan {
    pub insert_at: usize,
    pub delete_end: usize,
    pub prepend_newline: bool,
    pub emit_top_h2: bool,
    pub next_module_index: usize,
    pub anchor_heading_text: String,
    pub next_heading_text: String,
    pub stop_heading_text: String,
    pub matched_module_text: String,
    pub resolved_module_title: String,
    pub anchor_has_numbered_bullet: bool,
    pub anchor_list_id: String,
    pub skip_start_tag_bullet: bool,
    pub bullet_base_nest: usize,
    pub action_taken: String,
    /// Number the original document's native list will give the inserted module heading
    /// (e.g. "1.3.5"). Empty = legacy/explicit numbering path. Filled only by `push_to_google_doc`.
    pub native_module_number: String,
    /// Explicit continuing number when preceding sibling modules in the doc are text-numbered
    /// without native list bullets (e.g. after `1.4.4 Phân hệ ...` -> `"1.4.5"`, or `"1.4.4"`
    /// when appending H4s directly under `1.4.4`). Filled only by `push_to_google_doc`.
    pub explicit_module_number: String,
    /// Starting offset for H4 section numbering when appending directly under an existing
    /// text-numbered H3 module (e.g. `18` after `1.4.4.18` so the next section is `1.4.4.19`).
    pub start_section_offset: usize,
}

#[derive(Debug, Clone)]
struct HeadingEntry<'a> {
    idx: usize,
    lvl: u8,
    text: String,
    el: &'a Value,
    sim_num: String,
}

fn bullet_list_id(el: Option<&Value>) -> String {
    el.and_then(|v| v.get("paragraph"))
        .and_then(Value::as_object)
        .and_then(|p| p.get("bullet"))
        .and_then(Value::as_object)
        .and_then(|b| b.get("listId"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_default()
}

fn bullet_nesting_level(el: Option<&Value>) -> usize {
    let Some(bullet) = el
        .and_then(|v| v.get("paragraph"))
        .and_then(Value::as_object)
        .and_then(|p| p.get("bullet"))
        .and_then(Value::as_object)
    else {
        return 0;
    };
    let has_lid = bullet
        .get("listId")
        .and_then(Value::as_str)
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    if !has_lid {
        return 0;
    }
    json_usize(bullet.get("nestingLevel"), 0)
}

fn has_numbered_bullet(el: Option<&Value>) -> bool {
    !bullet_list_id(el).is_empty()
}

fn element_ending_at<'a>(content: &'a [Value], index: usize) -> Option<&'a Value> {
    let target = index as i64;
    content
        .iter()
        .find(|el| json_i64(el.get("endIndex"), -1) == target)
}

fn element_starting_at<'a>(content: &'a [Value], index: usize) -> Option<&'a Value> {
    let target = index as i64;
    content
        .iter()
        .find(|el| json_i64(el.get("startIndex"), -1) == target)
}

fn resolve_module_heading_title(
    module_title: &str,
    sibling_modules: &[&HeadingEntry<'_>],
    matched_module: Option<&HeadingEntry<'_>>,
) -> String {
    let clean_mod = strip_leading_numbering(module_title);
    if clean_mod.is_empty() {
        return String::new();
    }
    let clean_low = clean_mod.to_lowercase();
    let already_prefixed =
        clean_low.starts_with("phân hệ ") || clean_low.starts_with("module ");

    if let Some(matched) = matched_module {
        let existing_clean = strip_leading_numbering(&matched.text);
        if existing_clean.to_lowercase().starts_with("phân hệ ") && !already_prefixed {
            return format!("Phân hệ {clean_mod}");
        }
    }
    let siblings_use_phan_he = sibling_modules
        .iter()
        .any(|sib| strip_leading_numbering(&sib.text).to_lowercase().starts_with("phân hệ "));
    if siblings_use_phan_he && !already_prefixed {
        return format!("Phân hệ {clean_mod}");
    }
    clean_mod
}

/// Decide whether the inserted block must skip the start-tag bullet and which nesting level
/// the adjacent native list uses (shared by every planning branch).
fn bullet_bridge(
    content: &[Value],
    anchor_numbered: bool,
    anchor_list_id: &str,
    ins_at: usize,
    del_end: usize,
) -> (bool, usize) {
    if !anchor_numbered {
        return (false, 0);
    }
    let prev_el = element_ending_at(content, ins_at);
    let after_el = element_starting_at(content, del_end);
    let prev_lid = bullet_list_id(prev_el);
    let after_lid = bullet_list_id(after_el);
    if prev_lid.is_empty() && !after_lid.is_empty() {
        if anchor_list_id.is_empty() || after_lid == anchor_list_id {
            return (true, bullet_nesting_level(after_el));
        }
    }
    if !prev_lid.is_empty() && (anchor_list_id.is_empty() || prev_lid == anchor_list_id) {
        return (false, bullet_nesting_level(prev_el));
    }
    (false, 0)
}

/// Stop-heading-first planner: modules are siblings of "Chi tiết các nghiệp vụ ảnh hưởng"
/// under the same parent heading. New modules go right above it; an existing module with the
/// same name is replaced in place. Returns `None` when the document has no usable stop heading.
#[allow(clippy::too_many_arguments)]
fn plan_before_stop_heading(
    content: &[Value],
    headings: &[HeadingEntry<'_>],
    mode: &str,
    section_prefix: &str,
    module_title: &str,
    stop_heading: &str,
    safe_doc_end: usize,
    any_heading_bullet: bool,
) -> Option<InsertionPlan> {
    let stop_pos = headings
        .iter()
        .position(|h| h.lvl >= 2 && is_stop_heading(&h.text, stop_heading))?;
    let stop = &headings[stop_pos];
    let stop_start = json_usize(stop.el.get("startIndex"), safe_doc_end).min(safe_doc_end);
    let parent_pos = headings[..stop_pos].iter().rposition(|h| h.lvl < stop.lvl)?;
    let parent = &headings[parent_pos];

    let siblings: Vec<&HeadingEntry<'_>> = headings[(parent_pos + 1)..stop_pos]
        .iter()
        .filter(|h| h.lvl == stop.lvl)
        .collect();

    let anchor_list_id = {
        let stop_lid = bullet_list_id(Some(stop.el));
        if stop_lid.is_empty() {
            bullet_list_id(Some(parent.el))
        } else {
            stop_lid
        }
    };
    let anchor_numbered = !anchor_list_id.is_empty() || any_heading_bullet;

    let target_mod_key = if module_title.trim().is_empty() {
        String::new()
    } else {
        normalize_module_key(module_title)
    };
    let matched_pos = if target_mod_key.is_empty() {
        None
    } else {
        siblings
            .iter()
            .position(|sib| normalize_module_key(&sib.text) == target_mod_key)
    };
    let matched_module = matched_pos.map(|pos| siblings[pos]);
    let resolved_mod_title = resolve_module_heading_title(module_title, &siblings, matched_module);

    let mut max_sub = siblings.len();
    if !section_prefix.is_empty() {
        if let Ok(sub_re) = Regex::new(&format!(
            r"^\s*{}\.(\d+)(?:\s|\.|:|$)",
            regex::escape(section_prefix)
        )) {
            for sib in &siblings {
                if let Some(m) = sub_re.captures(&sib.text) {
                    if let Ok(n) = m[1].parse::<usize>() {
                        max_sub = max_sub.max(n);
                    }
                }
            }
        }
    }

    if mode == "upsert_module" {
        if let (Some(matched), Some(mpos)) = (matched_module, matched_pos) {
            let mod_start = json_usize(matched.el.get("startIndex"), stop_start).min(safe_doc_end);
            let next_after_mod = siblings.get(mpos + 1).copied();
            let mut mod_end = match next_after_mod {
                Some(nh) => json_usize(nh.el.get("startIndex"), stop_start).min(safe_doc_end),
                None => stop_start,
            };
            if mod_end < mod_start {
                mod_end = mod_start;
            }
            let (skip_start, base_nest) =
                bullet_bridge(content, anchor_numbered, &anchor_list_id, mod_start, mod_end);
            return Some(InsertionPlan {
                insert_at: mod_start,
                delete_end: mod_end,
                prepend_newline: false,
                emit_top_h2: false,
                next_module_index: mpos + 1,
                anchor_heading_text: parent.text.clone(),
                next_heading_text: next_after_mod
                    .map(|h| h.text.clone())
                    .unwrap_or_else(|| stop.text.clone()),
                stop_heading_text: stop.text.clone(),
                matched_module_text: matched.text.clone(),
                resolved_module_title: resolved_mod_title,
                anchor_has_numbered_bullet: anchor_numbered,
                anchor_list_id,
                skip_start_tag_bullet: skip_start,
                bullet_base_nest: base_nest,
                action_taken: "replace_module".to_string(),
                native_module_number: String::new(),
                explicit_module_number: String::new(),
                start_section_offset: 0,
            });
        }
    }

    let (skip_start, base_nest) =
        bullet_bridge(content, anchor_numbered, &anchor_list_id, stop_start, stop_start);
    Some(InsertionPlan {
        insert_at: stop_start,
        delete_end: stop_start,
        prepend_newline: false,
        emit_top_h2: false,
        next_module_index: max_sub + 1,
        anchor_heading_text: parent.text.clone(),
        next_heading_text: stop.text.clone(),
        stop_heading_text: stop.text.clone(),
        matched_module_text: String::new(),
        resolved_module_title: resolved_mod_title,
        anchor_has_numbered_bullet: anchor_numbered,
        anchor_list_id,
        skip_start_tag_bullet: skip_start,
        bullet_base_nest: base_nest,
        action_taken: "insert_before_stop".to_string(),
        native_module_number: String::new(),
        explicit_module_number: String::new(),
        start_section_offset: 0,
    })
}

/// Detect when the document's preceding sibling modules right before `plan.insert_at`
/// use explicit text numbering (`1.4.1`, `1.4.2`, ..., `1.4.4`) WITHOUT native list bullets.
///
/// In that case, joining a native list on `Chi tiết các nghiệp vụ ảnh hưởng` would jump
/// backwards to a mismatched section number (e.g. `1.3.5` after `1.4.4`). Instead:
/// - If inserting/replacing a named module H3 -> continue the sibling H3 sequence (`1.4.4` -> `1.4.5`).
/// - If appending screens without a module H3 -> continue the H4 sequence under `1.4.4` (`1.4.4.18` -> offset `18` => `1.4.4.19`).
pub fn preceding_text_numbered_module(
    content: &[Value],
    plan: &InsertionPlan,
) -> Option<(String, usize)> {
    if plan.emit_top_h2
        || !matches!(
            plan.action_taken.as_str(),
            "insert_before_stop" | "replace_module" | "append_section"
        )
    {
        return None;
    }

    let num_re = Regex::new(r"^\s*(\d+(?:\.\d+)*)\.(\d+)(?:\.|\s|:|$)").ok()?;

    // Walk headings strictly before `plan.insert_at` inside the same outer section (since the last H1/H2).
    let mut last_h3: Option<(usize, String, bool)> = None;
    let mut h4s_after_last_h3: Vec<String> = Vec::new();
    for (idx, el) in content.iter().enumerate() {
        let start = json_i64(el.get("startIndex"), -1);
        if start < 0 {
            continue;
        }
        if start as usize >= plan.insert_at {
            break;
        }
        let Some(lvl) = heading_level_of(el) else {
            continue;
        };
        let txt = paragraph_text(el).trim().to_string();
        if txt.is_empty() {
            continue;
        }
        if lvl <= 2 {
            last_h3 = None;
            h4s_after_last_h3.clear();
        } else if lvl == 3 {
            last_h3 = Some((idx, txt, !bullet_list_id(Some(el)).is_empty()));
            h4s_after_last_h3.clear();
        } else if lvl == 4 && last_h3.is_some() {
            h4s_after_last_h3.push(txt);
        }
    }

    let (_, prev_h3_text, prev_h3_has_bullet) = last_h3?;
    if prev_h3_has_bullet {
        // Preceding sibling module uses native Google Docs numbering -> let native list handle it.
        return None;
    }

    let caps = num_re.captures(&prev_h3_text)?;
    let prefix = caps.get(1)?.as_str();
    let prev_n: usize = caps.get(2)?.as_str().parse().ok()?;

    if !plan.resolved_module_title.trim().is_empty() {
        return Some((format!("{prefix}.{}", prev_n + 1), 0));
    }

    // No new H3 module title: continue H4 items directly under `prefix.prev_n`.
    let base = format!("{prefix}.{prev_n}");
    let child_re = Regex::new(&format!(
        r"^\s*{}\.(\d+)(?:\.|\s|:|$)",
        regex::escape(&base)
    ))
    .ok()?;
    let mut max_child = 0usize;
    for h4 in &h4s_after_last_h3 {
        if let Some(c) = child_re.captures(h4) {
            if let Ok(n) = c[1].parse::<usize>() {
                max_child = max_child.max(n);
            }
        }
    }
    Some((base, max_child))
}

/// The native list paragraph the inserted module heading will join (the heading that starts
/// right where the inserted block ends). Only a bulleted HEADING_3 qualifies.
pub fn native_list_anchor<'a>(content: &'a [Value], plan: &InsertionPlan) -> Option<&'a Value> {
    if plan.resolved_module_title.trim().is_empty() || plan.emit_top_h2 || plan.prepend_newline {
        return None;
    }
    if !matches!(plan.action_taken.as_str(), "insert_before_stop" | "replace_module") {
        return None;
    }
    let after = element_starting_at(content, plan.delete_end)?;
    if heading_level_of(after)? != 3 || bullet_list_id(Some(after)).is_empty() {
        return None;
    }
    Some(after)
}

/// Number the original document's own auto-numbering will give the inserted module heading,
/// e.g. `"1.3.5"`. Simulates Google Docs list counters over every paragraph of that list
/// located before the insertion point.
pub fn native_list_module_number(content: &[Value], plan: &InsertionPlan) -> Option<String> {
    let anchor = native_list_anchor(content, plan)?;
    let list_id = bullet_list_id(Some(anchor));
    let nest = bullet_nesting_level(Some(anchor));
    let mut counters = [0usize; 9];
    if nest >= counters.len() {
        return None;
    }
    for el in content {
        let start = json_i64(el.get("startIndex"), -1);
        if start < 0 {
            continue;
        }
        if start as usize >= plan.insert_at {
            break;
        }
        if bullet_list_id(Some(el)) != list_id {
            continue;
        }
        let lvl = bullet_nesting_level(Some(el));
        if lvl >= counters.len() {
            continue;
        }
        counters[lvl] += 1;
        for slot in &mut counters[(lvl + 1)..] {
            *slot = 0;
        }
    }
    counters[nest] += 1;
    Some(
        (0..=nest)
            .map(|k| counters[k].max(1).to_string())
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// Locate the exact UTF-16 insertion/replacement range inside the Google Doc body.
pub fn plan_insertion_zone(
    content: &[Value],
    mode: &str,
    section_prefix: &str,
    section_title: &str,
    module_title: &str,
    stop_heading: &str,
) -> InsertionPlan {
    let mut max_end: usize = 2;
    let mut first_lock_start: Option<usize> = None;
    for el in content {
        let txt = paragraph_text(el);
        if txt.contains("[[TLGP_LOCK:") {
            let ls = json_usize(el.get("startIndex"), 0);
            if ls > 0 {
                first_lock_start = Some(match first_lock_start {
                    Some(prev) => prev.min(ls),
                    None => ls,
                });
            }
            continue;
        }
        max_end = max_end.max(json_usize(el.get("endIndex"), 2));
    }
    let safe_doc_end = match first_lock_start {
        Some(ls) => ls.max(1),
        None => max_end.saturating_sub(1).max(1),
    };

    let mut headings: Vec<HeadingEntry<'_>> = Vec::new();
    let mut list_counters: HashMap<String, [usize; 9]> = HashMap::new();
    for (idx, el) in content.iter().enumerate() {
        if let Some(lvl) = heading_level_of(el) {
            let txt = paragraph_text(el).trim().to_string();
            if !txt.is_empty() {
                let mut sim_num = String::new();
                if let Some(bullet) = el
                    .get("paragraph")
                    .and_then(Value::as_object)
                    .and_then(|p| p.get("bullet"))
                    .and_then(Value::as_object)
                {
                    if let Some(lid) = bullet
                        .get("listId")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        let nest = json_usize(bullet.get("nestingLevel"), 0);
                        let cnt = list_counters.entry(lid.to_string()).or_insert([0; 9]);
                        if nest < cnt.len() {
                            cnt[nest] += 1;
                            for slot in &mut cnt[(nest + 1)..] {
                                *slot = 0;
                            }
                            sim_num = (0..=nest)
                                .map(|k| cnt[k].max(1).to_string())
                                .collect::<Vec<_>>()
                                .join(".");
                        }
                    }
                }
                headings.push(HeadingEntry {
                    idx,
                    lvl,
                    text: txt,
                    el,
                    sim_num,
                });
            }
        }
    }

    let mut anchor: Option<&HeadingEntry<'_>> = None;
    let norm_title = if section_title.is_empty() {
        String::new()
    } else {
        normalize_heading_compare(section_title)
    };
    // `1.4` must match "1.4 Chi tiết…" / "1.4. …" but NOT a child module "1.4.1 Phân hệ…"
    // (that used to shrink the zone into a single module and insert in a random spot).
    let prefix_re = if !section_prefix.is_empty() {
        Regex::new(&format!(
            r"^\s*{}\.?(?:\s|:|$)",
            regex::escape(section_prefix)
        ))
        .ok()
    } else {
        None
    };

    for item in &headings {
        if let Some(re) = &prefix_re {
            if re.is_match(&item.text)
                || (!item.sim_num.is_empty() && item.sim_num == section_prefix)
            {
                anchor = Some(item);
                break;
            }
        }
    }
    if anchor.is_none() && !norm_title.is_empty() {
        for item in &headings {
            if normalize_heading_compare(&item.text) == norm_title {
                anchor = Some(item);
                break;
            }
        }
    }
    if anchor.is_none() && section_prefix.trim() == "1.4" {
        for item in &headings {
            if normalize_heading_compare(&item.text) == "chi tiết các chức năng yêu cầu" {
                anchor = Some(item);
                break;
            }
        }
    }

    let any_heading_bullet = headings.iter().any(|h| has_numbered_bullet(Some(h.el)));
    let clean_module_fallback = strip_leading_numbering(module_title);

    // Viettel TLGP rule: new/updated modules always sit right above
    // "Chi tiết các nghiệp vụ ảnh hưởng" (= at the end of the last module before it),
    // regardless of how the document numbers its sections.
    if matches!(mode, "upsert_module" | "append_section") {
        if let Some(plan) = plan_before_stop_heading(
            content,
            &headings,
            mode,
            section_prefix,
            module_title,
            stop_heading,
            safe_doc_end,
            any_heading_bullet,
        ) {
            return plan;
        }
    }

    let mode_known = matches!(mode, "upsert_module" | "replace_section" | "append_section");
    let Some(anchor) = (if mode_known { anchor } else { None }) else {
        return InsertionPlan {
            insert_at: safe_doc_end,
            delete_end: safe_doc_end,
            prepend_newline: paragraph_nonempty_at(content, safe_doc_end),
            emit_top_h2: !section_prefix.is_empty() || !section_title.is_empty(),
            next_module_index: 1,
            anchor_heading_text: String::new(),
            next_heading_text: String::new(),
            stop_heading_text: String::new(),
            matched_module_text: String::new(),
            resolved_module_title: clean_module_fallback,
            anchor_has_numbered_bullet: any_heading_bullet,
            anchor_list_id: String::new(),
            skip_start_tag_bullet: false,
            bullet_base_nest: 0,
            action_taken: "append_doc_end".to_string(),
            native_module_number: String::new(),
            explicit_module_number: String::new(),
            start_section_offset: 0,
        };
    };

    let anchor_idx = anchor.idx;
    let anchor_lvl = anchor.lvl;
    let anchor_txt = anchor.text.clone();
    let anchor_el = anchor.el;
    let anchor_list_id = bullet_list_id(Some(anchor_el));
    let anchor_numbered = !anchor_list_id.is_empty() || any_heading_bullet;

    let next_outer_h = headings
        .iter()
        .find(|item| item.idx > anchor_idx && item.lvl <= anchor_lvl);

    let outer_upper_idx = next_outer_h.map(|h| h.idx).unwrap_or(content.len());

    let stop_h = headings.iter().find(|item| {
        item.idx > anchor_idx
            && item.idx < outer_upper_idx
            && is_stop_heading(&item.text, stop_heading)
    });

    let zone_end_h = stop_h.or(next_outer_h);
    let zone_end_idx = zone_end_h.map(|h| h.idx).unwrap_or(content.len());
    let zone_end_offset = match zone_end_h {
        Some(zh) => json_usize(zh.el.get("startIndex"), safe_doc_end).min(safe_doc_end),
        None => safe_doc_end,
    };

    let sibling_modules: Vec<&HeadingEntry<'_>> = headings
        .iter()
        .filter(|item| {
            item.idx > anchor_idx && item.idx < zone_end_idx && item.lvl == anchor_lvl + 1
        })
        .collect();

    let target_mod_key = if module_title.trim().is_empty() {
        String::new()
    } else {
        normalize_module_key(module_title)
    };
    let mut matched_pos: Option<usize> = None;
    let mut matched_module: Option<&HeadingEntry<'_>> = None;
    if !target_mod_key.is_empty() {
        for (pos, sib) in sibling_modules.iter().enumerate() {
            if normalize_module_key(&sib.text) == target_mod_key {
                matched_pos = Some(pos);
                matched_module = Some(*sib);
                break;
            }
        }
    }

    let resolved_mod_title =
        resolve_module_heading_title(module_title, &sibling_modules, matched_module);

    let mut max_sub = sibling_modules.len();
    if !section_prefix.is_empty() {
        if let Ok(sub_re) = Regex::new(&format!(
            r"^\s*{}\.(\d+)(?:\s|\.|:|$)",
            regex::escape(section_prefix)
        )) {
            for item in &headings {
                if item.idx > anchor_idx && item.idx < zone_end_idx {
                    let cap = sub_re.captures(&item.text).or_else(|| {
                        if !item.sim_num.is_empty() {
                            sub_re.captures(&item.sim_num)
                        } else {
                            None
                        }
                    });
                    if let Some(m) = cap {
                        if let Ok(n) = m[1].parse::<usize>() {
                            max_sub = max_sub.max(n);
                        }
                    }
                }
            }
        }
    }

    let compute_bullet_bridge = |ins_at: usize, del_end: usize| -> (bool, usize) {
        bullet_bridge(content, anchor_numbered, &anchor_list_id, ins_at, del_end)
    };

    let anchor_end = json_usize(anchor_el.get("endIndex"), 1);
    let stop_text = stop_h.map(|h| h.text.clone()).unwrap_or_default();

    if mode == "upsert_module" {
        if let (Some(matched), Some(mpos)) = (matched_module, matched_pos) {
            let mod_start = json_usize(matched.el.get("startIndex"), anchor_end);
            let next_after_mod = if mpos + 1 < sibling_modules.len() {
                Some(sibling_modules[mpos + 1])
            } else {
                zone_end_h
            };
            let mut mod_end = match next_after_mod {
                Some(nh) => json_usize(nh.el.get("startIndex"), safe_doc_end).min(safe_doc_end),
                None => safe_doc_end,
            };
            if mod_end < mod_start {
                mod_end = mod_start;
            }
            let (skip_start, base_nest) = compute_bullet_bridge(mod_start, mod_end);
            return InsertionPlan {
                insert_at: mod_start,
                delete_end: mod_end,
                prepend_newline: false,
                emit_top_h2: false,
                next_module_index: mpos + 1,
                anchor_heading_text: anchor_txt,
                next_heading_text: next_after_mod.map(|h| h.text.clone()).unwrap_or_default(),
                stop_heading_text: stop_text,
                matched_module_text: matched.text.clone(),
                resolved_module_title: resolved_mod_title,
                anchor_has_numbered_bullet: anchor_numbered,
                anchor_list_id,
                skip_start_tag_bullet: skip_start,
                bullet_base_nest: base_nest,
                action_taken: "replace_module".to_string(),
                native_module_number: String::new(),
                explicit_module_number: String::new(),
                start_section_offset: 0,
            };
        }
        let prepend_nl = zone_end_h.is_none() && paragraph_nonempty_at(content, zone_end_offset);
        let (skip_start, base_nest) = compute_bullet_bridge(zone_end_offset, zone_end_offset);
        return InsertionPlan {
            insert_at: zone_end_offset,
            delete_end: zone_end_offset,
            prepend_newline: prepend_nl,
            emit_top_h2: false,
            next_module_index: max_sub + 1,
            anchor_heading_text: anchor_txt,
            next_heading_text: zone_end_h.map(|h| h.text.clone()).unwrap_or_default(),
            stop_heading_text: stop_text,
            matched_module_text: String::new(),
            resolved_module_title: resolved_mod_title,
            anchor_has_numbered_bullet: anchor_numbered,
            anchor_list_id,
            skip_start_tag_bullet: skip_start,
            bullet_base_nest: base_nest,
            action_taken: if stop_h.is_some() {
                "insert_before_stop".to_string()
            } else {
                "append_section".to_string()
            },
            native_module_number: String::new(),
            explicit_module_number: String::new(),
            start_section_offset: 0,
        };
    }

    if mode == "append_section" {
        let prepend_nl = zone_end_h.is_none() && paragraph_nonempty_at(content, zone_end_offset);
        let (skip_start, base_nest) = compute_bullet_bridge(zone_end_offset, zone_end_offset);
        return InsertionPlan {
            insert_at: zone_end_offset,
            delete_end: zone_end_offset,
            prepend_newline: prepend_nl,
            emit_top_h2: false,
            next_module_index: max_sub + 1,
            anchor_heading_text: anchor_txt,
            next_heading_text: zone_end_h.map(|h| h.text.clone()).unwrap_or_default(),
            stop_heading_text: stop_text,
            matched_module_text: String::new(),
            resolved_module_title: resolved_mod_title,
            anchor_has_numbered_bullet: anchor_numbered,
            anchor_list_id,
            skip_start_tag_bullet: skip_start,
            bullet_base_nest: base_nest,
            action_taken: if stop_h.is_some() {
                "insert_before_stop".to_string()
            } else {
                "append_section".to_string()
            },
            native_module_number: String::new(),
            explicit_module_number: String::new(),
            start_section_offset: 0,
        };
    }

    // mode == "replace_section"
    if anchor_end > safe_doc_end {
        return InsertionPlan {
            insert_at: safe_doc_end,
            delete_end: safe_doc_end,
            prepend_newline: true,
            emit_top_h2: false,
            next_module_index: 1,
            anchor_heading_text: anchor_txt,
            next_heading_text: zone_end_h.map(|h| h.text.clone()).unwrap_or_default(),
            stop_heading_text: stop_text,
            matched_module_text: String::new(),
            resolved_module_title: resolved_mod_title,
            anchor_has_numbered_bullet: anchor_numbered,
            anchor_list_id,
            skip_start_tag_bullet: false,
            bullet_base_nest: 0,
            action_taken: "replace_section".to_string(),
            native_module_number: String::new(),
            explicit_module_number: String::new(),
            start_section_offset: 0,
        };
    }

    let del_end = zone_end_offset.max(anchor_end);
    let (skip_start, base_nest) = compute_bullet_bridge(anchor_end, del_end);
    InsertionPlan {
        insert_at: anchor_end,
        delete_end: del_end,
        prepend_newline: false,
        emit_top_h2: false,
        next_module_index: 1,
        anchor_heading_text: anchor_txt,
        next_heading_text: zone_end_h.map(|h| h.text.clone()).unwrap_or_default(),
        stop_heading_text: stop_text,
        matched_module_text: String::new(),
        resolved_module_title: resolved_mod_title,
        anchor_has_numbered_bullet: anchor_numbered,
        anchor_list_id,
        skip_start_tag_bullet: skip_start,
        bullet_base_nest: base_nest,
        action_taken: if stop_h.is_some() {
            "replace_section_before_stop".to_string()
        } else {
            "replace_section".to_string()
        },
        native_module_number: String::new(),
        explicit_module_number: String::new(),
        start_section_offset: 0,
    }
}
