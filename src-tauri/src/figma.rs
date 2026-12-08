//! Figma bundle ingestion (port of `ingestFigmaBundle` + automatic `ic_` / `img_` asset prefixing).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{bail, Result};
use serde_json::{json, Map, Value};

use crate::tasks::{obj_mut, screen_dir, task_id_of, write_task};
use crate::util::{self, js};

/// Shared category classifier for SVG/image assets (used by both `/api/figma-bundle` and `/api/export-assets`).
pub fn classify_export_category(
    explicit: Option<&str>,
    file_name: &str,
    is_svg: bool,
    width: Option<f64>,
    height: Option<f64>,
) -> &'static str {
    if let Some(cat) = explicit {
        let lower = cat.trim().to_ascii_lowercase();
        if lower == "icon" {
            return "icon";
        }
        if lower == "image" || lower == "img" {
            return "image";
        }
    }
    if !is_svg {
        return "image";
    }
    let lower_name = file_name.trim().to_ascii_lowercase();
    for p in [
        "img_", "img-", "image_", "image-", "bg_", "bg-", "banner_", "banner-",
        "avatar_", "avatar-", "illu_", "illu-",
    ] {
        if lower_name.starts_with(p) {
            return "image";
        }
    }
    for p in ["ic_", "ic-", "icon_", "icon-"] {
        if lower_name.starts_with(p) {
            return "icon";
        }
    }
    let max_dim = width.unwrap_or(0.0).max(height.unwrap_or(0.0));
    if max_dim > 64.0 {
        return "image";
    }
    "icon"
}

/// Guarantees every asset extracted from Figma carries `ic_` (for SVG/vector icons)
/// or `img_` (for raster images and SVG illustrations/banners > 64px) before being stored.
pub fn ensure_asset_prefix(safe_name: &str, kind: Option<&str>, mime: Option<&str>) -> String {
    ensure_asset_prefix_with_meta(safe_name, None, kind, mime, None, None)
}

pub fn ensure_asset_prefix_with_meta(
    safe_name: &str,
    explicit_category: Option<&str>,
    kind: Option<&str>,
    mime: Option<&str>,
    width: Option<f64>,
    height: Option<f64>,
) -> String {
    let ext = match safe_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => format!(".{}", e.to_ascii_lowercase()),
        _ => String::new(),
    };

    let is_svg = ext == ".svg"
        || matches!(kind, Some(k) if k.eq_ignore_ascii_case("svg"))
        || matches!(mime, Some(m) if m.eq_ignore_ascii_case("image/svg+xml"));

    let category = classify_export_category(explicit_category, safe_name, is_svg, width, height);
    ensure_category_prefix(safe_name, category, is_svg)
}

/// Ensures `ic_` prefix for icons and `img_` prefix for images/illustrations,
/// preserving the file extension (e.g. `.svg` for large SVG illustrations, `.png` for rasters).
pub fn ensure_category_prefix(safe_name: &str, category: &str, is_svg: bool) -> String {
    let (stem_raw, ext) = match safe_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, format!(".{}", e.to_ascii_lowercase())),
        _ => (safe_name, String::new()),
    };

    let lower = stem_raw.to_ascii_lowercase();
    let is_icon = category.eq_ignore_ascii_case("icon");
    let stripped = ["ic_", "ic-", "icon_", "icon-", "img_", "img-", "image_", "image-"]
        .iter()
        .find_map(|p| lower.starts_with(p).then(|| &stem_raw[p.len()..]))
        .unwrap_or(stem_raw)
        .trim_start_matches(['_', '-']);

    let default_ext = if is_svg { ".svg" } else { ".png" };
    let final_ext = if ext.is_empty() {
        default_ext.to_string()
    } else if is_svg && ext != ".svg" {
        ".svg".to_string()
    } else if !is_svg && ext == ".svg" {
        ".png".to_string()
    } else {
        ext
    };
    if is_icon {
        let clean = if stripped.is_empty() { "icon" } else { stripped };
        format!("ic_{clean}{final_ext}")
    } else {
        let clean = if stripped.is_empty() { "image" } else { stripped };
        format!("img_{clean}{final_ext}")
    }
}

fn rewrite_ir_assets(node: &mut Value, renames: &HashMap<String, String>) {
    match node {
        Value::Object(map) => {
            // Strip redundant recursive `html` from IR nodes (raw.html already stores the root HTML).
            map.shift_remove("html");
            for key in ["asset", "backgroundAsset"] {
                if let Some(Value::String(asset)) = map.get_mut(key) {
                    if let Some(new_name) = renames.get(asset.as_str()) {
                        *asset = new_name.clone();
                    }
                }
            }
            for (_, v) in map.iter_mut() {
                rewrite_ir_assets(v, renames);
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                rewrite_ir_assets(item, renames);
            }
        }
        _ => {}
    }
}

/// Generates a compact human/agent-readable `design-summary.md` from `design-ir.json`
/// (token summary + indented layout/text/asset/component tree) so agents avoid burning
/// hundreds of thousands of tokens reading raw 700KB JSON trees.
pub fn build_design_summary_md(ir: &Value, screen_name: &str) -> String {
    use std::collections::BTreeSet;
    let mut colors: BTreeSet<String> = BTreeSet::new();
    let mut fonts: BTreeSet<String> = BTreeSet::new();
    let mut radii: BTreeSet<String> = BTreeSet::new();
    let mut shadows: BTreeSet<String> = BTreeSet::new();
    let mut tree_lines: Vec<String> = Vec::new();
    const MAX_TREE_LINES: usize = 320;

    fn walk_summary(
        node: &Value,
        depth: usize,
        colors: &mut BTreeSet<String>,
        fonts: &mut BTreeSet<String>,
        radii: &mut BTreeSet<String>,
        shadows: &mut BTreeSet<String>,
        lines: &mut Vec<String>,
    ) {
        let Some(obj) = node.as_object() else { return };
        if let Some(css) = obj.get("css").and_then(Value::as_object) {
            for k in ["color", "background", "background-color", "border-color"] {
                if let Some(v) = css.get(k).and_then(Value::as_str) {
                    let t = v.trim();
                    if !t.is_empty() && !t.starts_with("url(") && t.len() <= 64 {
                        colors.insert(t.to_string());
                    }
                }
            }
            if let (Some(ff), Some(fs)) = (
                css.get("font-family").and_then(Value::as_str),
                css.get("font-size").and_then(Value::as_str),
            ) {
                let fw = css.get("font-weight").and_then(Value::as_str).unwrap_or("400");
                let lh = css.get("line-height").and_then(Value::as_str).unwrap_or("");
                let desc = if lh.is_empty() {
                    format!("{ff} {fs} w{fw}")
                } else {
                    format!("{ff} {fs}/{lh} w{fw}")
                };
                fonts.insert(desc);
            }
            if let Some(br) = css.get("border-radius").and_then(Value::as_str) {
                if !br.trim().is_empty() && br.trim() != "0px" {
                    radii.insert(br.trim().to_string());
                }
            }
            if let Some(sh) = css.get("box-shadow").and_then(Value::as_str) {
                if !sh.trim().is_empty() && sh.trim() != "none" {
                    shadows.insert(sh.trim().to_string());
                }
            }
        }

        if lines.len() < MAX_TREE_LINES {
            let ntype = obj.get("type").and_then(Value::as_str).unwrap_or("NODE");
            let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
            let cls = obj.get("className").and_then(Value::as_str).unwrap_or("");
            let mut tags: Vec<String> = Vec::new();
            if let Some(lay) = obj.get("layout").and_then(Value::as_object) {
                let w = lay.get("width").and_then(Value::as_f64);
                let h = lay.get("height").and_then(Value::as_f64);
                if let (Some(wv), Some(hv)) = (w, h) {
                    tags.push(format!("{}x{}", wv.round() as i64, hv.round() as i64));
                }
                if let Some(lm) = lay.get("layoutMode").and_then(Value::as_str) {
                    let gap = lay.get("itemSpacing").and_then(Value::as_f64).unwrap_or(0.0);
                    let dir = if lm == "HORIZONTAL" { "row" } else { "col" };
                    tags.push(if gap > 0.0 {
                        format!("{dir} gap={}", gap.round() as i64)
                    } else {
                        dir.to_string()
                    });
                }
                if let Some(sh) = lay.get("sizingH").and_then(Value::as_str) {
                    if sh == "FILL" {
                        tags.push("w:fill".to_string());
                    }
                }
            }
            if let Some(asset) = obj.get("asset").and_then(Value::as_str) {
                tags.push(format!("asset={asset}"));
            }
            if let Some(bg_asset) = obj.get("backgroundAsset").and_then(Value::as_str) {
                tags.push(format!("bg={bg_asset}"));
            }
            if let Some(comp) = obj.get("component").and_then(Value::as_object) {
                if let Some(sn) = comp.get("setName").and_then(Value::as_str) {
                    let vn = comp.get("variantName").and_then(Value::as_str).unwrap_or("");
                    tags.push(format!("comp={sn}[{vn}]"));
                }
            }
            let text_snippet = obj
                .get("text")
                .and_then(Value::as_str)
                .map(|t| {
                    let clean: String = t.replace('\n', " ").chars().take(60).collect();
                    format!(" \"{clean}\"")
                })
                .unwrap_or_default();
            let indent = "  ".repeat(depth.min(12));
            let meta_str = if tags.is_empty() {
                String::new()
            } else {
                format!(" ({})", tags.join(", "))
            };
            lines.push(format!("{indent}- {ntype} `.{cls}` [{name}]{meta_str}{text_snippet}"));
        }

        if let Some(children) = obj.get("children").and_then(Value::as_array) {
            for ch in children {
                walk_summary(ch, depth + 1, colors, fonts, radii, shadows, lines);
            }
        }
    }

    walk_summary(ir, 0, &mut colors, &mut fonts, &mut radii, &mut shadows, &mut tree_lines);
    let mut out = vec![format!("# Design Summary: {screen_name}"), String::new()];
    if !colors.is_empty() {
        out.push(format!(
            "- **Colors ({}):** {}",
            colors.len(),
            colors.iter().take(24).cloned().collect::<Vec<_>>().join(" · ")
        ));
    }
    if !fonts.is_empty() {
        out.push(format!(
            "- **Typography ({}):** {}",
            fonts.len(),
            fonts.iter().take(16).cloned().collect::<Vec<_>>().join(" · ")
        ));
    }
    if !radii.is_empty() {
        out.push(format!(
            "- **Radii:** {}",
            radii.iter().take(12).cloned().collect::<Vec<_>>().join(" · ")
        ));
    }
    if !shadows.is_empty() {
        out.push(format!(
            "- **Shadows:** {}",
            shadows.iter().take(6).cloned().collect::<Vec<_>>().join(" | ")
        ));
    }
    out.push(String::new());
    out.push("## Layout & Component Tree".to_string());
    out.extend(tree_lines);
    if out.len() >= MAX_TREE_LINES {
        out.push("_(Tree truncated — inspect `raw.html` / `raw.css` / `design-ir.json` for deep details)_".to_string());
    }
    out.push(String::new());
    out.join("\n")
}

/// Writes `reference.png`, `raw.html`, `raw.css`, `design-ir.json` and `assets/*` for one screen,
/// auto-prefixes assets with `ic_` / `img_`, upserts the screen record (matched by `meta.nodeId`) and saves the task.
pub fn ingest_figma_bundle(tasks_dir: &Path, task: &mut Value, bundle: &Value) -> Result<Value> {
    if !task.get("screens").map(Value::is_array).unwrap_or(false) {
        obj_mut(task).insert("screens".into(), json!([]));
    }
    let id = task_id_of(task);
    let meta = bundle.get("meta");
    let node_id = meta.and_then(|m| m.get("nodeId"));
    let node_name = meta.and_then(|m| m.get("nodeName"));
    let incoming_file_sig = meta
        .and_then(|m| m.get("fileKey").or_else(|| m.get("fileName")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let screens: Vec<Value> = task["screens"].as_array().cloned().unwrap_or_default();
    let existing: Option<Value> = if js::truthy(node_id) {
        screens
            .iter()
            .find(|s| {
                if s.get("meta").and_then(|m| m.get("nodeId")) != node_id {
                    return false;
                }
                let existing_sig = s
                    .get("meta")
                    .and_then(|m| m.get("fileKey").or_else(|| m.get("fileName")))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|st| !st.is_empty());
                match (incoming_file_sig, existing_sig) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                }
            })
            .cloned()
    } else {
        None
    };

    let scr_id = match existing.as_ref().and_then(|e| e.get("id")).filter(|v| js::truthy(Some(v))) {
        Some(v) => js::to_string(v),
        None => format!(
            "scr-{}-{}",
            js::base36(js::now_ms()),
            js::slice_utf16(&util::sanitize_slug(&js::or_str(node_name, ""), "screen"), 24)
        ),
    };

    let s_dir = screen_dir(tasks_dir, &id, &scr_id)?;
    std::fs::create_dir_all(&s_dir)?;
    let assets_dir = s_dir.join("assets");
    let mut s_dir_stale_cleared = false;
    if s_dir.join("design-ir.json").is_file() {
        let _ = std::fs::remove_file(s_dir.join("live-audit-report.json"));
        let _ = std::fs::remove_file(s_dir.join("live-dom-audit.json"));
        s_dir_stale_cleared = true;
    }
    let _ = s_dir_stale_cleared;
    let assets_tmp = s_dir.join(format!("assets.{}.tmp", uuid::Uuid::new_v4().simple()));
    let _ = std::fs::remove_dir_all(&assets_tmp);
    std::fs::create_dir_all(&assets_tmp)?;

    let mut asset_meta: Vec<Value> = Vec::new();
    let mut renames: HashMap<String, String> = HashMap::new();
    // Case-insensitive collision tracking (macOS APFS / Windows NTFS)
    let mut used_names_ci: HashSet<String> = HashSet::new();

    if js::truthy(bundle.get("assets")) {
        if let Some(arr) = bundle["assets"].as_array() {
            for asset in arr {
                let raw_name = js::or_str(asset.get("fileName"), "");
                let safe = util::sanitize_file_name(&raw_name, "asset.bin");
                let kind_s = asset.get("kind").and_then(Value::as_str);
                let mime_s = asset.get("mimeType").and_then(Value::as_str);
                let cat_s = asset.get("category").and_then(Value::as_str);
                let w_f = asset.get("width").and_then(Value::as_f64);
                let h_f = asset.get("height").and_then(Value::as_f64);
                let mut prefixed = ensure_asset_prefix_with_meta(&safe, cat_s, kind_s, mime_s, w_f, h_f);
                // Chong ghi de khi 2 asset khac nhau sanitize ve cung 1 ten (khong phan biet hoa/thuong)
                if used_names_ci.contains(&prefixed.to_ascii_lowercase()) {
                    let (stem, ext) = match prefixed.rsplit_once('.') {
                        Some((s, e)) => (s.to_string(), format!(".{e}")),
                        None => (prefixed.clone(), String::new()),
                    };
                    let mut n = 2;
                    loop {
                        let cand = format!("{stem}-{n}{ext}");
                        if !used_names_ci.contains(&cand.to_ascii_lowercase()) {
                            prefixed = cand;
                            break;
                        }
                        n += 1;
                    }
                }
                used_names_ci.insert(prefixed.to_ascii_lowercase());

                if !raw_name.is_empty() && raw_name != prefixed {
                    renames.entry(raw_name).or_insert_with(|| prefixed.clone());
                }
                if safe != prefixed {
                    renames.entry(safe).or_insert_with(|| prefixed.clone());
                }

                let b64 = match asset.get("base64") {
                    Some(Value::String(s)) => s.clone(),
                    _ => {
                        let _ = std::fs::remove_dir_all(&assets_tmp);
                        bail!("Asset \"{prefixed}\" thiếu dữ liệu base64");
                    }
                };
                let raw_bytes = js::decode_base64(&b64);
                let is_svg_asset = prefixed.to_ascii_lowercase().ends_with(".svg")
                    || matches!(kind_s, Some(k) if k.eq_ignore_ascii_case("svg"))
                    || matches!(mime_s, Some(m) if m.eq_ignore_ascii_case("image/svg+xml"));

                let mut final_bytes = raw_bytes;
                let mut svg_width: Option<f64> = None;
                let mut svg_height: Option<f64> = None;
                let mut did_optimize_svg = false;

                if is_svg_asset {
                    if let Ok(svg_text) = std::str::from_utf8(&final_bytes) {
                        if svg_text.contains("</svg>") {
                            let svg_opts: crate::svg_export::SvgExportOptions = bundle
                                .get("svgExportOptions")
                                .and_then(|v| serde_json::from_value(v.clone()).ok())
                                .unwrap_or_default();
                            let opt = crate::svg_export::optimize_svg(svg_text, &prefixed, &svg_opts);
                            final_bytes = opt.svg.into_bytes();
                            svg_width = opt.width;
                            svg_height = opt.height;
                            did_optimize_svg = true;
                        }
                    }
                }

                std::fs::write(assets_tmp.join(&prefixed), &final_bytes)?;
                let mut m = Map::new();
                m.insert("fileName".into(), json!(prefixed));
                for k in ["mimeType", "kind", "category", "sizeBytes", "width", "height"] {
                    if let Some(v) = asset.get(k) {
                        m.insert(k.into(), v.clone());
                    }
                }
                if did_optimize_svg {
                    m.insert("sizeBytes".into(), json!(final_bytes.len()));
                    if let Some(w) = svg_width {
                        m.insert("width".into(), json!(w));
                    }
                    if let Some(h) = svg_height {
                        m.insert("height".into(), json!(h));
                    }
                }
                asset_meta.push(Value::Object(m));
            }
        }
    }

    // Atomic swap of assets directory only after all assets validated and written cleanly
    let _ = std::fs::remove_dir_all(&assets_dir);
    std::fs::rename(&assets_tmp, &assets_dir)?;

    let has_png = js::truthy(bundle.get("referencePngBase64"));
    if has_png {
        let bytes = js::decode_base64(&js::to_string(&bundle["referencePngBase64"]));
        std::fs::write(s_dir.join("reference.png"), bytes)?;
    } else {
        // Xoa anh cu keo UI hien anh stale khi extract lai khong co reference png
        let _ = std::fs::remove_file(s_dir.join("reference.png"));
    }

    let mut raw_html = js::or_str(bundle.get("rawHtml"), "");
    let mut raw_css = js::or_str(bundle.get("rawCss"), "");
    let mut sorted_renames: Vec<(&String, &String)> = renames.iter().collect();
    sorted_renames.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(b.0)));
    for (old_n, new_n) in sorted_renames {
        for delim in ['"', '\'', ')'] {
            let from = format!("assets/{old_n}{delim}");
            let to = format!("assets/{new_n}{delim}");
            if raw_html.contains(&from) {
                raw_html = raw_html.replace(&from, &to);
            }
            if raw_css.contains(&from) {
                raw_css = raw_css.replace(&from, &to);
            }
        }
    }
    std::fs::write(s_dir.join("raw.html"), raw_html.as_bytes())?;
    std::fs::write(s_dir.join("raw.css"), raw_css.as_bytes())?;

    let mut ir = if js::truthy(bundle.get("ir")) { bundle["ir"].clone() } else { json!({}) };
    rewrite_ir_assets(&mut ir, &renames);
    std::fs::write(s_dir.join("design-ir.json"), serde_json::to_string_pretty(&ir)?)?;
    let summary_md = build_design_summary_md(&ir, &js::or_str(node_name, "Screen"));
    std::fs::write(s_dir.join("design-summary.md"), summary_md.as_bytes())?;

    let comp_variants: Vec<Value> = bundle
        .get("componentVariants")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let variants_path = s_dir.join("component-variants.json");
    let has_component_variants = !comp_variants.is_empty();
    let component_variant_set_count = comp_variants.len();
    let component_variant_count: usize = comp_variants
        .iter()
        .filter_map(|s| s.get("variants").and_then(Value::as_array).map(Vec::len))
        .sum();
    if has_component_variants {
        std::fs::write(&variants_path, serde_json::to_string_pretty(&comp_variants)?)?;
    } else {
        let _ = std::fs::remove_file(&variants_path);
    }

    let name = if js::truthy(node_name) {
        node_name.cloned().unwrap_or(Value::Null)
    } else {
        json!(format!("Screen {}", screens.len() + 1))
    };
    let field = |k: &str| -> Value {
        match existing.as_ref().and_then(|e| e.get(k)) {
            Some(v) if js::truthy(Some(v)) => v.clone(),
            _ => json!(""),
        }
    };
    let meta_state_of = meta
        .and_then(|m| m.get("stateOfScreenId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != scr_id.as_str())
        .map(String::from)
        .or_else(|| {
            let var_node_id = meta.and_then(|m| m.get("variantOfNodeId"))?;
            if !js::truthy(Some(var_node_id)) {
                return None;
            }
            screens
                .iter()
                .find(|s| s.get("meta").and_then(|m| m.get("nodeId")) == Some(var_node_id))
                .and_then(|s| s.get("id").and_then(Value::as_str))
                .filter(|id| *id != scr_id.as_str())
                .map(String::from)
        });
    let state_of_screen_id = meta_state_of.map(|s| json!(s)).unwrap_or_else(|| field("stateOfScreenId"));
    let meta_state_label = meta
        .and_then(|m| m.get("stateLabel"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| json!(s))
        .unwrap_or_else(|| field("stateLabel"));
    let included = match &existing {
        Some(e) => e.get("included") != Some(&Value::Bool(false)),
        None => true,
    };
    let meta_section_name = meta
        .and_then(|m| m.get("sectionName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let preserved_screen_name = {
        let cur = field("screenName");
        if js::truthy(Some(&cur)) {
            cur
        } else if let Some(sn) = meta_section_name {
            json!(sn)
        } else {
            json!("")
        }
    };
    let preserved_parent = {
        let p = field("parentScreenId");
        if js::truthy(Some(&p)) {
            p
        } else {
            state_of_screen_id.clone()
        }
    };
    let mut screen_obj = Map::new();
    screen_obj.insert("id".into(), json!(scr_id));
    screen_obj.insert("name".into(), name);
    screen_obj.insert("screenName".into(), preserved_screen_name);
    screen_obj.insert("routeHint".into(), field("routeHint"));
    screen_obj.insert("notes".into(), field("notes"));
    screen_obj.insert("stateOfScreenId".into(), state_of_screen_id);
    screen_obj.insert("parentScreenId".into(), preserved_parent);
    screen_obj.insert("stateLabel".into(), meta_state_label);
    screen_obj.insert("included".into(), json!(included));
    // Preserve any user-organized frame classification fields across re-extraction
    for extra_key in [
        "frameRole",
        "componentName",
        "displayCondition",
        "sharedInScreenIds",
        "captureSelector",
        "progressStatus",
    ] {
        if let Some(v) = existing.as_ref().and_then(|e| e.get(extra_key)) {
            if !v.is_null() {
                screen_obj.insert(extra_key.into(), v.clone());
            }
        }
    }
    if let Some(prev_exports) = existing
        .as_ref()
        .and_then(|e| e.get("exportedAssets"))
        .and_then(Value::as_array)
    {
        let current_names: HashSet<String> = asset_meta
            .iter()
            .filter_map(|a| a.get("fileName").and_then(Value::as_str).map(str::to_string))
            .collect();
        let kept: Vec<Value> = prev_exports
            .iter()
            .filter(|rec| {
                rec.get("sourceFileName")
                    .and_then(Value::as_str)
                    .is_some_and(|sf| current_names.contains(sf))
            })
            .cloned()
            .collect();
        if !kept.is_empty() {
            screen_obj.insert("exportedAssets".into(), Value::Array(kept));
        }
    }
    screen_obj.insert(
        "meta".into(),
        if js::truthy(meta) { meta.cloned().unwrap_or(Value::Null) } else { json!({}) },
    );
    screen_obj.insert("hasReferencePng".into(), json!(has_png));
    screen_obj.insert("hasComponentVariants".into(), json!(has_component_variants));
    screen_obj.insert("componentVariantSetCount".into(), json!(component_variant_set_count));
    screen_obj.insert("componentVariantCount".into(), json!(component_variant_count));
    screen_obj.insert("rawHtmlLength".into(), json!(js::utf16_len(&raw_html)));
    screen_obj.insert("rawCssLength".into(), json!(js::utf16_len(&raw_css)));
    screen_obj.insert("assets".into(), json!(asset_meta));
    screen_obj.insert("updatedAt".into(), json!(util::now_iso()));
    let screen = Value::Object(screen_obj);

    if let Some(Value::Array(arr)) = obj_mut(task).get_mut("screens") {
        match existing
            .as_ref()
            .and_then(|_| arr.iter().position(|s| s.get("id").map(js::to_string).as_deref() == Some(scr_id.as_str())))
        {
            Some(idx) => arr[idx] = screen.clone(),
            None => arr.push(screen.clone()),
        }
    }

    let title = task.get("title");
    let title_s = title.and_then(Value::as_str);
    let title_auto = task.get("titleAuto").and_then(Value::as_bool).unwrap_or(false);
    if !js::truthy(title) || title_auto || title_s == Some("New Feature") || title_s == Some("Figma Design") {
        let file_name = meta.and_then(|m| m.get("fileName"));
        let new_title = if js::truthy(file_name) {
            file_name.cloned()
        } else if js::truthy(node_name) {
            node_name.cloned()
        } else {
            title.cloned()
        };
        match new_title {
            Some(v) => {
                obj_mut(task).insert("title".into(), v);
                obj_mut(task).shift_remove("titleAuto");
            }
            None => {
                obj_mut(task).shift_remove("title");
            }
        }
    }

    write_task(tasks_dir, task)?;
    Ok(screen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn prefixes_svg_and_raster_names() {
        assert_eq!(ensure_asset_prefix("search-ab12.svg", Some("svg"), None), "ic_search-ab12.svg");
        assert_eq!(ensure_asset_prefix("icon-search-ab12.svg", Some("svg"), None), "ic_search-ab12.svg");
        assert_eq!(ensure_asset_prefix("ic_close.svg", Some("svg"), None), "ic_close.svg");
        assert_eq!(ensure_asset_prefix("banner.png", Some("png@2x"), None), "img_banner.png");
        assert_eq!(ensure_asset_prefix("image-avatar.png", Some("raster-original"), None), "img_avatar.png");
        assert_eq!(ensure_asset_prefix("img_hero.webp", None, None), "img_hero.webp");
    }

    #[test]
    fn ingests_synthetic_bundle_and_upserts_by_node_id() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("New Feature")).unwrap();
        let id = task_id_of(&task);
        let bundle = json!({
            "meta": {"nodeId": "12:34", "nodeName": "Danh sách nhân viên", "fileName": "OA Design",
                     "pageName": "Page 1", "width": 1440, "height": 900, "extractedAt": "2024-01-01T00:00:00.000Z"},
            "referencePngBase64": b64(b"\x89PNG fake"),
            "rawHtml": "<div class=\"root\"><img src=\"assets/icon-search-ab12.svg\" />Xin chào</div>",
            "rawCss": ".root { display: flex; }",
            "ir": {"type": "FRAME", "asset": "icon-search-ab12.svg", "children": [], "layout": {"gap": 8.5}},
            "assets": [
                {"fileName": "icon-search-ab12.svg", "mimeType": "image/svg+xml", "kind": "svg",
                 "sizeBytes": 5, "width": 24, "height": 24, "base64": b64(b"<svg/>")},
                {"fileName": "../evil name.png", "mimeType": "image/png", "kind": "png@2x", "base64": b64(b"png")}
            ]
        });
        let screen = ingest_figma_bundle(dir, &mut task, &bundle).unwrap();
        let scr_id = screen["id"].as_str().unwrap().to_string();
        assert!(scr_id.starts_with("scr-"));
        assert!(scr_id.ends_with("-danh-sach-nhan-vien"));
        let s_dir = dir.join(&id).join("screens").join(&scr_id);
        assert_eq!(std::fs::read(s_dir.join("reference.png")).unwrap(), b"\x89PNG fake");
        assert_eq!(std::fs::read_to_string(s_dir.join("raw.css")).unwrap(), ".root { display: flex; }");
        let html = std::fs::read_to_string(s_dir.join("raw.html")).unwrap();
        assert!(html.contains("assets/ic_search-ab12.svg"));
        let ir: Value = serde_json::from_str(&std::fs::read_to_string(s_dir.join("design-ir.json")).unwrap()).unwrap();
        assert_eq!(ir["layout"]["gap"], 8.5);
        assert_eq!(ir["asset"], "ic_search-ab12.svg");
        assert!(s_dir.join("assets/ic_search-ab12.svg").exists());
        assert!(s_dir.join("assets/img_evil_name.png").exists());
        assert_eq!(
            screen["assets"][0],
            json!({"fileName": "ic_search-ab12.svg", "mimeType": "image/svg+xml", "kind": "svg", "sizeBytes": 5, "width": 24, "height": 24})
        );
        assert!(screen["assets"][1].get("width").is_none());
        assert_eq!(screen["hasReferencePng"], true);
        assert_eq!(screen["included"], true);
        assert_eq!(task["title"], "OA Design");

        // Edit then re-ingest same nodeId: same screen id, routeHint/notes/included kept.
        task["screens"][0]["routeHint"] = json!("/employees");
        task["screens"][0]["included"] = json!(false);
        let mut b2 = bundle.clone();
        b2["assets"] = json!([]);
        b2["referencePngBase64"] = Value::Null;
        let s2 = ingest_figma_bundle(dir, &mut task, &b2).unwrap();
        assert_eq!(s2["id"], scr_id);
        assert_eq!(s2["routeHint"], "/employees");
        assert_eq!(s2["included"], false);
        assert_eq!(s2["hasReferencePng"], false);
        assert_eq!(task["screens"].as_array().unwrap().len(), 1);
        assert!(!s_dir.join("assets/ic_search-ab12.svg").exists());
        let saved = crate::tasks::read_task(dir, &id).unwrap().unwrap();
        assert_eq!(saved["screens"][0]["routeHint"], "/employees");
    }

    #[test]
    fn optimizes_real_figma_svg_assets_on_ingest() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Icons")).unwrap();
        let id = task_id_of(&task);
        let raw_svg = r##"<svg width="24" height="24" xmlns="http://www.w3.org/2000/svg"><g id="Unused_G" clip-path="url(#clip0)"><path d="M0 0h24v24H0z" fill="url(#paint0)"/></g><defs><linearGradient id="paint0"><stop stop-color="#EE0033"/></linearGradient><clipPath id="clip0"><rect width="24" height="24"/></clipPath></defs></svg>"##;
        let bundle = json!({
            "meta": {"nodeId": "99:1", "nodeName": "Icon Test"},
            "assets": [{
                "fileName": "star.svg",
                "mimeType": "image/svg+xml",
                "kind": "svg",
                "width": 20,
                "height": 20,
                "base64": b64(raw_svg.as_bytes())
            }]
        });
        let screen = ingest_figma_bundle(dir, &mut task, &bundle).unwrap();
        let scr_id = screen["id"].as_str().unwrap();
        let written = std::fs::read_to_string(
            dir.join(&id).join("screens").join(scr_id).join("assets/ic_star.svg"),
        )
        .unwrap();
        assert!(written.contains(r#"viewBox="0 0 24 24""#));
        assert!(!written.contains("Unused_G"));
        assert!(!written.contains(r#"id="clip0""#));
        assert!(!written.contains(r#"id="paint0""#));
        // svg_export canonicalizes referenced IDs to content-derived `s<8hex>_0`, `s<8hex>_1`
        assert!(written.contains(r#"_0""#) && written.contains(r#"_1""#));
        assert!(written.contains("url(#s"));
        assert_eq!(screen["assets"][0]["width"], json!(24.0));
        assert_eq!(screen["assets"][0]["height"], json!(24.0));
    }

    #[test]
    fn persists_component_variants_and_builds_prompt_summary() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Posts")).unwrap();
        let id = task_id_of(&task);
        let bundle = json!({
            "meta": {"nodeId": "200:1", "nodeName": "Quan ly bai viet"},
            "componentVariants": [
                {
                    "setId": "10:1",
                    "setName": "Status Tag",
                    "source": "component_set",
                    "totalVariantsInFigma": 4,
                    "variants": [
                        {
                            "variantId": "10:2",
                            "variantName": "Type=Draft",
                            "suggestedEnumKey": "DRAFT",
                            "observedTexts": ["Nháp"],
                            "usedOnScreen": true,
                            "container": { "height": 24, "background": "#E6F4FF", "borderRadius": "9999px" },
                            "dot": { "width": 6, "height": 6, "background": "#1677FF" },
                            "text": { "color": "#1677FF", "fontSize": "12px" }
                        },
                        {
                            "variantId": "10:3",
                            "variantName": "Type=Approved",
                            "suggestedEnumKey": "APPROVED",
                            "observedTexts": ["Đã duyệt"],
                            "usedOnScreen": true,
                            "container": { "height": 24, "background": "#E6F9EE", "borderRadius": "9999px" },
                            "dot": { "width": 6, "height": 6, "background": "#00A854" },
                            "text": { "color": "#00A854", "fontSize": "12px" }
                        }
                    ]
                }
            ]
        });
        let screen = ingest_figma_bundle(dir, &mut task, &bundle).unwrap();
        let scr_id = screen["id"].as_str().unwrap();
        assert_eq!(screen["hasComponentVariants"], true);
        assert_eq!(screen["componentVariantSetCount"], 1);
        assert_eq!(screen["componentVariantCount"], 2);
        let v_path = dir.join(&id).join("screens").join(scr_id).join("component-variants.json");
        assert!(v_path.exists());

        let prompt = crate::prompts::build_agent_prompt(dir, &task, "", None).unwrap();
        assert!(prompt.contains("component-variants.json"));
        assert!(prompt.contains("Status Tag"));
        assert!(prompt.contains("DRAFT(\"Nháp\")"));
        assert!(prompt.contains("APPROVED(\"Đã duyệt\")"));
        assert!(prompt.contains("Component Variants, Badges & Enums:"));
    }
}
