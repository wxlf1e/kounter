//! Sổ tay Nghiệp vụ 2 bước (Business Handbook) — `<taskDir>/bizflow/handbook.json`.
//!
//! Pipeline:
//! 1. Stage 1 (`Tổng hợp TLNV + API + Figma`): đọc TLNV (`.md/.txt/.docx/.pdf`), tài liệu API
//!    (`.md/.pdf/.txt/.docx/.json/.yaml`) & Figma manifest (`task.screens`) -> AI chỉ đọc ->
//!    bóc tách màn hình, logic hiển thị UI, thao tác (`on_load`/`user_action`), API + vùng UI,
//!    nhánh phản hồi BE & điểm cần làm rõ (`tlnv`, `api_vs_tlnv`, `figma_vs_tlnv`, `api_vs_figma`).
//! 2. Stage 2 (`Ghép Code & API`): kết hợp Knowledge Graph (`bugfix_graph`) + Component Inspector
//!    (`component_inspector`) -> AI chỉ đọc -> gắn `codeRef`, `apis` + `fields`, kiểm tra
//!    `responseBehaviors` + `edgeCases`, phát hiện `codeDeviations` & `gaps` (`source: "code_diff"`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::bugfix_graph::{build_feature_code_graph, discover_feature_dirs, resolve_default_scope_dir};
use crate::component_inspector::inspect_component;
use crate::prompts::{clean_tlnv_markdown, read_doc_source, DocReadResult};
use crate::tasks::{obj_mut, screen_dir, task_dir, task_id_of};
use crate::util::{self, js};

pub const SCHEMA_VERSION: u32 = 2;
const MAX_TLNV_TOTAL_BYTES: usize = 36 * 1024;
const MAX_API_TOTAL_BYTES: usize = 36 * 1024;
const MAX_FIGMA_MANIFEST_BYTES: usize = 16 * 1024;
const MAX_GROUNDING_BYTES: usize = 28 * 1024;
const MAX_EXISTING_CONTEXT_BYTES: usize = 36 * 1024;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_direction() -> String {
    "both".to_string()
}

fn default_phase() -> String {
    "user_action".to_string()
}

fn default_behavior_status() -> String {
    "spec_only".to_string()
}

fn default_edge_status() -> String {
    "tlnv_only".to_string()
}

fn default_severity() -> String {
    "medium".to_string()
}

fn default_gap_source() -> String {
    "tlnv".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookSource {
    pub name: String,
    pub abs_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookFieldMapping {
    pub ui_label: String,
    pub api_field: String,
    pub direction: String, // "request" | "response" | "both"
    pub ui_target: String, // Vùng UI / control nhận hoặc gửi dữ liệu
    pub note: String,
}

impl Default for HandbookFieldMapping {
    fn default() -> Self {
        Self {
            ui_label: String::new(),
            api_field: String::new(),
            direction: default_direction(),
            ui_target: String::new(),
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookResponseBehavior {
    pub condition: String,
    pub ui_handling: String,
    pub status: String, // "spec_only" | "ok" | "missing" | "mismatch"
    pub actual_in_code: Option<String>,
}

impl Default for HandbookResponseBehavior {
    fn default() -> Self {
        Self {
            condition: String::new(),
            ui_handling: String::new(),
            status: default_behavior_status(),
            actual_in_code: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookActionApi {
    pub method: String,
    pub endpoint: String,
    pub purpose: String,
    pub code_ref: Option<String>,
    pub fields: Vec<HandbookFieldMapping>,
    pub response_behaviors: Vec<HandbookResponseBehavior>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookEdgeCase {
    pub scenario: String,
    pub expected_by_tlnv: String,
    pub actual_in_code: Option<String>,
    pub status: String, // "tlnv_only" | "ok" | "missing" | "mismatch"
}

impl Default for HandbookEdgeCase {
    fn default() -> Self {
        Self {
            scenario: String::new(),
            expected_by_tlnv: String::new(),
            actual_in_code: None,
            status: default_edge_status(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookDeviation {
    pub description: String,
    pub tlnv_says: String,
    pub code_does: String,
    pub code_ref: Option<String>,
    pub severity: String, // "high" | "medium"
}

impl Default for HandbookDeviation {
    fn default() -> Self {
        Self {
            description: String::new(),
            tlnv_says: String::new(),
            code_does: String::new(),
            code_ref: None,
            severity: default_severity(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookAction {
    pub id: String,
    pub name: String,
    pub phase: String, // "on_load" | "user_action" | "background"
    pub trigger: String,
    pub code_ref: Option<String>,
    pub rules: Vec<String>,
    pub apis: Vec<HandbookActionApi>,
    pub edge_cases: Vec<HandbookEdgeCase>,
    pub code_deviations: Vec<HandbookDeviation>,
}

impl Default for HandbookAction {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            phase: default_phase(),
            trigger: String::new(),
            code_ref: None,
            rules: Vec::new(),
            apis: Vec::new(),
            edge_cases: Vec::new(),
            code_deviations: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookScreen {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub route: Option<String>,
    pub component_file: Option<String>,
    pub figma_screen_names: Vec<String>,
    pub ui_display_rules: Vec<String>,
    pub actions: Vec<HandbookAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookGap {
    pub id: String,
    pub severity: String, // "high" | "medium"
    pub category: String,
    pub title: String,
    pub detail: String,
    pub screen_id: Option<String>,
    pub action_id: Option<String>,
    pub question_for_team: String,
    pub source: String, // "tlnv" | "api_vs_tlnv" | "figma_vs_tlnv" | "api_vs_figma" | "code_diff"
    pub resolved: bool,
    pub resolution_note: String,
}

impl Default for HandbookGap {
    fn default() -> Self {
        Self {
            id: String::new(),
            severity: default_severity(),
            category: String::new(),
            title: String::new(),
            detail: String::new(),
            screen_id: None,
            action_id: None,
            question_for_team: String::new(),
            source: default_gap_source(),
            resolved: false,
            resolution_note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BusinessHandbook {
    pub schema_version: u32,
    pub feature_name: String,
    pub summary: String,
    pub tlnv_sources: Vec<HandbookSource>,
    pub api_sources: Vec<HandbookSource>,
    pub figma_screens: Vec<String>,
    pub feature_scope: String,
    pub summarized_at: Option<String>,
    pub mapped_at: Option<String>,
    pub repo_branch: Option<String>,
    pub repo_head: Option<String>,
    pub screens: Vec<HandbookScreen>,
    pub gaps: Vec<HandbookGap>,
}

impl Default for BusinessHandbook {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            feature_name: String::new(),
            summary: String::new(),
            tlnv_sources: Vec::new(),
            api_sources: Vec::new(),
            figma_screens: Vec::new(),
            feature_scope: String::new(),
            summarized_at: None,
            mapped_at: None,
            repo_branch: None,
            repo_head: None,
            screens: Vec::new(),
            gaps: Vec::new(),
        }
    }
}

fn extract_balanced_json_object(src: &str, start_brace: usize) -> Option<&str> {
    let bytes = src.as_bytes();
    if bytes.get(start_brace) != Some(&b'{') {
        return None;
    }
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut i = start_brace;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return src.get(start_brace..=i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_fenced_json_candidates(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = src[search_from..].find("```") {
        let fence_start = search_from + rel;
        let after_ticks = fence_start + 3;
        let line_end = src[after_ticks..]
            .find('\n')
            .map(|n| after_ticks + n)
            .unwrap_or(src.len());
        let tag = src[after_ticks..line_end].trim().to_string();
        let body_start = if line_end < src.len() { line_end + 1 } else { line_end };
        if let Some(brace_rel) = src[body_start..].find('{') {
            let obj_start = body_start + brace_rel;
            let between = src[body_start..obj_start].trim();
            if between.is_empty() {
                if let Some(json_slice) = extract_balanced_json_object(src, obj_start) {
                    out.push((tag, json_slice.to_string()));
                    search_from = obj_start + json_slice.len();
                    continue;
                }
            }
        }
        search_from = after_ticks;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn clip_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn run_git_raw(repo_root: &Path, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("git");
    util::no_window(&mut cmd);
    cmd.current_dir(repo_root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    match cmd.output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string(),
        _ => String::new(),
    }
}

fn run_git_quick(repo_root: &Path, args: &[&str]) -> String {
    run_git_raw(repo_root, args).trim().to_string()
}

fn collect_git_touched_lite(repo_root: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    for args in [
        vec!["diff", "--name-only", "HEAD"],
        vec!["diff", "--cached", "--name-only"],
        vec!["log", "-n", "8", "--name-only", "--pretty=format:"],
    ] {
        let out = run_git_quick(repo_root, &args);
        for line in out.lines() {
            let clean = line.trim().replace('\\', "/");
            if !clean.is_empty() {
                set.insert(clean);
            }
        }
    }
    set
}

fn git_branch_and_head(repo_root: &Path) -> (Option<String>, Option<String>) {
    if !repo_root.is_dir() {
        return (None, None);
    }
    let branch_raw = run_git_quick(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let head_raw = run_git_quick(repo_root, &["rev-parse", "--short", "HEAD"]);
    let branch = if branch_raw.is_empty() {
        None
    } else {
        Some(branch_raw)
    };
    let head = if head_raw.is_empty() {
        None
    } else {
        Some(head_raw)
    };
    (branch, head)
}

fn task_doc_sources(task: &Value, key: &str) -> Vec<HandbookSource> {
    task.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let abs_path = js::tpl(f.get("absPath"));
                    if abs_path.is_empty() {
                        return None;
                    }
                    let mut name = js::tpl(f.get("name"));
                    if name.is_empty() {
                        name = Path::new(&abs_path)
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| abs_path.clone());
                    }
                    Some(HandbookSource { name, abs_path })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn task_tlnv_sources(task: &Value) -> Vec<HandbookSource> {
    task_doc_sources(task, "tlnvFiles")
}

fn task_api_sources(task: &Value) -> Vec<HandbookSource> {
    task_doc_sources(task, "apiFiles")
}

fn is_structured_api_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "json" | "yaml" | "yml")
}

fn format_doc_sources_clipped(
    sources: &[HandbookSource],
    total_budget: usize,
    allow_structured_api: bool,
) -> (String, usize) {
    let mut remaining = total_budget;
    let mut blocks = Vec::new();
    let mut usable_count = 0usize;

    for (idx, src) in sources.iter().enumerate() {
        let p = Path::new(&src.abs_path);
        match read_doc_source(p, allow_structured_api) {
            DocReadResult::Unreadable => {
                blocks.push(format!(
                    "### Nguồn {}: {}\n- Đường dẫn: `{}`\n- Trạng thái: Không đọc được định dạng hoặc file không tồn tại.\n",
                    idx + 1,
                    src.name,
                    src.abs_path
                ));
            }
            DocReadResult::ScannedEmpty => {
                usable_count += 1;
                blocks.push(format!(
                    "### Nguồn {}: {}\n- Đường dẫn: `{}`\n- Trạng thái: File PDF dạng ảnh/scan (không trích xuất được lớp text trực tiếp). Hãy dùng công cụ đọc trực tiếp file gốc tại đường dẫn trên nếu agent hỗ trợ đọc PDF/ảnh.\n",
                    idx + 1,
                    src.name,
                    src.abs_path
                ));
            }
            DocReadResult::Text(raw) => {
                usable_count += 1;
                let clean = if is_structured_api_ext(p) {
                    raw.trim().to_string()
                } else {
                    clean_tlnv_markdown(&raw)
                };
                if remaining == 0 {
                    blocks.push(format!(
                        "### Nguồn {}: {}\n- Đường dẫn: `{}`\n_(Đã chạm giới hạn dung lượng ngữ cảnh — hãy đọc trực tiếp file gốc theo đường dẫn trên nếu cần chi tiết)_\n",
                        idx + 1,
                        src.name,
                        src.abs_path
                    ));
                    continue;
                }
                let clipped = clip_utf8_bytes(&clean, remaining);
                let was_clipped = clipped.len() < clean.len();
                remaining = remaining.saturating_sub(clipped.len());
                let suffix = if was_clipped {
                    format!(
                        "\n... (đã cắt bớt để giữ prompt gọn; xem đầy đủ tại `{}`)",
                        src.abs_path
                    )
                } else {
                    String::new()
                };
                blocks.push(format!(
                    "### Nguồn {}: {}\n- Đường dẫn: `{}`\n\n{}{}\n",
                    idx + 1,
                    src.name,
                    src.abs_path,
                    clipped,
                    suffix
                ));
            }
        }
    }

    (blocks.join("\n"), usable_count)
}

fn task_figma_screens_summary(tasks_dir: &Path, task: &Value) -> Vec<Value> {
    let task_id = task_id_of(task);
    task.get("screens")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let id = js::trim_str(s.get("id"));
                    if id.is_empty() {
                        return None;
                    }
                    let screen_name = js::trim_str(s.get("screenName"));
                    let fallback_name = js::trim_str(s.get("name"));
                    let name = if !screen_name.is_empty() {
                        screen_name
                    } else if !fallback_name.is_empty() {
                        fallback_name
                    } else {
                        id.clone()
                    };
                    let frame_role = js::or_str(s.get("frameRole"), "screen");
                    let parent_screen_id = js::trim_str(s.get("parentScreenId"));
                    let state_of_screen_id = js::trim_str(s.get("stateOfScreenId"));
                    let state_label = js::trim_str(s.get("stateLabel"));
                    let included = s.get("included").and_then(Value::as_bool).unwrap_or(true);
                    let route_hint = js::trim_str(s.get("routeHint"));
                    let display_condition = js::trim_str(s.get("displayCondition"));
                    let notes = js::trim_str(s.get("notes"));

                    let sdir = screen_dir(tasks_dir, &task_id, &id).ok();
                    let has_ref_disk = sdir
                        .as_ref()
                        .map(|d| d.join("reference.png").is_file())
                        .unwrap_or(false);
                    let has_summary_disk = sdir
                        .as_ref()
                        .map(|d| d.join("design-summary.md").is_file())
                        .unwrap_or(false);

                    Some(json!({
                        "id": id,
                        "name": name,
                        "frameRole": frame_role,
                        "parentScreenId": if parent_screen_id.is_empty() { Value::Null } else { json!(parent_screen_id) },
                        "stateOfScreenId": if state_of_screen_id.is_empty() { Value::Null } else { json!(state_of_screen_id) },
                        "stateLabel": state_label,
                        "included": included,
                        "routeHint": route_hint,
                        "displayCondition": display_condition,
                        "notes": notes,
                        "hasReferencePng": has_ref_disk || js::truthy(s.get("hasReferencePng")),
                        "hasDesignSummary": has_summary_disk,
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn format_figma_manifest(tasks_dir: &Path, task: &Value, total_budget: usize) -> (String, Vec<String>) {
    let task_id = task_id_of(task);
    let raw_screens = task.get("screens").and_then(Value::as_array).cloned().unwrap_or_default();
    if raw_screens.is_empty() {
        return (String::new(), Vec::new());
    }

    struct FigmaEntry {
        idx: usize,
        id: String,
        screen_group_key: String,
        display_name: String,
        frame_role: String,
        included: bool,
        state_label: String,
        route_hint: String,
        display_condition: String,
        notes: String,
        summary_path: Option<PathBuf>,
        ref_path: Option<PathBuf>,
    }

    let mut entries: Vec<FigmaEntry> = Vec::new();
    let mut screen_names: Vec<String> = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    for (idx, s) in raw_screens.iter().enumerate() {
        let id = js::trim_str(s.get("id"));
        if id.is_empty() {
            continue;
        }
        let sname = js::trim_str(s.get("screenName"));
        let screen_group_key = sname.to_lowercase();
        let fname = js::trim_str(s.get("name"));
        let base_name = if !sname.is_empty() {
            sname
        } else if !fname.is_empty() {
            fname
        } else {
            id.clone()
        };
        let state_label = js::trim_str(s.get("stateLabel"));
        let display_name = if !state_label.is_empty() {
            format!("{base_name} [{state_label}]")
        } else {
            base_name
        };
        if seen_names.insert(display_name.clone()) {
            screen_names.push(display_name.clone());
        }

        let sdir = screen_dir(tasks_dir, &task_id, &id).ok();
        let summary_path = sdir.as_ref().map(|d| d.join("design-summary.md")).filter(|p| p.is_file());
        let ref_path = sdir.as_ref().map(|d| d.join("reference.png")).filter(|p| p.is_file());

        entries.push(FigmaEntry {
            idx,
            id,
            screen_group_key,
            display_name,
            frame_role: js::or_str(s.get("frameRole"), "screen"),
            included: s.get("included").and_then(Value::as_bool).unwrap_or(true),
            state_label,
            route_hint: js::trim_str(s.get("routeHint")),
            display_condition: js::trim_str(s.get("displayCondition")),
            notes: js::trim_str(s.get("notes")),
            summary_path,
            ref_path,
        });
    }

    // Prioritize included primary screens (`frameRole == "screen"`) so large 30+ frame sets keep core screen UI details.
    entries.sort_by_key(|e| {
        let is_primary = e.frame_role.eq_ignore_ascii_case("screen");
        (!e.included, !is_primary, e.idx)
    });

    let mut remaining = total_budget;
    let mut emitted_group_notes: HashSet<String> = HashSet::new();
    let mut blocks: Vec<String> = Vec::new();
    for entry in &entries {
        let mut meta_bits: Vec<String> = vec![format!("role: `{}`", entry.frame_role)];
        if !entry.included {
            meta_bits.push("bỏ chọn (`included: false`)".to_string());
        }
        if !entry.route_hint.is_empty() {
            meta_bits.push(format!("routeHint: `{}`", entry.route_hint));
        }
        if !entry.display_condition.is_empty() {
            meta_bits.push(format!("displayCondition: {}", entry.display_condition));
        }
        if !entry.state_label.is_empty() {
            meta_bits.push(format!("state: `{}`", entry.state_label));
        }

        let mut line = format!("- **{}** (`{}`) — {}", entry.display_name, entry.id, meta_bits.join(" · "));
        if !entry.screen_group_key.is_empty() && emitted_group_notes.insert(entry.screen_group_key.clone()) {
            let group_note = crate::prompts::lookup_screen_group_note(task, &entry.screen_group_key);
            if !group_note.is_empty() {
                line.push_str(&format!(
                    "\n  - Ghi chú chung màn hình: {}",
                    clip_utf8_bytes(&group_note, 300)
                ));
            }
        }
        if !entry.notes.is_empty() {
            let short_note = clip_utf8_bytes(&entry.notes, 240);
            line.push_str(&format!("\n  - Ghi chú Figma: {short_note}"));
        }
        if let Some(rp) = &entry.ref_path {
            line.push_str(&format!("\n  - Ảnh tham chiếu: `{}`", util::path_str(rp)));
        }

        if let Some(sp) = &entry.summary_path {
            let sp_str = util::path_str(sp);
            if remaining > 400 {
                if let Ok(raw_sum) = std::fs::read_to_string(sp) {
                    let per_cap = remaining.min(1200);
                    let snippet = clip_utf8_bytes(raw_sum.trim(), per_cap);
                    if !snippet.is_empty() {
                        remaining = remaining.saturating_sub(snippet.len() + 120);
                        let clipped_tag = if snippet.len() < raw_sum.trim().len() { " (cắt gọn)" } else { "" };
                        line.push_str(&format!(
                            "\n  - Tóm tắt UI Figma{clipped_tag} (`{sp_str}`):\n```markdown\n{snippet}\n```"
                        ));
                    } else {
                        line.push_str(&format!("\n  - File tóm tắt UI: `{sp_str}`"));
                    }
                }
            } else {
                line.push_str(&format!("\n  - File tóm tắt UI: `{sp_str}`"));
            }
        }
        blocks.push(line);
    }

    (blocks.join("\n"), screen_names)
}

fn normalize_direction(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "request" | "req" | "input" => "request".into(),
        "response" | "res" | "output" => "response".into(),
        _ => "both".into(),
    }
}

fn normalize_edge_status(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "ok" | "matched" | "pass" | "done" => "ok".into(),
        "missing" | "absent" => "missing".into(),
        "mismatch" | "partial" | "diff" | "deviation" => "mismatch".into(),
        _ => "tlnv_only".into(),
    }
}

fn normalize_severity(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" | "critical" | "blocker" | "cao" => "high".into(),
        _ => "medium".into(),
    }
}

fn normalize_action_phase(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "on_load" | "onload" | "init" | "load" | "mount" | "vao_man" => "on_load".into(),
        "background" | "polling" | "socket" | "auto" => "background".into(),
        _ => "user_action".into(),
    }
}

fn normalize_behavior_status(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "ok" | "matched" | "pass" | "done" => "ok".into(),
        "missing" | "absent" => "missing".into(),
        "mismatch" | "partial" | "diff" | "deviation" => "mismatch".into(),
        _ => "spec_only".into(),
    }
}

fn normalize_gap_source(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "code_diff" | "codediff" | "code" => "code_diff".into(),
        "api_vs_tlnv" | "tlnv_vs_api" | "api_mismatch" | "api_doc" | "api" => "api_vs_tlnv".into(),
        "figma_vs_tlnv" | "tlnv_vs_figma" | "figma_mismatch" | "figma" => "figma_vs_tlnv".into(),
        "api_vs_figma" | "figma_vs_api" => "api_vs_figma".into(),
        _ => "tlnv".into(),
    }
}

fn next_free_id(prefix: &str, used: &mut HashSet<String>, counter: &mut usize) -> String {
    loop {
        *counter += 1;
        let cand = format!("{prefix}-{}", *counter);
        if used.insert(cand.clone()) {
            return cand;
        }
    }
}

fn normalize_handbook(hb: &mut BusinessHandbook) {
    hb.schema_version = SCHEMA_VERSION;

    let mut used_screens: HashSet<String> = hb
        .screens
        .iter()
        .map(|s| s.id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    let mut used_actions: HashSet<String> = hb
        .screens
        .iter()
        .flat_map(|s| s.actions.iter())
        .map(|a| a.id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    let mut used_gaps: HashSet<String> = hb
        .gaps
        .iter()
        .map(|g| g.id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();

    let mut scr_counter = 0usize;
    let mut act_counter = 0usize;
    let mut gap_counter = 0usize;

    for scr in &mut hb.screens {
        if scr.id.trim().is_empty() {
            scr.id = next_free_id("scr", &mut used_screens, &mut scr_counter);
        } else {
            scr.id = scr.id.trim().to_string();
        }
        for act in &mut scr.actions {
            if act.id.trim().is_empty() {
                act.id = next_free_id("act", &mut used_actions, &mut act_counter);
            } else {
                act.id = act.id.trim().to_string();
            }
            act.phase = normalize_action_phase(&act.phase);
            for api in &mut act.apis {
                let m = api.method.trim();
                if !m.is_empty() {
                    api.method = m.to_ascii_uppercase();
                }
                for f in &mut api.fields {
                    f.direction = normalize_direction(&f.direction);
                }
                for rb in &mut api.response_behaviors {
                    rb.status = normalize_behavior_status(&rb.status);
                }
            }
            for ec in &mut act.edge_cases {
                ec.status = normalize_edge_status(&ec.status);
            }
            for dev in &mut act.code_deviations {
                dev.severity = normalize_severity(&dev.severity);
            }
        }
    }

    for gap in &mut hb.gaps {
        if gap.id.trim().is_empty() {
            gap.id = next_free_id("gap", &mut used_gaps, &mut gap_counter);
        } else {
            gap.id = gap.id.trim().to_string();
        }
        gap.severity = normalize_severity(&gap.severity);
        gap.source = normalize_gap_source(&gap.source);
    }
}

fn titles_overlap_for_gap(a: &str, b: &str) -> bool {
    let a_words: HashSet<String> = a
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_string)
        .collect();
    let b_words: HashSet<String> = b
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_string)
        .collect();
    if a_words.is_empty() || b_words.is_empty() {
        return false;
    }
    let inter = a_words.intersection(&b_words).count();
    inter * 2 >= a_words.len().min(b_words.len())
}

fn merge_resolved_gaps(
    prev: Option<&BusinessHandbook>,
    next: &mut BusinessHandbook,
    allow_id_only_match: bool,
) {
    let Some(prev_hb) = prev else {
        return;
    };
    let carried: Vec<HandbookGap> = prev_hb
        .gaps
        .iter()
        .filter(|g| g.resolved || !g.resolution_note.trim().is_empty())
        .cloned()
        .collect();
    if carried.is_empty() {
        return;
    }

    let mut matched_prev_indices: HashSet<usize> = HashSet::new();
    for ng in &mut next.gaps {
        let found_idx = carried.iter().enumerate().position(|(idx, pg)| {
            if matched_prev_indices.contains(&idx) {
                return false;
            }
            let same_title = !pg.title.trim().is_empty()
                && pg.title.trim().eq_ignore_ascii_case(ng.title.trim())
                && pg.source == ng.source;
            if same_title {
                return true;
            }
            let same_id = !pg.id.trim().is_empty() && pg.id == ng.id;
            same_id && (allow_id_only_match || titles_overlap_for_gap(&pg.title, &ng.title))
        });
        if let Some(idx) = found_idx {
            matched_prev_indices.insert(idx);
            let pg = &carried[idx];
            ng.resolved = pg.resolved;
            if !pg.resolution_note.trim().is_empty() {
                ng.resolution_note = pg.resolution_note.clone();
            }
        }
    }

    // Reassign IDs of unrelated new gaps if they collide with a carried-forward gap ID
    let mut used_ids: HashSet<String> = next
        .gaps
        .iter()
        .map(|g| g.id.clone())
        .filter(|id| !id.is_empty())
        .collect();
    let mut gap_counter = next.gaps.len();

    for (idx, pg) in carried.into_iter().enumerate() {
        if matched_prev_indices.contains(&idx) {
            continue;
        }
        let mut carried_gap = pg;
        if !carried_gap.id.trim().is_empty() && used_ids.contains(&carried_gap.id) {
            if let Some(collider) = next.gaps.iter_mut().find(|g| g.id == carried_gap.id) {
                collider.id = next_free_id("gap", &mut used_ids, &mut gap_counter);
            }
        }
        if carried_gap.id.trim().is_empty() {
            carried_gap.id = next_free_id("gap", &mut used_ids, &mut gap_counter);
        } else {
            used_ids.insert(carried_gap.id.clone());
        }
        next.gaps.push(carried_gap);
    }
}

// ---------------------------------------------------------------------------------------------
// Persistence & API responses
// ---------------------------------------------------------------------------------------------

pub fn handbook_path(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    Ok(task_dir(tasks_dir, task_id)?.join("bizflow").join("handbook.json"))
}

pub fn load(tasks_dir: &Path, task_id: &str) -> Result<Option<BusinessHandbook>> {
    let p = handbook_path(tasks_dir, task_id)?;
    if !p.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&p)?;
    let hb: BusinessHandbook =
        serde_json::from_str(&raw).map_err(|e| anyhow!("handbook.json không hợp lệ: {e}"))?;
    Ok(Some(hb))
}

pub fn save(tasks_dir: &Path, task_id: &str, handbook: &BusinessHandbook) -> Result<PathBuf> {
    let p = handbook_path(tasks_dir, task_id)?;
    let body = serde_json::to_string_pretty(handbook)?;
    util::atomic_write_bytes(&p, body.as_bytes())?;
    Ok(p)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookDriftReport {
    pub changed_files: Vec<String>,
    pub affected_files: Vec<String>,
    pub stale_screen_ids: Vec<String>,
    pub stale_action_ids: Vec<String>,
    pub working_tree_dirty: bool,
}

fn normalize_code_ref_path(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_start_matches('@').trim();
    if s.is_empty() {
        return None;
    }
    if let Some((before_hash, _)) = s.split_once('#') {
        s = before_hash;
    }
    // Strip trailing `:line` or `:line-line` / `:line:col` without breaking Windows drive letters (`C:\...`).
    while let Some((head, tail)) = s.rsplit_once(':') {
        let is_line_suffix = !tail.is_empty()
            && tail.chars().all(|c| c.is_ascii_digit() || c == '-');
        if is_line_suffix && head.len() > 1 {
            s = head;
        } else {
            break;
        }
    }
    let clean = s.trim().replace('\\', "/").trim_start_matches("./").to_string();
    if clean.is_empty() || !clean.contains('.') {
        return None;
    }
    Some(clean)
}

fn path_matches_changed(code_path: &str, changed: &HashSet<String>) -> Option<String> {
    if changed.contains(code_path) {
        return Some(code_path.to_string());
    }
    for ch in changed {
        if ch.ends_with(&format!("/{code_path}")) || code_path.ends_with(&format!("/{ch}")) {
            return Some(ch.clone());
        }
    }
    None
}

/// Computes granular per-screen / per-action Git drift since `hb.repo_head` (including uncommitted edits).
pub fn compute_handbook_file_drift(repo_root: &Path, hb: &BusinessHandbook) -> HandbookDriftReport {
    if !repo_root.is_dir() {
        return HandbookDriftReport::default();
    }

    let mut changed_set: HashSet<String> = HashSet::new();
    let mut working_tree_dirty = false;

    if let Some(prev_head) = hb
        .repo_head
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        let out = run_git_raw(
            repo_root,
            &["-c", "core.quotepath=false", "diff", "--name-only", prev_head, "--"],
        );
        for line in out.lines() {
            let clean = line.trim().replace('\\', "/").trim_start_matches("./").to_string();
            if !clean.is_empty() {
                changed_set.insert(clean);
            }
        }
    }

    let status_out = run_git_raw(
        repo_root,
        &["-c", "core.quotepath=false", "status", "--porcelain", "-uall"],
    );
    for line in status_out.lines() {
        if line.len() < 4 || !line.is_char_boundary(3) {
            continue;
        }
        let prefix = &line[..3];
        if !prefix.is_ascii() || !prefix.ends_with(' ') {
            continue;
        }
        working_tree_dirty = true;
        let raw_path = line.get(3..).unwrap_or("").trim();
        let effective = raw_path
            .rsplit_once(" -> ")
            .map(|(_, dst)| dst)
            .unwrap_or(raw_path)
            .trim_matches('"')
            .replace('\\', "/");
        let clean = effective.trim_start_matches("./").to_string();
        if !clean.is_empty() {
            changed_set.insert(clean);
        }
    }

    let mut affected_set: HashSet<String> = HashSet::new();
    let mut stale_screen_ids: Vec<String> = Vec::new();
    let mut stale_action_ids: Vec<String> = Vec::new();

    for screen in &hb.screens {
        let mut screen_stale = false;
        if let Some(cf) = screen.component_file.as_deref().and_then(normalize_code_ref_path) {
            if let Some(hit) = path_matches_changed(&cf, &changed_set) {
                affected_set.insert(hit);
                screen_stale = true;
            }
        }

        for action in &screen.actions {
            let mut action_stale = false;
            let mut refs: Vec<&str> = Vec::new();
            if let Some(r) = action.code_ref.as_deref() {
                refs.push(r);
            }
            for api in &action.apis {
                if let Some(r) = api.code_ref.as_deref() {
                    refs.push(r);
                }
            }
            for dev in &action.code_deviations {
                if let Some(r) = dev.code_ref.as_deref() {
                    refs.push(r);
                }
            }
            for raw_ref in refs {
                if let Some(norm) = normalize_code_ref_path(raw_ref) {
                    if let Some(hit) = path_matches_changed(&norm, &changed_set) {
                        affected_set.insert(hit);
                        action_stale = true;
                    }
                }
            }
            if action_stale {
                screen_stale = true;
                if !action.id.is_empty() {
                    let scoped_id = if screen.id.is_empty() {
                        action.id.clone()
                    } else {
                        format!("{}::{}", screen.id, action.id)
                    };
                    if !stale_action_ids.contains(&scoped_id) {
                        stale_action_ids.push(scoped_id);
                    }
                }
            }
        }

        if screen_stale && !screen.id.is_empty() && !stale_screen_ids.contains(&screen.id) {
            stale_screen_ids.push(screen.id.clone());
        }
    }

    let mut changed_files: Vec<String> = changed_set.into_iter().collect();
    changed_files.sort();
    let mut affected_files: Vec<String> = affected_set.into_iter().collect();
    affected_files.sort();

    HandbookDriftReport {
        changed_files,
        affected_files,
        stale_screen_ids,
        stale_action_ids,
        working_tree_dirty,
    }
}

fn md_table_cell(raw: &str) -> String {
    raw.replace('\r', "")
        .replace('\n', "; ")
        .replace('|', "\\|")
        .trim()
        .to_string()
}

/// Converts the task's BizFlow BusinessHandbook into a TLGP-ready draft (Markdown + JSON)
/// saved under `<taskDir>/tlgp/bizflow_tlgp_draft.{md,json}` without modifying existing TLGP files.
pub fn export_handbook_to_tlgp_draft(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let Some(hb) = load(tasks_dir, &task_id)? else {
        bail!("Chưa có Sổ tay Nghiệp vụ (BizFlow) để xuất sang TLGP. Hãy chạy Tổng hợp TLNV + API trước.");
    };

    let mut md = String::new();
    let title = if hb.feature_name.trim().is_empty() {
        js::or_str(task.get("title"), "Tính năng")
    } else {
        hb.feature_name.trim().to_string()
    };
    md.push_str(&format!("# Bản nháp TLGP từ Sổ tay Nghiệp vụ: {title}\n\n"));
    if !hb.summary.trim().is_empty() {
        md.push_str(&format!("**Tổng quan nghiệp vụ:** {}\n\n", hb.summary.trim()));
    }

    let mut total_actions = 0usize;
    let mut total_apis = 0usize;
    let mut screen_drafts: Vec<Value> = Vec::new();

    for (s_idx, screen) in hb.screens.iter().enumerate() {
        let s_name = if screen.name.trim().is_empty() {
            screen.id.as_str()
        } else {
            screen.name.trim()
        };
        md.push_str(&format!("## {}. {}\n\n", s_idx + 1, s_name));
        if !screen.summary.trim().is_empty() {
            md.push_str(&format!("- **Mô tả màn hình:** {}\n", screen.summary.trim()));
        }
        if let Some(route) = screen.route.as_deref().filter(|r| !r.trim().is_empty()) {
            md.push_str(&format!("- **Route:** `{}`\n", route.trim()));
        }
        if let Some(cf) = screen.component_file.as_deref().filter(|c| !c.trim().is_empty()) {
            md.push_str(&format!("- **Component FE:** `{}`\n", cf.trim()));
        }
        if !screen.ui_display_rules.is_empty() {
            md.push_str("- **Quy tắc hiển thị UI:**\n");
            for r in &screen.ui_display_rules {
                if !r.trim().is_empty() {
                    md.push_str(&format!("  - {}\n", r.trim()));
                }
            }
        }
        md.push('\n');

        let mut rows_json: Vec<Value> = Vec::new();
        if !screen.actions.is_empty() {
            md.push_str("| STT | Thành phần / Thao tác | Mô tả / Kích hoạt | Quy tắc nghiệp vụ | API gọi & Trường dữ liệu | Phản hồi & Edge case | Ghi chú / Code Ref |\n");
            md.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
            for (a_idx, action) in screen.actions.iter().enumerate() {
                total_actions += 1;
                total_apis += action.apis.len();
                let phase_prefix = if action.phase == "on_load" {
                    "[Vào màn] "
                } else {
                    ""
                };
                let comp_name = format!("{phase_prefix}{}", action.name.trim());
                let rules_str = action.rules.join("; ");
                let api_str = action
                    .apis
                    .iter()
                    .map(|a| {
                        let base = format!("{} {}", a.method.to_uppercase(), a.endpoint).trim().to_string();
                        if a.fields.is_empty() {
                            base
                        } else {
                            let flds: Vec<String> = a
                                .fields
                                .iter()
                                .take(5)
                                .map(|f| format!("{}→{}", f.ui_label, f.api_field))
                                .collect();
                            format!("{base} ({})", flds.join(", "))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ; ");
                let mut reactions: Vec<String> = Vec::new();
                for a in &action.apis {
                    for rb in &a.response_behaviors {
                        reactions.push(format!("{}: {}", rb.condition, rb.ui_handling));
                    }
                }
                for ec in &action.edge_cases {
                    reactions.push(format!("{}: {}", ec.scenario, ec.expected_by_tlnv));
                }
                let reaction_str = reactions.join("; ");
                let mut notes: Vec<String> = Vec::new();
                if let Some(cr) = action.code_ref.as_deref().filter(|s| !s.trim().is_empty()) {
                    notes.push(format!("Code: {}", cr.trim()));
                }
                for dev in &action.code_deviations {
                    notes.push(format!("Lệch: {}", dev.description.trim()));
                }
                let notes_str = notes.join("; ");

                md.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} | {} |\n",
                    a_idx + 1,
                    md_table_cell(&comp_name),
                    md_table_cell(&action.trigger),
                    md_table_cell(&rules_str),
                    md_table_cell(&api_str),
                    md_table_cell(&reaction_str),
                    md_table_cell(&notes_str),
                ));

                rows_json.push(json!({
                    "stt": a_idx + 1,
                    "component": comp_name,
                    "trigger": action.trigger,
                    "rules": action.rules,
                    "apiSummary": api_str,
                    "reactions": reactions,
                    "notes": notes_str,
                }));
            }
            md.push('\n');
        }

        screen_drafts.push(json!({
            "screenId": screen.id,
            "screenName": s_name,
            "summary": screen.summary,
            "route": screen.route,
            "componentFile": screen.component_file,
            "figmaScreenNames": screen.figma_screen_names,
            "uiDisplayRules": screen.ui_display_rules,
            "rows": rows_json,
        }));
    }

    let tlgp_dir = task_dir(tasks_dir, &task_id)?.join("tlgp");
    std::fs::create_dir_all(&tlgp_dir)?;
    let draft_md_path = tlgp_dir.join("bizflow_tlgp_draft.md");
    let draft_json_path = tlgp_dir.join("bizflow_tlgp_draft.json");
    util::atomic_write_bytes(&draft_md_path, md.as_bytes())?;
    let json_payload = json!({
        "generatedAt": util::now_iso(),
        "featureName": title,
        "summary": hb.summary,
        "screenCount": hb.screens.len(),
        "actionCount": total_actions,
        "apiCount": total_apis,
        "screens": screen_drafts,
    });
    let json_body = serde_json::to_string_pretty(&json_payload)?;
    util::atomic_write_bytes(&draft_json_path, json_body.as_bytes())?;

    Ok(json!({
        "ok": true,
        "draftMdPath": draft_md_path.to_string_lossy(),
        "draftJsonPath": draft_json_path.to_string_lossy(),
        "screenCount": hb.screens.len(),
        "actionCount": total_actions,
        "apiCount": total_apis,
        "markdown": md,
    }))
}

/// `{ ok, exists, handbook, tlnvFiles, apiFiles, apiNote, figmaScreens, featureDirs, defaultScope, drift }` used by `GET /bizflow`.
pub fn load_response(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let handbook = load(tasks_dir, &task_id)?;
    let tlnv_files = task
        .get("tlnvFiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let api_files = task
        .get("apiFiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let api_note = js::trim_str(task.get("apiNote"));
    let figma_screens = task_figma_screens_summary(tasks_dir, task);

    let repo_raw = js::trim_str(task.get("repoPath"));
    let repo_root = util::resolve_abs(&repo_raw);
    let (feature_dirs, default_scope) = if !repo_raw.is_empty() && repo_root.is_dir() {
        let dirs = discover_feature_dirs(&repo_root);
        let preferred = handbook
            .as_ref()
            .map(|h| h.feature_scope.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| js::trim_str(task.get("targetFeatureDir")));
        let git_touched = collect_git_touched_lite(&repo_root);
        let scope = resolve_default_scope_dir(&repo_root, &preferred, &git_touched);
        (dirs, scope)
    } else {
        (Vec::new(), js::trim_str(task.get("targetFeatureDir")))
    };

    let mut stale_reasons: Vec<String> = Vec::new();
    let mut drift = HandbookDriftReport::default();
    if let Some(ref hb) = handbook {
        if !repo_raw.is_empty() && repo_root.is_dir() && hb.mapped_at.is_some() {
            drift = compute_handbook_file_drift(&repo_root, hb);
            let (cur_branch, cur_head) = git_branch_and_head(&repo_root);
            if let (Some(prev_b), Some(cur_b)) = (hb.repo_branch.as_deref(), cur_branch.as_deref()) {
                if !prev_b.is_empty() && prev_b != cur_b {
                    stale_reasons.push(format!("Nhánh Git đã đổi ({prev_b} → {cur_b})"));
                }
            }
            if !drift.affected_files.is_empty() {
                let sample: Vec<&str> = drift
                    .affected_files
                    .iter()
                    .take(3)
                    .map(|p| p.rsplit('/').next().unwrap_or(p.as_str()))
                    .collect();
                let more = drift.affected_files.len().saturating_sub(sample.len());
                let suffix = if more > 0 {
                    format!(", +{more} file")
                } else {
                    String::new()
                };
                stale_reasons.push(format!(
                    "{} màn hình / {} thao tác có file code thay đổi ({}{})",
                    drift.stale_screen_ids.len(),
                    drift.stale_action_ids.len(),
                    sample.join(", "),
                    suffix
                ));
            } else if let (Some(prev_h), Some(cur_h)) = (hb.repo_head.as_deref(), cur_head.as_deref()) {
                if !prev_h.is_empty() && prev_h != cur_h {
                    stale_reasons.push(format!("Code trên nhánh đã thay đổi (HEAD {prev_h} → {cur_h})"));
                }
            }
        }
        let cur_tlnv: HashSet<String> = task_tlnv_sources(task)
            .into_iter()
            .map(|s| s.abs_path)
            .filter(|s| !s.is_empty())
            .collect();
        let prev_tlnv: HashSet<String> = hb
            .tlnv_sources
            .iter()
            .map(|s| s.abs_path.clone())
            .filter(|s| !s.is_empty())
            .collect();
        if cur_tlnv != prev_tlnv {
            stale_reasons.push("Danh sách tài liệu TLNV đã thay đổi".into());
        }
        let cur_api: HashSet<String> = task_api_sources(task)
            .into_iter()
            .map(|s| s.abs_path)
            .filter(|s| !s.is_empty())
            .collect();
        let prev_api: HashSet<String> = hb
            .api_sources
            .iter()
            .map(|s| s.abs_path.clone())
            .filter(|s| !s.is_empty())
            .collect();
        if cur_api != prev_api {
            stale_reasons.push("Danh sách tài liệu API đã thay đổi".into());
        }
    }
    let last_parse_error = js::trim_str(task.get("bizflowParseError"));

    Ok(json!({
        "ok": true,
        "exists": handbook.is_some(),
        "handbook": handbook,
        "tlnvFiles": tlnv_files,
        "apiFiles": api_files,
        "apiNote": api_note,
        "figmaScreens": figma_screens,
        "featureDirs": feature_dirs,
        "defaultScope": default_scope,
        "isStale": !stale_reasons.is_empty(),
        "staleReasons": stale_reasons,
        "drift": drift,
        "lastParseError": last_parse_error,
    }))
}

pub fn update_gap_resolution(
    tasks_dir: &Path,
    task_id: &str,
    gap_id: &str,
    resolved: bool,
    resolution_note: &str,
) -> Result<Option<BusinessHandbook>> {
    let Some(mut hb) = load(tasks_dir, task_id)? else {
        return Ok(None);
    };
    let Some(gap) = hb.gaps.iter_mut().find(|g| g.id == gap_id) else {
        return Ok(None);
    };
    gap.resolved = resolved;
    gap.resolution_note = resolution_note.trim().to_string();
    save(tasks_dir, task_id, &hb)?;
    Ok(Some(hb))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FigmaNodeBox {
    pub node_id: String,
    pub name: String,
    pub text: String,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Default for FigmaNodeBox {
    fn default() -> Self {
        Self {
            node_id: String::new(),
            name: String::new(),
            text: String::new(),
            kind: String::new(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookPinOverride {
    pub pin_key: String,
    pub figma_screen_id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Default for HandbookPinOverride {
    fn default() -> Self {
        Self {
            pin_key: String::new(),
            figma_screen_id: String::new(),
            x: 0.0,
            y: 0.0,
            w: 0.08,
            h: 0.04,
        }
    }
}

pub fn pins_path(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    Ok(task_dir(tasks_dir, task_id)?.join("bizflow").join("pins.json"))
}

pub fn load_pins(tasks_dir: &Path, task_id: &str) -> Result<Vec<HandbookPinOverride>> {
    let p = pins_path(tasks_dir, task_id)?;
    if !p.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&p)?;
    let parsed: Vec<HandbookPinOverride> = serde_json::from_str(&raw).unwrap_or_default();
    Ok(parsed)
}

fn save_pins(tasks_dir: &Path, task_id: &str, pins: &[HandbookPinOverride]) -> Result<()> {
    let p = pins_path(tasks_dir, task_id)?;
    let body = serde_json::to_string_pretty(pins)?;
    util::atomic_write_bytes(&p, body.as_bytes())?;
    Ok(())
}

pub fn upsert_pin(
    tasks_dir: &Path,
    task_id: &str,
    mut pin: HandbookPinOverride,
    remove: bool,
) -> Result<Vec<HandbookPinOverride>> {
    pin.pin_key = pin.pin_key.trim().to_string();
    pin.figma_screen_id = pin.figma_screen_id.trim().to_string();
    if pin.pin_key.is_empty() || pin.figma_screen_id.is_empty() {
        bail!("Thiếu pinKey hoặc figmaScreenId để lưu ghim.");
    }
    let mut pins = load_pins(tasks_dir, task_id)?;
    pins.retain(|p| !(p.pin_key == pin.pin_key && p.figma_screen_id == pin.figma_screen_id));
    if !remove {
        pin.x = pin.x.clamp(0.0, 1.0);
        pin.y = pin.y.clamp(0.0, 1.0);
        pin.w = pin.w.clamp(0.01, (1.0 - pin.x).max(0.01));
        pin.h = pin.h.clamp(0.01, (1.0 - pin.y).max(0.01));
        pins.push(pin);
    }
    save_pins(tasks_dir, task_id, &pins)?;
    Ok(pins)
}

pub fn extract_figma_screen_boxes(
    tasks_dir: &Path,
    task_id: &str,
    screen_id: &str,
) -> Result<Option<Value>> {
    let Ok(sdir) = screen_dir(tasks_dir, task_id, screen_id) else {
        return Ok(None);
    };
    let ir_path = sdir.join("design-ir.json");
    if !ir_path.is_file() {
        return Ok(None);
    }
    let Ok(raw) = std::fs::read_to_string(&ir_path) else {
        return Ok(None);
    };
    let Ok(ir) = serde_json::from_str::<Value>(&raw) else {
        return Ok(None);
    };

    let root_w = ir
        .pointer("/layout/width")
        .and_then(Value::as_f64)
        .filter(|&v| v > 1.0)
        .unwrap_or(1440.0);
    let root_h = ir
        .pointer("/layout/height")
        .and_then(Value::as_f64)
        .filter(|&v| v > 1.0)
        .unwrap_or(900.0);

    fn walk_boxes(
        node: &Value,
        depth: usize,
        parent_rx: f64,
        parent_ry: f64,
        root_w: f64,
        root_h: f64,
        text_boxes: &mut Vec<FigmaNodeBox>,
        other_boxes: &mut Vec<FigmaNodeBox>,
    ) {
        let Some(obj) = node.as_object() else { return };
        let lay = obj.get("layout").and_then(Value::as_object);
        let cur_rx = lay
            .and_then(|l| l.get("rx").and_then(Value::as_f64))
            .unwrap_or_else(|| {
                let lx = lay.and_then(|l| l.get("x").and_then(Value::as_f64)).unwrap_or(0.0);
                parent_rx + lx
            });
        let cur_ry = lay
            .and_then(|l| l.get("ry").and_then(Value::as_f64))
            .unwrap_or_else(|| {
                let ly = lay.and_then(|l| l.get("y").and_then(Value::as_f64)).unwrap_or(0.0);
                parent_ry + ly
            });
        let w = lay.and_then(|l| l.get("width").and_then(Value::as_f64)).unwrap_or(0.0);
        let h = lay.and_then(|l| l.get("height").and_then(Value::as_f64)).unwrap_or(0.0);

        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let text = obj
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        if depth > 0 && w >= 6.0 && h >= 6.0 && (!text.is_empty() || !name.is_empty()) {
            let nx = (cur_rx / root_w).clamp(0.0, 1.0);
            let ny = (cur_ry / root_h).clamp(0.0, 1.0);
            let nw = (w / root_w).clamp(0.0, (1.0 - nx).max(0.0));
            let nh = (h / root_h).clamp(0.0, (1.0 - ny).max(0.0));
            let is_giant_wrapper = nw > 0.92 && nh > 0.92 && text.is_empty();
            if !is_giant_wrapper && nw > 0.0 && nh > 0.0 {
                let item = FigmaNodeBox {
                    node_id: obj
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                    name,
                    text: text.clone(),
                    kind: kind.clone(),
                    x: nx,
                    y: ny,
                    w: nw,
                    h: nh,
                };
                if !text.is_empty() || kind.eq_ignore_ascii_case("TEXT") {
                    text_boxes.push(item);
                } else {
                    other_boxes.push(item);
                }
            }
        }

        if let Some(children) = obj.get("children").and_then(Value::as_array) {
            for ch in children {
                walk_boxes(ch, depth + 1, cur_rx, cur_ry, root_w, root_h, text_boxes, other_boxes);
            }
        }
    }

    let mut text_boxes = Vec::new();
    let mut other_boxes = Vec::new();
    walk_boxes(&ir, 0, 0.0, 0.0, root_w, root_h, &mut text_boxes, &mut other_boxes);

    let mut combined = Vec::with_capacity(240);
    combined.extend(text_boxes.into_iter().take(160));
    let rem = 240usize.saturating_sub(combined.len());
    combined.extend(other_boxes.into_iter().take(rem));

    Ok(Some(json!({
        "screenId": screen_id,
        "width": root_w,
        "height": root_h,
        "boxes": combined,
    })))
}

pub fn load_visual_map_response(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let pins = load_pins(tasks_dir, &task_id)?;
    let mut map = serde_json::Map::new();

    if let Some(screens) = task.get("screens").and_then(Value::as_array) {
        for s in screens.iter().take(40) {
            let sid = js::trim_str(s.get("id"));
            if sid.is_empty() {
                continue;
            }
            if let Some(entry) = extract_figma_screen_boxes(tasks_dir, &task_id, &sid)? {
                map.insert(sid, entry);
            }
        }
    }

    Ok(json!({
        "ok": true,
        "pins": pins,
        "figmaBoxesByScreen": Value::Object(map),
    }))
}

fn normalized_tokens(s: &str) -> Vec<String> {
    let folded = util::sanitize_slug(s, "");
    const STOP: &[&str] = &[
        "bam", "nhan", "nut", "man", "hinh", "hien", "thi", "khong", "duoc", "chua",
        "trong", "cua", "cho", "voi", "khi", "sau", "truoc", "nhung", "van", "loi",
        "co", "la", "va", "hay", "hoac", "bi", "ra", "vao", "len", "xuong",
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tok in folded.split('-').filter(|t| t.len() >= 2 && !STOP.contains(t)) {
        if seen.insert(tok.to_string()) {
            out.push(tok.to_string());
        }
    }
    out
}

fn candidate_stems(candidate_files: &[String]) -> Vec<String> {
    let mut stems = Vec::new();
    for raw in candidate_files {
        let norm = raw.trim().replace('\\', "/").to_ascii_lowercase();
        if norm.is_empty() {
            continue;
        }
        stems.push(norm.clone());
        let file = norm.rsplit('/').next().unwrap_or("");
        let stripped = file
            .strip_suffix(".component.ts")
            .or_else(|| file.strip_suffix(".component.html"))
            .or_else(|| file.strip_suffix(".component.scss"))
            .or_else(|| file.strip_suffix(".service.ts"))
            .or_else(|| file.strip_suffix(".ts"))
            .or_else(|| file.strip_suffix(".html"))
            .unwrap_or(file);
        if stripped.len() >= 3 {
            stems.push(stripped.to_string());
        }
    }
    stems
}

fn ref_matches_candidates(code_ref: Option<&str>, stems: &[String]) -> bool {
    let Some(raw) = code_ref.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let clean = raw.split('#').next().unwrap_or(raw).split(':').next().unwrap_or(raw);
    let norm = clean.trim().replace('\\', "/").to_ascii_lowercase();
    stems.iter().any(|st| norm.contains(st) || st.contains(&norm))
}

/// Extracts only the matching screens, actions, APIs, edge cases, and resolved gap notes
/// from `bizflow/handbook.json` for Fix Bug packets (zero LLM cost, bounded UTF-8 bytes).
pub fn extract_relevant_handbook_context(
    tasks_dir: &Path,
    task_id: &str,
    query_text: &str,
    candidate_files: &[String],
    max_bytes: usize,
) -> Option<String> {
    let hb = load(tasks_dir, task_id).ok().flatten()?;
    if hb.screens.is_empty() && hb.gaps.is_empty() {
        return None;
    }

    let q_tokens = normalized_tokens(query_text);
    let stems = candidate_stems(candidate_files);

    let mut scored_actions: Vec<(usize, usize, i32)> = Vec::new();
    let mut screen_overlaps: HashSet<usize> = HashSet::new();

    for (si, scr) in hb.screens.iter().enumerate() {
        let scr_file_hit = ref_matches_candidates(scr.component_file.as_deref(), &stems);
        if scr_file_hit {
            screen_overlaps.insert(si);
        }
        let scr_norm = util::sanitize_slug(&format!("{} {}", scr.name, scr.summary), "");

        for (ai, act) in scr.actions.iter().enumerate() {
            let mut score = 0i32;
            let action_file_hit = scr_file_hit
                || ref_matches_candidates(act.code_ref.as_deref(), &stems)
                || act.apis.iter().any(|api| ref_matches_candidates(api.code_ref.as_deref(), &stems));
            if action_file_hit {
                score += 12;
            }

            let mut primary_hay = format!("{} {} {}", scr_norm, util::sanitize_slug(&act.name, ""), util::sanitize_slug(&act.trigger, ""));
            for api in &act.apis {
                primary_hay.push(' ');
                primary_hay.push_str(&util::sanitize_slug(&format!("{} {}", api.endpoint, api.purpose), ""));
            }
            let secondary_hay = util::sanitize_slug(
                &format!(
                    "{} {} {}",
                    act.rules.join(" "),
                    act.edge_cases.iter().map(|e| format!("{} {}", e.scenario, e.expected_by_tlnv)).collect::<Vec<_>>().join(" "),
                    act.code_deviations.iter().map(|d| d.description.as_str()).collect::<Vec<_>>().join(" ")
                ),
                "",
            );

            let mut primary_hits = 0i32;
            let mut secondary_hits = 0i32;
            for tok in &q_tokens {
                if primary_hay.contains(tok) {
                    primary_hits += 1;
                } else if secondary_hay.contains(tok) {
                    secondary_hits += 1;
                }
            }
            score += primary_hits.min(5) * 4 + secondary_hits.min(4) * 2;
            if score >= 6 {
                scored_actions.push((si, ai, score));
            }
        }
    }

    scored_actions.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)).then_with(|| a.1.cmp(&b.1)));
    let mut picked: Vec<(usize, usize)> = scored_actions.into_iter().take(3).map(|(si, ai, _)| (si, ai)).collect();

    if picked.is_empty() && hb.screens.len() <= 2 && !screen_overlaps.is_empty() {
        for &si in &screen_overlaps {
            for ai in 0..hb.screens[si].actions.len().min(2) {
                picked.push((si, ai));
                if picked.len() >= 2 {
                    break;
                }
            }
        }
    }

    let picked_screen_ids: HashSet<&str> = picked.iter().map(|(si, _)| hb.screens[*si].id.as_str()).collect();
    let picked_action_ids: HashSet<&str> = picked.iter().map(|(si, ai)| hb.screens[*si].actions[*ai].id.as_str()).collect();

    let mut matched_gaps: Vec<(&HandbookGap, i32)> = Vec::new();
    for gap in &hb.gaps {
        let mut gscore = 0i32;
        if gap.action_id.as_deref().is_some_and(|aid| picked_action_ids.contains(aid)) {
            gscore += 10;
        }
        if gap.screen_id.as_deref().is_some_and(|sid| picked_screen_ids.contains(sid)) {
            gscore += 6;
        }
        let g_hay = util::sanitize_slug(&format!("{} {} {}", gap.title, gap.detail, gap.resolution_note), "");
        let tok_hits = q_tokens.iter().filter(|tok| g_hay.contains(tok.as_str())).count() as i32;
        if tok_hits >= 2 {
            gscore += tok_hits * 3;
        }
        if gap.resolved && !gap.resolution_note.trim().is_empty() && gscore > 0 {
            gscore += 4;
        }
        if gscore >= 6 {
            matched_gaps.push((gap, gscore));
        }
    }
    matched_gaps.sort_by(|a, b| b.1.cmp(&a.1));
    matched_gaps.truncate(4);

    if picked.is_empty() && matched_gaps.is_empty() {
        return None;
    }

    let mut lines: Vec<String> = Vec::new();
    let fname = if hb.feature_name.trim().is_empty() { "Tính năng" } else { hb.feature_name.trim() };
    let fsum = hb.summary.trim();
    if fsum.is_empty() {
        lines.push(format!("- **Tính năng**: {fname}"));
    } else {
        lines.push(format!("- **Tính năng**: {fname} — {fsum}"));
    }

    let mut last_screen: Option<usize> = None;
    for (si, ai) in picked {
        let scr = &hb.screens[si];
        let act = &scr.actions[ai];
        if last_screen != Some(si) {
            let sref = scr.component_file.as_deref().filter(|s| !s.trim().is_empty()).map(|s| format!(" (`{s}`)")).unwrap_or_default();
            lines.push(format!("- **Màn hình `{}`**{sref}: {}", scr.name, scr.summary.trim()));
            if !scr.ui_display_rules.is_empty() {
                lines.push(format!(
                    "  - Logic hiển thị UI: {}",
                    scr.ui_display_rules.iter().take(4).cloned().collect::<Vec<_>>().join("; ")
                ));
            }
            last_screen = Some(si);
        }
        let cref = act.code_ref.as_deref().filter(|s| !s.trim().is_empty()).map(|s| format!(" [`{s}`]")).unwrap_or_default();
        let phase_prefix = if act.phase == "on_load" { "[Vào màn] " } else { "" };
        lines.push(format!("  - **{phase_prefix}Thao tác: {}**{cref} — Kích hoạt: {}", act.name, act.trigger));
        if !act.rules.is_empty() {
            lines.push("    - Quy tắc TLNV:".into());
            for rule in act.rules.iter().take(6) {
                lines.push(format!("      • {rule}"));
            }
        }
        for api in act.apis.iter().take(3) {
            let api_ref = api.code_ref.as_deref().filter(|s| !s.trim().is_empty()).map(|s| format!(" (`{s}`)")).unwrap_or_default();
            let fields: Vec<String> = api
                .fields
                .iter()
                .take(5)
                .map(|f| {
                    if f.ui_target.trim().is_empty() {
                        format!("{}↔`{}`", f.ui_label, f.api_field)
                    } else {
                        format!("{} ({})↔`{}`", f.ui_label, f.ui_target.trim(), f.api_field)
                    }
                })
                .collect();
            let field_suffix = if fields.is_empty() {
                String::new()
            } else {
                format!(" [trường: {}]", fields.join(", "))
            };
            lines.push(format!("    - API `{}` `{}`{api_ref}: {}{field_suffix}", api.method, api.endpoint, api.purpose));
            for rb in api.response_behaviors.iter().take(4) {
                lines.push(format!(
                    "    - Phản hồi BE [{}]: {} → {}",
                    rb.status, rb.condition, rb.ui_handling
                ));
            }
        }
        for ec in act.edge_cases.iter().take(4) {
            let actual = ec.actual_in_code.as_deref().filter(|s| !s.trim().is_empty()).map(|s| format!(" | Code: {s}")).unwrap_or_default();
            lines.push(format!("    - Biên [{}]: {} → TLNV: {}{actual}", ec.status, ec.scenario, ec.expected_by_tlnv));
        }
        for dev in act.code_deviations.iter().take(3) {
            lines.push(format!("    - Lệch TLNV ({}): {} (TLNV: {} | Code: {})", dev.severity, dev.description, dev.tlnv_says, dev.code_does));
        }
    }

    if !matched_gaps.is_empty() {
        lines.push("- **Điểm nghiệp vụ đã chốt / cần lưu ý**:".into());
        for (gap, _) in matched_gaps {
            if gap.resolved && !gap.resolution_note.trim().is_empty() {
                lines.push(format!("  • [Đã chốt] {}: {}", gap.title, gap.resolution_note.trim()));
            } else {
                lines.push(format!("  • [Cần lưu ý - {}] {}: {}", gap.severity, gap.title, gap.question_for_team));
            }
        }
    }

    let joined = lines.join("\n");
    let clipped = clip_utf8_bytes(&joined, max_bytes);
    if clipped.len() < joined.len() {
        Some(format!("{clipped}\n... (đã rút gọn Sổ tay nghiệp vụ)"))
    } else {
        Some(clipped.to_string())
    }
}

// ---------------------------------------------------------------------------------------------
// Prompt builders (Stage 1 & Stage 2)
// ---------------------------------------------------------------------------------------------

const HANDBOOK_SCHEMA_EXAMPLE: &str = r#"```kounter-handbook
{
  "featureName": "Tên tính năng bằng tiếng Việt dễ hiểu",
  "summary": "Tóm tắt ngắn gọn 2-3 câu mục tiêu nghiệp vụ của tính năng",
  "tlnvSources": [{ "name": "ten-file.docx", "absPath": "/abs/path/to/file.docx" }],
  "apiSources": [{ "name": "api-spec.md", "absPath": "/abs/path/to/api-spec.md" }],
  "figmaScreens": ["Ten man hinh Figma"],
  "screens": [
    {
      "id": "scr-1",
      "name": "Tên màn hình / khu vực UI",
      "summary": "Người dùng làm gì trên màn hình này",
      "figmaScreenNames": ["Tên frame Figma tương ứng (nếu có)"],
      "uiDisplayRules": [
        "Logic hiển thị UI từ TLNV/Figma (VD: Chỉ hiện nút Gia hạn khi gói status = ACTIVE)"
      ],
      "route": null,
      "componentFile": null,
      "actions": [
        {
          "id": "act-1",
          "name": "Tên thao tác (VD: Tải danh sách khi vào màn / Tạo mới gói cước)",
          "phase": "on_load|user_action|background",
          "trigger": "Khi vừa mở màn hình hoặc khi người dùng bấm nút",
          "codeRef": null,
          "rules": ["Điều kiện/quy tắc nghiệp vụ quan trọng bằng tiếng Việt dễ hiểu"],
          "apis": [
            {
              "method": "POST",
              "endpoint": "/v1/example (từ tài liệu API hoặc TLNV, không có thì để mảng rỗng)",
              "purpose": "Mục đích gọi API",
              "codeRef": null,
              "fields": [
                {
                  "uiLabel": "Tên trường trên UI",
                  "apiField": "fieldName",
                  "direction": "request|response|both",
                  "uiTarget": "Vùng UI / bảng / modal / nút hiển thị hoặc lấy dữ liệu",
                  "note": "Ghi chú validate / format / điều kiện hiển thị"
                }
              ],
              "responseBehaviors": [
                {
                  "condition": "BE trả HTTP 200 nhưng data.items rỗng []",
                  "uiHandling": "Hiện Empty State + ẩn nút Xuất Excel",
                  "status": "spec_only",
                  "actualInCode": null
                }
              ]
            }
          ],
          "edgeCases": [
            {
              "scenario": "Tình huống ngoại lệ / biên",
              "expectedByTlnv": "TLNV/API quy định xử lý thế nào",
              "actualInCode": null,
              "status": "tlnv_only"
            }
          ],
          "codeDeviations": []
        }
      ]
    }
  ],
  "gaps": [
    {
      "id": "gap-1",
      "severity": "high",
      "category": "missing_rule|ambiguous|conflict|api_mismatch|missing_case",
      "title": "Tiêu đề ngắn gọn điểm chưa rõ hoặc lệch giữa TLNV / API / Figma",
      "detail": "Giải thích chi tiết chỗ thiếu, mơ hồ hoặc xung đột giữa các nguồn",
      "screenId": "scr-1",
      "actionId": "act-1",
      "questionForTeam": "Câu hỏi cụ thể để hỏi BA/BE/QA/Design chốt phương án",
      "source": "tlnv|api_vs_tlnv|figma_vs_tlnv|api_vs_figma",
      "resolved": false,
      "resolutionNote": ""
    }
  ]
}
```"#;

pub fn build_summarize_prompt(tasks_dir: &Path, task: &Value, include_figma: bool) -> Result<String> {
    let tlnv_sources = task_tlnv_sources(task);
    let api_sources = task_api_sources(task);
    if tlnv_sources.is_empty() && api_sources.is_empty() {
        bail!("Feature chưa có file TLNV hoặc tài liệu API. Hãy gắn ít nhất một tài liệu (.md / .pdf / .docx / .txt) trước khi tổng hợp.");
    }

    let (tlnv_body, tlnv_usable) = if tlnv_sources.is_empty() {
        (String::new(), 0usize)
    } else {
        format_doc_sources_clipped(&tlnv_sources, MAX_TLNV_TOTAL_BYTES, false)
    };
    let (api_body, api_usable) = if api_sources.is_empty() {
        (String::new(), 0usize)
    } else {
        format_doc_sources_clipped(&api_sources, MAX_API_TOTAL_BYTES, true)
    };

    if tlnv_usable + api_usable == 0 {
        bail!("Không đọc được file TLNV hoặc tài liệu API nào (hỗ trợ .md / .pdf / .docx / .txt / .json / .yaml).");
    }

    let (figma_manifest, figma_screen_names) = if include_figma {
        format_figma_manifest(tasks_dir, task, MAX_FIGMA_MANIFEST_BYTES)
    } else {
        (String::new(), Vec::new())
    };

    let title = js::or_str(task.get("title"), "Tính năng");
    let tlnv_note = js::trim_str(task.get("tlnvNote"));
    let api_note = js::trim_str(task.get("apiNote"));

    let mut prompt = String::new();
    prompt.push_str(&format!(
        "# Yêu cầu: Lập Sổ tay Nghiệp vụ 3 nguồn (Giai đoạn 1 — TLNV + Tài liệu API + Figma) cho tính năng \"{title}\"\n\n"
    ));
    prompt.push_str("## QUY TẮC BẮT BUỘC — CHỈ ĐỌC (READ-ONLY)\n");
    prompt.push_str("- TUYỆT ĐỐI KHÔNG tạo, sửa, hoặc xóa bất kỳ file nào trong workspace hay thư mục task.\n");
    prompt.push_str("- KHÔNG chạy lệnh chỉnh sửa code. Nếu cần xem thêm nội dung bị cắt của file TLNV/API/Figma hoặc đọc file PDF scan, chỉ dùng công cụ đọc file tại đường dẫn tuyệt đối bên dưới.\n\n");

    prompt.push_str("## Nguồn đầu vào đính kèm\n");
    if !tlnv_sources.is_empty() {
        let list = tlnv_sources
            .iter()
            .map(|s| format!("  - `{}` (`{}`)", s.name, s.abs_path))
            .collect::<Vec<_>>()
            .join("\n");
        prompt.push_str(&format!("- **Tài liệu TLNV ({} file):**\n{list}\n", tlnv_sources.len()));
    } else {
        prompt.push_str("- **Tài liệu TLNV:** _(Chưa gắn — hãy phân tích dựa trên tài liệu API và Figma hiện có)_\n");
    }
    if !api_sources.is_empty() {
        let list = api_sources
            .iter()
            .map(|s| format!("  - `{}` (`{}`)", s.name, s.abs_path))
            .collect::<Vec<_>>()
            .join("\n");
        prompt.push_str(&format!("- **Tài liệu API ({} file):**\n{list}\n", api_sources.len()));
    }
    if !figma_screen_names.is_empty() {
        prompt.push_str(&format!(
            "- **Thiết kế Figma ({} màn/frame đã import):** {}\n",
            figma_screen_names.len(),
            figma_screen_names.join(", ")
        ));
    }
    if !tlnv_note.is_empty() {
        prompt.push_str(&format!("\n### Ghi chú TLNV từ người dùng\n{tlnv_note}\n"));
    }
    if !api_note.is_empty() {
        prompt.push_str(&format!("\n### Ghi chú API từ người dùng\n{api_note}\n"));
    }

    prompt.push_str("\n## Cách trình bày & yêu cầu đối chiếu chéo\n");
    prompt.push_str("- Viết hoàn toàn bằng **tiếng Việt tự nhiên, dễ hiểu hàng ngày** cho PM/QA/Dev (tổ chức theo từng **Màn hình** và **Thao tác / Vào màn**, tránh thuật ngữ học thuật khô cứng).\n");
    prompt.push_str("- Với từng **Màn hình (`screens[]`)**: gắn tên frame Figma tương ứng vào `figmaScreenNames[]` và tổng hợp các quy tắc ẩn/hiện/disabled/trạng thái ban đầu vào `uiDisplayRules[]`.\n");
    prompt.push_str("- Phân biệt rõ `actions[].phase`: dùng **`\"on_load\"`** cho luồng tự gọi API / load dữ liệu ngay khi vào màn hình, **`\"user_action\"`** khi người dùng thao tác (bấm nút, tìm kiếm, submit...), hoặc **`\"background\"`** nếu chạy nền.\n");
    prompt.push_str("- Với từng **API (`apis[]`)**: điền `fields[]` kèm **`uiTarget`** (chỉ rõ trường data đổ vào vùng/cột/nút nào trên UI hay chi phối điều kiện hiển thị nào) và **`responseBehaviors[]`** (liệt kê cụ thể từng tình huống BE trả về: HTTP 200 có data, data rỗng, mã lỗi nghiệp vụ, timeout... → UI xử lý tương ứng, đặt `status: \"spec_only\"`, `actualInCode: null`).\n");
    prompt.push_str("- Đối chiếu chéo 3 chiều để phát hiện lỗ hổng/mâu thuẫn và đưa vào `gaps[]` với đúng `source`: **`\"tlnv\"`** (mơ hồ/thiếu rule trong TLNV), **`\"api_vs_tlnv\"`** (TLNV đòi trường/rule nhưng API thiếu hoặc lệch kiểu/mã lỗi), **`\"figma_vs_tlnv\"`** (Figma có nút/trạng thái mà TLNV chưa tả hoặc ngược lại), **`\"api_vs_figma\"`** (UI Figma hiển thị trường chưa có trong API response/request).\n");
    prompt.push_str("- Kết thúc câu trả lời bằng đúng **1 khối code fence** ```` ```kounter-handbook ... ``` ```` chứa JSON hợp lệ theo mẫu sau:\n\n");
    prompt.push_str(HANDBOOK_SCHEMA_EXAMPLE);

    if !tlnv_body.is_empty() {
        prompt.push_str("\n\n## Nội dung TLNV đã trích xuất (tối đa 36 KB)\n\n");
        prompt.push_str(&tlnv_body);
    }
    if !api_body.is_empty() {
        prompt.push_str("\n\n## Nội dung Tài liệu API đã trích xuất (tối đa 36 KB)\n\n");
        prompt.push_str(&api_body);
    }
    if !figma_manifest.is_empty() {
        prompt.push_str("\n\n## Tổng quan màn hình Figma của Feature (tối đa 16 KB)\n\n");
        prompt.push_str(&figma_manifest);
    }

    Ok(prompt)
}

fn summarize_code_grounding(resolved_scope: &str, feature_dirs: &[String]) -> String {
    let mut lines = Vec::new();
    lines.push(format!("- Scope đang phân tích: `{resolved_scope}`"));
    if !feature_dirs.is_empty() {
        let preview = feature_dirs.iter().take(15).cloned().collect::<Vec<_>>().join(", ");
        lines.push(format!("- Các feature dirs trong repo: {preview}"));
    }
    lines.join("\n")
}

pub fn build_map_code_prompt(
    tasks_dir: &Path,
    task: &Value,
    repo_root: &Path,
    scope_dir: Option<&str>,
) -> Result<(String, String)> {
    if !repo_root.is_dir() {
        bail!("Thư mục Repo đích không tồn tại.");
    }
    let task_id = task_id_of(task);
    let existing = load(tasks_dir, &task_id)?;

    let requested_scope = scope_dir
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            existing
                .as_ref()
                .map(|h| h.feature_scope.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| js::trim_str(task.get("targetFeatureDir")));

    let vault_dir = task_dir(tasks_dir, &task_id)?.join("bugfix").join("vault");
    let feature_dirs = discover_feature_dirs(repo_root);
    let graph = build_feature_code_graph(repo_root, &vault_dir, &requested_scope, &[], &[])?;
    let resolved_scope = graph.scope_dir.clone();

    // Build compact code grounding from graph + component_inspector
    let mut grounding_parts: Vec<String> = Vec::new();
    grounding_parts.push(summarize_code_grounding(&resolved_scope, &feature_dirs));

    let structural_nodes: Vec<String> = graph
        .nodes
        .iter()
        .filter(|n| matches!(n.kind.as_str(), "route" | "service" | "store"))
        .take(25)
        .map(|n| format!("- [{}] `{}` (`{}`)", n.kind, n.label, n.rel_path))
        .collect();
    if !structural_nodes.is_empty() {
        grounding_parts.push(format!(
            "\n### Routes / Services / Stores trong scope\n{}",
            structural_nodes.join("\n")
        ));
    }

    let mut comp_nodes: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == "component")
        .collect();
    comp_nodes.sort_by_key(|n| {
        let in_scope = !resolved_scope.is_empty() && n.rel_path.starts_with(&resolved_scope);
        (!in_scope, n.rel_path.clone())
    });

    let mut comp_summaries = Vec::new();
    for node in comp_nodes.into_iter().take(14) {
        let Ok(info) = inspect_component(repo_root, &graph, &node.id) else {
            continue;
        };
        let selector = js::or_str(info.get("selector"), "");
        let ts_file = js::or_str(info.get("tsFile"), &node.rel_path);
        let html_file = js::or_str(info.get("htmlFile"), "");

        let texts: Vec<String> = info
            .get("texts")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .take(10)
                    .filter_map(|t| {
                        let txt = js::trim_str(t.get("text"));
                        if txt.is_empty() {
                            None
                        } else {
                            let hl = t.get("htmlLine").and_then(Value::as_u64).unwrap_or(0);
                            Some(format!("\"{txt}\" (L{hl})"))
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let actions: Vec<String> = info
            .get("actions")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .take(12)
                    .map(|a| {
                        let ev = js::or_str(a.get("event"), "click");
                        let handler = js::or_str(a.get("handler"), "");
                        let label = js::or_str(a.get("label"), "");
                        let hl = a.get("htmlLine").and_then(Value::as_u64).unwrap_or(0);
                        let tl = a.get("tsLine").and_then(Value::as_u64).unwrap_or(0);
                        format!("({ev}) `{handler}` [\"{label}\"] html:L{hl} ts:L{tl}")
                    })
                    .collect()
            })
            .unwrap_or_default();

        let apis: Vec<String> = info
            .get("apis")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .take(8)
                    .map(|api| {
                        let method = js::or_str(api.get("method"), "");
                        let url = js::or_str(api.get("url"), "");
                        let sfile = js::or_str(api.get("serviceFile"), "");
                        let sline = api.get("serviceLine").and_then(Value::as_u64).unwrap_or(0);
                        let rtype = js::or_str(api.get("responseType"), "");
                        let fields: Vec<String> = api
                            .get("fields")
                            .and_then(Value::as_array)
                            .map(|fa| {
                                fa.iter()
                                    .take(12)
                                    .filter_map(|x| x.as_str().map(ToString::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let fields_str = if fields.is_empty() {
                            String::new()
                        } else {
                            format!(" | fields: [{}]", fields.join(", "))
                        };
                        format!("{method} `{url}` ({sfile}#L{sline}) `{rtype}`{fields_str}")
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut block = format!("#### Component `{}`", node.label);
        if !selector.is_empty() {
            block.push_str(&format!(" `<{selector}>`"));
        }
        block.push_str(&format!("\n- TS: `{ts_file}`"));
        if !html_file.is_empty() {
            block.push_str(&format!(" | HTML: `{html_file}`"));
        }
        if !texts.is_empty() {
            block.push_str(&format!("\n- UI Texts: {}", texts.join("; ")));
        }
        if !actions.is_empty() {
            block.push_str(&format!("\n- Handlers: {}", actions.join("; ")));
        }
        if !apis.is_empty() {
            block.push_str(&format!("\n- HTTP APIs: {}", apis.join("; ")));
        }
        comp_summaries.push(block);
    }
    if !comp_summaries.is_empty() {
        grounding_parts.push(format!(
            "\n### Components & APIs đã bóc tách từ code\n{}",
            comp_summaries.join("\n\n")
        ));
    }

    let grounding_joined = grounding_parts.join("\n");
    let grounding_clipped = clip_utf8_bytes(&grounding_joined, MAX_GROUNDING_BYTES);

    // Build business context: prefer existing handbook.json (Stage 1), fallback to reading TLNV & API files directly
    let tlnv_sources = task_tlnv_sources(task);
    let api_sources = task_api_sources(task);
    if existing.is_none() && tlnv_sources.is_empty() && api_sources.is_empty() {
        bail!("Chưa có Sổ tay nghiệp vụ, file TLNV hoặc tài liệu API. Hãy gắn tài liệu và chạy \"Tổng hợp TLNV + API\" trước khi ghép code.");
    }
    let business_context = if let Some(hb) = &existing {
        let raw_json = serde_json::to_string_pretty(hb).unwrap_or_default();
        let clipped = clip_utf8_bytes(&raw_json, MAX_EXISTING_CONTEXT_BYTES);
        let suffix = if clipped.len() < raw_json.len() {
            "\n... (rút gọn handbook hiện tại)"
        } else {
            ""
        };
        format!("## Sổ tay hiện tại (Giai đoạn 1 — hãy giữ nguyên apiSources, figmaScreens, figmaScreenNames, uiDisplayRules, phase, uiTarget & làm giàu bằng code thực tế)\n```json\n{clipped}{suffix}\n```")
    } else {
        let mut fallback_parts: Vec<String> = Vec::new();
        if !tlnv_sources.is_empty() {
            let (tlnv_body, _) = format_doc_sources_clipped(&tlnv_sources, MAX_EXISTING_CONTEXT_BYTES / 2, false);
            fallback_parts.push(format!("### Tài liệu TLNV gốc\n{tlnv_body}"));
        }
        if !api_sources.is_empty() {
            let (api_body, _) = format_doc_sources_clipped(&api_sources, MAX_EXISTING_CONTEXT_BYTES / 2, true);
            fallback_parts.push(format!("### Tài liệu API gốc\n{api_body}"));
        }
        format!(
            "## Tài liệu gốc (Chưa chạy Giai đoạn 1 — hãy đọc kết hợp code thực tế để lập Sổ tay hoàn chỉnh)\n{}",
            fallback_parts.join("\n\n")
        )
    };

    let title = js::or_str(task.get("title"), "Tính năng");
    let mut prompt = String::new();
    prompt.push_str(&format!(
        "# Yêu cầu: Ghép Code & API (Giai đoạn 2) cho Sổ tay Nghiệp vụ \"{title}\"\n\n"
    ));
    prompt.push_str("## QUY TẮC BẮT BUỘC — CHỈ ĐỌC (READ-ONLY)\n");
    prompt.push_str("- TUYỆT ĐỐI KHÔNG sửa, tạo, hay xóa bất kỳ file nào trong repo hoặc thư mục task.\n");
    prompt.push_str("- Chỉ kiểm tra file code trong repo ở chế độ đọc để xác nhận số dòng (`file#Lx-Ly`), DTO, và logic thực tế.\n\n");
    prompt.push_str("## Nhiệm vụ đối chiếu Code & API\n");
    prompt.push_str("- Gắn `route`, `componentFile`, và `codeRef` (`relative/path.ts#L10-L45`) cho từng màn hình và thao tác; bảo toàn `figmaScreenNames`, `uiDisplayRules` và `actions[].phase` (`on_load`|`user_action`|`background`).\n");
    prompt.push_str("- Trong mỗi `apis[]`, điền đủ `method`, `endpoint`, `purpose`, `codeRef` và ánh xạ `fields[]` (`uiLabel`, `apiField`, `direction`, `uiTarget`, `note`).\n");
    prompt.push_str("- Đối chiếu `apis[].responseBehaviors[]` với xử lý thực tế trong code FE: điền `actualInCode` và cập nhật `status` (`ok` | `missing` | `mismatch` | `spec_only`).\n");
    prompt.push_str("- Đối chiếu `edgeCases[]`: cập nhật `actualInCode` và `status` (`ok` | `missing` | `mismatch` | `tlnv_only`).\n");
    prompt.push_str("- Ghi nhận mọi sai lệch giữa tài liệu (TLNV/API) và code thực tế vào `codeDeviations[]` (`severity`: `high`|`medium`).\n");
    prompt.push_str("- Giữ lại các `gaps` từ Giai đoạn 1 (`tlnv`, `api_vs_tlnv`, `figma_vs_tlnv`, `api_vs_figma`) và bổ sung các phát hiện sai lệch/thiếu hụt mới vào `gaps` với `source: \"code_diff\"`.\n");
    prompt.push_str("- Trả về đúng **1 khối code fence** ```` ```kounter-handbook ... ``` ```` chứa JSON đầy đủ.\n\n");
    prompt.push_str("## Ngữ cảnh Code thực tế (Knowledge Graph + Component Inspector)\n");
    prompt.push_str(grounding_clipped);
    prompt.push_str("\n\n");
    prompt.push_str(&business_context);

    Ok((prompt, resolved_scope))
}

// ---------------------------------------------------------------------------------------------
// Parsing & state updates
// ---------------------------------------------------------------------------------------------

/// Deterministic, zero-LLM repair for the JSON slips weaker models make most often:
/// `//` and `/* */` comments, trailing commas before `}` / `]`, and raw control characters
/// (newline, tab, CR…) left unescaped inside string literals. String contents are never altered otherwise.
fn repair_json_lenient(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len() + 16);
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            if escaped {
                escaped = false;
                out.push(c);
            } else if c == '\\' {
                escaped = true;
                out.push(c);
            } else if c == '"' {
                in_string = false;
                out.push(c);
            } else if c == '\n' {
                out.push_str("\\n");
            } else if c == '\r' {
                out.push_str("\\r");
            } else if c == '\t' {
                out.push_str("\\t");
            } else if (c as u32) < 0x20 {
                out.push_str(&format!("\\u{:04x}", c as u32));
            } else {
                out.push(c);
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            ',' => {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if !matches!(chars.get(j), Some('}') | Some(']')) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// Strict parse first; on failure retry once on the leniently repaired text. Returns the strict error message.
fn parse_json_lenient(raw: &str) -> std::result::Result<Value, String> {
    match serde_json::from_str::<Value>(raw) {
        Ok(v) => Ok(v),
        Err(strict_err) => serde_json::from_str::<Value>(&repair_json_lenient(raw)).map_err(|_| strict_err.to_string()),
    }
}

fn has_screens_array(v: &Value) -> bool {
    v.get("screens").and_then(Value::as_array).is_some()
}

/// Like [`parse_handbook_response`] but explains in Vietnamese why no handbook could be read,
/// so the UI can tell the user the real cause instead of a generic "please re-run".
pub fn parse_handbook_response_detailed(response_text: &str) -> std::result::Result<BusinessHandbook, String> {
    let candidates = find_fenced_json_candidates(response_text);

    let mut chosen: Option<Value> = None;
    let mut syntax_err: Option<String> = None;
    let mut missing_screens = false;
    for prefer_tagged in [true, false] {
        for (tag, raw_json) in candidates.iter().rev() {
            if prefer_tagged && tag != "kounter-handbook" {
                continue;
            }
            match parse_json_lenient(raw_json) {
                Ok(v) if has_screens_array(&v) => {
                    chosen = Some(v);
                    break;
                }
                Ok(_) => missing_screens = true,
                Err(e) => {
                    syntax_err.get_or_insert(e);
                }
            }
        }
        if chosen.is_some() {
            break;
        }
    }

    if chosen.is_none() {
        let mut idx = 0;
        while let Some(rel) = response_text[idx..].find('{') {
            let start = idx + rel;
            if let Some(raw_json) = extract_balanced_json_object(response_text, start) {
                if let Ok(v) = parse_json_lenient(raw_json) {
                    if has_screens_array(&v) {
                        chosen = Some(v);
                        break;
                    }
                }
                idx = start + raw_json.len();
            } else {
                idx = start + 1;
            }
        }
    }

    let Some(val) = chosen else {
        if let Some(e) = syntax_err {
            return Err(format!("khối JSON sai cú pháp và không tự sửa được ({e})"));
        }
        if missing_screens {
            return Err("khối JSON thiếu danh sách màn hình `screens`".to_string());
        }
        if response_text.contains("```kounter-handbook") {
            return Err("khối JSON bị cắt giữa chừng (thường do câu trả lời quá dài — thử thu hẹp phạm vi TLNV)".to_string());
        }
        return Err("AI không trả về khối ```kounter-handbook``` nào".to_string());
    };
    let mut hb: BusinessHandbook = serde_json::from_value(val)
        .map_err(|e| format!("JSON đúng cú pháp nhưng sai kiểu dữ liệu so với mẫu Sổ tay ({e})"))?;
    normalize_handbook(&mut hb);
    Ok(hb)
}

pub fn parse_handbook_response(response_text: &str) -> Option<BusinessHandbook> {
    parse_handbook_response_detailed(response_text).ok()
}

pub fn apply_summarize_result(
    tasks_dir: &Path,
    task: &mut Value,
    include_figma: bool,
    run_status: &str,
    response_text: &str,
) -> Result<()> {
    if run_status != "SUCCESS" {
        return Ok(());
    }
    let mut next = match parse_handbook_response_detailed(response_text) {
        Ok(hb) => hb,
        Err(reason) => {
            obj_mut(task).insert(
                "bizflowParseError".into(),
                json!(format!("AI đã chạy xong nhưng không đọc được Sổ tay: {reason}. Hãy chạy lại Tổng hợp TLNV.")),
            );
            return Ok(());
        }
    };
    obj_mut(task).remove("bizflowParseError");
    let task_id = task_id_of(task);
    let prev = load(tasks_dir, &task_id)?;

    next.schema_version = SCHEMA_VERSION;
    next.summarized_at = Some(util::now_iso());
    next.mapped_at = None;
    next.repo_branch = None;
    next.repo_head = None;

    if next.feature_scope.trim().is_empty() {
        next.feature_scope = prev
            .as_ref()
            .map(|p| p.feature_scope.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| js::trim_str(task.get("targetFeatureDir")));
    }
    if next.tlnv_sources.is_empty() {
        next.tlnv_sources = task_tlnv_sources(task);
    }
    if next.api_sources.is_empty() {
        next.api_sources = task_api_sources(task);
    }
    if include_figma {
        if next.figma_screens.is_empty() {
            let (_, figma_names) = format_figma_manifest(tasks_dir, task, 0);
            next.figma_screens = figma_names;
        }
    } else {
        next.figma_screens.clear();
    }

    merge_resolved_gaps(prev.as_ref(), &mut next, false);
    normalize_handbook(&mut next);

    save(tasks_dir, &task_id, &next)?;
    obj_mut(task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
    Ok(())
}

pub fn apply_map_code_result(
    tasks_dir: &Path,
    task: &mut Value,
    repo_root: &Path,
    scope_dir: &str,
    run_status: &str,
    response_text: &str,
) -> Result<()> {
    if run_status != "SUCCESS" {
        return Ok(());
    }
    let mut next = match parse_handbook_response_detailed(response_text) {
        Ok(hb) => hb,
        Err(reason) => {
            obj_mut(task).insert(
                "bizflowParseError".into(),
                json!(format!("AI đã chạy xong Ghép Code & API nhưng không đọc được Sổ tay: {reason}. Hãy thử chạy lại.")),
            );
            return Ok(());
        }
    };
    obj_mut(task).remove("bizflowParseError");
    let task_id = task_id_of(task);
    let prev = load(tasks_dir, &task_id)?;

    next.schema_version = SCHEMA_VERSION;
    next.summarized_at = prev
        .as_ref()
        .and_then(|p| p.summarized_at.clone())
        .or(next.summarized_at);
    next.mapped_at = Some(util::now_iso());

    let trimmed_scope = scope_dir.trim();
    if !trimmed_scope.is_empty() {
        next.feature_scope = trimmed_scope.to_string();
    } else if next.feature_scope.trim().is_empty() {
        next.feature_scope = prev
            .as_ref()
            .map(|p| p.feature_scope.clone())
            .unwrap_or_default();
    }

    let (branch, head) = git_branch_and_head(repo_root);
    next.repo_branch = branch;
    next.repo_head = head;

    if next.tlnv_sources.is_empty() {
        next.tlnv_sources = prev
            .as_ref()
            .map(|p| p.tlnv_sources.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| task_tlnv_sources(task));
    }
    if next.api_sources.is_empty() {
        next.api_sources = prev
            .as_ref()
            .map(|p| p.api_sources.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| task_api_sources(task));
    }
    if next.figma_screens.is_empty() {
        if let Some(p) = &prev {
            next.figma_screens = p.figma_screens.clone();
        }
    }

    merge_resolved_gaps(prev.as_ref(), &mut next, true);
    normalize_handbook(&mut next);

    save(tasks_dir, &task_id, &next)?;
    obj_mut(task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::path_str;
    use std::process::Command;

    fn run_git(repo: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(repo)
            .args(args)
            .output()
            .expect("git command should run");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn deserializes_handbook_with_missing_optional_fields() {
        let raw = r#"{
            "featureName": "Quản lý gói cước",
            "screens": [
                {
                    "name": "Danh sách gói",
                    "actions": [
                        {
                            "name": "Tìm kiếm",
                            "apis": [
                                {
                                    "method": "GET",
                                    "endpoint": "/v1/packages",
                                    "fields": [
                                        { "uiLabel": "Tên gói", "apiField": "name" }
                                    ]
                                }
                            ],
                            "edgeCases": [
                                { "scenario": "Không có kết quả", "expectedByTlnv": "Hiện trạng thái trống" }
                            ],
                            "codeDeviations": [
                                { "description": "Khác số bản ghi", "tlnvSays": "20", "codeDoes": "10" }
                            ]
                        }
                    ]
                }
            ]
        }"#;
        let hb: BusinessHandbook = serde_json::from_str(raw).expect("minimal JSON should deserialize");
        assert_eq!(hb.schema_version, SCHEMA_VERSION);
        assert_eq!(hb.feature_name, "Quản lý gói cước");
        assert_eq!(hb.screens.len(), 1);
        assert_eq!(hb.screens[0].actions[0].phase, "user_action");
        assert_eq!(hb.screens[0].actions[0].apis[0].fields[0].direction, "both");
        assert_eq!(hb.screens[0].actions[0].apis[0].fields[0].ui_target, "");
        assert!(hb.screens[0].actions[0].apis[0].response_behaviors.is_empty());
        assert_eq!(hb.screens[0].actions[0].edge_cases[0].status, "tlnv_only");
        assert_eq!(hb.screens[0].actions[0].code_deviations[0].severity, "medium");
        assert!(hb.gaps.is_empty());
    }

    #[test]
    fn build_summarize_prompt_truncates_large_utf8_tlnv_safely() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path().join("tasks");
        std::fs::create_dir_all(&td).unwrap();
        let tlnv_path = tmp.path().join("tlnv-large.md");
        let chunk = "Quản lý đơn hàng — kiểm tra điều kiện áp dụng mã khuyến mãi và thông báo lỗi Tiếng Việt có dấu đầy đủ.\n";
        let mut content = String::new();
        while content.len() < 55 * 1024 {
            content.push_str(chunk);
        }
        std::fs::write(&tlnv_path, &content).unwrap();

        let task = json!({
            "id": "feat-test-utf8",
            "title": "Đơn hàng",
            "tlnvFiles": [{
                "name": "tlnv-large.md",
                "absPath": path_str(&tlnv_path),
            }]
        });

        let prompt = build_summarize_prompt(&td, &task, true).expect("should build prompt without panic");
        assert!(prompt.contains(&path_str(&tlnv_path)));
        assert!(prompt.contains("CHỈ ĐỌC"));
        assert!(prompt.contains("kounter-handbook"));
        assert!(prompt.len() < 60 * 1024);
    }

    #[test]
    fn parse_handbook_response_extracts_fenced_block_and_normalizes_ids() {
        let resp = r#"
Đây là bản tóm tắt nghiệp vụ:

```kounter-handbook
{
  "featureName": "Quản lý nhân viên",
  "summary": "Quản lý danh sách và phân quyền nhân viên",
  "screens": [
    {
      "name": "Danh sách nhân viên",
      "actions": [
        {
          "name": "Tạo mới nhân viên",
          "trigger": "Bấm nút Thêm mới",
          "apis": [
            {
              "method": "post",
              "endpoint": "/v1/employees",
              "fields": [
                { "uiLabel": "Họ tên", "apiField": "fullName", "direction": "REQUEST" }
              ]
            }
          ],
          "edgeCases": [
            { "scenario": "Trùng SĐT", "expectedByTlnv": "Báo lỗi", "status": "MISMATCH" }
          ],
          "codeDeviations": [
            { "description": "Thiếu validate", "tlnvSays": "Bắt buộc", "codeDoes": "Không check", "severity": "HIGH" }
          ]
        }
      ]
    }
  ],
  "gaps": [
    {
      "severity": "HIGH",
      "category": "missing_rule",
      "title": "Chưa rõ độ dài mật khẩu",
      "detail": "TLNV không nêu min/max",
      "questionForTeam": "Min/max mật khẩu là bao nhiêu?",
      "source": "CODE_DIFF"
    }
  ]
}
```
"#;

        let hb = parse_handbook_response(resp).expect("should extract fenced block");
        assert_eq!(hb.schema_version, SCHEMA_VERSION);
        assert_eq!(hb.screens[0].id, "scr-1");
        assert_eq!(hb.screens[0].actions[0].id, "act-1");
        assert_eq!(hb.screens[0].actions[0].apis[0].method, "POST");
        assert_eq!(hb.screens[0].actions[0].apis[0].fields[0].direction, "request");
        assert_eq!(hb.screens[0].actions[0].edge_cases[0].status, "mismatch");
        assert_eq!(hb.screens[0].actions[0].code_deviations[0].severity, "high");
        assert_eq!(hb.gaps[0].id, "gap-1");
        assert_eq!(hb.gaps[0].severity, "high");
        assert_eq!(hb.gaps[0].source, "code_diff");

        assert!(parse_handbook_response("Không có JSON hợp lệ nào cả").is_none());
    }

    #[test]
    fn parse_handbook_response_auto_repairs_common_model_json_slips() {
        // Trailing commas, a `//` comment and a raw newline inside a string: invalid JSON, but recoverable.
        let resp = "```kounter-handbook\n{\n  // tóm tắt\n  \"featureName\": \"Đơn hàng\",\n  \"summary\": \"Dòng 1\nDòng 2\",\n  \"screens\": [\n    { \"name\": \"Danh sách\", \"actions\": [], },\n  ],\n}\n```";
        let hb = parse_handbook_response_detailed(resp).expect("lenient repair should recover the handbook");
        assert_eq!(hb.feature_name, "Đơn hàng");
        assert_eq!(hb.summary, "Dòng 1\nDòng 2");
        assert_eq!(hb.screens.len(), 1);
    }

    #[test]
    fn repair_json_lenient_keeps_string_contents_intact() {
        let raw = r#"{"a": "x, ] // not a comment /* nor this */", "b": [1, 2,],}"#;
        let v: Value = serde_json::from_str(&repair_json_lenient(raw)).expect("repaired JSON parses");
        assert_eq!(v["a"], "x, ] // not a comment /* nor this */");
        assert_eq!(v["b"], json!([1, 2]));
    }

    #[test]
    fn parse_handbook_response_detailed_explains_failure_reason() {
        let truncated = "```kounter-handbook\n{\"featureName\": \"A\", \"screens\": [ {\"name\": \"B\"";
        assert!(parse_handbook_response_detailed(truncated).unwrap_err().contains("bị cắt giữa chừng"));
        let none = parse_handbook_response_detailed("Không có JSON hợp lệ nào cả").unwrap_err();
        assert!(none.contains("không trả về khối"), "{none}");
        let no_screens = parse_handbook_response_detailed("```kounter-handbook\n{\"featureName\": \"A\"}\n```").unwrap_err();
        assert!(no_screens.contains("screens"), "{no_screens}");
    }

    #[test]
    fn apply_summarize_result_clears_stale_map_but_preserves_resolved_tlnv_and_code_diff_gaps() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let mut task = json!({ "id": "feat-sum-1", "title": "Feature A", "tlnvFiles": [] });

        let prev = BusinessHandbook {
            schema_version: SCHEMA_VERSION,
            feature_name: "Feature A".into(),
            summary: "Cũ".into(),
            tlnv_sources: vec![],
            api_sources: vec![],
            figma_screens: vec![],
            feature_scope: "src/app/features/a".into(),
            summarized_at: Some("2026-12-01T00:00:00Z".into()),
            mapped_at: Some("2026-12-02T00:00:00Z".into()),
            repo_branch: Some("feat/old".into()),
            repo_head: Some("deadbeef".into()),
            screens: vec![],
            gaps: vec![
                HandbookGap {
                    id: "gap-1".into(),
                    severity: "high".into(),
                    category: "missing_rule".into(),
                    title: "Thiếu rule A".into(),
                    source: "tlnv".into(),
                    resolved: true,
                    resolution_note: "Đã chốt A".into(),
                    ..Default::default()
                },
                HandbookGap {
                    id: "gap-2".into(),
                    severity: "medium".into(),
                    category: "ambiguous".into(),
                    title: "Mơ hồ B".into(),
                    source: "tlnv".into(),
                    resolved: false,
                    resolution_note: "Đang chờ BA".into(),
                    ..Default::default()
                },
                HandbookGap {
                    id: "gap-3".into(),
                    severity: "high".into(),
                    category: "code_mismatch".into(),
                    title: "Lệch endpoint C".into(),
                    source: "code_diff".into(),
                    resolved: true,
                    resolution_note: "Giữ theo code".into(),
                    ..Default::default()
                },
                HandbookGap {
                    id: "gap-4".into(),
                    severity: "medium".into(),
                    category: "code_mismatch".into(),
                    title: "Gap chưa xử lý".into(),
                    source: "code_diff".into(),
                    resolved: false,
                    resolution_note: "   ".into(),
                    ..Default::default()
                },
            ],
        };
        save(td, "feat-sum-1", &prev).unwrap();

        let ai_resp = r#"```kounter-handbook
{
  "featureName": "Feature A v2",
  "summary": "Bản tóm tắt mới",
  "screens": [{ "id": "scr-1", "name": "Màn 1", "actions": [] }],
  "gaps": [
    { "id": "gap-1", "severity": "high", "category": "missing_rule", "title": "Thiếu rule A", "source": "tlnv", "resolved": false, "resolutionNote": "" },
    { "id": "gap-9", "severity": "medium", "category": "missing_rule", "title": "Gap mới hoàn toàn", "source": "tlnv" }
  ]
}
```"#;

        apply_summarize_result(td, &mut task, true, "SUCCESS", ai_resp).unwrap();
        let saved = load(td, "feat-sum-1").unwrap().expect("handbook should be saved");
        assert!(saved.summarized_at.is_some());
        assert!(saved.mapped_at.is_none());
        assert!(saved.repo_branch.is_none());
        assert!(saved.repo_head.is_none());
        assert!(task.get("bizflowUpdatedAt").and_then(Value::as_str).is_some());

        let g1 = saved.gaps.iter().find(|g| g.title == "Thiếu rule A").unwrap();
        assert!(g1.resolved);
        assert_eq!(g1.resolution_note, "Đã chốt A");

        let g2 = saved.gaps.iter().find(|g| g.title == "Mơ hồ B").unwrap();
        assert_eq!(g2.resolution_note, "Đang chờ BA");

        let g3 = saved.gaps.iter().find(|g| g.title == "Lệch endpoint C").unwrap();
        assert_eq!(g3.source, "code_diff");
        assert!(g3.resolved);
        assert_eq!(g3.resolution_note, "Giữ theo code");

        assert!(!saved.gaps.iter().any(|g| g.title == "Gap chưa xử lý"));
        assert!(saved.gaps.iter().any(|g| g.title == "Gap mới hoàn toàn"));
    }

    #[test]
    fn apply_map_code_result_stamps_branch_scope_and_preserves_resolutions() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&td).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        run_git(&repo, &["init"]);
        run_git(&repo, &["config", "user.email", "test@example.com"]);
        run_git(&repo, &["config", "user.name", "Test"]);
        run_git(&repo, &["checkout", "-b", "feat/kounter-handbook"]);
        run_git(&repo, &["commit", "--allow-empty", "-m", "init"]);

        let mut task = json!({ "id": "feat-map-1", "title": "Feature B", "tlnvFiles": [] });
        let prev = BusinessHandbook {
            schema_version: SCHEMA_VERSION,
            feature_name: "Feature B".into(),
            summarized_at: Some("2026-12-05T08:00:00.000Z".into()),
            gaps: vec![HandbookGap {
                id: "gap-1".into(),
                title: "Câu hỏi TLNV đã chốt".into(),
                source: "tlnv".into(),
                resolved: true,
                resolution_note: "BE xác nhận trả field status".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        save(&td, "feat-map-1", &prev).unwrap();

        let ai_resp = r#"```kounter-handbook
{
  "featureName": "Feature B",
  "summary": "Đã ghép code",
  "screens": [
    {
      "id": "scr-1",
      "name": "Chi tiết",
      "route": "/b/detail",
      "componentFile": "src/app/features/b/detail.ts",
      "actions": []
    }
  ],
  "gaps": [
    {
      "id": "gap-2",
      "severity": "high",
      "category": "code_mismatch",
      "title": "Code chưa xử lý timeout",
      "source": "code_diff"
    }
  ]
}
```"#;

        apply_map_code_result(&td, &mut task, &repo, "src/app/features/b", "SUCCESS", ai_resp).unwrap();
        let saved = load(&td, "feat-map-1").unwrap().expect("handbook should be saved");
        assert_eq!(saved.summarized_at.as_deref(), Some("2026-12-05T08:00:00.000Z"));
        assert!(saved.mapped_at.is_some());
        assert_eq!(saved.feature_scope, "src/app/features/b");
        assert_eq!(saved.repo_branch.as_deref(), Some("feat/kounter-handbook"));
        assert!(saved.repo_head.as_ref().map(|s| !s.is_empty()).unwrap_or(false));
        assert!(saved
            .gaps
            .iter()
            .any(|g| g.title == "Câu hỏi TLNV đã chốt" && g.resolved && g.resolution_note == "BE xác nhận trả field status"));
        assert!(saved
            .gaps
            .iter()
            .any(|g| g.title == "Code chưa xử lý timeout" && g.source == "code_diff"));
        assert!(task.get("bizflowUpdatedAt").and_then(Value::as_str).is_some());
    }

    #[test]
    fn apply_summarize_and_map_do_not_overwrite_existing_handbook_on_error_or_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&td).unwrap();
        std::fs::create_dir_all(&repo).unwrap();

        let mut task = json!({ "id": "feat-err-1", "title": "Feature C" });
        let sentinel = BusinessHandbook {
            schema_version: SCHEMA_VERSION,
            feature_name: "Sentinel Handbook".into(),
            summary: "Không được phép ghi đè".into(),
            ..Default::default()
        };
        save(&td, "feat-err-1", &sentinel).unwrap();

        let valid_payload = r#"```kounter-handbook
{"featureName":"Overwritten","screens":[]}
```"#;

        apply_summarize_result(&td, &mut task, true, "FAILED", valid_payload).unwrap();
        apply_summarize_result(&td, &mut task, true, "CANCELLED", valid_payload).unwrap();
        apply_summarize_result(&td, &mut task, true, "SUCCESS", "Không có JSON").unwrap();

        apply_map_code_result(&td, &mut task, &repo, "src/app", "FAILED", valid_payload).unwrap();
        apply_map_code_result(&td, &mut task, &repo, "src/app", "CANCELLED", valid_payload).unwrap();
        apply_map_code_result(&td, &mut task, &repo, "src/app", "SUCCESS", "Không có JSON").unwrap();

        let after = load(&td, "feat-err-1").unwrap().unwrap();
        assert_eq!(after.feature_name, "Sentinel Handbook");
        assert_eq!(after.summary, "Không được phép ghi đè");
        assert!(task.get("bizflowUpdatedAt").is_none());
    }

    #[test]
    fn update_gap_resolution_persists_resolved_and_note() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let hb = BusinessHandbook {
            schema_version: SCHEMA_VERSION,
            feature_name: "Feature D".into(),
            gaps: vec![HandbookGap {
                id: "gap-1".into(),
                title: "Cần xác nhận format ngày".into(),
                resolved: false,
                resolution_note: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        save(td, "feat-gap-1", &hb).unwrap();

        let updated = update_gap_resolution(td, "feat-gap-1", "gap-1", true, "Dùng ISO-8601 UTC")
            .unwrap()
            .unwrap();
        assert!(updated.gaps[0].resolved);
        assert_eq!(updated.gaps[0].resolution_note, "Dùng ISO-8601 UTC");

        let reloaded = load(td, "feat-gap-1").unwrap().unwrap();
        assert!(reloaded.gaps[0].resolved);
        assert_eq!(reloaded.gaps[0].resolution_note, "Dùng ISO-8601 UTC");

        assert!(update_gap_resolution(td, "feat-gap-1", "gap-missing", true, "note")
            .unwrap()
            .is_none());
    }

    #[test]
    fn build_map_code_prompt_grounds_with_graph_and_inspector_without_prior_handbook() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        let feat = repo.join("src/app/features/orders");
        std::fs::create_dir_all(&td).unwrap();
        std::fs::create_dir_all(&feat).unwrap();

        std::fs::write(
            feat.join("orders.component.ts"),
            "@Component({ selector: 'app-orders', templateUrl: './orders.component.html' })\nexport class OrdersComponent {\n  onApprove(): void {}\n}\n",
        )
        .unwrap();
        std::fs::write(
            feat.join("orders.component.html"),
            "<button (click)=\"onApprove()\">Duyệt đơn</button>\n",
        )
        .unwrap();

        let tlnv_path = tmp.path().join("orders.md");
        std::fs::write(&tlnv_path, "# Quản lý đơn\n- Bấm Duyệt đơn để xác nhận.\n").unwrap();

        let task = json!({
            "id": "feat-map-ground",
            "title": "Đơn hàng",
            "tlnvFiles": [{
                "name": "orders.md",
                "absPath": path_str(&tlnv_path),
            }]
        });

        let (prompt, resolved_scope) =
            build_map_code_prompt(&td, &task, &repo, Some("src/app/features/orders")).unwrap();
        assert_eq!(resolved_scope, "src/app/features/orders");
        assert!(prompt.contains("app-orders"));
        assert!(prompt.contains("onApprove"));
        assert!(prompt.contains("Duyệt đơn"));
        assert!(prompt.contains("orders.md"));
        assert!(prompt.contains("CHỈ ĐỌC"));
    }

    #[test]
    fn extract_relevant_handbook_context_selects_matching_action_and_resolved_gaps() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();

        // Missing handbook -> None cleanly
        assert!(extract_relevant_handbook_context(td, "feat-none", "duyệt đơn", &[], 4000).is_none());

        let hb = BusinessHandbook {
            schema_version: SCHEMA_VERSION,
            feature_name: "Quản lý đơn hàng".into(),
            summary: "Tạo và duyệt đơn.".into(),
            screens: vec![
                HandbookScreen {
                    id: "scr-order".into(),
                    name: "Danh sách đơn hàng".into(),
                    summary: "Hiển thị danh sách".into(),
                    component_file: Some("src/app/features/orders/order-list.component.ts".into()),
                    actions: vec![HandbookAction {
                        id: "act-approve".into(),
                        name: "Duyệt đơn hàng".into(),
                        phase: "user_action".into(),
                        trigger: "Bấm nút Duyệt đơn".into(),
                        code_ref: Some("order-list.component.ts#L88".into()),
                        rules: vec!["Chỉ OWNER hoặc ADMIN mới được duyệt đơn.".into()],
                        apis: vec![HandbookActionApi {
                            method: "POST".into(),
                            endpoint: "/api/v1/orders/approve".into(),
                            purpose: "Xác nhận duyệt đơn".into(),
                            code_ref: None,
                            fields: vec![HandbookFieldMapping {
                                ui_label: "Lý do".into(),
                                api_field: "reason".into(),
                                direction: "request".into(),
                                ui_target: "Ô nhập lý do trong modal duyệt".into(),
                                note: String::new(),
                            }],
                            response_behaviors: vec![HandbookResponseBehavior {
                                condition: "BE trả ERR_ORDER_CANCELLED".into(),
                                ui_handling: "Hiện toast cảnh báo và reload bảng".into(),
                                status: "ok".into(),
                                actual_in_code: None,
                            }],
                        }],
                        ..Default::default()
                    }],
                    figma_screen_names: vec!["Màn hình Danh sách đơn".into()],
                    ui_display_rules: vec!["Ẩn nút Duyệt nếu trạng thái != CHỜ DUYỆT".into()],
                    ..Default::default()
                },
                HandbookScreen {
                    id: "scr-unrelated".into(),
                    name: "Cấu hình thanh toán".into(),
                    summary: "Cài đặt ví điện tử".into(),
                    actions: vec![HandbookAction {
                        id: "act-wallet".into(),
                        name: "Liên kết ví".into(),
                        trigger: "Bấm Liên kết".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            gaps: vec![HandbookGap {
                id: "gap-1".into(),
                severity: "high".into(),
                title: "Thông báo lỗi khi duyệt đơn đã hủy".into(),
                screen_id: Some("scr-order".into()),
                action_id: Some("act-approve".into()),
                resolved: true,
                resolution_note: "Hiển thị message ERR_ORDER_CANCELLED từ BE".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        save(td, "feat-hb-bug", &hb).unwrap();

        let extracted = extract_relevant_handbook_context(
            td,
            "feat-hb-bug",
            "Bấm Duyệt đơn nhưng không hiện lỗi khi đơn đã hủy",
            &["src/app/features/orders/order-list.component.ts".into()],
            4500,
        )
        .expect("should match scr-order/act-approve");

        assert!(extracted.contains("Duyệt đơn hàng"));
        assert!(extracted.contains("Ẩn nút Duyệt nếu trạng thái != CHỜ DUYỆT"));
        assert!(extracted.contains("Ô nhập lý do trong modal duyệt"));
        assert!(extracted.contains("Phản hồi BE [ok]: BE trả ERR_ORDER_CANCELLED"));
        assert!(extracted.contains("Chỉ OWNER hoặc ADMIN mới được duyệt đơn."));
        assert!(extracted.contains("/api/v1/orders/approve"));
        assert!(extracted.contains("ERR_ORDER_CANCELLED"));
        assert!(!extracted.contains("Liên kết ví"));

        // Completely unrelated query without matching candidate files returns None
        assert!(extract_relevant_handbook_context(td, "feat-hb-bug", "sai chính tả footer", &[], 4500).is_none());
    }

    #[test]
    fn summarize_prompt_supports_api_only_and_three_source_figma_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path().join("tasks");
        let task_id = "feat-3src";
        let api_path = tmp.path().join("packages-api.md");
        std::fs::write(
            &api_path,
            "# API Packages\n- GET /v1/packages trả { items, total }\n",
        )
        .unwrap();

        let mut screens = Vec::new();
        for i in 1..=25 {
            let sid = format!("scr-{i}");
            let sdir = td.join(task_id).join("screens").join(&sid);
            std::fs::create_dir_all(&sdir).unwrap();
            std::fs::write(
                sdir.join("design-summary.md"),
                format!("# Summary {i}\n- Nut tao goi {i}\n{}", "x".repeat(900)),
            )
            .unwrap();
            screens.push(json!({
                "id": sid,
                "screenName": format!("Màn hình {i}"),
                "frameRole": if i <= 3 { "screen" } else { "state" },
                "included": i != 25,
                "displayCondition": if i == 25 { "Khi ẩn" } else { "" },
                "notes": format!("Note màn {i}"),
            }));
        }

        let mut task = json!({
            "id": task_id,
            "title": "Quản lý gói",
            "tlnvFiles": [],
            "apiFiles": [{
                "name": "packages-api.md",
                "absPath": path_str(&api_path),
            }],
            "apiNote": "Ưu tiên kiểm tra mã lỗi ERR_EXPIRED",
            "screens": screens,
        });

        let prompt_with_figma =
            build_summarize_prompt(&td, &task, true).expect("API-only prompt should succeed");
        assert!(prompt_with_figma.contains("GET /v1/packages"));
        assert!(prompt_with_figma.contains("Ưu tiên kiểm tra mã lỗi ERR_EXPIRED"));
        assert!(prompt_with_figma.contains("Tổng quan màn hình Figma"));
        assert!(prompt_with_figma.contains("Màn hình 1"));
        assert!(prompt_with_figma.contains("Màn hình 25"));

        let prompt_no_figma =
            build_summarize_prompt(&td, &task, false).expect("API-only without figma should succeed");
        assert!(!prompt_no_figma.contains("Tổng quan màn hình Figma"));

        // Verify apply_summarize_result clears figma_screens when include_figma is false
        // and apply_map_code_result preserves api_sources & figma_screens from Stage 1
        let ai_stage1 = r#"```kounter-handbook
{
  "featureName": "Quản lý gói",
  "screens": [
    {
      "id": "scr-1",
      "name": "Danh sách gói",
      "figmaScreenNames": ["Màn hình 1"],
      "uiDisplayRules": ["Ẩn nút Xóa khi gói đang active"],
      "actions": [
        {
          "id": "act-load",
          "name": "Tải danh sách",
          "phase": "on_load",
          "apis": [
            {
              "method": "GET",
              "endpoint": "/v1/packages",
              "fields": [
                { "uiLabel": "Tên gói", "apiField": "name", "direction": "response", "uiTarget": "Cột Tên bảng" }
              ],
              "responseBehaviors": [
                { "condition": "items = []", "uiHandling": "Hiện Empty State", "status": "spec_only" }
              ]
            }
          ]
        }
      ]
    }
  ],
  "gaps": [
    { "id": "gap-api", "title": "Lệch trường", "source": "API_MISMATCH" },
    { "id": "gap-fig", "title": "Lệch Figma", "source": "figma_vs_tlnv" },
    { "id": "gap-af", "title": "API vs Figma", "source": "api_vs_figma" }
  ]
}
```"#;

        apply_summarize_result(&td, &mut task, true, "SUCCESS", ai_stage1).unwrap();
        let saved1 = load(&td, task_id).unwrap().unwrap();
        assert_eq!(saved1.api_sources.len(), 1);
        assert_eq!(saved1.figma_screens.len(), 25);
        assert_eq!(saved1.screens[0].actions[0].phase, "on_load");
        assert_eq!(saved1.gaps[0].source, "api_vs_tlnv");
        assert_eq!(saved1.gaps[1].source, "figma_vs_tlnv");
        assert_eq!(saved1.gaps[2].source, "api_vs_figma");

        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        apply_map_code_result(&td, &mut task, &repo, "src/app/packages", "SUCCESS", ai_stage1).unwrap();
        let saved2 = load(&td, task_id).unwrap().unwrap();
        assert_eq!(saved2.api_sources.len(), 1);
        assert_eq!(saved2.figma_screens.len(), 25);

        apply_summarize_result(&td, &mut task, false, "SUCCESS", ai_stage1).unwrap();
        let saved3 = load(&td, task_id).unwrap().unwrap();
        assert!(saved3.figma_screens.is_empty());
    }

    #[test]
    fn extract_figma_screen_boxes_normalizes_text_and_control_coords_and_skips_root_wrapper() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let task_id = "feat-ir-boxes";
        let sid = "scr-main";
        let sdir = screen_dir(td, task_id, sid).unwrap();
        std::fs::create_dir_all(&sdir).unwrap();

        let ir = json!({
            "id": "0:1",
            "name": "Root Frame",
            "type": "FRAME",
            "layout": { "width": 1000, "height": 500, "rx": 0, "ry": 0 },
            "children": [
                {
                    "id": "0:2",
                    "name": "Full Wrapper",
                    "type": "FRAME",
                    "layout": { "width": 980, "height": 480, "rx": 10, "ry": 10 },
                    "children": [
                        {
                            "id": "0:3",
                            "name": "TitleLabel",
                            "type": "TEXT",
                            "text": "Tên gói cước",
                            "layout": { "width": 200, "height": 24, "rx": 100, "ry": 50 }
                        },
                        {
                            "id": "0:4",
                            "name": "SubmitButton",
                            "type": "INSTANCE",
                            "layout": { "width": 120, "height": 40, "rx": 800, "ry": 400 }
                        }
                    ]
                }
            ]
        });
        std::fs::write(sdir.join("design-ir.json"), serde_json::to_string(&ir).unwrap()).unwrap();

        let extracted = extract_figma_screen_boxes(td, task_id, sid)
            .unwrap()
            .expect("should extract boxes");
        let boxes = extracted["boxes"].as_array().unwrap();
        assert_eq!(boxes.len(), 2, "giant wrapper without text should be skipped");
        assert_eq!(boxes[0]["text"], "Tên gói cước");
        assert!((boxes[0]["x"].as_f64().unwrap() - 0.1).abs() < 1e-6);
        assert!((boxes[0]["y"].as_f64().unwrap() - 0.1).abs() < 1e-6);
        assert_eq!(boxes[1]["name"], "SubmitButton");
    }

    #[test]
    fn upsert_pin_persists_replaces_and_removes_manual_pin_overrides() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let task_id = "feat-pins";
        std::fs::create_dir_all(task_dir(td, task_id).unwrap()).unwrap();

        let p1 = HandbookPinOverride {
            pin_key: "act-1::output::name".into(),
            figma_screen_id: "scr-1".into(),
            x: 0.25,
            y: 0.40,
            w: 0.12,
            h: 0.05,
        };
        let after_insert = upsert_pin(td, task_id, p1, false).unwrap();
        assert_eq!(after_insert.len(), 1);

        let p1_moved = HandbookPinOverride {
            pin_key: "act-1::output::name".into(),
            figma_screen_id: "scr-1".into(),
            x: 1.5, // should clamp
            y: -0.2,
            w: 0.08,
            h: 0.04,
        };
        let after_move = upsert_pin(td, task_id, p1_moved.clone(), false).unwrap();
        assert_eq!(after_move.len(), 1);
        assert!((after_move[0].x - 1.0).abs() < 1e-6);
        assert!((after_move[0].y - 0.0).abs() < 1e-6);

        let after_remove = upsert_pin(td, task_id, p1_moved, true).unwrap();
        assert!(after_remove.is_empty());
    }

    #[test]
    fn figma_manifest_emits_shared_screen_group_note_once_per_group() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let task_id = "feat-manifest-group-note";
        std::fs::create_dir_all(td.join(task_id).join("screens").join("scr-1")).unwrap();
        std::fs::create_dir_all(td.join(task_id).join("screens").join("scr-2")).unwrap();

        let task = json!({
            "id": task_id,
            "title": "Quản lý nhân sự",
            "screenGroupNotes": {
                "quản lý nhân sự": "Filter giữ nguyên khi đổi tab"
            },
            "screens": [
                {
                    "id": "scr-1",
                    "screenName": "Quản lý nhân sự",
                    "frameRole": "screen",
                    "stateLabel": "Mặc định",
                    "notes": "Ghi chú riêng 1"
                },
                {
                    "id": "scr-2",
                    "screenName": "Quản lý nhân sự",
                    "frameRole": "state",
                    "stateLabel": "Trống",
                    "notes": "Ghi chú riêng 2"
                }
            ]
        });

        let (manifest, _) = format_figma_manifest(td, &task, 4000);
        assert_eq!(
            manifest.matches("Ghi chú chung màn hình: Filter giữ nguyên khi đổi tab").count(),
            1,
            "{manifest}"
        );
        assert!(manifest.contains("Ghi chú riêng 1"), "{manifest}");
        assert!(manifest.contains("Ghi chú riêng 2"), "{manifest}");
    }

    #[test]
    fn compute_handbook_file_drift_detects_uncommitted_mapped_files() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(repo)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed", args);
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.email", "t@t.local"]);
        run(&["config", "user.name", "Test"]);
        std::fs::create_dir_all(repo.join("src/cart")).unwrap();
        std::fs::write(repo.join("src/cart/cart.component.ts"), "export class Cart {}\n").unwrap();
        std::fs::write(repo.join("src/cart/other.ts"), "export const x = 1;\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);

        let head = run_git_quick(repo, &["rev-parse", "--short", "HEAD"]);
        // Uncommitted edit to cart.component.ts
        std::fs::write(repo.join("src/cart/cart.component.ts"), "export class Cart { v = 2; }\n").unwrap();

        let hb = BusinessHandbook {
            repo_head: Some(head),
            screens: vec![HandbookScreen {
                id: "scr-cart".into(),
                name: "Giỏ hàng".into(),
                component_file: Some("src/cart/cart.component.ts".into()),
                actions: vec![
                    HandbookAction {
                        id: "act-pay".into(),
                        name: "Thanh toán".into(),
                        code_ref: Some("@src/cart/cart.component.ts:12".into()),
                        ..Default::default()
                    },
                    HandbookAction {
                        id: "act-other".into(),
                        name: "Khác".into(),
                        code_ref: Some("src/cart/other.ts#L1-L5".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };

        let report = compute_handbook_file_drift(repo, &hb);
        assert!(report.working_tree_dirty);
        assert_eq!(report.affected_files, vec!["src/cart/cart.component.ts"]);
        assert_eq!(report.stale_screen_ids, vec!["scr-cart"]);
        assert_eq!(report.stale_action_ids, vec!["scr-cart::act-pay"]);

        // Verify unstaged Vietnamese UTF-8 filename + missing repo_head does not panic or drop first char
        std::fs::write(repo.join("đơn.ts"), "export const a = 1;\n").unwrap();
        let hb_no_head = BusinessHandbook {
            repo_head: Some("--output=/tmp/pwn".into()), // must be ignored (flag injection guard)
            screens: vec![HandbookScreen {
                id: "scr-vi".into(),
                name: "Đơn hàng".into(),
                component_file: Some(r"C:\repo\đơn.ts:42".into()),
                actions: vec![HandbookAction {
                    id: "act-1".into(),
                    code_ref: Some("src/cart/cart.component.ts:10-20".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let report2 = compute_handbook_file_drift(repo, &hb_no_head);
        assert!(report2.changed_files.iter().any(|p| p == "src/cart/cart.component.ts"));
        assert!(report2.changed_files.iter().any(|p| p == "đơn.ts"));
        assert_eq!(report2.stale_screen_ids, vec!["scr-vi"]);
        assert_eq!(report2.stale_action_ids, vec!["scr-vi::act-1"]);
    }

    #[test]
    fn export_handbook_to_tlgp_draft_writes_markdown_and_json_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let task_id = "feat-biz-tlgp";
        let hb = BusinessHandbook {
            feature_name: "Thanh toán đơn hàng".into(),
            summary: "Cho phép thanh toán nhiều gói".into(),
            screens: vec![HandbookScreen {
                id: "scr-1".into(),
                name: "Màn hình thanh toán".into(),
                summary: "Hiển thị tổng tiền và nút xác nhận".into(),
                route: Some("/checkout".into()),
                component_file: Some("src/checkout.component.ts".into()),
                ui_display_rules: vec!["Ẩn nút xác nhận khi tổng = 0".into()],
                actions: vec![HandbookAction {
                    id: "act-1".into(),
                    name: "Bấm Xác nhận".into(),
                    trigger: "Click nút Xác nhận".into(),
                    rules: vec!["Validate số điện thoại".into()],
                    apis: vec![HandbookActionApi {
                        method: "POST".into(),
                        endpoint: "/api/orders/confirm".into(),
                        fields: vec![HandbookFieldMapping {
                            ui_label: "Mã giảm giá".into(),
                            api_field: "couponCode".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        save(td, task_id, &hb).unwrap();
        let task = json!({ "id": task_id, "title": "Checkout" });

        let out = export_handbook_to_tlgp_draft(td, &task).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["screenCount"], 1);
        assert_eq!(out["actionCount"], 1);
        assert_eq!(out["apiCount"], 1);
        let md = out["markdown"].as_str().unwrap();
        assert!(md.contains("Màn hình thanh toán"));
        assert!(md.contains("POST /api/orders/confirm"));
        assert!(md.contains("Mã giảm giá→couponCode"));
        assert!(Path::new(out["draftMdPath"].as_str().unwrap()).is_file());
        assert!(Path::new(out["draftJsonPath"].as_str().unwrap()).is_file());
    }
}
