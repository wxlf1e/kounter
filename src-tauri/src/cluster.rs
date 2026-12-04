//! Smart auto-clustering of multi-screen Figma features (e.g. 16 frames -> 4-5 primary screens
//! + state variants), cross-screen `shared-tokens.md` extraction, and Wave Planning.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::tasks::{screen_dir, task_dir, task_id_of};
use crate::util::{js, path_str};

static RE_MESSY_FRAME_NAME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:frame|group|rectangle|screen|artboard|desktop|macbook|iphone|component|instance|copy|untitled)\s*[-_#]?\s*\d*(?:\s*copy\s*\d*)?$").unwrap()
});
static RE_TRAILING_NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\s_-]+(?:#?\d+|v\d+|copy(?:\s*\d+)?)$").unwrap());
static RE_STATE_SUFFIX: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)[\s/_-]+(?:default|mac dinh|mặc định|empty|trong|trống|loading|dang tai|đang tải|error|loi|lỗi|hover|active|disabled|checked|unchecked|selected|unselected|open|closed|expanded|collapsed|modal|popup|dialog|drawer|filter|loc|lọc|bulk|filled|invalid|valid|success|thanh cong|thành công|warning|canh bao|cảnh báo|on|off|bat|bật|tat|tắt|state\s*\d*|tt\s*\d*|trang thai\s*\d*|trạng thái\s*\d*)$").unwrap()
});

pub fn is_messy_screen_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.len() < 3 || RE_MESSY_FRAME_NAME.is_match(trimmed)
}

fn fold_vn(s: &str) -> String {
    s.to_lowercase()
        .replace(['à', 'á', 'ạ', 'ả', 'ã', 'â', 'ầ', 'ấ', 'ậ', 'ẩ', 'ẫ', 'ă', 'ằ', 'ắ', 'ặ', 'ẳ', 'ẵ'], "a")
        .replace(['è', 'é', 'ẹ', 'ẻ', 'ẽ', 'ê', 'ề', 'ế', 'ệ', 'ể', 'ễ'], "e")
        .replace(['ì', 'í', 'ị', 'ỉ', 'ĩ'], "i")
        .replace(['ò', 'ó', 'ọ', 'ỏ', 'õ', 'ô', 'ồ', 'ố', 'ộ', 'ổ', 'ỗ', 'ơ', 'ờ', 'ớ', 'ợ', 'ở', 'ỡ'], "o")
        .replace(['ù', 'ú', 'ụ', 'ủ', 'ũ', 'ư', 'ừ', 'ứ', 'ự', 'ử', 'ữ'], "u")
        .replace(['ỳ', 'ý', 'ỵ', 'ỷ', 'ỹ'], "y")
        .replace('đ', "d")
}

/// Splits a Figma frame name into `(normalized_base_stem, optional_state_label)`.
/// Examples:
/// - `"Employee List / Empty"` -> `("employee list", Some("Empty"))`
/// - `"Quản lý nhân sự - Đang lọc"` -> `("quan ly nhan su", Some("Đang lọc"))`
/// - `"Modal cảnh báo (Đạt hạn mức)"` -> `("modal canh bao", Some("Đạt hạn mức"))`
pub fn split_screen_name_and_state(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    // 1. Check explicit delimiters first (` / `, ` - `, ` — `, ` | `, `: `)
    for sep in [" / ", "/", " — ", " – ", " - ", " | ", ": "] {
        if let Some((left, right)) = trimmed.rsplit_once(sep) {
            let l = left.trim();
            let r = right.trim();
            if l.len() >= 3 && !r.is_empty() && r.len() <= 48 {
                return (normalize_stem(l), Some(r.to_string()));
            }
        }
    }
    // 2. Check trailing `(...)` when no explicit separator matched
    if let Some(open_idx) = trimmed.rfind('(') {
        if trimmed.ends_with(')') && open_idx > 2 {
            let base = trimmed[..open_idx].trim();
            let state = trimmed[open_idx + 1..trimmed.len() - 1].trim();
            if !base.is_empty() && !state.is_empty() {
                return (normalize_stem(base), Some(state.to_string()));
            }
        }
    }
    // 2. Check trailing known state keyword
    if let Some(m) = RE_STATE_SUFFIX.find(trimmed) {
        let base = trimmed[..m.start()].trim();
        let state = trimmed[m.start()..].trim_start_matches([' ', '/', '_', '-']).trim();
        if base.len() >= 3 && !state.is_empty() {
            return (normalize_stem(base), Some(state.to_string()));
        }
    }
    // 3. Strip trailing number suffix (`Screen A 2`)
    let stripped = RE_TRAILING_NUM.replace(trimmed, "").trim().to_string();
    if stripped.len() >= 3 && stripped != trimmed {
        let suffix = trimmed[stripped.len()..].trim_start_matches([' ', '_', '-']).trim();
        let label = if suffix.is_empty() { None } else { Some(format!("Trạng thái {suffix}")) };
        return (normalize_stem(&stripped), label);
    }
    (normalize_stem(trimmed), None)
}

fn normalize_stem(s: &str) -> String {
    let folded = fold_vn(s);
    folded
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

static RE_SCREEN_CODE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^((?:S|M|P|SCR|UC)\d+)(?:-[A-Z0-9]+)?(?:\s*[·•:\-—–/]|$)").unwrap()
});
static RE_EDGE_STATE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:trong|trống|empty|khong co|không có|chua co|chưa có|het han|hết hạn|dung het|dùng hết|loi|lỗi|error|disable|rong|rỗng|loading|scroll|max height|canh bao|cảnh báo)").unwrap()
});
static RE_DARK_RGBA: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)").unwrap()
});

fn extract_screen_code(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(caps) = RE_SCREEN_CODE.captures(trimmed) {
        if let Some(m) = caps.get(1) {
            return m.as_str().to_ascii_lowercase();
        }
    }
    String::new()
}

fn clean_screen_display_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Screen".to_string();
    }
    // Strip long suffix after ` — `, ` – `, ` / `
    let mut head = trimmed;
    for sep in [" — ", " – ", " / "] {
        if let Some((left, _)) = head.split_once(sep) {
            let l = left.trim();
            if l.len() >= 4 {
                head = l;
            }
        }
    }
    // Strip trailing ` - <variant/state>` if left still looks like a screen title
    if let Some((left, _)) = head.split_once(" - ") {
        let l = left.trim();
        if l.len() >= 4 {
            head = l;
        }
    }
    head.trim().to_string()
}

fn clean_variant_state_label(raw: &str, screen_title: Option<&str>, family_name: Option<&str>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let folded = fold_vn(trimmed);
    // Strip leading flow code like `AF02 · ` or `AF03 - ` or `S02-A · `
    let without_code = trimmed
        .split_once(" · ")
        .or_else(|| trimmed.split_once(" - "))
        .and_then(|(l, r)| {
            let lf = fold_vn(l);
            let is_code = lf.starts_with("af")
                || lf.starts_with("s0")
                || lf.starts_with("s1")
                || lf.starts_with("s2")
                || lf.starts_with("pop up")
                || lf.starts_with("popup")
                || lf.starts_with("view chi tiet");
            if is_code && !r.trim().is_empty() {
                Some(r.trim())
            } else {
                None
            }
        })
        .unwrap_or(trimmed);

    // If string has ` — ` take the descriptive part after it
    let body = if let Some((_, right)) = without_code.split_once(" — ") {
        let r = right.trim();
        if !r.is_empty() { r } else { without_code }
    } else {
        without_code
    };

    let mut label = body.to_string();
    // Strip screen title prefix (e.g. `"Lịch sử gói - hiển thị dropdown"` -> `"hiển thị dropdown"`)
    if let Some(st) = screen_title {
        let st_clean = st
            .split_once(" · ")
            .map(|(_, r)| r.trim())
            .unwrap_or(st.trim());
        for cand in [st.trim(), st_clean] {
            if cand.len() >= 3 {
                if let Some(rest) = label.strip_prefix(cand) {
                    let rest_trim = rest.trim_start_matches([' ', '-', '—', '–', '·', ':']).trim();
                    if !rest_trim.is_empty() {
                        label = rest_trim.to_string();
                        break;
                    }
                }
            }
        }
    }

    // Strip redundant phrases like "Bảng hạn mức sử dụng - " or "View chi tiết -"
    for prefix in [
        "Bảng hạn mức sử dụng - ",
        "Bang han muc su dung - ",
        "View chi tiết - ",
        "View chi tiết -",
        "View chi tiết-",
        "View chi tiet - ",
        "View chi tiet -",
        "Pop up chi tiết - ",
        "Popup chi tiết - ",
    ] {
        if let Some(rest) = label.strip_prefix(prefix) {
            if !rest.trim().is_empty() {
                label = rest.trim().to_string();
            }
        }
    }
    if let Some(fam) = family_name {
        if fold_vn(&label) == fold_vn(fam) {
            return Some("Mặc định".to_string());
        }
    }
    let final_lbl = label.trim().trim_start_matches(['-', '·', '—', ' ']).trim().to_string();
    if final_lbl.is_empty() || (fold_vn(&final_lbl) == folded && final_lbl.len() > 48) {
        split_screen_name_and_state(trimmed).1
    } else {
        Some(final_lbl)
    }
}

fn is_edge_state_text(s: &str) -> bool {
    RE_EDGE_STATE.is_match(s)
}

fn is_default_state_label(label: Option<&str>) -> bool {
    let Some(l) = label else { return true };
    let f = fold_vn(l);
    matches!(
        f.trim(),
        "" | "default" | "mac dinh" | "main" | "goc" | "ban dau" | "normal" | "1" | "co data" | "co data (filled)" | "filled"
    )
}

#[derive(Clone)]
struct ProtoTriggerInfo {
    source_idx: usize,
    trigger_label: String,
    trigger_type: String,
    navigation: String,
}

struct ScreenFingerprint {
    id: String,
    raw_name: String,
    section_name: String,
    screen_code: String,
    base_stem: String,
    state_label: Option<String>,
    width: f64,
    height: f64,
    canvas_x: Option<f64>,
    canvas_y: Option<f64>,
    ir_tokens: HashSet<String>,
    node_count: usize,
    has_modal_overlay: bool,
    has_filter_panel: bool,
    inferred_empty_state: Option<String>,
    existing_parent: String,
    existing_display_condition: String,
}

struct IrSignals {
    tokens: HashSet<String>,
    node_count: usize,
    has_modal_overlay: bool,
    has_filter_panel: bool,
    inferred_empty_state: Option<String>,
}

fn has_dark_overlay_css(css: &serde_json::Map<String, Value>) -> bool {
    for key in ["background", "background-color"] {
        let Some(val) = css.get(key).and_then(Value::as_str) else {
            continue;
        };
        let low = val.to_ascii_lowercase();
        if low.contains("overlay") || low.contains("backdrop") || low.contains("diaglog-overlay") || low.contains("dialog-overlay") {
            return true;
        }
        if let Some(caps) = RE_DARK_RGBA.captures(&low) {
            let r: u32 = caps.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(255);
            let g: u32 = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(255);
            let b: u32 = caps.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(255);
            let a: f64 = caps.get(4).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
            if r <= 65 && g <= 65 && b <= 65 && (0.15..=0.90).contains(&a) {
                return true;
            }
        }
    }
    false
}

fn parse_px(val: Option<&Value>) -> Option<f64> {
    let s = val?.as_str()?.trim();
    s.strip_suffix("px")?.trim().parse::<f64>().ok()
}

fn analyze_ir_signals(ir: &Value, frame_w: f64) -> IrSignals {
    let mut tokens = HashSet::new();
    let mut node_count = 0usize;
    let mut has_modal_overlay = false;
    let mut has_filter_word = false;
    let mut has_filter_action = false;
    let mut inferred_empty_state: Option<String> = None;

    // Check top-level direct children for fullscreen backdrop overlay or single centered modal card
    if let Some(Value::Array(top_children)) = ir.get("children") {
        if top_children.len() == 1 && frame_w >= 1000.0 {
            if let Some(css) = top_children[0].get("css").and_then(Value::as_object) {
                let pos = css.get("position").and_then(Value::as_str).unwrap_or("");
                if let Some(cw) = parse_px(css.get("width")) {
                    if pos.eq_ignore_ascii_case("absolute") && cw >= 280.0 && cw <= frame_w * 0.78 {
                        has_modal_overlay = true;
                    }
                }
            }
        }
        for ch in top_children {
            if let Some(css) = ch.get("css").and_then(Value::as_object) {
                if has_dark_overlay_css(css) {
                    has_modal_overlay = true;
                }
            }
            if let Some(Value::Array(grand)) = ch.get("children") {
                for g in grand {
                    if let Some(css) = g.get("css").and_then(Value::as_object) {
                        if has_dark_overlay_css(css) {
                            has_modal_overlay = true;
                        }
                    }
                }
            }
        }
    }

    fn walk(
        node: &Value,
        depth: usize,
        tokens: &mut HashSet<String>,
        count: &mut usize,
        has_filter_word: &mut bool,
        has_filter_action: &mut bool,
        inferred_empty_state: &mut Option<String>,
    ) {
        if depth > 12 || *count > 900 {
            return;
        }
        let Some(obj) = node.as_object() else { return };
        *count += 1;
        if let Some(name) = obj.get("name").and_then(Value::as_str) {
            let n = normalize_stem(name);
            if n.len() >= 3 && !is_messy_screen_name(name) {
                tokens.insert(format!("n:{n}"));
            }
            if n.contains("calendar") || n.contains("datepicker") {
                *has_filter_action = true;
            }
        }
        if let Some(txt) = obj.get("text").and_then(Value::as_str) {
            let t = normalize_stem(txt);
            if t.len() >= 3 && t.len() <= 60 && !t.chars().all(|c| c.is_ascii_digit() || c == ' ') {
                tokens.insert(format!("t:{t}"));
                if t == "bo loc" || t == "filter" {
                    *has_filter_word = true;
                }
                if t == "ap dung" || t == "xoa loc" || t == "apply" || t == "clear filter" {
                    *has_filter_action = true;
                }
                if inferred_empty_state.is_none() {
                    if t.contains("khong co ket qua") || t.contains("no result") {
                        *inferred_empty_state = Some("Tìm kiếm rỗng".to_string());
                    } else if t.contains("ban chua co")
                        || t.contains("chua co lich su")
                        || t.contains("chua co goi")
                        || t.contains("chua co du lieu")
                        || t == "khong co du lieu"
                        || t == "no data"
                    {
                        *inferred_empty_state = Some("Trống (Empty)".to_string());
                    }
                }
            }
        }
        if let Some(Value::Array(children)) = obj.get("children") {
            for ch in children {
                walk(
                    ch,
                    depth + 1,
                    tokens,
                    count,
                    has_filter_word,
                    has_filter_action,
                    inferred_empty_state,
                );
            }
        }
    }

    walk(
        ir,
        0,
        &mut tokens,
        &mut node_count,
        &mut has_filter_word,
        &mut has_filter_action,
        &mut inferred_empty_state,
    );

    IrSignals {
        tokens,
        node_count,
        has_modal_overlay,
        has_filter_panel: has_filter_word && has_filter_action,
        inferred_empty_state,
    }
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let uni = a.union(b).count() as f64;
    if uni <= 0.0 { 0.0 } else { inter / uni }
}

fn distinctive_overlap(
    a: &HashSet<String>,
    b: &HashSet<String>,
    boilerplate: &HashSet<String>,
) -> f64 {
    let a_filt: HashSet<&String> = a.iter().filter(|t| !boilerplate.contains(*t)).collect();
    let b_filt: HashSet<&String> = b.iter().filter(|t| !boilerplate.contains(*t)).collect();
    if a_filt.is_empty() || b_filt.is_empty() {
        return jaccard(a, b);
    }
    let inter = a_filt.intersection(&b_filt).count() as f64;
    let denom = (a_filt.len().min(b_filt.len())) as f64;
    if denom <= 0.0 { 0.0 } else { inter / denom }
}

fn is_small_widget_fragment(width: f64, height: f64, max_desktop_w: f64) -> bool {
    max_desktop_w >= 1000.0 && width > 0.0 && width < 680.0 && height > 0.0 && height < 680.0
}

fn is_likely_component_frame(name: &str, width: f64, height: f64, max_desktop_w: f64) -> bool {
    let folded = fold_vn(name);
    let keyword_hit = [
        "modal", "dialog", "popup", "pop up", "drawer", "sidebar", "filter", "popover",
        "dropdown", "tooltip", "toast", "alert", "confirm", "banner", "header",
        "footer", "bo loc", "canh bao", "hop thoai", "xac nhan", "them moi",
        "view chi tiet", "chi tiet", "calendar",
    ]
    .iter()
    .any(|kw| folded.contains(kw));
    let smaller_box = is_small_widget_fragment(width, height, max_desktop_w);
    keyword_hit || smaller_box
}

fn is_likely_responsive_frame(name: &str, width: f64, height: f64, primary_w: f64) -> bool {
    let low = name.to_ascii_lowercase();
    let kw = low.contains("mobile") || low.contains("tablet") || low.contains("responsive") || low.contains("375") || low.contains("768");
    let phone_or_tablet_viewport =
        primary_w >= 1100.0 && width >= 300.0 && width <= 860.0 && height >= 520.0;
    kw || phone_or_tablet_viewport
}

fn detect_component_family(
    fp: &ScreenFingerprint,
    max_desktop_w: f64,
    ov_info: Option<&ProtoTriggerInfo>,
) -> Option<String> {
    let folded = fold_vn(&fp.raw_name);
    // 1. Filter / Calendar / Dropdown family
    if fp.has_filter_panel
        || folded.contains("bo loc")
        || folded.contains("filter")
        || folded.contains("dropdown")
        || folded.contains("calendar")
        || folded.contains("datepicker")
    {
        return Some("Bộ lọc".to_string());
    }
    // 2. Detail Modal / Popup overlay family
    if fp.has_modal_overlay
        || folded.contains("view chi tiet")
        || folded.contains("pop up chi tiet")
        || folded.contains("popup chi tiet")
        || folded.contains("modal chi tiet")
    {
        if folded.contains("xac nhan") || folded.contains("confirm") {
            return Some("Modal xác nhận".to_string());
        }
        return Some("Modal chi tiết".to_string());
    }
    // 3. Explicit prototype overlay target -> keep its clean name
    if ov_info.is_some() {
        return Some(clean_screen_display_title(&fp.raw_name));
    }
    // 4. Other explicit modal/drawer/popup keywords
    if is_likely_component_frame(&fp.raw_name, fp.width, fp.height, max_desktop_w) {
        if folded.contains("modal") || folded.contains("popup") || folded.contains("pop up") || folded.contains("dialog") {
            return Some(clean_screen_display_title(&fp.raw_name));
        }
        if is_small_widget_fragment(fp.width, fp.height, max_desktop_w) {
            return Some(clean_screen_display_title(&fp.raw_name));
        }
    }
    None
}

fn format_prototype_condition(trigger_type: &str, trigger_label: &str) -> String {
    let lbl = trigger_label.trim();
    let verb = match trigger_type.to_ascii_uppercase().as_str() {
        "ON_HOVER" | "MOUSE_ENTER" => "Khi hover vào",
        "ON_PRESS" => "Khi nhấn giữ",
        "AFTER_TIMEOUT" => "Tự động hiển thị sau",
        _ => "Khi bấm",
    };
    if lbl.is_empty() {
        format!("{verb} trên màn hình gốc (Prototype Figma)")
    } else {
        format!("{verb} \"{lbl}\"")
    }
}

fn similarity_score(
    a: &ScreenFingerprint,
    b: &ScreenFingerprint,
    boilerplate: &HashSet<String>,
) -> f64 {
    // 1. Strongest structural signal: Figma SECTION
    if !a.section_name.is_empty() && !b.section_name.is_empty() {
        return if normalize_stem(&a.section_name) == normalize_stem(&b.section_name) {
            0.95
        } else {
            0.12
        };
    }
    // 2. Explicit screen code (`S01`, `S02`, `M01`...) — same code merges, different codes stay separate
    if !a.screen_code.is_empty() && !b.screen_code.is_empty() {
        return if a.screen_code == b.screen_code {
            0.92
        } else {
            0.10
        };
    }

    let mut score = 0.0;
    let stem_match = !a.base_stem.is_empty()
        && a.base_stem == b.base_stem
        && !is_messy_screen_name(&a.base_stem);
    if stem_match {
        score += 0.62;
    }
    let same_width = a.width > 0.0 && b.width > 0.0 && (a.width - b.width).abs() <= 40.0;
    let similar_height = a.height > 0.0 && b.height > 0.0 && (a.height - b.height).abs() <= 240.0;
    if same_width {
        score += 0.12;
        if similar_height {
            score += 0.05;
        }
    }
    let ir_sim = distinctive_overlap(&a.ir_tokens, &b.ir_tokens, boilerplate);
    if stem_match {
        score += 0.20 * ir_sim;
    } else if same_width && ir_sim >= 0.45 {
        score += 0.72 * ir_sim;
    } else {
        score += 0.50 * ir_sim;
    }
    if let (Some(ax), Some(ay), Some(bx), Some(by)) = (a.canvas_x, a.canvas_y, b.canvas_x, b.canvas_y) {
        if (ay - by).abs() <= 180.0 && (ax - bx).abs() <= 2600.0 && same_width && ir_sim >= 0.30 {
            score += 0.08;
        }
    }
    score.min(1.0)
}

/// Auto-Group 2.0: clusters frames into clean Screens, Data/Empty States, and grouped Modal/Filter
/// Components (1 base Component + nested data Sub-States) using Figma Sections, screen codes,
/// Prototype OVERLAY links, IR backdrop/filter detection, and boilerplate-filtered IR similarity.
pub fn auto_cluster_screens(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let tid = task_id_of(task);
    let screens = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut fps: Vec<ScreenFingerprint> = Vec::with_capacity(screens.len());
    let mut messy_ids: Vec<String> = Vec::new();
    let mut idx_by_node_id: HashMap<String, usize> = HashMap::new();

    for (idx, s) in screens.iter().enumerate() {
        let sid = js::tpl(s.get("id"));
        let node_id = s
            .pointer("/meta/nodeId")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if !node_id.is_empty() {
            idx_by_node_id.insert(node_id, idx);
        }
        // Always prefer raw Figma frame name (`meta.nodeName`) so old messy auto-titles don't pollute re-clustering
        let raw_name = s
            .pointer("/meta/nodeName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
            .unwrap_or_else(|| js::or_str(s.get("name"), "Screen"));
        if is_messy_screen_name(&raw_name) {
            messy_ids.push(sid.clone());
        }
        let section_name = s
            .pointer("/meta/sectionName")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let screen_code = extract_screen_code(&raw_name);
        let (base_stem, state_label) = split_screen_name_and_state(&raw_name);
        let width = s.pointer("/meta/width").and_then(Value::as_f64).unwrap_or(0.0);
        let height = s.pointer("/meta/height").and_then(Value::as_f64).unwrap_or(0.0);
        let canvas_x = s.pointer("/meta/canvasPos/x").and_then(Value::as_f64);
        let canvas_y = s.pointer("/meta/canvasPos/y").and_then(Value::as_f64);

        let mut sig = IrSignals {
            tokens: HashSet::new(),
            node_count: 0,
            has_modal_overlay: false,
            has_filter_panel: false,
            inferred_empty_state: None,
        };
        if let Ok(s_dir) = screen_dir(tasks_dir, &tid, &sid) {
            let ir_path = s_dir.join("design-ir.json");
            if let Ok(raw) = std::fs::read_to_string(&ir_path) {
                if let Ok(ir) = serde_json::from_str::<Value>(&raw) {
                    sig = analyze_ir_signals(&ir, width);
                }
            }
        }

        fps.push(ScreenFingerprint {
            id: sid,
            raw_name,
            section_name,
            screen_code,
            base_stem,
            state_label,
            width,
            height,
            canvas_x,
            canvas_y,
            ir_tokens: sig.tokens,
            node_count: sig.node_count,
            has_modal_overlay: sig.has_modal_overlay,
            has_filter_panel: sig.has_filter_panel,
            inferred_empty_state: sig.inferred_empty_state,
            existing_parent: js::trim_str(s.get("stateOfScreenId")),
            existing_display_condition: js::trim_str(s.get("displayCondition")),
        });
    }

    // Collect incoming Figma Prototype OVERLAY / SWAP triggers
    let mut incoming_overlay: HashMap<usize, ProtoTriggerInfo> = HashMap::new();
    for (src_idx, s) in screens.iter().enumerate() {
        let Some(links) = s.pointer("/meta/prototypeLinks").and_then(Value::as_array) else {
            continue;
        };
        for link in links {
            let nav = link
                .get("navigation")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            if nav != "OVERLAY" && nav != "SWAP" && nav != "CHANGE_TO" {
                continue;
            }
            let dest_nid = link
                .get("destinationNodeId")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let Some(&dest_idx) = idx_by_node_id.get(dest_nid) else {
                continue;
            };
            if dest_idx == src_idx {
                continue;
            }
            let trig_text = link.get("triggerText").and_then(Value::as_str).map(str::trim).unwrap_or("");
            let trig_name = link.get("triggerNodeName").and_then(Value::as_str).map(str::trim).unwrap_or("");
            let trigger_label = if !trig_text.is_empty() {
                trig_text.to_string()
            } else {
                trig_name.to_string()
            };
            let trigger_type = link
                .get("triggerType")
                .and_then(Value::as_str)
                .unwrap_or("ON_CLICK")
                .to_string();
            incoming_overlay.entry(dest_idx).or_insert(ProtoTriggerInfo {
                source_idx: src_idx,
                trigger_label,
                trigger_type,
                navigation: nav,
            });
        }
    }

    let max_desktop_w = fps.iter().map(|f| f.width).fold(0.0f64, f64::max);

    // Build global chrome/boilerplate token set (tokens appearing in >= 75% of full-page frames)
    let full_page_indices: Vec<usize> = (0..fps.len())
        .filter(|&i| fps[i].width >= 900.0 && !fps[i].ir_tokens.is_empty())
        .collect();
    let mut boilerplate: HashSet<String> = HashSet::new();
    if full_page_indices.len() >= 4 {
        let mut df: HashMap<&String, usize> = HashMap::new();
        for &i in &full_page_indices {
            for tok in &fps[i].ir_tokens {
                *df.entry(tok).or_insert(0) += 1;
            }
        }
        let thresh = ((full_page_indices.len() as f64) * 0.72).ceil() as usize;
        for (tok, cnt) in df {
            if cnt >= thresh {
                boilerplate.insert(tok.clone());
            }
        }
    }

    // Pre-classify each frame's component family (None => screen/state/responsive)
    let comp_families: Vec<Option<String>> = (0..fps.len())
        .map(|i| detect_component_family(&fps[i], max_desktop_w, incoming_overlay.get(&i)))
        .collect();

    // Stage 1: Cluster primary/state screen anchors (frames with comp_family == None)
    let mut assigned = vec![false; fps.len()];
    let mut raw_groups: Vec<Vec<usize>> = Vec::new();

    // 1a. Anchor screens that have explicit section/code or standard non-AF full-page layout first
    let mut anchor_order: Vec<usize> = (0..fps.len())
        .filter(|&i| comp_families[i].is_none())
        .collect();
    anchor_order.sort_by_key(|&i| {
        let has_code = !fps[i].screen_code.is_empty();
        let has_sec = !fps[i].section_name.is_empty();
        let is_af = fold_vn(&fps[i].raw_name).starts_with("af");
        (
            if has_sec || has_code { 0 } else { 1 },
            if is_af { 1 } else { 0 },
            if fps[i].inferred_empty_state.is_some() { 1 } else { 0 },
            i,
        )
    });

    for &i in &anchor_order {
        if assigned[i] {
            continue;
        }
        // Check if `i` already matches an existing screen group strongly (especially AF02 without screen_code!)
        let best_existing = raw_groups
            .iter()
            .enumerate()
            .filter_map(|(g_idx, grp)| {
                let best_sim = grp
                    .iter()
                    .map(|&m| similarity_score(&fps[m], &fps[i], &boilerplate))
                    .fold(0.0f64, f64::max);
                let has_conflict = grp.iter().any(|&m| {
                    (!fps[m].screen_code.is_empty()
                        && !fps[i].screen_code.is_empty()
                        && fps[m].screen_code != fps[i].screen_code)
                        || (!fps[m].section_name.is_empty()
                            && !fps[i].section_name.is_empty()
                            && normalize_stem(&fps[m].section_name) != normalize_stem(&fps[i].section_name))
                });
                if has_conflict {
                    return None;
                }
                if best_sim >= 0.56 {
                    Some((g_idx, best_sim))
                } else {
                    None
                }
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

        if let Some((g_idx, _)) = best_existing {
            assigned[i] = true;
            raw_groups[g_idx].push(i);
            continue;
        }

        assigned[i] = true;
        let mut grp = vec![i];
        let mut changed = true;
        while changed {
            changed = false;
            for &j in &anchor_order {
                if assigned[j] {
                    continue;
                }
                let has_conflict = grp.iter().any(|&m| {
                    (!fps[m].screen_code.is_empty()
                        && !fps[j].screen_code.is_empty()
                        && fps[m].screen_code != fps[j].screen_code)
                        || (!fps[m].section_name.is_empty()
                            && !fps[j].section_name.is_empty()
                            && normalize_stem(&fps[m].section_name) != normalize_stem(&fps[j].section_name))
                });
                if has_conflict {
                    continue;
                }
                let best_sim = grp
                    .iter()
                    .map(|&m| similarity_score(&fps[m], &fps[j], &boilerplate))
                    .fold(0.0f64, f64::max);
                if best_sim >= 0.56 {
                    assigned[j] = true;
                    grp.push(j);
                    changed = true;
                }
            }
        }
        raw_groups.push(grp);
    }

    // Stage 2: Attach component/modal/filter/small-fragment frames to their matching screen cluster
    // Run 2 passes so frames that match another already-attached modal (e.g. centered popup #15) also attach!
    let comp_indices: Vec<usize> = (0..fps.len()).filter(|&i| !assigned[i]).collect();
    for pass in 0..2 {
        for &idx in &comp_indices {
            if assigned[idx] || raw_groups.is_empty() {
                continue;
            }
            // 2a. Explicit prototype OVERLAY source
            if let Some(ov) = incoming_overlay.get(&idx) {
                if let Some((g_idx, _)) = raw_groups
                    .iter()
                    .enumerate()
                    .find(|(_, grp)| grp.contains(&ov.source_idx))
                {
                    assigned[idx] = true;
                    raw_groups[g_idx].push(idx);
                    continue;
                }
            }
            // 2b. Same Figma section
            if !fps[idx].section_name.is_empty() {
                let sec_norm = normalize_stem(&fps[idx].section_name);
                if let Some((g_idx, _)) = raw_groups.iter().enumerate().find(|(_, grp)| {
                    grp.iter()
                        .any(|&m| !fps[m].section_name.is_empty() && normalize_stem(&fps[m].section_name) == sec_norm)
                }) {
                    assigned[idx] = true;
                    raw_groups[g_idx].push(idx);
                    continue;
                }
            }
            // 2c. Same explicit screen code (`s01`, `s02`)
            if !fps[idx].screen_code.is_empty() {
                if let Some((g_idx, _)) = raw_groups.iter().enumerate().find(|(_, grp)| {
                    grp.iter().any(|&m| fps[m].screen_code == fps[idx].screen_code)
                }) {
                    assigned[idx] = true;
                    raw_groups[g_idx].push(idx);
                    continue;
                }
            }
            // 2d. Distinctive IR token overlap with any frame in a screen cluster
            let min_ov = if pass == 0 { 0.25 } else { 0.14 };
            let best_ir = raw_groups
                .iter()
                .enumerate()
                .filter_map(|(g_idx, grp)| {
                    let best = grp
                        .iter()
                        .map(|&m| distinctive_overlap(&fps[m].ir_tokens, &fps[idx].ir_tokens, &boilerplate))
                        .fold(0.0f64, f64::max);
                    if best >= min_ov { Some((g_idx, best)) } else { None }
                })
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((g_idx, _)) = best_ir {
                assigned[idx] = true;
                raw_groups[g_idx].push(idx);
                continue;
            }
            // 2e. On pass 1, attach small UI widget fragments (e.g. 245x56 Dropdown) to nearest preceding screen cluster
            if pass == 1 && is_small_widget_fragment(fps[idx].width, fps[idx].height, max_desktop_w) {
                let nearest_prev = (0..idx).rev().find_map(|prev_i| {
                    raw_groups.iter().position(|grp| grp.contains(&prev_i))
                });
                if let Some(g_idx) = nearest_prev {
                    assigned[idx] = true;
                    raw_groups[g_idx].push(idx);
                }
            }
        }
    }

    // Stage 2f: Any still-unassigned component frames (e.g. standalone "Modal xác nhận" group) cluster among themselves
    for i in 0..fps.len() {
        if assigned[i] {
            continue;
        }
        assigned[i] = true;
        let mut grp = vec![i];
        for j in (i + 1)..fps.len() {
            if assigned[j] {
                continue;
            }
            if similarity_score(&fps[i], &fps[j], &boilerplate) >= 0.56 {
                assigned[j] = true;
                grp.push(j);
            }
        }
        raw_groups.push(grp);
    }

    // Keep stable presentation order based on earliest frame index in each cluster
    raw_groups.sort_by_key(|grp| grp.iter().copied().min().unwrap_or(0));

    let mut clusters_json = Vec::new();
    let mut assignments = Vec::new();
    let mut suggested_variant_count = 0usize;

    for grp in &raw_groups {
        // Pick primary screen: non-component/non-overlay first, non-empty/non-edge first, default state, widest/richest IR
        let primary_pos = grp
            .iter()
            .copied()
            .min_by_key(|&idx| {
                let is_ov = incoming_overlay.contains_key(&idx);
                let is_comp = comp_families[idx].is_some();
                let is_empty = fps[idx].inferred_empty_state.is_some();
                let is_edge = is_edge_state_text(&fps[idx].raw_name)
                    || fps[idx].state_label.as_deref().map(is_edge_state_text).unwrap_or(false);
                let is_def = is_default_state_label(fps[idx].state_label.as_deref())
                    || fold_vn(&fps[idx].raw_name).contains("mac dinh");
                let is_af = fold_vn(&fps[idx].raw_name).starts_with("af");
                (
                    if is_ov { 1 } else { 0 },
                    if is_comp { 1 } else { 0 },
                    if is_empty { 1 } else { 0 },
                    if is_af { 1 } else { 0 },
                    if is_edge { 1 } else { 0 },
                    if is_def { 0 } else { 1 },
                    std::cmp::Reverse(fps[idx].width.round() as i64),
                    std::cmp::Reverse(fps[idx].node_count),
                    idx,
                )
            })
            .unwrap_or(grp[0]);
        let primary = &fps[primary_pos];
        let primary_is_comp = comp_families[primary_pos].is_some();
        let primary_role = if primary_is_comp && raw_groups.len() > 1 {
            "shared-component"
        } else {
            "screen"
        };

        // Compute clean screen name: Figma Section -> cleaned primary frame title
        let cluster_screen_name = if !primary.section_name.is_empty() {
            primary.section_name.clone()
        } else if let Some(sec) = grp.iter().find_map(|&idx| {
            let s = fps[idx].section_name.trim();
            if s.is_empty() { None } else { Some(s.to_string()) }
        }) {
            sec
        } else {
            clean_screen_display_title(&primary.raw_name)
        };

        let primary_label = if grp.len() > 1 {
            "Mặc định (Có data)".to_string()
        } else {
            primary.state_label.clone().unwrap_or_default()
        };

        let mut variants = Vec::new();
        let mut all_ids = vec![primary.id.clone()];
        let primary_comp_name = if primary_role == "shared-component" {
            comp_families[primary_pos].clone().unwrap_or_else(|| cluster_screen_name.clone())
        } else {
            String::new()
        };
        assignments.push(json!({
            "screenId": primary.id,
            "screenName": if primary_role == "shared-component" { "" } else { cluster_screen_name.as_str() },
            "frameRole": primary_role,
            "parentScreenId": "",
            "stateOfScreenId": "",
            "stateLabel": primary_label,
            "componentName": primary_comp_name,
            "displayCondition": primary.existing_display_condition,
        }));

        // Partition non-primary frames in this cluster into:
        // (a) direct screen states / responsive breakpoints
        // (b) component families (each family elects 1 base Component + N nested Sub-States!)
        let mut comp_family_buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut direct_children: Vec<usize> = Vec::new();

        for &idx in grp {
            if idx == primary_pos {
                continue;
            }
            if !primary_is_comp {
                if let Some(ref fam) = comp_families[idx] {
                    comp_family_buckets.entry(fam.clone()).or_default().push(idx);
                    continue;
                }
            }
            direct_children.push(idx);
        }

        // Emit direct screen states & responsive frames
        for (v_i, &idx) in direct_children.iter().enumerate() {
            suggested_variant_count += 1;
            let v = &fps[idx];
            let v_role = if is_likely_responsive_frame(&v.raw_name, v.width, v.height, primary.width) {
                "responsive"
            } else {
                "state"
            };
            let st_clean = cluster_screen_name
                .split_once(" · ")
                .map(|(_, r)| r.trim())
                .unwrap_or(cluster_screen_name.trim());
            let raw_clean = clean_variant_state_label(&v.raw_name, Some(&cluster_screen_name), None)
                .filter(|l| {
                    let fl = fold_vn(l);
                    !l.is_empty() && fl != fold_vn(&cluster_screen_name) && fl != fold_vn(st_clean)
                });
            let raw_is_specific = raw_clean
                .as_deref()
                .map(|l| {
                    let f = fold_vn(l);
                    !f.contains("mac dinh")
                        && !f.contains("thu gon")
                        && !f.contains("chua co lich su")
                })
                .unwrap_or(false);
            let lbl = if v_role == "responsive" {
                format!("Responsive ({}px)", v.width.round() as i64)
            } else if raw_is_specific {
                raw_clean.unwrap()
            } else if let Some(ref emp) = v.inferred_empty_state {
                emp.clone()
            } else {
                raw_clean.unwrap_or_else(|| format!("Trạng thái {}", v_i + 1))
            };
            let sim = (similarity_score(primary, v, &boilerplate) * 100.0).round() as i64;
            all_ids.push(v.id.clone());
            variants.push(json!({
                "id": v.id,
                "name": v.raw_name,
                "suggestedRole": v_role,
                "suggestedStateLabel": lbl,
                "similarityPct": sim,
                "alreadyLinked": v.existing_parent == primary.id,
            }));
            assignments.push(json!({
                "screenId": v.id,
                "screenName": if primary_role == "shared-component" { "" } else { cluster_screen_name.as_str() },
                "frameRole": v_role,
                "parentScreenId": primary.id,
                "stateOfScreenId": primary.id,
                "stateLabel": lbl,
                "componentName": primary_comp_name,
                "displayCondition": v.existing_display_condition,
            }));
        }

        // Emit grouped Component Families (1 Base Component + N nested Sub-States!)
        for (fam_name, members) in comp_family_buckets {
            // Elect best Base Component: full-size non-edge, non-sub-popup (no open dropdown/calendar) frame with richest IR
            let base_idx = members
                .iter()
                .copied()
                .min_by_key(|&idx| {
                    let is_small = is_small_widget_fragment(fps[idx].width, fps[idx].height, max_desktop_w);
                    let is_edge = is_edge_state_text(&fps[idx].raw_name);
                    let f = fold_vn(&fps[idx].raw_name);
                    let is_af = f.starts_with("af");
                    let is_sub_picker = fam_name == "Bộ lọc"
                        && (f.contains("dropdown") || f.contains("bo loc ngay") || f.contains("calendar"));
                    let is_proto = incoming_overlay.contains_key(&idx);
                    (
                        if is_small { 1 } else { 0 },
                        if is_sub_picker { 1 } else { 0 },
                        if is_af { 1 } else { 0 },
                        if is_edge { 1 } else { 0 },
                        if is_proto { 0 } else { 1 },
                        std::cmp::Reverse(fps[idx].node_count),
                        idx,
                    )
                })
                .unwrap_or(members[0]);

            let base_fp = &fps[base_idx];
            let base_ov = incoming_overlay.get(&base_idx);
            let base_cond = if !base_fp.existing_display_condition.is_empty() {
                base_fp.existing_display_condition.clone()
            } else if let Some(ov) = base_ov {
                format_prototype_condition(&ov.trigger_type, &ov.trigger_label)
            } else if fam_name == "Bộ lọc" {
                "Khi bấm nút Bộ lọc".to_string()
            } else if fam_name == "Modal chi tiết" {
                "Khi bấm Xem chi tiết".to_string()
            } else {
                String::new()
            };
            let base_state_lbl = if members.len() > 1 {
                "Mặc định (Có data)".to_string()
            } else if base_ov.map(|o| o.navigation == "OVERLAY").unwrap_or(false) {
                "Modal / Overlay mở".to_string()
            } else {
                "Mở".to_string()
            };

            suggested_variant_count += 1;
            all_ids.push(base_fp.id.clone());
            variants.push(json!({
                "id": base_fp.id,
                "name": base_fp.raw_name,
                "suggestedRole": "component",
                "suggestedStateLabel": base_state_lbl,
                "similarityPct": if base_ov.is_some() { 95 } else { 85 },
                "alreadyLinked": base_fp.existing_parent == primary.id,
            }));
            assignments.push(json!({
                "screenId": base_fp.id,
                "screenName": cluster_screen_name,
                "frameRole": "component",
                "parentScreenId": primary.id,
                "stateOfScreenId": primary.id,
                "stateLabel": base_state_lbl,
                "componentName": fam_name,
                "displayCondition": base_cond,
            }));

            for (sub_i, &m_idx) in members.iter().enumerate() {
                if m_idx == base_idx {
                    continue;
                }
                suggested_variant_count += 1;
                let sub = &fps[m_idx];
                let sub_lbl = clean_variant_state_label(&sub.raw_name, Some(&cluster_screen_name), Some(&fam_name))
                    .filter(|l| {
                        let fl = fold_vn(l);
                        let st_clean = cluster_screen_name
                            .split_once(" · ")
                            .map(|(_, r)| r.trim())
                            .unwrap_or(cluster_screen_name.trim());
                        !l.is_empty() && fl != fold_vn(&cluster_screen_name) && fl != fold_vn(st_clean)
                    })
                    .unwrap_or_else(|| format!("Biến thể {}", sub_i + 1));
                all_ids.push(sub.id.clone());
                variants.push(json!({
                    "id": sub.id,
                    "name": sub.raw_name,
                    "suggestedRole": "state",
                    "suggestedStateLabel": sub_lbl,
                    "similarityPct": 90,
                    "alreadyLinked": sub.existing_parent == base_fp.id,
                }));
                assignments.push(json!({
                    "screenId": sub.id,
                    "screenName": cluster_screen_name,
                    "frameRole": "state",
                    "parentScreenId": base_fp.id,
                    "stateOfScreenId": base_fp.id,
                    "stateLabel": sub_lbl,
                    "componentName": fam_name,
                    "displayCondition": "",
                }));
            }
        }

        clusters_json.push(json!({
            "primaryId": primary.id,
            "primaryName": cluster_screen_name,
            "primaryRole": primary_role,
            "primaryStateLabel": primary_label,
            "variants": variants,
            "allScreenIds": all_ids,
            "totalScreens": all_ids.len(),
        }));
    }

    // Build balanced Execution Waves (up to 2 primary clusters per wave, capped at ~6 frames/wave)
    let mut waves = Vec::new();
    let mut cur_wave_clusters: Vec<String> = Vec::new();
    let mut cur_wave_screen_ids: Vec<String> = Vec::new();
    let mut cur_wave_names: Vec<String> = Vec::new();

    for c in &clusters_json {
        let pid = js::tpl(c.get("primaryId"));
        let pname = js::tpl(c.get("primaryName"));
        let sids: Vec<String> = c
            .get("allScreenIds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();

        if !cur_wave_clusters.is_empty()
            && (cur_wave_clusters.len() >= 2 || cur_wave_screen_ids.len() + sids.len() > 6)
        {
            waves.push(json!({
                "waveIndex": waves.len() + 1,
                "title": format!("Đợt {}: {}", waves.len() + 1, cur_wave_names.join(" + ")),
                "primaryIds": cur_wave_clusters,
                "screenIds": cur_wave_screen_ids,
                "screenCount": cur_wave_screen_ids.len(),
            }));
            cur_wave_clusters = Vec::new();
            cur_wave_screen_ids = Vec::new();
            cur_wave_names = Vec::new();
        }
        cur_wave_clusters.push(pid);
        cur_wave_names.push(pname);
        cur_wave_screen_ids.extend(sids);
    }
    if !cur_wave_clusters.is_empty() {
        waves.push(json!({
            "waveIndex": waves.len() + 1,
            "title": format!("Đợt {}: {}", waves.len() + 1, cur_wave_names.join(" + ")),
            "primaryIds": cur_wave_clusters,
            "screenIds": cur_wave_screen_ids,
            "screenCount": cur_wave_screen_ids.len(),
        }));
    }

    Ok(json!({
        "ok": true,
        "totalScreens": fps.len(),
        "clusterCount": clusters_json.len(),
        "suggestedVariantCount": suggested_variant_count,
        "messyNameScreenIds": messy_ids,
        "clusters": clusters_json,
        "assignments": assignments,
        "waves": waves,
    }))
}

fn collect_design_tokens_from_ir(
    node: &Value,
    screen_id: &str,
    colors: &mut BTreeMap<String, usize>,
    fonts: &mut BTreeMap<String, usize>,
    radii: &mut BTreeMap<String, usize>,
    shadows: &mut BTreeMap<String, usize>,
    comp_screens: &mut HashMap<String, HashSet<String>>,
    depth: usize,
) {
    if depth > 10 {
        return;
    }
    let Some(obj) = node.as_object() else { return };

    // Track repeated named components / blocks across screens
    if depth >= 1 && depth <= 5 {
        if let Some(ntype) = obj.get("type").and_then(Value::as_str) {
            if matches!(ntype, "INSTANCE" | "COMPONENT" | "COMPONENT_SET" | "FRAME") {
                if let Some(name) = obj.get("name").and_then(Value::as_str) {
                    let trimmed = name.trim();
                    if trimmed.len() >= 3 && trimmed.len() <= 50 && !is_messy_screen_name(trimmed) {
                        comp_screens
                            .entry(trimmed.to_string())
                            .or_default()
                            .insert(screen_id.to_string());
                    }
                }
            }
        }
    }

    if let Some(css) = obj.get("css").and_then(Value::as_object) {
        for key in ["color", "background", "background-color", "border-color"] {
            if let Some(val) = css.get(key).and_then(Value::as_str) {
                let v = val.trim();
                if v.starts_with('#') || v.starts_with("rgb") {
                    *colors.entry(v.to_string()).or_insert(0) += 1;
                }
            }
        }
        if let Some(r) = css.get("border-radius").and_then(Value::as_str) {
            let v = r.trim();
            if !v.is_empty() && v != "0" && v != "0px" {
                *radii.entry(v.to_string()).or_insert(0) += 1;
            }
        }
        if let Some(sh) = css.get("box-shadow").and_then(Value::as_str) {
            let v = sh.trim();
            if !v.is_empty() && v != "none" {
                *shadows.entry(v.to_string()).or_insert(0) += 1;
            }
        }
        let fam = css.get("font-family").and_then(Value::as_str).unwrap_or("").trim();
        let sz = css.get("font-size").and_then(Value::as_str).unwrap_or("").trim();
        let wt = css.get("font-weight").and_then(Value::as_str).unwrap_or("").trim();
        let lh = css.get("line-height").and_then(Value::as_str).unwrap_or("").trim();
        if !sz.is_empty() {
            let sig = format!(
                "{} / {} / w{}{}",
                if fam.is_empty() { "inherit" } else { fam },
                sz,
                if wt.is_empty() { "400" } else { wt },
                if lh.is_empty() { String::new() } else { format!(" / lh {lh}") }
            );
            *fonts.entry(sig).or_insert(0) += 1;
        }
    }

    if let Some(Value::Array(children)) = obj.get("children") {
        for ch in children {
            collect_design_tokens_from_ir(
                ch,
                screen_id,
                colors,
                fonts,
                radii,
                shadows,
                comp_screens,
                depth + 1,
            );
        }
    }
}

/// Aggregates design tokens & repeated components across ALL screens in a feature
/// and writes `<taskDir>/docs/shared-tokens.md`.
pub fn compile_shared_tokens_md(tasks_dir: &Path, task: &Value) -> Result<(PathBuf, Value)> {
    let tid = task_id_of(task);
    let out_path = task_dir(tasks_dir, &tid)?.join("docs").join("shared-tokens.md");
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let screens = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut colors: BTreeMap<String, usize> = BTreeMap::new();
    let mut fonts: BTreeMap<String, usize> = BTreeMap::new();
    let mut radii: BTreeMap<String, usize> = BTreeMap::new();
    let mut shadows: BTreeMap<String, usize> = BTreeMap::new();
    let mut comp_screens: HashMap<String, HashSet<String>> = HashMap::new();
    let mut scanned_screens = 0usize;

    for s in &screens {
        let sid = js::tpl(s.get("id"));
        if let Ok(s_dir) = screen_dir(tasks_dir, &tid, &sid) {
            let ir_path = s_dir.join("design-ir.json");
            if let Ok(raw) = std::fs::read_to_string(&ir_path) {
                if let Ok(ir) = serde_json::from_str::<Value>(&raw) {
                    scanned_screens += 1;
                    collect_design_tokens_from_ir(
                        &ir,
                        &sid,
                        &mut colors,
                        &mut fonts,
                        &mut radii,
                        &mut shadows,
                        &mut comp_screens,
                        0,
                    );
                }
            }
        }
    }

    let sort_top = |m: &BTreeMap<String, usize>, limit: usize| -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = m.iter().map(|(k, &c)| (k.clone(), c)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(limit);
        v
    };

    let top_colors = sort_top(&colors, 24);
    let top_fonts = sort_top(&fonts, 16);
    let top_radii = sort_top(&radii, 12);
    let top_shadows = sort_top(&shadows, 8);

    let mut repeated_comps: Vec<(String, usize)> = comp_screens
        .into_iter()
        .filter(|(_, set)| set.len() >= 2)
        .map(|(k, set)| (k, set.len()))
        .collect();
    repeated_comps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    repeated_comps.truncate(20);

    let mut md = vec![
        format!("# Shared Design Tokens — {}", js::or_str(task.get("title"), "Feature")),
        format!(
            "> Tự động tổng hợp từ {scanned_screens} màn hình Figma để đảm bảo 100% thống nhất token SCSS & Component dùng chung."
        ),
        String::new(),
        "## 1. Bảng màu chuẩn (Colors)".to_string(),
    ];
    if top_colors.is_empty() {
        md.push("- (Chưa có dữ liệu màu trong design-ir.json)".into());
    } else {
        for (c, n) in &top_colors {
            md.push(format!("- `{c}` ({n} lượt dùng)"));
        }
    }

    md.push(String::new());
    md.push("## 2. Thang Typography".to_string());
    if top_fonts.is_empty() {
        md.push("- (Chưa có dữ liệu font)".into());
    } else {
        for (f, n) in &top_fonts {
            md.push(format!("- `{f}` ({n} node)"));
        }
    }

    md.push(String::new());
    md.push("## 3. Bo góc (Border Radius) & Đổ bóng (Shadow)".to_string());
    if !top_radii.is_empty() {
        let r_line = top_radii
            .iter()
            .map(|(r, n)| format!("`{r}` ({n})"))
            .collect::<Vec<_>>()
            .join(", ");
        md.push(format!("- **Border radius**: {r_line}"));
    }
    for (sh, n) in &top_shadows {
        md.push(format!("- **Shadow**: `{sh}` ({n})"));
    }

    md.push(String::new());
    md.push("## 4. Component lặp lại giữa nhiều màn (Ưu tiên tách Shared Component)".to_string());
    if repeated_comps.is_empty() {
        md.push("- (Chưa phát hiện component trùng tên trên ≥ 2 màn)".into());
    } else {
        for (name, cnt) in &repeated_comps {
            md.push(format!("- `{name}` — xuất hiện ở **{cnt} màn hình**"));
        }
    }
    md.push(String::new());

    std::fs::write(&out_path, md.join("\n"))?;

    let summary = json!({
        "ok": true,
        "path": path_str(&out_path),
        "scannedScreens": scanned_screens,
        "colorCount": top_colors.len(),
        "fontCount": top_fonts.len(),
        "radiusCount": top_radii.len(),
        "repeatedComponentsCount": repeated_comps.len(),
        "topColors": top_colors.into_iter().take(12).map(|(k, c)| json!({"value": k, "count": c})).collect::<Vec<_>>(),
        "repeatedComponents": repeated_comps.into_iter().take(12).map(|(k, c)| json!({"name": k, "screenCount": c})).collect::<Vec<_>>(),
    });

    Ok((out_path, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn auto_clusters_16_screens_into_4_primaries_and_balanced_waves() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path();
        let mut screens = Vec::new();
        let groups = [
            ("Danh sách nhân sự", ["Mặc định", "Trống (Empty)", "Đang lọc", "Chọn hàng loạt"]),
            ("Thêm nhân sự", ["Mặc định", "Lỗi validate", "Đạt giới hạn", "Đang lưu"]),
            ("Cài đặt gói cước", ["Mặc định", "Gói hiện tại", "Nâng cấp", "Hết hạn"]),
            ("Modal xác nhận", ["Mặc định", "Cấp danh thiếp", "Thu hồi", "Xoá nhân sự"]),
        ];
        let mut idx = 1;
        for (base, states) in groups {
            for st in states {
                let sid = format!("scr-{idx}");
                screens.push(json!({
                    "id": sid,
                    "name": format!("{base} / {st}"),
                    "meta": { "width": 1440, "height": 900 },
                }));
                idx += 1;
            }
        }
        let task = json!({
            "id": "feat-cluster-16",
            "title": "16 Screen Test",
            "screens": screens,
        });

        let res = auto_cluster_screens(tasks_dir, &task).unwrap();
        assert_eq!(res["totalScreens"].as_u64(), Some(16));
        assert_eq!(res["clusterCount"].as_u64(), Some(4));
        assert_eq!(res["suggestedVariantCount"].as_u64(), Some(12));
        // 4 clusters × 4 screens each -> 4 waves (cap 6 screens/wave)
        assert!(res["waves"].as_array().unwrap().len() >= 2);
    }

    #[test]
    fn flags_messy_frame_names_and_extracts_shared_tokens() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path();
        for sid in ["scr-1", "scr-2"] {
            let sdir = tasks_dir.join("feat-tok").join("screens").join(sid);
            std::fs::create_dir_all(&sdir).unwrap();
            let ir = json!({
                "name": "Page",
                "type": "FRAME",
                "css": { "background": "#FFFFFF" },
                "children": [
                    {
                        "name": "FilterBar",
                        "type": "INSTANCE",
                        "css": { "border-radius": "12px", "color": "#1D1D1D", "font-size": "14px", "font-weight": "600" }
                    }
                ]
            });
            std::fs::write(sdir.join("design-ir.json"), serde_json::to_string(&ir).unwrap()).unwrap();
        }
        let task = json!({
            "id": "feat-tok",
            "title": "Tok Test",
            "screens": [
                { "id": "scr-1", "name": "Frame 427319", "meta": { "width": 1440, "height": 900 } },
                { "id": "scr-2", "name": "Employee List", "meta": { "width": 1440, "height": 900 } }
            ]
        });
        let cluster = auto_cluster_screens(tasks_dir, &task).unwrap();
        assert_eq!(
            cluster["messyNameScreenIds"].as_array().unwrap(),
            &vec![json!("scr-1")]
        );
        let (path, summary) = compile_shared_tokens_md(tasks_dir, &task).unwrap();
        assert!(path.is_file());
        assert_eq!(summary["scannedScreens"].as_u64(), Some(2));
        assert_eq!(summary["repeatedComponentsCount"].as_u64(), Some(1));
    }

    #[test]
    fn clusters_by_figma_section_and_detects_prototype_overlay_trigger() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path();
        let task = json!({
            "id": "feat-proto",
            "title": "Quản lý gói",
            "screens": [
                {
                    "id": "scr-main",
                    "name": "S01 · Bảng hạn mức",
                    "meta": {
                        "nodeId": "10:1",
                        "sectionName": "Quản lý gói",
                        "width": 1440,
                        "height": 1024,
                        "prototypeLinks": [
                            {
                                "triggerNodeName": "BtnViewDetail",
                                "triggerText": "Xem chi tiết",
                                "triggerType": "ON_CLICK",
                                "navigation": "OVERLAY",
                                "destinationNodeId": "10:3",
                                "destinationNodeName": "Modal chi tiết gói"
                            }
                        ]
                    }
                },
                {
                    "id": "scr-empty",
                    "name": "AF02 · Không có Addon",
                    "meta": {
                        "nodeId": "10:2",
                        "sectionName": "Quản lý gói",
                        "width": 1440,
                        "height": 1024
                    }
                },
                {
                    "id": "scr-modal",
                    "name": "Modal chi tiết gói",
                    "meta": {
                        "nodeId": "10:3",
                        "width": 640,
                        "height": 480
                    }
                }
            ]
        });

        let res = auto_cluster_screens(tasks_dir, &task).unwrap();
        assert_eq!(res["clusterCount"].as_u64(), Some(1));
        assert_eq!(res["clusters"][0]["primaryName"].as_str(), Some("Quản lý gói"));
        let assigns = res["assignments"].as_array().unwrap();
        let modal_a = assigns.iter().find(|a| a["screenId"] == "scr-modal").unwrap();
        assert_eq!(modal_a["frameRole"].as_str(), Some("component"));
        assert_eq!(modal_a["screenName"].as_str(), Some("Quản lý gói"));
        assert_eq!(modal_a["displayCondition"].as_str(), Some("Khi bấm \"Xem chi tiết\""));
    }

    #[test]
    fn groups_modals_filters_and_empty_states_into_clean_hierarchy() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path();
        let tid = "feat-23";

        let write_ir = |sid: &str, ir: Value| {
            let d = tasks_dir.join(tid).join("screens").join(sid);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("design-ir.json"), serde_json::to_string(&ir).unwrap()).unwrap();
        };

        // Shared sidebar chrome across desktop screens
        let chrome = || {
            json!([
                { "name": "Sidebar", "children": [{ "text": "Quản lý tài khoản" }, { "text": "Quản lý gói" }] },
                { "name": "Header", "children": [{ "text": "Tammi OA" }] }
            ])
        };

        // S02 History screens + Filter component + small Dropdown fragment
        write_ir("s2-1", json!({ "name": "S02", "children": [chrome(), { "name": "Body", "children": [{ "text": "Lịch sử gói" }, { "text": "Mã đơn hàng" }, { "text": "Chu kỳ" }] }] }));
        write_ir("s2-empty", json!({ "name": "S02-A", "children": [chrome(), { "name": "Body", "children": [{ "text": "Lịch sử gói" }, { "text": "Chưa có lịch sử đăng ký gói" }] }] }));
        write_ir("s2-filter", json!({ "name": "S02", "children": [chrome(), { "name": "Body", "children": [{ "text": "Lịch sử gói" }, { "text": "Bộ lọc" }, { "text": "Áp dụng" }, { "text": "Xoá lọc" }] }] }));
        write_ir("s2-cal", json!({ "name": "S02 Cal", "children": [chrome(), { "name": "Calendar", "children": [{ "text": "Lịch sử gói" }, { "text": "Bộ lọc" }, { "text": "Áp dụng" }] }] }));
        write_ir("s2-dd", json!({ "name": "Dropdown", "children": [{ "text": "Loại gói" }, { "text": "Tất cả" }, { "text": "Chính" }] }));

        // S01 Quota screens + 3 Modal overlay frames + copy-pasted empty state
        write_ir("s1-1", json!({ "name": "S01", "children": [chrome(), { "name": "Body", "children": [{ "text": "Quản lý hạn mức" }, { "text": "Gói OA Plus" }, { "text": "OA Chat" }, { "text": "Tiện ích số" }] }] }));
        write_ir("s1-noaddon", json!({ "name": "AF02", "children": [chrome(), { "name": "Body", "children": [{ "text": "Quản lý hạn mức" }, { "text": "Gói OA Plus" }, { "text": "OA Chat" }, { "text": "Tiện ích số" }] }] }));
        write_ir("s1-empty", json!({ "name": "S01", "children": [chrome(), { "name": "Body", "children": [{ "text": "Quản lý hạn mức" }, { "text": "Bạn chưa có gói nào" }] }] }));
        write_ir("s1-mod1", json!({ "name": "S01 Modal", "children": [chrome(), { "name": "Body", "children": [{ "text": "Quản lý hạn mức" }, { "text": "Gói OA Plus" }] }, { "name": "Overlay", "css": { "position": "absolute", "background": "rgba(27, 27, 27, 0.60)" }, "children": [{ "text": "Bài viết trang OA" }, { "text": "Gói bài viết - BV123" }] }] }));
        write_ir("s1-mod2", json!({ "name": "AF03", "children": [chrome(), { "name": "Body", "children": [{ "text": "Quản lý hạn mức" }, { "text": "Gói OA Plus" }] }, { "name": "Overlay", "css": { "position": "absolute", "background": "rgba(27, 27, 27, 0.60)" }, "children": [{ "text": "Bài viết trang OA" }, { "text": "Hết hạn" }] }] }));
        write_ir("s1-mod3", json!({ "name": "Popup", "children": [{ "name": "DialogCard", "css": { "position": "absolute", "width": "673px" }, "children": [{ "text": "Bài viết trang OA" }, { "text": "Gói bài viết - BV123" }] }] }));

        let task = json!({
            "id": tid,
            "title": "Quản lý gói",
            "screens": [
                { "id": "s2-1", "name": "S02 · Lịch sử gói", "meta": { "nodeName": "S02 · Lịch sử gói", "width": 1440, "height": 942 } },
                { "id": "s2-empty", "name": "S02-A · Chưa có lịch sử", "meta": { "nodeName": "S02-A · Chưa có lịch sử", "width": 1440, "height": 942 } },
                { "id": "s2-filter", "name": "S02 · Lịch sử gói", "meta": { "nodeName": "S02 · Lịch sử gói", "width": 1440, "height": 942 } },
                { "id": "s2-dd", "name": "Dropdown", "meta": { "nodeName": "Dropdown", "width": 245, "height": 56 } },
                { "id": "s2-cal", "name": "S02 · Lịch sử gói - hiển thị bộ lọc ngày", "meta": { "nodeName": "S02 · Lịch sử gói - hiển thị bộ lọc ngày", "width": 1440, "height": 942 } },
                { "id": "s1-1", "name": "S01 · Quản lý gói — Bảng hạn mức sử dụng - thu gọn - mặc định", "meta": { "nodeName": "S01 · Quản lý gói — Bảng hạn mức sử dụng - thu gọn - mặc định", "width": 1440, "height": 1729 } },
                { "id": "s1-mod1", "name": "S01 · Quản lý gói — Bảng hạn mức sử dụng - View chi tiết", "meta": { "nodeName": "S01 · Quản lý gói — Bảng hạn mức sử dụng - View chi tiết", "width": 1440, "height": 1024 } },
                { "id": "s1-mod2", "name": "AF03 - Addon đã hết hạn", "meta": { "nodeName": "AF03 - Addon đã hết hạn", "width": 1440, "height": 1024 } },
                { "id": "s1-noaddon", "name": "AF02 · Không có Addon", "meta": { "nodeName": "AF02 · Không có Addon", "width": 1440, "height": 1543 } },
                { "id": "s1-mod3", "name": "View chi tiết - add on hết hạn", "meta": { "nodeName": "View chi tiết - add on hết hạn", "width": 1440, "height": 1025 } },
                { "id": "s1-empty", "name": "S01 · Quản lý gói — Bảng hạn mức sử dụng - thu gọn - mặc định", "meta": { "nodeName": "S01 · Quản lý gói — Bảng hạn mức sử dụng - thu gọn - mặc định", "width": 1440, "height": 942 } }
            ]
        });

        let res = auto_cluster_screens(tasks_dir, &task).unwrap();
        assert_eq!(res["clusterCount"].as_u64(), Some(2), "Expected 2 primary screens:\n{res}");
        let assigns = res["assignments"].as_array().unwrap();
        let find = |id: &str| assigns.iter().find(|a| a["screenId"] == id).unwrap();

        // S02 Filter + Dropdown + Calendar all grouped into ONE component "Bộ lọc"
        assert_eq!(find("s2-1")["frameRole"], "screen");
        assert_eq!(find("s2-filter")["componentName"], "Bộ lọc");
        assert_eq!(find("s2-cal")["componentName"], "Bộ lọc");
        assert_eq!(find("s2-dd")["componentName"], "Bộ lọc");
        assert_ne!(find("s2-dd")["frameRole"], "responsive", "245x56 Dropdown must NOT be misclassified as responsive");

        // S01 primary is s1-1 (filled default), s1-empty detected as Empty, s1-noaddon attached to S01
        assert_eq!(find("s1-1")["frameRole"], "screen");
        assert_eq!(find("s1-empty")["stateLabel"], "Trống (Empty)");
        assert_eq!(find("s1-noaddon")["parentScreenId"], "s1-1");

        // All 3 S01 modal frames (including AF03 and centered card s1-mod3) grouped into ONE "Modal chi tiết"
        assert_eq!(find("s1-mod1")["frameRole"], "component");
        assert_eq!(find("s1-mod1")["componentName"], "Modal chi tiết");
        assert_eq!(find("s1-mod2")["componentName"], "Modal chi tiết");
        assert_eq!(find("s1-mod2")["parentScreenId"], "s1-mod1");
        assert_eq!(find("s1-mod3")["componentName"], "Modal chi tiết");
        assert_eq!(find("s1-mod3")["parentScreenId"], "s1-mod1");
    }
}
