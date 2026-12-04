//! Safe, deterministic SVG Export post-processor (inspired by the Figma "SVG Export" plugin).
//!
//! Design goals:
//! - Prefix every internal `id="..."` and every reference (`url(#...)`, `href="#..."`, `xlink:href="#..."`)
//!   with a unique content-derived prefix so gradients/clips/masks/filters NEVER collide when multiple SVGs
//!   appear on the same page, while identical icons with different layer names still deduplicate cleanly.
//! - Guarantee a valid root `viewBox="0 0 W H"` and parse accurate rendered `(width, height)` preferring
//!   explicit positive `width`/`height` attributes before falling back to `viewBox`.
//! - Remove safe Figma bloat (unreferenced layer IDs, empty `<g></g>` / `<defs></defs>`, unused `xmlns:xlink`)
//!   WITHOUT touching `clipPath`, `mask`, `filter`, `fill-opacity="1"` (inherited!), `fill-rule`, `stroke-*`,
//!   `<style>` `#id` selectors, or `aria-labelledby` targets.
//! - Optional `currentColor` mode for strictly monochrome icons — skips `<defs>`, `<mask>`, `<clipPath>`,
//!   `<filter>`, and `<pattern>` subtrees so masks/clips are NEVER corrupted, checks inline `style` &
//!   implicit black fills, and supports pure-white monochrome icons when requested.

use std::collections::{HashMap, HashSet};

use once_cell::sync::Lazy;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgExportOptions {
    /// `"clean"` (default) | `"currentColor"` | `"raw"`
    #[serde(default = "default_preset")]
    pub preset: String,
    #[serde(default = "default_true")]
    pub prefix_ids: bool,
    #[serde(default = "default_true")]
    pub remove_unused_ids: bool,
    #[serde(default = "default_true")]
    pub ensure_viewbox: bool,
    #[serde(default = "default_true")]
    pub clean_redundant: bool,
    #[serde(default)]
    pub current_color: bool,
}

fn default_preset() -> String {
    "clean".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for SvgExportOptions {
    fn default() -> Self {
        Self {
            preset: "clean".to_string(),
            prefix_ids: true,
            remove_unused_ids: true,
            ensure_viewbox: true,
            clean_redundant: true,
            current_color: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgOptimizeResult {
    pub svg: String,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub view_box: Option<String>,
    pub prefixed_id_count: usize,
    pub current_color_applied: bool,
}

static RE_SVG_OPEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<svg\b[^>]*>").unwrap());
static RE_VIEWBOX: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bviewBox\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_WIDTH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bwidth\s*=\s*["']\s*([0-9]+(?:\.[0-9]+)?)(?:px)?\s*["']"#).unwrap());
static RE_HEIGHT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bheight\s*=\s*["']\s*([0-9]+(?:\.[0-9]+)?)(?:px)?\s*["']"#).unwrap());
static RE_ID_ATTR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\s+\bid\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_ALREADY_PREFIXED: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s[0-9a-f]{8}_").unwrap());
static RE_URL_REF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"url\(\s*['"]?#([^)'"]+)['"]?\s*\)"#).unwrap());
static RE_HREF_REF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\b((?:xlink:)?href\s*=\s*["'])#([^"']+)(["'])"#).unwrap());
static RE_ARIA_REF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\b(?:aria-labelledby|aria-describedby)\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_STYLE_BLOCK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<style\b[^>]*>([\s\S]*?)</style>").unwrap());
static RE_CSS_ID_SEL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"#([A-Za-z_][A-Za-z0-9_-]*)").unwrap());
static RE_XML_DECL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)^\s*<\?xml[^?]*\?>\s*").unwrap());
static RE_COMMENTS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)<!--[\s\S]*?-->").unwrap());
static RE_EMPTY_DEFS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<defs\b[^>]*>\s*</defs>").unwrap());
static RE_EMPTY_G: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<g\b[^>]*>\s*</g>").unwrap());
static RE_XMLNS_XLINK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\s+xmlns:xlink\s*=\s*["'][^"']+["']"#).unwrap());
static RE_COLOR_ATTR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\b(fill|stroke)\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_STYLE_ATTR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\bstyle\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_CSS_PAINT_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(?:fill|stroke|stop-color|flood-color)\s*:\s*([^;]+)").unwrap());
static RE_NON_RENDER_BLOCKS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)<(defs|mask|clipPath|filter|pattern|style)\b[^>]*>[\s\S]*?</(?:defs|mask|clipPath|filter|pattern|style)>").unwrap()
});
static RE_GEOM_TAG: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)<(path|rect|circle|ellipse|polygon|polyline)\b([^>]*)/?>").unwrap()
});
static RE_ROOT_FILL_NONE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bfill\s*=\s*["']\s*none\s*["']"#).unwrap());

/// Parses `(width, height, viewBox)` from an SVG root tag.
/// Prefers explicit positive `width`/`height` attributes (so `<svg width="24" height="24" viewBox="0 0 256 256">`
/// reports `24×24`, not `256×256`), falling back to `viewBox` width/height when explicit attributes are absent.
pub fn parse_svg_dimensions(svg: &str) -> (Option<f64>, Option<f64>, Option<String>) {
    let Some(m) = RE_SVG_OPEN.find(svg) else {
        return (None, None, None);
    };
    let tag = m.as_str();
    let view_box = RE_VIEWBOX
        .captures(tag)
        .and_then(|c| c.get(1))
        .map(|v| v.as_str().trim().to_string());
    let attr_w = RE_WIDTH
        .captures(tag)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .filter(|&v| v > 0.0)
        .map(round2);
    let attr_h = RE_HEIGHT
        .captures(tag)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .filter(|&v| v > 0.0)
        .map(round2);

    if let (Some(w), Some(h)) = (attr_w, attr_h) {
        return (Some(w), Some(h), view_box);
    }

    if let Some(ref vb) = view_box {
        let nums: Vec<f64> = vb
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
            return (
                Some(attr_w.unwrap_or_else(|| round2(nums[2]))),
                Some(attr_h.unwrap_or_else(|| round2(nums[3]))),
                view_box,
            );
        }
    }

    (attr_w, attr_h, view_box)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn format_num(v: f64) -> String {
    let r = round2(v);
    if (r - r.round()).abs() < 1e-6 {
        format!("{}", r.round() as i64)
    } else {
        let s = format!("{r:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn short_content_hash(svg: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(svg.as_bytes());
    let digest = hex::encode(hasher.finalize());
    digest[..8].to_string()
}

fn normalize_color(raw: &str) -> String {
    let c = raw.trim().to_ascii_lowercase();
    match c.as_str() {
        "#000" | "black" | "rgb(0,0,0)" | "rgb(0, 0, 0)" => "#000000".to_string(),
        "#fff" | "white" | "rgb(255,255,255)" | "rgb(255, 255, 255)" => "#ffffff".to_string(),
        _ => {
            // Expand 3-digit hex `#abc` -> `#aabbcc` so `#333` and `#333333` unify
            if c.len() == 4 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) {
                let mut out = String::with_capacity(7);
                out.push('#');
                for ch in c[1..].chars() {
                    out.push(ch);
                    out.push(ch);
                }
                out
            } else {
                c
            }
        }
    }
}

fn is_non_paint_value(val: &str) -> bool {
    let c = val.trim().to_ascii_lowercase();
    c.is_empty() || c == "none" || c == "transparent" || c == "inherit" || c == "currentcolor"
}

/// Apply `currentColor` replacement ONLY outside `<defs>`, `<mask>`, `<clipPath>`, `<filter>`, `<pattern>`, `<style>`.
fn apply_current_color_safely(svg: &str) -> (String, bool) {
    // Collect spans of non-renderable definition/mask/clip/filter/pattern/style blocks to skip.
    let mut skip_spans: Vec<(usize, usize)> = RE_NON_RENDER_BLOCKS
        .find_iter(svg)
        .map(|m| (m.start(), m.end()))
        .collect();
    skip_spans.sort_by_key(|s| s.0);

    // Build slice segments of renderable markup outside skip_spans.
    let mut render_segments: Vec<(usize, usize)> = Vec::new();
    let mut cursor = 0usize;
    for &(s, e) in &skip_spans {
        if s > cursor {
            render_segments.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if cursor < svg.len() {
        render_segments.push((cursor, svg.len()));
    }

    let render_only: String = render_segments
        .iter()
        .map(|&(s, e)| &svg[s..e])
        .collect::<Vec<_>>()
        .join("");

    // Bail out if `<style>` defines fill/stroke colors (too risky to rewrite partially).
    for cap in RE_STYLE_BLOCK.captures_iter(svg) {
        if let Some(body) = cap.get(1) {
            for pcap in RE_CSS_PAINT_PROP.captures_iter(body.as_str()) {
                let val = pcap.get(1).map(|m| m.as_str()).unwrap_or("");
                if !is_non_paint_value(val) {
                    return (svg.to_string(), false);
                }
            }
        }
    }

    let mut colors: HashSet<String> = HashSet::new();
    let mut has_paint_server_or_inline_style = false;

    for cap in RE_COLOR_ATTR.captures_iter(&render_only) {
        let val = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
        if is_non_paint_value(val) {
            continue;
        }
        if val.to_ascii_lowercase().starts_with("url(") {
            has_paint_server_or_inline_style = true;
            break;
        }
        colors.insert(normalize_color(val));
    }
    if has_paint_server_or_inline_style {
        return (svg.to_string(), false);
    }

    // Check inline `style="..."` for fill/stroke/url paint values.
    for cap in RE_STYLE_ATTR.captures_iter(&render_only) {
        if let Some(st) = cap.get(1) {
            for pcap in RE_CSS_PAINT_PROP.captures_iter(st.as_str()) {
                let val = pcap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                if !is_non_paint_value(val) {
                    return (svg.to_string(), false);
                }
            }
        }
    }

    // Detect implicit black (`#000000`) on geometry elements lacking `fill=` when root `<svg>` does not set `fill="none"`.
    let root_fill_none = RE_SVG_OPEN
        .find(svg)
        .map(|m| RE_ROOT_FILL_NONE.is_match(m.as_str()))
        .unwrap_or(false);
    if !root_fill_none {
        for cap in RE_GEOM_TAG.captures_iter(&render_only) {
            let attrs = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            let has_fill = attrs.to_ascii_lowercase().contains("fill=");
            if !has_fill {
                colors.insert("#000000".to_string());
            }
        }
    }

    // Strictly monochrome: exactly 1 concrete paint color across all renderable shapes (allows white monochrome too).
    if colors.len() != 1 {
        return (svg.to_string(), false);
    }
    let target = colors.into_iter().next().unwrap();

    // Rewrite ONLY inside renderable segments, preserving `<defs>`/`<mask>`/`<clipPath>`/`<filter>` verbatim.
    let mut out = String::with_capacity(svg.len() + 32);
    let mut pos = 0usize;
    let mut replaced_any = false;
    for &(s, e) in &render_segments {
        if s > pos {
            out.push_str(&svg[pos..s]);
        }
        let seg = &svg[s..e];
        let rewritten = RE_COLOR_ATTR.replace_all(seg, |caps: &Captures| {
            let attr = caps.get(1).map(|m| m.as_str()).unwrap_or("fill");
            let val = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if !is_non_paint_value(val) && normalize_color(val) == target {
                replaced_any = true;
                format!("{attr}=\"currentColor\"")
            } else {
                caps.get(0).unwrap().as_str().to_string()
            }
        });
        out.push_str(&rewritten);
        pos = e;
    }
    if pos < svg.len() {
        out.push_str(&svg[pos..]);
    }
    (out, replaced_any)
}

/// Optimizes and sanitizes a Figma-exported SVG string safely.
pub fn optimize_svg(raw_svg: &str, _seed_name: &str, opts: &SvgExportOptions) -> SvgOptimizeResult {
    let trimmed = raw_svg.trim();
    if !RE_SVG_OPEN.is_match(trimmed) {
        return SvgOptimizeResult {
            svg: raw_svg.to_string(),
            width: None,
            height: None,
            view_box: None,
            prefixed_id_count: 0,
            current_color_applied: false,
        };
    }

    if opts.preset.eq_ignore_ascii_case("raw") {
        let (width, height, view_box) = parse_svg_dimensions(trimmed);
        return SvgOptimizeResult {
            svg: format!("{trimmed}\n"),
            width,
            height,
            view_box,
            prefixed_id_count: 0,
            current_color_applied: false,
        };
    }

    let mut svg = RE_XML_DECL.replace(trimmed, "").into_owned();
    if opts.clean_redundant {
        svg = RE_COMMENTS.replace_all(&svg, "").into_owned();
    }

    // Ensure root <svg> has viewBox="0 0 W H" when width & height exist.
    if opts.ensure_viewbox {
        if let Some(m) = RE_SVG_OPEN.find(&svg) {
            let tag = m.as_str().to_string();
            if !RE_VIEWBOX.is_match(&tag) {
                let w = RE_WIDTH
                    .captures(&tag)
                    .and_then(|c| c.get(1))
                    .and_then(|v| v.as_str().parse::<f64>().ok());
                let h = RE_HEIGHT
                    .captures(&tag)
                    .and_then(|c| c.get(1))
                    .and_then(|v| v.as_str().parse::<f64>().ok());
                if let (Some(wv), Some(hv)) = (w, h) {
                    if wv > 0.0 && hv > 0.0 {
                        let vb_attr = format!(" viewBox=\"0 0 {} {}\"", format_num(wv), format_num(hv));
                        let new_tag = if tag.ends_with("/>") {
                            format!("{}{}/>", &tag[..tag.len() - 2], vb_attr)
                        } else {
                            format!("{}{}>", &tag[..tag.len() - 1], vb_attr)
                        };
                        svg.replace_range(m.range(), &new_tag);
                    }
                }
            }
        }
    }

    // Collect all referenced IDs (`url(#...)`, `href="#..."`, `xlink:href="#..."`, `<style>` `#id`, `aria-*`).
    let mut referenced_ids: HashSet<String> = HashSet::new();
    let mut protected_no_rename: HashSet<String> = HashSet::new();
    for cap in RE_URL_REF.captures_iter(&svg) {
        if let Some(id) = cap.get(1) {
            referenced_ids.insert(id.as_str().trim().to_string());
        }
    }
    for cap in RE_HREF_REF.captures_iter(&svg) {
        if let Some(id) = cap.get(2) {
            referenced_ids.insert(id.as_str().trim().to_string());
        }
    }
    for cap in RE_ARIA_REF.captures_iter(&svg) {
        if let Some(list) = cap.get(1) {
            for tok in list.as_str().split_whitespace() {
                if !tok.is_empty() {
                    referenced_ids.insert(tok.to_string());
                    protected_no_rename.insert(tok.to_string());
                }
            }
        }
    }
    for cap in RE_STYLE_BLOCK.captures_iter(&svg) {
        if let Some(body) = cap.get(1) {
            for icap in RE_CSS_ID_SEL.captures_iter(body.as_str()) {
                if let Some(id) = icap.get(1) {
                    referenced_ids.insert(id.as_str().to_string());
                    protected_no_rename.insert(id.as_str().to_string());
                }
            }
        }
    }

    // Content-only hash prefix so identical SVGs with different layer names produce identical bytes.
    let prefix = format!("s{}_", short_content_hash(&svg));
    let mut id_map: HashMap<String, String> = HashMap::new();
    if opts.prefix_ids {
        for id in &referenced_ids {
            if protected_no_rename.contains(id) || id.starts_with(&prefix) || RE_ALREADY_PREFIXED.is_match(id) {
                continue;
            }
            id_map.insert(id.clone(), format!("{prefix}{id}"));
        }
    }

    let mut prefixed_id_count = 0usize;
    if opts.prefix_ids || opts.remove_unused_ids {
        svg = RE_ID_ATTR
            .replace_all(&svg, |caps: &Captures| {
                let id = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                if referenced_ids.contains(id) {
                    if let Some(new_id) = id_map.get(id) {
                        prefixed_id_count += 1;
                        return format!(" id=\"{new_id}\"");
                    }
                    return caps.get(0).unwrap().as_str().to_string();
                }
                if opts.remove_unused_ids {
                    String::new()
                } else if opts.prefix_ids && !id.starts_with(&prefix) && !RE_ALREADY_PREFIXED.is_match(id) {
                    prefixed_id_count += 1;
                    format!(" id=\"{prefix}{id}\"")
                } else {
                    caps.get(0).unwrap().as_str().to_string()
                }
            })
            .into_owned();

        if !id_map.is_empty() {
            svg = RE_URL_REF
                .replace_all(&svg, |caps: &Captures| {
                    let id = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                    if let Some(new_id) = id_map.get(id) {
                        format!("url(#{new_id})")
                    } else {
                        caps.get(0).unwrap().as_str().to_string()
                    }
                })
                .into_owned();

            svg = RE_HREF_REF
                .replace_all(&svg, |caps: &Captures| {
                    let pre = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    let id = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                    let suf = caps.get(3).map(|m| m.as_str()).unwrap_or("");
                    if let Some(new_id) = id_map.get(id) {
                        format!("{pre}#{new_id}{suf}")
                    } else {
                        caps.get(0).unwrap().as_str().to_string()
                    }
                })
                .into_owned();
        }
    }

    // Optional currentColor conversion (only for strictly monochrome icons outside `<defs>`/`<mask>`/`<clipPath>`).
    let want_current_color =
        opts.current_color || opts.preset.eq_ignore_ascii_case("currentColor");
    let mut current_color_applied = false;
    if want_current_color {
        let (next_svg, applied) = apply_current_color_safely(&svg);
        svg = next_svg;
        current_color_applied = applied;
    }

    if opts.clean_redundant {
        for _ in 0..3 {
            let next = RE_EMPTY_DEFS.replace_all(&svg, "").into_owned();
            let next = RE_EMPTY_G.replace_all(&next, "").into_owned();
            if next == svg {
                break;
            }
            svg = next;
        }
        if !svg.contains("xlink:href") && !svg.contains("xlink:title") {
            svg = RE_XMLNS_XLINK.replace_all(&svg, "").into_owned();
        }
        svg = svg.replace(" >", ">").replace(" />", "/>");
    }

    let final_svg = format!("{}\n", svg.trim());
    let (width, height, view_box) = parse_svg_dimensions(&final_svg);

    SvgOptimizeResult {
        svg: final_svg,
        width,
        height,
        view_box,
        prefixed_id_count,
        current_color_applied,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_referenced_ids_and_removes_unused_figma_ids() {
        let input = r##"<svg width="24" height="24" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
<g id="Layer_1" clip-path="url(#clip0_12_34)" fill-opacity="0.5">
  <path id="Vector_2" d="M0 0h24v24H0z" fill="url(#paint0_linear_12_34)" fill-opacity="1"/>
</g>
<defs>
  <linearGradient id="paint0_linear_12_34"><stop stop-color="#EE0033"/></linearGradient>
  <clipPath id="clip0_12_34"><rect width="24" height="24"/></clipPath>
</defs>
</svg>"##;

        let res = optimize_svg(input, "ic_star.svg", &SvgExportOptions::default());
        assert_eq!(res.width, Some(24.0));
        assert_eq!(res.height, Some(24.0));
        assert_eq!(res.view_box.as_deref(), Some("0 0 24 24"));
        assert!(res.svg.contains(r#"viewBox="0 0 24 24""#));
        assert!(!res.svg.contains("Layer_1"));
        assert!(!res.svg.contains("Vector_2"));
        assert!(!res.svg.contains("xmlns:xlink"));
        // Preserves inherited fill-opacity="1" override
        assert!(res.svg.contains(r#"fill-opacity="1""#));
        assert_eq!(res.prefixed_id_count, 2);
        assert!(!res.svg.contains(r#"id="clip0_12_34""#));
        assert!(!res.svg.contains(r#"url(#clip0_12_34)"#));
        assert!(res.svg.contains("_clip0_12_34"));
        assert!(res.svg.contains("_paint0_linear_12_34"));
        // Content-hash prefix: identical SVG with different seed_name produces identical output
        let res_other_name = optimize_svg(input, "ic_different.svg", &SvgExportOptions::default());
        assert_eq!(res_other_name.svg, res.svg);
        // Idempotent when re-run
        let res2 = optimize_svg(&res.svg, "ic_star.svg", &SvgExportOptions::default());
        assert_eq!(res2.prefixed_id_count, 0);
        assert_eq!(res2.svg, res.svg);
    }

    #[test]
    fn current_color_respects_masks_white_icons_and_implicit_black() {
        let opts = SvgExportOptions {
            preset: "currentColor".into(),
            current_color: true,
            ..Default::default()
        };

        // 1. Masked monochrome icon: <mask> white fill must stay untouched, icon path becomes currentColor
        let masked = r##"<svg width="24" height="24" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg"><mask id="m0"><rect width="24" height="24" fill="white"/></mask><g mask="url(#m0)"><path d="M2 10h20" fill="#1D1D1D"/></g></svg>"##;
        let res_masked = optimize_svg(masked, "ic_masked.svg", &opts);
        assert!(res_masked.current_color_applied);
        assert!(res_masked.svg.contains(r#"fill="white""#), "mask fill must not be rewritten");
        assert!(res_masked.svg.contains(r#"fill="currentColor""#));

        // 2. White monochrome icon on dark button
        let white_ico = r##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M2 10h16" stroke="#FFFFFF" stroke-width="2"/></svg>"##;
        let res_white = optimize_svg(white_ico, "ic_white.svg", &opts);
        assert!(res_white.current_color_applied);
        assert!(res_white.svg.contains(r#"stroke="currentColor""#));

        // 3. Implicit black + colored path = multi-color -> MUST NOT apply currentColor
        let implicit_multi = r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M0 0h10v10H0z"/><path d="M10 10h10v10H10z" fill="#EE0033"/></svg>"##;
        let res_imp = optimize_svg(implicit_multi, "ic_imp.svg", &opts);
        assert!(!res_imp.current_color_applied);
        assert!(res_imp.svg.contains("#EE0033"));
    }

    #[test]
    fn prefers_explicit_width_height_over_large_viewbox() {
        let scaled = r##"<svg width="24" height="24" viewBox="0 0 256 256" xmlns="http://www.w3.org/2000/svg"><path d="M0 0h256v256H0z"/></svg>"##;
        let (w, h, vb) = parse_svg_dimensions(scaled);
        assert_eq!(w, Some(24.0));
        assert_eq!(h, Some(24.0));
        assert_eq!(vb.as_deref(), Some("0 0 256 256"));
    }

    #[test]
    fn preserves_style_and_aria_referenced_ids() {
        let input = r##"<svg width="24" height="24" aria-labelledby="title-1" xmlns="http://www.w3.org/2000/svg"><title id="title-1">Star</title><style>#star-path { fill: #EE0033; }</style><path id="star-path" d="M0 0h24v24H0z"/></svg>"##;
        let res = optimize_svg(input, "ic_star.svg", &SvgExportOptions::default());
        assert!(res.svg.contains(r#"id="title-1""#));
        assert!(res.svg.contains(r#"id="star-path""#));
    }

    #[test]
    fn raw_preset_preserves_svg_untouched_and_reads_viewbox_dimensions() {
        let raw = r##"<svg viewBox="0 0 32.5 28" xmlns="http://www.w3.org/2000/svg"><g id="KeepMe"><path d="M0 0h10v10H0z"/></g></svg>"##;
        let opts = SvgExportOptions {
            preset: "raw".into(),
            ..Default::default()
        };
        let res = optimize_svg(raw, "raw.svg", &opts);
        assert!(res.svg.contains(r#"id="KeepMe""#));
        assert_eq!(res.width, Some(32.5));
        assert_eq!(res.height, Some(28.0));
    }
}
