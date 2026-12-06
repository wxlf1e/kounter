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
static RE_CANONICAL_PREFIXED: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s[0-9a-f]{8}_\d+$").unwrap());
static RE_ANY_S_PREFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s[0-9a-f]{8}_").unwrap());
static RE_FLOAT_NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"-?\d+\.\d+").unwrap());
static RE_HEX_COLOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"#[0-9A-Fa-f]{3,8}\b").unwrap());
static RE_WS_RUN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static RE_PATH_D_ATTR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bd\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_RENDER_ELEM: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)<(path|rect|circle|ellipse|line|polygon|polyline|text|image)\b([^>]*)/?>").unwrap()
});
static RE_STROKE_ATTR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bstroke\s*=\s*["']([^"']+)["']"#).unwrap());
static RE_FILL_ATTR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bfill\s*=\s*["']([^"']+)["']"#).unwrap());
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

fn is_invisible_paint_value(val: &str) -> bool {
    let c = val.trim().to_ascii_lowercase();
    c.is_empty() || c == "none" || c == "transparent"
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

    // Collect all referenced IDs in deterministic document appearance order.
    let mut referenced_ids: HashSet<String> = HashSet::new();
    let mut referenced_order: Vec<String> = Vec::new();
    let mut protected_no_rename: HashSet<String> = HashSet::new();
    let mut push_ref = |id: String| {
        if !id.is_empty() && referenced_ids.insert(id.clone()) {
            referenced_order.push(id);
        }
    };
    for cap in RE_URL_REF.captures_iter(&svg) {
        if let Some(id) = cap.get(1) {
            push_ref(id.as_str().trim().to_string());
        }
    }
    for cap in RE_HREF_REF.captures_iter(&svg) {
        if let Some(id) = cap.get(2) {
            push_ref(id.as_str().trim().to_string());
        }
    }
    for cap in RE_ARIA_REF.captures_iter(&svg) {
        if let Some(list) = cap.get(1) {
            for tok in list.as_str().split_whitespace() {
                if !tok.is_empty() {
                    push_ref(tok.to_string());
                    protected_no_rename.insert(tok.to_string());
                }
            }
        }
    }
    for cap in RE_STYLE_BLOCK.captures_iter(&svg) {
        if let Some(body) = cap.get(1) {
            for icap in RE_CSS_ID_SEL.captures_iter(body.as_str()) {
                if let Some(id) = icap.get(1) {
                    push_ref(id.as_str().to_string());
                    protected_no_rename.insert(id.as_str().to_string());
                }
            }
        }
    }

    // Step 1: Strip unreferenced layer IDs BEFORE computing content hash so different Figma layer names
    // never perturb the hash.
    if opts.remove_unused_ids {
        svg = RE_ID_ATTR
            .replace_all(&svg, |caps: &Captures| {
                let id = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                if referenced_ids.contains(id) {
                    caps.get(0).unwrap().as_str().to_string()
                } else {
                    String::new()
                }
            })
            .into_owned();
    }

    // Step 2: Canonicalize all non-protected referenced IDs (including Figma's random `clip0_534_15321`
    // and legacy prefixed `s12345678_clip0_534_15321`) into sequential neutral placeholders `__k0__`, `__k1__`
    // BEFORE hashing, so identical icons across frames produce 100% byte-identical output and hashes.
    let mut prefixed_id_count = 0usize;
    if opts.prefix_ids {
        let rename_candidates: Vec<String> = referenced_order
            .iter()
            .filter(|id| !protected_no_rename.contains(id.as_str()))
            .cloned()
            .collect();

        let already_canonical = !rename_candidates.is_empty()
            && rename_candidates.iter().all(|id| RE_CANONICAL_PREFIXED.is_match(id));

        if !rename_candidates.is_empty() && !already_canonical {
            let mut placeholder_map: HashMap<String, String> = HashMap::new();
            for (idx, id) in rename_candidates.iter().enumerate() {
                placeholder_map.insert(id.clone(), format!("__k{idx}__"));
            }

            let mut canonical = RE_ID_ATTR
                .replace_all(&svg, |caps: &Captures| {
                    let id = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    if let Some(ph) = placeholder_map.get(id) {
                        format!(" id=\"{ph}\"")
                    } else {
                        caps.get(0).unwrap().as_str().to_string()
                    }
                })
                .into_owned();
            canonical = RE_URL_REF
                .replace_all(&canonical, |caps: &Captures| {
                    let id = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                    if let Some(ph) = placeholder_map.get(id) {
                        format!("url(#{ph})")
                    } else {
                        caps.get(0).unwrap().as_str().to_string()
                    }
                })
                .into_owned();
            canonical = RE_HREF_REF
                .replace_all(&canonical, |caps: &Captures| {
                    let pre = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    let id = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                    let suf = caps.get(3).map(|m| m.as_str()).unwrap_or("");
                    if let Some(ph) = placeholder_map.get(id) {
                        format!("{pre}#{ph}{suf}")
                    } else {
                        caps.get(0).unwrap().as_str().to_string()
                    }
                })
                .into_owned();

            let prefix = format!("s{}_", short_content_hash(&canonical));
            for idx in 0..rename_candidates.len() {
                let ph = format!("__k{idx}__");
                let final_id = format!("{prefix}{idx}");
                canonical = canonical.replace(&ph, &final_id);
                prefixed_id_count += 1;
            }
            svg = canonical;
        } else if !opts.remove_unused_ids {
            // Prefix remaining unreferenced IDs only when remove_unused_ids is disabled
            let prefix = format!("s{}_", short_content_hash(&svg));
            svg = RE_ID_ATTR
                .replace_all(&svg, |caps: &Captures| {
                    let id = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    if referenced_ids.contains(id) || RE_ANY_S_PREFIX.is_match(id) {
                        caps.get(0).unwrap().as_str().to_string()
                    } else {
                        prefixed_id_count += 1;
                        format!(" id=\"{prefix}{id}\"")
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

/// Computes a float-jitter-tolerant, ID-agnostic canonical SHA-256 fingerprint for an SVG.
/// Collapses identical Figma icons that differ only by random `clip0_XXX_YYY` IDs, layer names,
/// hex color casing, whitespace, or `±0.0003px` sub-pixel coordinate jitter.
pub fn canonical_svg_dedup_hash(svg: &str) -> String {
    let mut s = RE_XML_DECL.replace(svg.trim(), "").into_owned();
    s = RE_COMMENTS.replace_all(&s, "").into_owned();

    // Canonicalize referenced IDs to neutral `k0`, `k1`, ... and strip unreferenced IDs
    let mut ref_order: Vec<String> = Vec::new();
    let mut ref_set: HashSet<String> = HashSet::new();
    for cap in RE_URL_REF.captures_iter(&s) {
        if let Some(id) = cap.get(1) {
            let k = id.as_str().trim().to_string();
            if !k.is_empty() && ref_set.insert(k.clone()) {
                ref_order.push(k);
            }
        }
    }
    for cap in RE_HREF_REF.captures_iter(&s) {
        if let Some(id) = cap.get(2) {
            let k = id.as_str().trim().to_string();
            if !k.is_empty() && ref_set.insert(k.clone()) {
                ref_order.push(k);
            }
        }
    }
    let id_map: HashMap<String, String> = ref_order
        .into_iter()
        .enumerate()
        .map(|(i, id)| (id, format!("k{i}")))
        .collect();

    s = RE_ID_ATTR
        .replace_all(&s, |caps: &Captures| {
            let id = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            match id_map.get(id) {
                Some(k) => format!(" id=\"{k}\""),
                None => String::new(),
            }
        })
        .into_owned();
    if !id_map.is_empty() {
        s = RE_URL_REF
            .replace_all(&s, |caps: &Captures| {
                let id = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                match id_map.get(id) {
                    Some(k) => format!("url(#{k})"),
                    None => caps.get(0).unwrap().as_str().to_string(),
                }
            })
            .into_owned();
        s = RE_HREF_REF
            .replace_all(&s, |caps: &Captures| {
                let pre = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                let id = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
                let suf = caps.get(3).map(|m| m.as_str()).unwrap_or("");
                match id_map.get(id) {
                    Some(k) => format!("{pre}#{k}{suf}"),
                    None => caps.get(0).unwrap().as_str().to_string(),
                }
            })
            .into_owned();
    }

    // Normalize hex & named white/black colors
    s = RE_HEX_COLOR
        .replace_all(&s, |caps: &Captures| normalize_color(caps.get(0).unwrap().as_str()))
        .into_owned();
    s = s
        .replace("\"white\"", "\"#ffffff\"")
        .replace("'white'", "\"#ffffff\"")
        .replace("\"black\"", "\"#000000\"")
        .replace("'black'", "\"#000000\"");

    // Round floating-point coordinates to 1 decimal place (0.1px tolerance eliminates Figma float jitter)
    s = RE_FLOAT_NUM
        .replace_all(&s, |caps: &Captures| {
            let raw = caps.get(0).unwrap().as_str();
            let Ok(v) = raw.parse::<f64>() else {
                return raw.to_string();
            };
            let r = (v * 10.0).round() / 10.0;
            if r.abs() < 1e-9 {
                "0".to_string()
            } else if (r - r.round()).abs() < 1e-6 {
                format!("{}", r.round() as i64)
            } else {
                format!("{r:.1}")
            }
        })
        .into_owned();

    let compact = RE_WS_RUN.replace_all(s.trim(), " ");
    let mut hasher = Sha256::new();
    hasher.update(compact.as_bytes());
    hex::encode(hasher.finalize())
}

/// For strictly monochrome SVGs, returns the canonical shape hash ignoring color so Kounter can
/// highlight icons that are identical shapes differing only by color (e.g. green vs gray arrows).
pub fn monochrome_shape_hash(optimized_svg: &str) -> Option<String> {
    let (cc_svg, applied) = apply_current_color_safely(optimized_svg);
    if applied {
        Some(canonical_svg_dedup_hash(&cc_svg))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NonAssetVerdict {
    pub kind: &'static str,
    pub reason: &'static str,
}

fn is_pure_circle_path_d(d: &str) -> bool {
    let trimmed = d.trim();
    if !(trimmed.starts_with('M') || trimmed.starts_with('m')) {
        return false;
    }
    if !(trimmed.ends_with('Z') || trimmed.ends_with('z')) {
        return false;
    }
    let mut c_count = 0usize;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphabetic() {
            match ch {
                'M' | 'm' | 'Z' | 'z' => {}
                'C' | 'c' => c_count += 1,
                _ => return false,
            }
        }
    }
    c_count == 4
}

fn is_simple_triangle_path_d(d: &str) -> bool {
    let trimmed = d.trim();
    if !(trimmed.starts_with('M') || trimmed.starts_with('m')) {
        return false;
    }
    if !(trimmed.ends_with('Z') || trimmed.ends_with('z')) {
        return false;
    }
    let mut line_cmds = 0usize;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphabetic() {
            match ch {
                'M' | 'm' | 'Z' | 'z' => {}
                'L' | 'l' | 'H' | 'h' | 'V' | 'v' => line_cmds += 1,
                _ => return false,
            }
        }
    }
    (2..=3).contains(&line_cmds)
}

/// Detects SVGs that are actually UI dividers, pure CSS dots/boxes/carets, dynamic chart curves,
/// or large HTML text blocks that should be coded in HTML/CSS/Chart rather than exported as static `.svg`.
pub fn classify_non_asset_svg(
    optimized_svg: &str,
    width: Option<f64>,
    height: Option<f64>,
) -> Option<NonAssetVerdict> {
    let (parsed_w, parsed_h, _) = parse_svg_dimensions(optimized_svg);
    let w = width.or(parsed_w).unwrap_or(0.0);
    let h = height.or(parsed_h).unwrap_or(0.0);
    let min_dim = w.min(h);
    let max_dim = w.max(h);

    // 1. CSS Horizontal / Vertical Divider Line (e.g. 974x1, 974x2, 1x189)
    if min_dim > 0.0 && min_dim <= 3.5 && max_dim >= 14.0 {
        return Some(NonAssetVerdict {
            kind: "css-divider",
            reason: "Đường kẻ ngang/dọc — nên code bằng CSS border",
        });
    }

    let render_only = RE_NON_RENDER_BLOCKS.replace_all(optimized_svg, "");
    let root_fill_none = RE_SVG_OPEN
        .find(optimized_svg)
        .map(|m| RE_ROOT_FILL_NONE.is_match(m.as_str()))
        .unwrap_or(false);

    let mut path_count = 0usize;
    let mut rect_count = 0usize;
    let mut circle_count = 0usize;
    let mut ellipse_count = 0usize;
    let mut line_count = 0usize;
    let mut polygon_count = 0usize;
    let mut polyline_count = 0usize;
    let mut text_count = 0usize;
    let mut image_count = 0usize;
    let mut stroke_only_paths = 0usize;
    let mut first_path_d: Option<String> = None;

    for cap in RE_RENDER_ELEM.captures_iter(&render_only) {
        let tag = cap.get(1).map(|m| m.as_str().to_ascii_lowercase()).unwrap_or_default();
        let attrs = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        match tag.as_str() {
            "path" => {
                path_count += 1;
                if first_path_d.is_none() {
                    if let Some(dc) = RE_PATH_D_ATTR.captures(attrs).and_then(|c| c.get(1)) {
                        first_path_d = Some(dc.as_str().to_string());
                    }
                }
                let has_stroke = RE_STROKE_ATTR
                    .captures(attrs)
                    .and_then(|c| c.get(1))
                    .map(|m| !is_invisible_paint_value(m.as_str()))
                    .unwrap_or(false);
                let fill_val = RE_FILL_ATTR
                    .captures(attrs)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().trim().to_ascii_lowercase());
                let is_unfilled = match fill_val.as_deref() {
                    Some(v) => is_invisible_paint_value(v),
                    None => root_fill_none,
                };
                if has_stroke && is_unfilled {
                    stroke_only_paths += 1;
                }
            }
            "rect" => rect_count += 1,
            "circle" => circle_count += 1,
            "ellipse" => ellipse_count += 1,
            "line" => line_count += 1,
            "polygon" => polygon_count += 1,
            "polyline" => polyline_count += 1,
            "text" => text_count += 1,
            "image" => image_count += 1,
            _ => {}
        }
    }

    // 2. Pure CSS Rectangle / Box / Line (zero vector paths/circles/artwork)
    if path_count == 0
        && circle_count == 0
        && ellipse_count == 0
        && polygon_count == 0
        && polyline_count == 0
        && text_count == 0
        && image_count == 0
        && (rect_count + line_count) >= 1
    {
        return Some(NonAssetVerdict {
            kind: "css-box",
            reason: "Khung chữ nhật / đường thẳng đơn giản — nên code bằng HTML/CSS",
        });
    }

    // 3. Small Pure CSS Circle / Legend Dot (<= 16px)
    if max_dim > 0.0 && max_dim <= 16.5 && image_count == 0 && text_count == 0 {
        if (circle_count + ellipse_count) >= 1
            && path_count == 0
            && rect_count == 0
            && polygon_count == 0
            && polyline_count == 0
            && line_count == 0
        {
            return Some(NonAssetVerdict {
                kind: "css-dot",
                reason: "Chấm tròn đơn giản — nên code bằng CSS border-radius: 50%",
            });
        }
        if path_count == 1
            && rect_count == 0
            && polygon_count == 0
            && polyline_count == 0
            && line_count == 0
            && first_path_d.as_deref().map(is_pure_circle_path_d).unwrap_or(false)
        {
            return Some(NonAssetVerdict {
                kind: "css-dot",
                reason: "Chấm tròn đơn giản — nên code bằng CSS border-radius: 50%",
            });
        }
    }

    // 4. Tiny CSS Tooltip Caret Triangle (<= 14px)
    if max_dim > 0.0
        && max_dim <= 14.5
        && (path_count + polygon_count) == 1
        && rect_count == 0
        && circle_count == 0
        && ellipse_count == 0
        && text_count == 0
        && image_count == 0
        && first_path_d.as_deref().map(is_simple_triangle_path_d).unwrap_or(false)
    {
        return Some(NonAssetVerdict {
            kind: "css-caret",
            reason: "Mũi nhọn / tam giác nhỏ — nên code bằng CSS",
        });
    }

    // 5. Wide Dynamic Chart Data Curve (e.g. 974x42, 976x186, 843x217 stroke-only series paths)
    if max_dim >= 220.0
        && image_count == 0
        && text_count == 0
        && rect_count == 0
        && polygon_count == 0
        && path_count >= 1
        && path_count <= 6
        && stroke_only_paths == path_count
    {
        return Some(NonAssetVerdict {
            kind: "chart-line",
            reason: "Đường biểu đồ động — nên vẽ bằng thư viện Chart, không xuất SVG",
        });
    }

    // 6. Large UI Text Card accidentally exported as SVG
    if text_count >= 1 && max_dim >= 160.0 {
        return Some(NonAssetVerdict {
            kind: "html-text",
            reason: "Chứa văn bản kích thước lớn — nên code bằng HTML/CSS",
        });
    }

    None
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
        assert!(res.svg.contains("_0\""));
        assert!(res.svg.contains("_1\""));
        // Different Figma node IDs (`clip0_999_888`) produce 100% byte-identical output!
        let input_other_ids = input
            .replace("clip0_12_34", "clip0_999_888")
            .replace("paint0_linear_12_34", "paint0_linear_999_888")
            .replace("Layer_1", "OtherLayer");
        let res_other_ids = optimize_svg(&input_other_ids, "ic_different.svg", &SvgExportOptions::default());
        assert_eq!(res_other_ids.svg, res.svg);
        // Idempotent when re-run
        let res2 = optimize_svg(&res.svg, "ic_star.svg", &SvgExportOptions::default());
        assert_eq!(res2.prefixed_id_count, 0);
        assert_eq!(res2.svg, res.svg);
    }

    #[test]
    fn dedup_hash_collapses_float_jitter_and_classifier_catches_html_css_chart_junk() {
        let a = r##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M7.49992 14.1667L5.83325 12.5" stroke="#1D1D1D" stroke-width="1.5"/></svg>"##;
        let b = r##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M7.50016 14.1665L5.8335 12.5" stroke="#1d1d1d" stroke-width="1.5"/></svg>"##;
        assert_eq!(canonical_svg_dedup_hash(a), canonical_svg_dedup_hash(b));

        // Divider 974x1 -> css-divider
        let div_svg = r##"<svg width="974" height="1" viewBox="0 0 974 1" fill="none"><path d="M0 0.5H973.811" stroke="#EAEAEA"/></svg>"##;
        assert_eq!(classify_non_asset_svg(div_svg, Some(974.0), Some(1.0)).map(|v| v.kind), Some("css-divider"));

        // Chart curve 974x42 -> chart-line
        let chart_svg = r##"<svg width="974" height="42" viewBox="0 0 974 42" fill="none"><path d="M0 40.5C54 40 108 23 162 23" stroke="#1570EF" stroke-width="2"/></svg>"##;
        assert_eq!(classify_non_asset_svg(chart_svg, Some(974.0), Some(42.0)).map(|v| v.kind), Some("chart-line"));

        // Concentric dot 10x10 -> css-dot
        let dot_svg = r##"<svg width="10" height="10" viewBox="0 0 10 10" fill="none"><circle cx="5" cy="5" r="5" fill="#1DCADD"/><circle cx="5" cy="5" r="3" fill="#04C4D9"/></svg>"##;
        assert_eq!(classify_non_asset_svg(dot_svg, Some(10.0), Some(10.0)).map(|v| v.kind), Some("css-dot"));

        // Tooltip caret 8x4 -> css-caret
        let caret_svg = r##"<svg width="8" height="4" viewBox="0 0 8 4" fill="none"><path d="M4 0L8 4L0 4L4 0Z" fill="white"/></svg>"##;
        assert_eq!(classify_non_asset_svg(caret_svg, Some(8.0), Some(4.0)).map(|v| v.kind), Some("css-caret"));

        // Real icon 20x20 -> MUST stay None (valid SVG!)
        assert_eq!(classify_non_asset_svg(a, Some(20.0), Some(20.0)), None);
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

    #[test]
    fn chart_line_remains_classified_after_current_color_transform() {
        let chart = r##"<svg width="974" height="120" viewBox="0 0 974 120" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M1 100C200 10 400 110 973 20" stroke="#079455" stroke-width="2"/></svg>"##;
        let opts = SvgExportOptions {
            current_color: true,
            ..Default::default()
        };
        let res = optimize_svg(chart, "img_chart.svg", &opts);
        assert!(res.svg.contains(r#"stroke="currentColor""#));
        let verdict = classify_non_asset_svg(&res.svg, res.width, res.height);
        assert_eq!(verdict.map(|v| v.kind), Some("chart-line"));
    }
}
