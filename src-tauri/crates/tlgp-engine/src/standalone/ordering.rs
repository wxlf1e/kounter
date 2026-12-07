//! Reading-Order XY-Cut Tree Recalculation (1:1 port of `tlgp_standalone_engine.py` & `tlgpOrdering.ts`).

use serde_json::{Map, Value};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy)]
struct Bounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn read_bounds(obj: &Value) -> Bounds {
    let b = obj.get("bounds").and_then(Value::as_object);
    let num = |k: &str| -> f64 {
        b.and_then(|m| m.get(k))
            .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|i| i as f64)))
            .unwrap_or(0.0)
    };
    Bounds {
        x: num("x"),
        y: num("y"),
        w: num("w"),
        h: num("h"),
    }
}

fn get_max_gap(objs: &[Value], axis_x: bool) -> Option<(f64, f64)> {
    if objs.len() <= 1 {
        return None;
    }
    let mut intervals: Vec<(f64, f64)> = Vec::with_capacity(objs.len());
    for o in objs {
        let b = read_bounds(o);
        if axis_x {
            let left = b.x;
            let right = b.x + b.w;
            let tol = 2.0_f64.min(((right - left) / 4.0).floor());
            intervals.push((left + tol, right - tol));
        } else {
            let top = b.y;
            let bottom = b.y + b.h;
            let tol = 2.0_f64.min(((bottom - top) / 4.0).floor());
            intervals.push((top + tol, bottom - tol));
        }
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in intervals {
        if let Some(prev) = merged.last_mut() {
            if start <= prev.1 {
                if end > prev.1 {
                    prev.1 = end;
                }
            } else {
                merged.push((start, end));
            }
        } else {
            merged.push((start, end));
        }
    }

    if merged.len() <= 1 {
        return None;
    }

    let mut max_gap_width = -1.0_f64;
    let mut cut_coord = 0.0_f64;
    for i in 0..(merged.len() - 1) {
        let gw = merged[i + 1].0 - merged[i].1;
        if gw > max_gap_width {
            max_gap_width = gw;
            cut_coord = (merged[i].1 + merged[i + 1].0) / 2.0;
        }
    }
    Some((max_gap_width, cut_coord))
}

fn compare_fallback(a: &Value, b: &Value) -> Ordering {
    let ba = read_bounds(a);
    let bb = read_bounds(b);
    let (al, ar, at, ab) = (ba.x, ba.x + ba.w, ba.y, ba.y + ba.h);
    let (bl, br, bt, bbot) = (bb.x, bb.x + bb.w, bb.y, bb.y + bb.h);
    let a_contains_b = al <= bl && ar >= br && at <= bt && ab >= bbot;
    let b_contains_a = bl <= al && br >= ar && bt <= at && bbot >= ab;
    if a_contains_b && !b_contains_a {
        return Ordering::Less;
    }
    if b_contains_a && !a_contains_b {
        return Ordering::Greater;
    }
    let cy_a = (at + ab) / 2.0;
    let cy_b = (bt + bbot) / 2.0;
    let h_limit = 10.0_f64.min(ba.h / 4.0).min(bb.h / 4.0);
    if (cy_a - cy_b).abs() < h_limit {
        let cx_a = (al + ar) / 2.0;
        let cx_b = (bl + br) / 2.0;
        if cx_a < cx_b {
            return Ordering::Less;
        }
        if cx_a > cx_b {
            return Ordering::Greater;
        }
        return Ordering::Equal;
    }
    if cy_a < cy_b {
        return Ordering::Less;
    }
    if cy_a > cy_b {
        return Ordering::Greater;
    }
    Ordering::Equal
}

fn sort_fallback(mut objs: Vec<Value>) -> Vec<Value> {
    objs.sort_by(compare_fallback);
    objs
}

pub fn sort_components_reading_order(components: Vec<Value>) -> Vec<Value> {
    if components.len() <= 1 {
        return components;
    }
    let x_gap = get_max_gap(&components, true);
    let y_gap = get_max_gap(&components, false);
    let x_w = x_gap.map(|g| g.0).unwrap_or(-1.0);
    let y_w = y_gap.map(|g| g.0).unwrap_or(-1.0);

    if x_w <= 0.0 && y_w <= 0.0 {
        return sort_fallback(components);
    }

    if x_w > y_w {
        if let Some((_, cut)) = x_gap {
            let (mut left_g, mut right_g) = (Vec::new(), Vec::new());
            for o in &components {
                let b = read_bounds(o);
                if b.x + b.w / 2.0 < cut {
                    left_g.push(o.clone());
                } else {
                    right_g.push(o.clone());
                }
            }
            if left_g.is_empty() || right_g.is_empty() {
                return sort_fallback(components);
            }
            let mut out = sort_components_reading_order(left_g);
            out.extend(sort_components_reading_order(right_g));
            return out;
        }
    }

    if let Some((_, cut)) = y_gap {
        let (mut top_g, mut bot_g) = (Vec::new(), Vec::new());
        for o in &components {
            let b = read_bounds(o);
            if b.y + b.h / 2.0 < cut {
                top_g.push(o.clone());
            } else {
                bot_g.push(o.clone());
            }
        }
        if top_g.is_empty() || bot_g.is_empty() {
            return sort_fallback(components);
        }
        let mut out = sort_components_reading_order(top_g);
        out.extend(sort_components_reading_order(bot_g));
        return out;
    }

    sort_fallback(components)
}

fn sort_children_in_map(comps: &mut Map<String, Value>, parent_id: &str) {
    let kid_ids: Vec<String> = comps
        .get(parent_id)
        .and_then(|p| p.get("childrenIds"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|cid| comps.contains_key(cid))
                .collect()
        })
        .unwrap_or_default();

    let kids: Vec<Value> = kid_ids
        .iter()
        .filter_map(|cid| comps.get(cid).cloned())
        .collect();
    let ordered = sort_components_reading_order(kids);
    let ordered_ids: Vec<String> = ordered
        .iter()
        .filter_map(|c| c.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();

    if let Some(parent_obj) = comps.get_mut(parent_id).and_then(Value::as_object_mut) {
        parent_obj.insert(
            "childrenIds".into(),
            Value::Array(ordered_ids.iter().cloned().map(Value::String).collect()),
        );
    }

    for (idx, cid) in ordered_ids.iter().enumerate() {
        if let Some(c_obj) = comps.get_mut(cid).and_then(Value::as_object_mut) {
            c_obj.insert("number".into(), Value::String((idx + 1).to_string()));
            c_obj.insert("parentId".into(), Value::String(parent_id.to_string()));
        }
        sort_children_in_map(comps, cid);
    }
}

pub fn recalculate_workspace_tree(ws: &mut Value) {
    let root_ids: Vec<String> = ws
        .get("rootComponents")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let Some(comps) = ws.get_mut("components").and_then(Value::as_object_mut) else {
        return;
    };

    let roots: Vec<Value> = root_ids
        .iter()
        .filter_map(|rid| comps.get(rid).cloned())
        .collect();
    let ordered_roots = sort_components_reading_order(roots);
    let ordered_root_ids: Vec<String> = ordered_roots
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();

    for (idx, rid) in ordered_root_ids.iter().enumerate() {
        if let Some(r_obj) = comps.get_mut(rid).and_then(Value::as_object_mut) {
            r_obj.insert("number".into(), Value::String((idx + 1).to_string()));
            r_obj.insert("parentId".into(), Value::Null);
        }
        sort_children_in_map(comps, rid);
    }

    if let Some(ws_obj) = ws.as_object_mut() {
        ws_obj.insert(
            "rootComponents".into(),
            Value::Array(ordered_root_ids.into_iter().map(Value::String).collect()),
        );
    }
}
