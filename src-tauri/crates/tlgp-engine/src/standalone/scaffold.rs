//! Native Rust TLGP Scaffolder (1:1 port of `cmd_scaffold` in `tlgp_standalone_engine.py`).
//!
//! Clamps workspace boxes, recalculates XY-Cut reading order, slices along `cutLines`,
//! crops sub-components, paints red-box + pill-badge PNGs natively, merges existing
//! `spec.json` semantic fields & standalone modal/drawer subtrees, and writes `mapping.json`.

use super::ordering::recalculate_workspace_tree;
use super::renderer::paint_annotations;
use anyhow::{anyhow, Result};
use image::{imageops, RgbImage};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::Command;

static SLUG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[^a-zA-Z0-9]+").unwrap());
static NON_ALNUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[^a-zA-Z0-9]").unwrap());
static GENERIC_LABEL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:Thành phần|Khối|Component|Màn hình|Screen)\s*\d*$").unwrap()
});

pub const TODO_WIDGET_TYPE: &str =
    "[TODO: Widget Type (e.g. Button, Text, TextField, Select, Table, Icon, Tabbar)]";

#[derive(Debug, Clone)]
pub struct ScaffoldOptions {
    pub ws_path: std::path::PathBuf,
    pub img_path: std::path::PathBuf,
    pub export_dir: std::path::PathBuf,
    pub section_prefix: String,
    pub section_title: String,
    pub module_title: String,
    pub screen_location: String,
}

/// Load a source screenshot as `RgbImage` (native PNG/TIFF via `image`; fallback via macOS `sips` for JPEG/WebP).
pub fn load_rgb_image(img_path: &Path) -> Result<RgbImage> {
    if let Ok(im) = image::open(img_path) {
        return Ok(im.to_rgb8());
    }
    #[cfg(target_os = "macos")]
    {
        let tmp = tempfile::Builder::new().prefix("tlgp-sips-").tempdir()?;
        let out_png = tmp.path().join("converted.png");
        let status = Command::new("/usr/bin/sips")
            .args([
                "-s",
                "format",
                "png",
                &img_path.to_string_lossy(),
                "--out",
                &out_png.to_string_lossy(),
            ])
            .output();
        if let Ok(out) = status {
            if out.status.success() && out_png.is_file() {
                if let Ok(im) = image::open(&out_png) {
                    return Ok(im.to_rgb8());
                }
            }
        }
    }
    Err(anyhow!(
        "Không đọc được ảnh nguồn: {}",
        img_path.display()
    ))
}

fn slugify(text: &str, fallback: &str) -> String {
    let low = text.trim().to_lowercase();
    let replaced = SLUG_RE.replace_all(&low, "_");
    let trimmed = replaced.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(36).collect()
    }
}

fn num_round_i64(v: Option<&Value>, default: i64) -> i64 {
    v.and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|i| i as f64)))
        .map(|f| f.round() as i64)
        .unwrap_or(default)
}

fn clamp_box(b: Option<&Value>, px: i64, py: i64, pw: i64, ph: i64) -> Value {
    let eff_pw = pw.max(4);
    let eff_ph = ph.max(4);
    let bw = b.and_then(|v| v.get("w"));
    let bh = b.and_then(|v| v.get("h"));
    let bx = b.and_then(|v| v.get("x"));
    let by = b.and_then(|v| v.get("y"));
    let w = num_round_i64(bw, 24).min(eff_pw).max(4);
    let h = num_round_i64(bh, 24).min(eff_ph).max(4);
    let x = num_round_i64(bx, px).min(px + eff_pw - w).max(px);
    let y = num_round_i64(by, py).min(py + eff_ph - h).max(py);
    json!({ "x": x, "y": y, "w": w, "h": h })
}

fn clamp_subtree(
    comps: &mut Map<String, Value>,
    cid: &str,
    px: i64,
    py: i64,
    pw: i64,
    ph: i64,
    seen: &mut HashSet<String>,
) {
    if seen.contains(cid) || !comps.contains_key(cid) {
        return;
    }
    seen.insert(cid.to_string());

    let (cb, valid_kids) = {
        let c = comps.get(cid).unwrap();
        let cb = clamp_box(c.get("bounds"), px, py, pw, ph);
        let kids: Vec<String> = c
            .get("childrenIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .filter(|k| comps.contains_key(k) && !seen.contains(k))
                    .collect()
            })
            .unwrap_or_default();
        (cb, kids)
    };

    if let Some(c_obj) = comps.get_mut(cid).and_then(Value::as_object_mut) {
        c_obj.insert("id".into(), Value::String(cid.to_string()));
        c_obj.insert("bounds".into(), cb.clone());
        c_obj.insert(
            "childrenIds".into(),
            Value::Array(valid_kids.iter().cloned().map(Value::String).collect()),
        );
    }

    let cbx = cb["x"].as_i64().unwrap_or(px);
    let cby = cb["y"].as_i64().unwrap_or(py);
    let cbw = cb["w"].as_i64().unwrap_or(pw);
    let cbh = cb["h"].as_i64().unwrap_or(ph);

    for kid in valid_kids {
        if let Some(k_obj) = comps.get_mut(&kid).and_then(Value::as_object_mut) {
            k_obj.insert("parentId".into(), Value::String(cid.to_string()));
        }
        clamp_subtree(comps, &kid, cbx, cby, cbw, cbh, seen);
    }
}

fn is_generic_label(val: Option<&Value>) -> bool {
    let s = val.and_then(Value::as_str).unwrap_or("").trim();
    if s.is_empty() || s.contains("TODO") {
        return true;
    }
    GENERIC_LABEL_RE.is_match(s)
}

fn merge_prev(nid: &str, mut base_node: Value, prev_nodes_by_id: &HashMap<String, Value>) -> Value {
    let Some(prev) = prev_nodes_by_id.get(nid).and_then(Value::as_object) else {
        return base_node;
    };
    let Some(base_obj) = base_node.as_object_mut() else {
        return base_node;
    };
    const MERGE_KEYS: [&str; 10] = [
        "label",
        "controlType",
        "description",
        "changeSummary",
        "screenLocation",
        "required",
        "editable",
        "maxLength",
        "interactions",
        "apis",
    ];
    for k in MERGE_KEYS {
        let Some(pv) = prev.get(k) else {
            continue;
        };
        if pv.is_null() {
            continue;
        }
        if let Some(s) = pv.as_str() {
            if s.contains("TODO") || s.trim().is_empty() {
                continue;
            }
        }
        if let Some(arr) = pv.as_array() {
            if arr.is_empty() {
                continue;
            }
        }
        if k == "label" && !is_generic_label(base_obj.get("label")) {
            continue;
        }
        base_obj.insert(k.to_string(), pv.clone());
    }
    base_node
}

/// Run the full standalone TLGP scaffold (workspace normalize + PNG rendering + `spec.json` + `mapping.json`).
pub fn scaffold_workspace(opts: &ScaffoldOptions) -> Result<(Value, Value)> {
    let section_prefix = {
        let s = opts.section_prefix.trim();
        if s.is_empty() { "1.4" } else { s }.to_string()
    };
    let section_title = opts.section_title.trim().to_string();
    let module_title = opts.module_title.trim().to_string();
    let screen_location = opts.screen_location.trim().to_string();

    let raw_txt = std::fs::read_to_string(&opts.ws_path)
        .map_err(|e| anyhow!("Không đọc được workspace.json {}: {e}", opts.ws_path.display()))?;
    let mut raw_ws: Value = serde_json::from_str(&raw_txt)?;
    let render_style = raw_ws
        .get("renderStyle")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "strokeWidth": 1.0,
                "badgeSize": "sm",
                "defaultPosition": "top_left",
                "badgePlacement": "edge",
            })
        });

    let src_im = load_rgb_image(&opts.img_path)?;
    let img_w = src_im.width();
    let img_h = src_im.height();

    if let Some(ws_obj) = raw_ws.as_object_mut() {
        let img_entry = ws_obj
            .entry("image")
            .or_insert_with(|| Value::Object(Map::new()));
        if !img_entry.is_object() {
            *img_entry = Value::Object(Map::new());
        }
        if let Some(img_obj) = img_entry.as_object_mut() {
            img_obj.insert("width".into(), json!(img_w));
            img_obj.insert("height".into(), json!(img_h));
        }
        if !ws_obj.get("components").map(Value::is_object).unwrap_or(false) {
            ws_obj.insert("components".into(), Value::Object(Map::new()));
        }
    }

    let valid_corners: [&str; 4] = ["top_left", "top_right", "bottom_left", "bottom_right"];
    let mut custom_styles: HashMap<String, Value> = HashMap::new();

    if let Some(comps) = raw_ws.get_mut("components").and_then(Value::as_object_mut) {
        for (cid, c) in comps.iter_mut() {
            let mut st_map = c
                .get("style")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let pc = st_map
                .get("pillCorner")
                .and_then(Value::as_str)
                .unwrap_or("top_left");
            let valid_pc = if valid_corners.contains(&pc) {
                pc.to_string()
            } else {
                "top_left".to_string()
            };
            st_map.insert("pillCorner".into(), Value::String(valid_pc));
            let st_val = Value::Object(st_map);
            custom_styles.insert(cid.clone(), st_val.clone());
            if let Some(c_obj) = c.as_object_mut() {
                c_obj.insert("style".into(), st_val);
            }
        }
    }

    let raw_roots: Vec<String> = raw_ws
        .get("rootComponents")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut seen_ids: HashSet<String> = HashSet::new();
    let valid_roots: Vec<String> = if let Some(comps) =
        raw_ws.get_mut("components").and_then(Value::as_object_mut)
    {
        let vr: Vec<String> = raw_roots
            .into_iter()
            .filter(|r| comps.contains_key(r))
            .collect();
        for rid in &vr {
            if let Some(r_obj) = comps.get_mut(rid).and_then(Value::as_object_mut) {
                r_obj.insert("parentId".into(), Value::Null);
            }
            clamp_subtree(comps, rid, 0, 0, img_w as i64, img_h as i64, &mut seen_ids);
        }
        let orphans: Vec<String> = comps
            .keys()
            .filter(|k| !seen_ids.contains(*k))
            .cloned()
            .collect();
        for orphan in orphans {
            comps.remove(&orphan);
        }
        vr
    } else {
        Vec::new()
    };

    let cut_lines: Vec<u32> = raw_ws
        .get("cutLines")
        .and_then(Value::as_array)
        .map(|arr| {
            let mut set = BTreeSet::new();
            for v in arr {
                let y = num_round_i64(Some(v), -1);
                if y >= 1 && (y as u32) < img_h {
                    set.insert((y as u32).clamp(1, img_h.saturating_sub(1)));
                }
            }
            set.into_iter().collect()
        })
        .unwrap_or_default();

    if let Some(ws_obj) = raw_ws.as_object_mut() {
        ws_obj.insert(
            "rootComponents".into(),
            Value::Array(valid_roots.iter().cloned().map(Value::String).collect()),
        );
        ws_obj.insert(
            "cutLines".into(),
            Value::Array(cut_lines.iter().map(|&y| json!(y)).collect()),
        );
    }

    recalculate_workspace_tree(&mut raw_ws);
    if let Some(ws_obj) = raw_ws.as_object_mut() {
        ws_obj.insert("renderStyle".into(), render_style.clone());
    }
    std::fs::write(&opts.ws_path, serde_json::to_string_pretty(&raw_ws)?)?;

    // Clean & recreate annotated/ and raw/
    let ann_dir = opts.export_dir.join("annotated");
    let raw_dir = opts.export_dir.join("raw");
    for d in [&ann_dir, &raw_dir] {
        if d.exists() {
            std::fs::remove_dir_all(d)?;
        }
        std::fs::create_dir_all(d)?;
    }

    let comps = raw_ws
        .get("components")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let ordered_roots: Vec<String> = raw_ws
        .get("rootComponents")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let root_objs: Vec<Value> = ordered_roots
        .iter()
        .filter_map(|rid| comps.get(rid).cloned())
        .collect();

    // Export raw root
    src_im.save_with_format(raw_dir.join("root.png"), image::ImageFormat::Png)?;

    // Export annotated root (full or sliced along cutLines)
    let mut root_annotated_rels: Vec<String> = Vec::new();
    if cut_lines.is_empty() {
        let ann_im = paint_annotations(&src_im, &root_objs, 0, 0, img_w, &render_style, &custom_styles);
        ann_im.save_with_format(ann_dir.join("root_1.png"), image::ImageFormat::Png)?;
        root_annotated_rels.push("annotated/root_1.png".to_string());
    } else {
        let mut ys: Vec<u32> = Vec::with_capacity(cut_lines.len() + 2);
        ys.push(0);
        ys.extend_from_slice(&cut_lines);
        ys.push(img_h);

        let num_strips = ys.len() - 1;
        let mut strip_boxes: Vec<Vec<Value>> = vec![Vec::new(); num_strips];
        for obj in &root_objs {
            let b = &obj["bounds"];
            let by = b["y"].as_f64().unwrap_or(0.0);
            let bh = b["h"].as_f64().unwrap_or(0.0);
            let cy = by + bh * 0.5;
            let mut assigned = num_strips - 1;
            for si in 0..num_strips {
                if (ys[si] as f64) <= cy && cy < (ys[si + 1] as f64) {
                    assigned = si;
                    break;
                }
            }
            strip_boxes[assigned].push(obj.clone());
        }

        for si in 0..num_strips {
            let y1 = ys[si];
            let y2 = ys[si + 1];
            if y2 <= y1 {
                continue;
            }
            let slice_im = imageops::crop_imm(&src_im, 0, y1, img_w, y2 - y1).to_image();
            let fname = format!("root_{}.png", si + 1);
            let ann_slice = paint_annotations(
                &slice_im,
                &strip_boxes[si],
                0,
                y1 as i32,
                img_w,
                &render_style,
                &custom_styles,
            );
            ann_slice.save_with_format(ann_dir.join(&fname), image::ImageFormat::Png)?;
            root_annotated_rels.push(format!("annotated/{fname}"));
        }
    }

    // Export sub-components in parallel across CPU cores via `std::thread::scope`
    let mut comp_raw_map: HashMap<String, String> = HashMap::new();
    let mut comp_ann_map: HashMap<String, Vec<String>> = HashMap::new();
    let pad: i64 = 12;

    struct SubCompJob {
        fname: String,
        cx1: u32,
        cy1: u32,
        cx2: u32,
        cy2: u32,
        kids: Vec<Value>,
    }

    let mut sub_jobs: Vec<SubCompJob> = Vec::new();
    let mut used_fnames: HashSet<String> = HashSet::new();
    let mut sorted_cids: Vec<&String> = comps.keys().collect();
    sorted_cids.sort();
    for cid in sorted_cids {
        let Some(c) = comps.get(cid) else {
            continue;
        };
        let kids: Vec<Value> = c
            .get("childrenIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .filter_map(|k| comps.get(k).cloned())
                    .collect()
            })
            .unwrap_or_default();
        if kids.is_empty() {
            continue;
        }
        let bx = num_round_i64(c.pointer("/bounds/x"), 0);
        let by = num_round_i64(c.pointer("/bounds/y"), 0);
        let bw = num_round_i64(c.pointer("/bounds/w"), 0);
        let bh = num_round_i64(c.pointer("/bounds/h"), 0);
        let cx1 = (bx - pad).max(0) as u32;
        let cy1 = (by - pad).max(0) as u32;
        let cx2 = (bx + bw + pad).min(img_w as i64).max(0) as u32;
        let cy2 = (by + bh + pad).min(img_h as i64).max(0) as u32;
        if cx2 <= cx1 || cy2 <= cy1 {
            continue;
        }
        let slug = slugify(c.get("label").and_then(Value::as_str).unwrap_or(""), "comp");
        let cleaned_id = NON_ALNUM_RE.replace_all(cid, "");
        let short_id: String = if cleaned_id.is_empty() {
            "node".to_string()
        } else {
            cleaned_id.chars().take(6).collect()
        };
        let base_fname = format!("comp_{slug}_{short_id}");
        let mut fname = format!("{base_fname}.png");
        let mut suffix = 2usize;
        while !used_fnames.insert(fname.clone()) {
            fname = format!("{base_fname}_{suffix}.png");
            suffix += 1;
        }
        comp_raw_map.insert(cid.clone(), format!("raw/{fname}"));
        comp_ann_map.insert(cid.clone(), vec![format!("annotated/{fname}")]);
        sub_jobs.push(SubCompJob {
            fname,
            cx1,
            cy1,
            cx2,
            cy2,
            kids,
        });
    }

    let render_one = |job: &SubCompJob| -> Result<()> {
        let crop_im = imageops::crop_imm(
            &src_im,
            job.cx1,
            job.cy1,
            job.cx2 - job.cx1,
            job.cy2 - job.cy1,
        )
        .to_image();
        crop_im.save_with_format(raw_dir.join(&job.fname), image::ImageFormat::Png)?;
        let ann_crop = paint_annotations(
            &crop_im,
            &job.kids,
            job.cx1 as i32,
            job.cy1 as i32,
            img_w,
            &render_style,
            &custom_styles,
        );
        ann_crop.save_with_format(ann_dir.join(&job.fname), image::ImageFormat::Png)?;
        Ok(())
    };

    if sub_jobs.len() <= 1 {
        for job in &sub_jobs {
            render_one(job)?;
        }
    } else {
        let max_workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(sub_jobs.len())
            .max(1);
        let chunk_size = (sub_jobs.len() + max_workers - 1) / max_workers;
        std::thread::scope(|s| -> Result<()> {
            let mut handles = Vec::new();
            for chunk in sub_jobs.chunks(chunk_size) {
                let render_ref = &render_one;
                handles.push(s.spawn(move || -> Result<()> {
                    for job in chunk {
                        render_ref(job)?;
                    }
                    Ok(())
                }));
            }
            for h in handles {
                h.join()
                    .map_err(|_| anyhow!("Worker thread panicked while rendering TLGP sub-component"))??;
            }
            Ok(())
        })?;
    }

    // Preserve existing spec.json metadata & standalone modal/drawer nodes
    let spec_path = opts.export_dir.join("spec.json");
    let mut prev_spec = Value::Object(Map::new());
    let mut prev_nodes_by_id: HashMap<String, Value> = HashMap::new();
    if spec_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&spec_path) {
            if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                if let Some(arr) = parsed.get("nodes").and_then(Value::as_array) {
                    for n in arr {
                        if let Some(id_s) = n.get("id").and_then(Value::as_str) {
                            if !id_s.is_empty() {
                                prev_nodes_by_id.insert(id_s.to_string(), n.clone());
                            }
                        }
                    }
                }
                prev_spec = parsed;
            }
        }
    }

    let screen_name = raw_ws
        .pointer("/screen/name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Màn hình")
        .to_string();
    let screen_desc = raw_ws
        .pointer("/screen/description")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    let mut nodes: Vec<Value> = Vec::new();
    let root_node = json!({
        "id": "root",
        "label": screen_name,
        "controlType": "Screen",
        "required": false,
        "maxLength": Value::Null,
        "editable": false,
        "description": screen_desc,
        "screenLocation": screen_location,
        "childrenIds": ordered_roots,
        "rawImage": "raw/root.png",
        "annotatedImages": root_annotated_rels,
        "interactions": [],
        "apis": [],
    });
    nodes.push(merge_prev("root", root_node, &prev_nodes_by_id));

    let mut ws_emitted: HashSet<String> = HashSet::new();
    ws_emitted.insert("root".to_string());

    #[allow(clippy::too_many_arguments)]
    fn emit_node(
        cid: &str,
        comps: &Map<String, Value>,
        comp_raw_map: &HashMap<String, String>,
        comp_ann_map: &HashMap<String, Vec<String>>,
        prev_nodes_by_id: &HashMap<String, Value>,
        ws_emitted: &mut HashSet<String>,
        nodes: &mut Vec<Value>,
    ) {
        if ws_emitted.contains(cid) || !comps.contains_key(cid) {
            return;
        }
        ws_emitted.insert(cid.to_string());
        let c = &comps[cid];
        let kids: Vec<String> = c
            .get("childrenIds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let has_kids = !kids.is_empty();
        let raw_lbl = c
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let lbl = if !raw_lbl.is_empty() {
            raw_lbl.to_string()
        } else {
            let num_s = c.get("number").and_then(Value::as_str).unwrap_or("");
            format!("Thành phần {num_s}").trim().to_string()
        };
        let mut node = json!({
            "id": cid,
            "label": lbl,
            "controlType": if has_kids { "Component" } else { TODO_WIDGET_TYPE },
            "required": false,
            "maxLength": Value::Null,
            "editable": false,
            "description": "",
            "childrenIds": kids,
            "rawImage": comp_raw_map.get(cid).cloned().unwrap_or_default(),
            "annotatedImages": comp_ann_map.get(cid).cloned().unwrap_or_default(),
            "interactions": [],
            "apis": [],
        });
        node = merge_prev(cid, node, prev_nodes_by_id);

        if let Some(obj) = node.as_object_mut() {
            if has_kids {
                obj.insert("controlType".into(), json!("Component"));
                obj.insert("childrenIds".into(), json!(kids));
                obj.insert(
                    "rawImage".into(),
                    json!(comp_raw_map.get(cid).cloned().unwrap_or_default()),
                );
                obj.insert(
                    "annotatedImages".into(),
                    json!(comp_ann_map.get(cid).cloned().unwrap_or_default()),
                );
            } else {
                obj.insert("childrenIds".into(), json!([]));
                obj.insert("interactions".into(), json!([]));
                obj.insert("apis".into(), json!([]));
                let ct = obj.get("controlType").and_then(Value::as_str).unwrap_or("");
                if ct == "Screen" || ct == "Component" {
                    obj.insert("controlType".into(), json!(TODO_WIDGET_TYPE));
                }
            }
        }
        nodes.push(node);
        for k in kids {
            emit_node(
                &k,
                comps,
                comp_raw_map,
                comp_ann_map,
                prev_nodes_by_id,
                ws_emitted,
                nodes,
            );
        }
    }

    for rid in &ordered_roots {
        emit_node(
            rid,
            &comps,
            &comp_raw_map,
            &comp_ann_map,
            &prev_nodes_by_id,
            &mut ws_emitted,
            &mut nodes,
        );
    }

    // Preserve standalone modal/drawer subtrees previously added to spec.json
    if let Some(prev_nodes) = prev_spec.get("nodes").and_then(Value::as_array) {
        for prev_n in prev_nodes {
            if !prev_n.is_object() {
                continue;
            }
            let pid = prev_n
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if pid.is_empty() || ws_emitted.contains(&pid) {
                continue;
            }
            let has_own_kids = prev_n
                .get("childrenIds")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let referenced_by_standalone = prev_nodes.iter().any(|other| {
                let oid = other.get("id").and_then(Value::as_str).unwrap_or("");
                if oid.is_empty() || ws_emitted.contains(oid) {
                    return false;
                }
                other
                    .get("childrenIds")
                    .and_then(Value::as_array)
                    .map(|kids| kids.iter().any(|k| k.as_str() == Some(pid.as_str())))
                    .unwrap_or(false)
            });
            if has_own_kids || referenced_by_standalone {
                nodes.push(prev_n.clone());
                ws_emitted.insert(pid);
            }
        }
    }

    let mut spec_map = Map::new();
    spec_map.insert("sectionPrefix".into(), json!(section_prefix));
    spec_map.insert("rootId".into(), json!("root"));
    spec_map.insert("nodes".into(), Value::Array(nodes));

    if !section_title.is_empty() {
        spec_map.insert("sectionTitle".into(), json!(section_title));
    } else if let Some(prev_st) = prev_spec
        .get("sectionTitle")
        .filter(|v| !v.is_null() && v.as_str().map(|s| !s.is_empty()).unwrap_or(true))
    {
        spec_map.insert("sectionTitle".into(), prev_st.clone());
    }

    if !module_title.is_empty() {
        spec_map.insert("moduleTitle".into(), json!(module_title));
    } else if let Some(prev_mt) = prev_spec
        .get("moduleTitle")
        .filter(|v| !v.is_null() && v.as_str().map(|s| !s.is_empty()).unwrap_or(true))
    {
        spec_map.insert("moduleTitle".into(), prev_mt.clone());
    }

    if !screen_location.is_empty() {
        spec_map.insert("screenLocation".into(), json!(screen_location));
    }
    if let Some(dm) = prev_spec
        .get("docMode")
        .filter(|v| !v.is_null() && v.as_str().map(|s| !s.is_empty()).unwrap_or(true))
    {
        spec_map.insert("docMode".into(), dm.clone());
    }
    if let Some(br) = prev_spec
        .get("baseRef")
        .filter(|v| !v.is_null() && v.as_str().map(|s| !s.is_empty()).unwrap_or(true))
    {
        spec_map.insert("baseRef".into(), br.clone());
    }

    let spec_obj = Value::Object(spec_map);
    std::fs::write(&spec_path, serde_json::to_string_pretty(&spec_obj)?)?;

    let mut comp_mapping = Map::new();
    for (cid, c) in &comps {
        comp_mapping.insert(
            cid.clone(),
            json!({
                "number": c.get("number").cloned().unwrap_or(Value::Null),
                "label": c.get("label").cloned().unwrap_or(Value::Null),
                "rawImage": comp_raw_map.get(cid).cloned().unwrap_or_default(),
                "annotatedImages": comp_ann_map.get(cid).cloned().unwrap_or_default(),
            }),
        );
    }
    let mapping = json!({
        "screen": screen_name,
        "rootAnnotatedImages": root_annotated_rels,
        "components": comp_mapping,
    });
    std::fs::write(
        opts.export_dir.join("mapping.json"),
        serde_json::to_string_pretty(&mapping)?,
    )?;

    Ok((raw_ws, spec_obj))
}
