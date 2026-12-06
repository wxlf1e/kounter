//! Sổ tay Nghiệp vụ 2 bước (Business Handbook) — `<taskDir>/bizflow/handbook.json`.
//!
//! Pipeline:
//! 1. Stage 1 (`Tóm tắt TLNV`): đọc TLNV gốc (.md/.txt/.docx) -> AI chỉ đọc -> tóm tắt màn hình,
//!    thao tác, ngoại lệ & điểm cần làm rõ (`source: "tlnv"`).
//! 2. Stage 2 (`Ghép Code & API`): kết hợp Knowledge Graph (`bugfix_graph`) + Component Inspector
//!    (`component_inspector`) -> AI chỉ đọc -> gắn `codeRef`, `apis` + `fields`, kiểm tra
//!    `edgeCases`, phát hiện `codeDeviations` & `gaps` (`source: "code_diff"`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::bugfix_graph::{build_feature_code_graph, discover_feature_dirs, resolve_default_scope_dir};
use crate::component_inspector::inspect_component;
use crate::prompts::{clean_tlnv_markdown, read_tlnv_source};
use crate::tasks::{obj_mut, task_dir, task_id_of};
use crate::util::{self, js};

pub const SCHEMA_VERSION: u32 = 2;
const MAX_TLNV_TOTAL_BYTES: usize = 48 * 1024;
const MAX_GROUNDING_BYTES: usize = 28 * 1024;
const MAX_EXISTING_CONTEXT_BYTES: usize = 24 * 1024;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_direction() -> String {
    "both".to_string()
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
    pub note: String,
}

impl Default for HandbookFieldMapping {
    fn default() -> Self {
        Self {
            ui_label: String::new(),
            api_field: String::new(),
            direction: default_direction(),
            note: String::new(),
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookAction {
    pub id: String,
    pub name: String,
    pub trigger: String,
    pub code_ref: Option<String>,
    pub rules: Vec<String>,
    pub apis: Vec<HandbookActionApi>,
    pub edge_cases: Vec<HandbookEdgeCase>,
    pub code_deviations: Vec<HandbookDeviation>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HandbookScreen {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub route: Option<String>,
    pub component_file: Option<String>,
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
    pub source: String, // "tlnv" | "code_diff"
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

static RE_HANDBOOK_FENCE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)```(kounter-handbook|json)?\s*(\{.*?\})\s*```").unwrap());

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

fn run_git_quick(repo_root: &Path, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("git");
    util::no_window(&mut cmd);
    cmd.current_dir(repo_root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    match cmd.output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    }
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

fn task_tlnv_sources(task: &Value) -> Vec<HandbookSource> {
    task.get("tlnvFiles")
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

fn format_tlnv_sources_clipped(sources: &[HandbookSource], total_budget: usize) -> (String, usize) {
    let mut remaining = total_budget;
    let mut blocks = Vec::new();
    let mut readable_count = 0usize;

    for (idx, src) in sources.iter().enumerate() {
        let Some(raw) = read_tlnv_source(Path::new(&src.abs_path)) else {
            blocks.push(format!(
                "### Nguồn {}: {}\n- Đường dẫn: `{}`\n- Trạng thái: Không đọc được định dạng hoặc file không tồn tại.\n",
                idx + 1,
                src.name,
                src.abs_path
            ));
            continue;
        };
        readable_count += 1;
        let clean = clean_tlnv_markdown(&raw);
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

    (blocks.join("\n"), readable_count)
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

fn normalize_gap_source(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "code_diff" | "codediff" | "code" => "code_diff".into(),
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
            for api in &mut act.apis {
                let m = api.method.trim();
                if !m.is_empty() {
                    api.method = m.to_ascii_uppercase();
                }
                for f in &mut api.fields {
                    f.direction = normalize_direction(&f.direction);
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

fn merge_resolved_gaps(prev: Option<&BusinessHandbook>, next: &mut BusinessHandbook) {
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
            let same_id = !pg.id.trim().is_empty() && pg.id == ng.id;
            let same_title = !pg.title.trim().is_empty()
                && pg.title.trim().eq_ignore_ascii_case(ng.title.trim())
                && pg.source == ng.source;
            same_id || same_title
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
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(handbook)?;
    let tmp = p.with_file_name(".handbook.json.tmp");
    std::fs::write(&tmp, body.as_bytes())?;
    std::fs::rename(&tmp, &p)?;
    Ok(p)
}

/// `{ ok, exists, handbook, tlnvFiles, featureDirs, defaultScope }` used by `GET /bizflow`.
pub fn load_response(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let handbook = load(tasks_dir, &task_id)?;
    let tlnv_files = task
        .get("tlnvFiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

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

    Ok(json!({
        "ok": true,
        "exists": handbook.is_some(),
        "handbook": handbook,
        "tlnvFiles": tlnv_files,
        "featureDirs": feature_dirs,
        "defaultScope": default_scope,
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

// ---------------------------------------------------------------------------------------------
// Prompt builders (Stage 1 & Stage 2)
// ---------------------------------------------------------------------------------------------

const HANDBOOK_SCHEMA_EXAMPLE: &str = r#"```kounter-handbook
{
  "featureName": "Tên tính năng bằng tiếng Việt dễ hiểu",
  "summary": "Tóm tắt ngắn gọn 2-3 câu mục tiêu nghiệp vụ của tính năng",
  "tlnvSources": [{ "name": "ten-file.docx", "absPath": "/abs/path/to/file.docx" }],
  "screens": [
    {
      "id": "scr-1",
      "name": "Tên màn hình / khu vực UI",
      "summary": "Người dùng làm gì trên màn hình này",
      "route": null,
      "componentFile": null,
      "actions": [
        {
          "id": "act-1",
          "name": "Tên thao tác (VD: Tạo mới gói cước)",
          "trigger": "Khi người dùng bấm nút Tạo mới hoặc gửi form",
          "codeRef": null,
          "rules": ["Điều kiện/quy tắc nghiệp vụ quan trọng bằng tiếng Việt dễ hiểu"],
          "apis": [
            {
              "method": "POST",
              "endpoint": "/v1/example (nếu TLNV có nêu, không có thì để mảng rỗng)",
              "purpose": "Mục đích gọi API",
              "codeRef": null,
              "fields": [
                { "uiLabel": "Tên trên UI", "apiField": "fieldName", "direction": "request|response|both", "note": "Ghi chú validate/hiển thị" }
              ]
            }
          ],
          "edgeCases": [
            {
              "scenario": "Tình huống ngoại lệ / biên",
              "expectedByTlnv": "TLNV quy định xử lý thế nào",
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
      "category": "missing_rule",
      "title": "Tiêu đề ngắn gọn điểm chưa rõ",
      "detail": "Giải thích chi tiết chỗ thiếu/mơ hồ trong TLNV",
      "screenId": "scr-1",
      "actionId": "act-1",
      "questionForTeam": "Câu hỏi cụ thể để hỏi BA/BE/QA chốt phương án",
      "source": "tlnv",
      "resolved": false,
      "resolutionNote": ""
    }
  ]
}
```"#;

pub fn build_summarize_prompt(task: &Value) -> Result<String> {
    let sources = task_tlnv_sources(task);
    if sources.is_empty() {
        bail!("Feature chưa có file TLNV. Hãy gắn file TLNV (.md / .txt / .docx) trước khi tóm tắt.");
    }

    let (tlnv_body, readable_count) = format_tlnv_sources_clipped(&sources, MAX_TLNV_TOTAL_BYTES);
    if readable_count == 0 {
        bail!("Không đọc được file TLNV nào (chỉ hỗ trợ .md / .txt / .markdown / .docx).");
    }

    let title = js::or_str(task.get("title"), "Tính năng");
    let tlnv_note = js::trim_str(task.get("tlnvNote"));
    let file_list = sources
        .iter()
        .map(|s| format!("- `{}` (`{}`)", s.name, s.abs_path))
        .collect::<Vec<_>>()
        .join("\n");

    let mut prompt = String::new();
    prompt.push_str(&format!(
        "# Yêu cầu: Lập Sổ tay Nghiệp vụ (Giai đoạn 1 — Tóm tắt TLNV) cho tính năng \"{title}\"\n\n"
    ));
    prompt.push_str("## QUY TẮC BẮT BUỘC — CHỈ ĐỌC (READ-ONLY)\n");
    prompt.push_str("- TUYỆT ĐỐI KHÔNG tạo, sửa, hoặc xóa bất kỳ file nào trong workspace hay thư mục task.\n");
    prompt.push_str("- KHÔNG chạy lệnh chỉnh sửa code. Nếu cần xem thêm nội dung bị cắt của file TLNV, chỉ dùng công cụ đọc file tại đường dẫn tuyệt đối bên dưới.\n\n");

    prompt.push_str("## Tài liệu TLNV đính kèm\n");
    prompt.push_str(&file_list);
    prompt.push('\n');
    if !tlnv_note.is_empty() {
        prompt.push_str(&format!("\n### Ghi chú thêm từ người dùng\n{tlnv_note}\n"));
    }

    prompt.push_str("\n## Cách trình bày & yêu cầu đầu ra\n");
    prompt.push_str("- Viết hoàn toàn bằng **tiếng Việt tự nhiên, dễ hiểu hàng ngày** cho PM/QA/Dev (tổ chức theo từng **Màn hình** và **Thao tác người dùng**, tránh thuật ngữ học thuật khô cứng).\n");
    prompt.push_str("- Tách rõ từng màn hình (`screens`) và từng thao tác (`actions`): điều kiện/quy tắc nghiệp vụ (`rules`), API nếu tài liệu có nhắc (`apis`), kịch bản biên/ngoại lệ (`edgeCases` với `status: \"tlnv_only\"`, `actualInCode: null`).\n");
    prompt.push_str("- Mọi điểm mơ hồ, thiếu điều kiện, thiếu message lỗi hoặc mâu thuẫn trong TLNV đưa vào `gaps` với `source: \"tlnv\"` và `questionForTeam` thật cụ thể.\n");
    prompt.push_str("- Kết thúc câu trả lời bằng đúng **1 khối code fence** ```` ```kounter-handbook ... ``` ```` chứa JSON hợp lệ theo mẫu sau:\n\n");
    prompt.push_str(HANDBOOK_SCHEMA_EXAMPLE);
    prompt.push_str("\n\n## Nội dung TLNV đã trích xuất (tối đa 48 KB)\n\n");
    prompt.push_str(&tlnv_body);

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

    // Build business context: prefer existing handbook.json (Stage 1), fallback to reading TLNV files directly
    let sources = task_tlnv_sources(task);
    if existing.is_none() && sources.is_empty() {
        bail!("Chưa có Sổ tay nghiệp vụ hoặc file TLNV. Hãy gắn file TLNV và chạy \"Tóm tắt TLNV\" trước khi ghép code.");
    }
    let business_context = if let Some(hb) = &existing {
        let raw_json = serde_json::to_string_pretty(hb).unwrap_or_default();
        let clipped = clip_utf8_bytes(&raw_json, MAX_EXISTING_CONTEXT_BYTES);
        let suffix = if clipped.len() < raw_json.len() {
            "\n... (rút gọn handbook hiện tại)"
        } else {
            ""
        };
        format!("## Sổ tay hiện tại (Giai đoạn 1 — hãy giữ nguyên ý nghĩa đúng & làm giàu bằng code thực tế)\n```json\n{clipped}{suffix}\n```")
    } else if !sources.is_empty() {
        let (tlnv_body, _) = format_tlnv_sources_clipped(&sources, MAX_EXISTING_CONTEXT_BYTES);
        format!("## Tài liệu TLNV gốc (Chưa chạy Giai đoạn 1 — hãy đọc TLNV kết hợp code thực tế để lập Sổ tay hoàn chỉnh)\n{tlnv_body}")
    } else {
        "## Ngữ cảnh TLNV\nChưa có handbook Giai đoạn 1 và chưa gắn file TLNV — hãy lập sổ tay nghiệp vụ dựa trên code thực tế trong scope.".to_string()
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
    prompt.push_str("- Gắn `route`, `componentFile`, và `codeRef` (`relative/path.ts#L10-L45`) cho từng màn hình và thao tác.\n");
    prompt.push_str("- Trong mỗi `apis[]`, điền đủ `method`, `endpoint`, `purpose`, `codeRef` và ánh xạ `fields[]` (`uiLabel` ↔ `apiField`, `direction`: `request`|`response`|`both`, `note`).\n");
    prompt.push_str("- Đối chiếu `edgeCases[]`: cập nhật `actualInCode` và `status` (`ok` | `missing` | `mismatch` | `tlnv_only`).\n");
    prompt.push_str("- Ghi nhận mọi sai lệch giữa TLNV và code thực tế vào `codeDeviations[]` (`severity`: `high`|`medium`).\n");
    prompt.push_str("- Giữ lại các `gaps` từ TLNV (`source: \"tlnv\"`) và bổ sung các phát hiện sai lệch/thiếu hụt mới vào `gaps` với `source: \"code_diff\"`.\n");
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

pub fn parse_handbook_response(response_text: &str) -> Option<BusinessHandbook> {
    let caps: Vec<_> = RE_HANDBOOK_FENCE.captures_iter(response_text).collect();

    let mut chosen: Option<Value> = None;
    for prefer_tagged in [true, false] {
        for cap in caps.iter().rev() {
            let tag = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if prefer_tagged && tag != "kounter-handbook" {
                continue;
            }
            let raw_json = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            if let Ok(v) = serde_json::from_str::<Value>(raw_json) {
                if v.get("screens").and_then(Value::as_array).is_some() {
                    chosen = Some(v);
                    break;
                }
            }
        }
        if chosen.is_some() {
            break;
        }
    }

    if chosen.is_none() {
        if let (Some(start), Some(end)) = (response_text.find('{'), response_text.rfind('}')) {
            if start < end {
                if let Ok(v) = serde_json::from_str::<Value>(&response_text[start..=end]) {
                    if v.get("screens").and_then(Value::as_array).is_some() {
                        chosen = Some(v);
                    }
                }
            }
        }
    }

    let val = chosen?;
    let mut hb: BusinessHandbook = serde_json::from_value(val).ok()?;
    normalize_handbook(&mut hb);
    Some(hb)
}

pub fn apply_summarize_result(
    tasks_dir: &Path,
    task: &mut Value,
    run_status: &str,
    response_text: &str,
) -> Result<()> {
    if run_status != "SUCCESS" {
        return Ok(());
    }
    let Some(mut next) = parse_handbook_response(response_text) else {
        return Ok(());
    };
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

    merge_resolved_gaps(prev.as_ref(), &mut next);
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
    let Some(mut next) = parse_handbook_response(response_text) else {
        return Ok(());
    };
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

    merge_resolved_gaps(prev.as_ref(), &mut next);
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
        assert_eq!(hb.screens[0].actions[0].apis[0].fields[0].direction, "both");
        assert_eq!(hb.screens[0].actions[0].edge_cases[0].status, "tlnv_only");
        assert_eq!(hb.screens[0].actions[0].code_deviations[0].severity, "medium");
        assert!(hb.gaps.is_empty());
    }

    #[test]
    fn build_summarize_prompt_truncates_large_utf8_tlnv_safely() {
        let tmp = tempfile::tempdir().unwrap();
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

        let prompt = build_summarize_prompt(&task).expect("should build prompt without panic");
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
    fn apply_summarize_result_clears_stale_map_but_preserves_resolved_tlnv_and_code_diff_gaps() {
        let tmp = tempfile::tempdir().unwrap();
        let td = tmp.path();
        let mut task = json!({ "id": "feat-sum-1", "title": "Feature A", "tlnvFiles": [] });

        let prev = BusinessHandbook {
            schema_version: SCHEMA_VERSION,
            feature_name: "Feature A".into(),
            summary: "Cũ".into(),
            tlnv_sources: vec![],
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

        apply_summarize_result(td, &mut task, "SUCCESS", ai_resp).unwrap();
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

        apply_summarize_result(&td, &mut task, "FAILED", valid_payload).unwrap();
        apply_summarize_result(&td, &mut task, "CANCELLED", valid_payload).unwrap();
        apply_summarize_result(&td, &mut task, "SUCCESS", "Không có JSON").unwrap();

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
}
