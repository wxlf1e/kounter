//! Kounter Fix Bug Engine:
//! - Multi-format `HT:` / `MM:` batch parser (plain text, numbered lists, Excel/Sheets TSV, shorthand `>`).
//! - Persistent bug lifecycle (`open` -> `fixing` -> `ready_to_test` -> `done` | `failed` -> `committed`).
//! - Inline Fail feedback with screenshots & full Re-Fix packet generation (with ACP native image blocks).
//! - Selective Safe Git Commit for choosing 1 or more `done` bugs without staging `failed` bug code.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::acp::PromptImage;
use crate::bugfix_graph::{
    analyze_bug_conflicts, build_feature_code_graph, localize_bug_with_shared_fallback,
    normalize_vi, save_semantic_notes, BugCandidateFile, FeatureCodeGraph,
};
use crate::tasks::{obj_mut, task_dir, task_id_of};
use crate::util::{self, js};

static RE_HT_PREFIX: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:[-*•]\s*)?(?:(?:#|bug\s*)?\d+[.):\-\s]+)?(?:hiện\s*tại\s*(?:\(\s*ht\s*\)|ht)?|thực\s*tế|actual|ht)\s*[:\-]\s*(.*)$").unwrap()
});
static RE_MM_PREFIX: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:[-*•]\s*)?(?:mong\s*muốn\s*(?:\(\s*mm\s*\)|mm)?|kỳ\s*vọng|expected|mm)\s*[:\-]\s*(.*)$").unwrap()
});
static RE_BUG_HEADER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:[-*•]\s*)?(?:bug\s*#?\d+|#\d+|\d+[.)])\s*[:\-]?\s*(.*)$").unwrap()
});
static RE_RESULT_BLOCK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)```(?:kounter-bug-result|json)\s*(\{.*?\}|\[.*?\])\s*```").unwrap()
});
static RE_TRACE_BLOCK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)```(kounter-bug-trace|json)\s*(\{.*?\})\s*```").unwrap()
});
static RE_VAULT_NOTES_BLOCK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)```(?:kounter-vault-notes|json)\s*(\{.*?\})\s*```").unwrap()
});

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugAttachment {
    pub file_name: String,
    pub rel_path: String,
    pub mime_type: String,
    #[serde(default)]
    pub label: String,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugAttempt {
    pub attempt_no: u32,
    pub run_id: String,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    pub outcome: String, // "running" | "ready_to_test" | "done" | "failed" | "cancelled" | "error"
    #[serde(default)]
    pub root_cause: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub self_test_hint: String,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub fail_note: String,
    #[serde(default)]
    pub fail_attachments: Vec<BugAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugTraceResult {
    #[serde(default)]
    pub verdict: String, // "fe" | "be" | "both" | "need_network"
    #[serde(default)]
    pub verdict_headline: String,
    #[serde(default)]
    pub ui_location: String,
    #[serde(default)]
    pub code_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_line: Option<usize>,
    #[serde(default)]
    pub api_endpoint: String,
    #[serde(default)]
    pub api_fields: String,
    #[serde(default)]
    pub explanation: Vec<String>,
    #[serde(default)]
    pub handoff_message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_needed_hint: Option<String>,
    #[serde(default)]
    pub traced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugFixBrief {
    #[serde(default)]
    pub what_changed: Vec<String>,
    #[serde(default)]
    pub local_test_steps: Vec<String>,
    #[serde(default)]
    pub tester_reply: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugTypeCheckResult {
    pub ok: bool,
    pub tool: String,
    pub duration_ms: u64,
    pub total_errors: usize,
    #[serde(default)]
    pub relevant_errors: Vec<String>,
    #[serde(default)]
    pub checked_at: String,
    #[serde(default)]
    pub auto_healed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BugItem {
    pub id: String,
    pub title: String,
    pub ht: String,
    pub mm: String,
    pub category: String,
    pub status: String, // "open" | "tracing" | "fixing" | "ready_to_test" | "done" | "failed" | "committed"
    #[serde(default)]
    pub extra_context: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked_screen_id: Option<String>,
    #[serde(default)]
    pub attachments: Vec<BugAttachment>,
    #[serde(default)]
    pub candidates: Vec<BugCandidateFile>,
    #[serde(default)]
    pub matched_node_ids: Vec<String>,
    #[serde(default)]
    pub blast_radius_node_ids: Vec<String>,
    #[serde(default)]
    pub matched_i18n_keys: Vec<String>,
    #[serde(default)]
    pub attempts: Vec<BugAttempt>,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_cause: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_test_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_fail_note: Option<String>,
    #[serde(default)]
    pub fail_attachments: Vec<BugAttachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub network_snippet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<BugTraceResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_brief: Option<BugFixBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_check: Option<BugTypeCheckResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugInvariant {
    pub id: String,
    pub bug_id: String,
    pub rule: String,
    #[serde(default)]
    pub files: Vec<String>,
    pub created_at: String,
}

pub const MAX_WARM_SESSION_TURNS: u32 = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugfixWorkspace {
    #[serde(default)]
    pub scope_dir: String,
    #[serde(default = "default_strategy")]
    pub strategy: String,
    #[serde(default = "default_next_seq")]
    pub next_seq: u32,
    #[serde(default)]
    pub bugs: Vec<BugItem>,
    #[serde(default)]
    pub invariants: Vec<BugInvariant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warm_conversation_id: Option<String>,
    #[serde(default)]
    pub warm_session_turns: u32,
}

fn default_strategy() -> String {
    "fast".into()
}

fn default_next_seq() -> u32 {
    1
}

impl Default for BugfixWorkspace {
    fn default() -> Self {
        Self {
            scope_dir: String::new(),
            strategy: default_strategy(),
            next_seq: 1,
            bugs: Vec::new(),
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedBugDraft {
    pub title: String,
    pub ht: String,
    pub mm: String,
    pub category: String,
    pub extra_context: String,
}

pub fn bugfix_dir(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    Ok(task_dir(tasks_dir, task_id)?.join("bugfix"))
}

pub fn vault_dir(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    Ok(bugfix_dir(tasks_dir, task_id)?.join("vault"))
}

pub fn load_workspace(tasks_dir: &Path, task_id: &str) -> Result<BugfixWorkspace> {
    let p = bugfix_dir(tasks_dir, task_id)?.join("bugs.json");
    if !p.is_file() {
        return Ok(BugfixWorkspace::default());
    }
    let raw = std::fs::read_to_string(&p)?;
    Ok(serde_json::from_str::<BugfixWorkspace>(&raw).unwrap_or_default())
}

pub fn save_workspace(tasks_dir: &Path, task_id: &str, ws: &BugfixWorkspace) -> Result<()> {
    let dir = bugfix_dir(tasks_dir, task_id)?;
    let p = dir.join("bugs.json");
    let body = serde_json::to_string_pretty(ws)?;
    util::atomic_write_bytes(&p, body.as_bytes())?;
    Ok(())
}

/// Syncs lightweight bug count badge (`bugfixSummary`) onto `task.json` for Sidebar display.
pub fn sync_task_bugfix_summary(task: &mut Value, ws: &BugfixWorkspace) {
    let total = ws.bugs.len();
    let open = ws
        .bugs
        .iter()
        .filter(|b| b.status == "open" || b.status == "fixing" || b.status == "tracing")
        .count();
    let ready_to_test = ws.bugs.iter().filter(|b| b.status == "ready_to_test").count();
    let done = ws.bugs.iter().filter(|b| b.status == "done").count();
    let failed = ws.bugs.iter().filter(|b| b.status == "failed").count();
    let committed = ws.bugs.iter().filter(|b| b.status == "committed").count();
    let be_issue_count = ws
        .bugs
        .iter()
        .filter(|b| {
            b.status == "be_issue"
                || (!matches!(b.status.as_str(), "done" | "committed")
                    && b.trace
                        .as_ref()
                        .map(|t| t.verdict == "be" || t.verdict == "both" || t.verdict == "mixed")
                        .unwrap_or(false))
        })
        .count();
    obj_mut(task).insert(
        "bugfixSummary".into(),
        json!({
            "total": total,
            "open": open,
            "readyToTest": ready_to_test,
            "done": done,
            "failed": failed,
            "committed": committed,
            "activeCount": open + ready_to_test + failed,
            "beIssueCount": be_issue_count,
        }),
    );
}

pub fn classify_bug_category(ht: &str, mm: &str, extra: &str) -> String {
    let low = normalize_vi(&format!("{ht} {mm} {extra}"));
    if low.contains("padding")
        || low.contains("margin")
        || low.contains("font-size")
        || low.contains("font size")
        || low.contains("font-family")
        || low.contains("co chu")
        || low.contains("bo goc")
        || low.contains("can le")
        || low.contains("border-radius")
        || low.contains("box-shadow")
        || low.contains("width:")
        || low.contains("height:")
        || low.contains("spacing")
        || low.contains("mau ")
        || low.contains("style")
        || low.contains("css")
        || low.contains("kich thuoc")
        || low.contains("lech ")
        || low.contains("tran chu")
    {
        return "ui-style".into();
    }
    if low.contains("api")
        || low.contains("traceid")
        || low.contains("json")
        || low.contains("payload")
        || low.contains("status 500")
        || low.contains("status 400")
        || low.contains("gia tien")
        || low.contains("tong tien")
        || low.contains("quote")
    {
        return "api-data".into();
    }
    if low.contains("dieu huong")
        || low.contains("route")
        || low.contains("guard")
        || low.contains("thoat ra")
        || low.contains("quay lai")
        || low.contains("redirect")
        || low.contains("clear cache")
    {
        return "navigation-guard".into();
    }
    if low.contains("doi thanh")
        || low.contains("chuyen thanh")
        || low.contains("sai chinh ta")
        || low.contains("text ")
        || low.contains("label")
        || low.contains("i18n")
    {
        return "copy-i18n".into();
    }
    "logic-state".into()
}

fn derive_short_title(ht: &str, mm: &str) -> String {
    let src = if !mm.trim().is_empty() && mm.trim().len() <= 72 {
        mm.trim()
    } else {
        ht.trim()
    };
    let first = src.lines().next().unwrap_or(src).trim();
    js::slice_utf16(first, 76)
}

/// Parses RFC-4180 quote-aware TSV rows so multiline Excel/Google Sheets cells (`"line1\nline2"`) stay in a single row.
fn parse_tsv_rows(raw: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if in_quotes {
            if ch == '"' {
                if chars.get(i + 1) == Some(&'"') {
                    cell.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
                i += 1;
                continue;
            }
            if ch != '\r' {
                cell.push(ch);
            }
            i += 1;
            continue;
        }
        match ch {
            '"' if cell.is_empty() => {
                in_quotes = true;
            }
            '\t' => {
                row.push(cell.trim().to_string());
                cell.clear();
            }
            '\n' => {
                row.push(cell.trim().to_string());
                cell.clear();
                if row.iter().any(|c| !c.is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            '\r' => {}
            _ => cell.push(ch),
        }
        i += 1;
    }
    row.push(cell.trim().to_string());
    if row.iter().any(|c| !c.is_empty()) {
        rows.push(row);
    }
    rows
}

/// Parses 1 or N bugs from messy tester input (`HT:`/`MM:`, `Hiện tại HT:`/`Mong muốn MM:`,
/// numbered blocks, Excel/Google Sheets TSV rows, or shorthand `HT: ... > ...`).
pub fn parse_bug_input(raw_text: &str) -> Vec<ParsedBugDraft> {
    let normalized_nl = raw_text.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized_nl.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    // 1. Detect quote-aware Tab-Separated Values (Excel / Google Sheets / Jira copy-paste, including single-row pastes)
    let tsv_rows = parse_tsv_rows(trimmed);
    let multi_col_rows = tsv_rows.iter().filter(|r| r.len() >= 2).count();
    if !tsv_rows.is_empty() && multi_col_rows >= 1 && multi_col_rows * 2 >= tsv_rows.len() {
        let mut drafts = Vec::new();
        let mut ht_col: Option<usize> = None;
        let mut mm_col: Option<usize> = None;
        let mut screen_col: Option<usize> = None;
        let mut data_start = 0usize;

        if let Some(first_cols) = tsv_rows.first() {
            let norm_cols: Vec<String> = first_cols.iter().map(|c| normalize_vi(c)).collect();
            let looks_header = norm_cols.iter().any(|c| {
                c == "ht"
                    || c.contains("hien tai")
                    || c.contains("thuc te")
                    || c == "mm"
                    || c.contains("mong muon")
                    || c.contains("ky vong")
            });
            if looks_header {
                for (ci, nc) in norm_cols.iter().enumerate() {
                    if ht_col.is_none() && (nc == "ht" || nc.contains("hien tai") || nc.contains("thuc te")) {
                        ht_col = Some(ci);
                    } else if mm_col.is_none() && (nc == "mm" || nc.contains("mong muon") || nc.contains("ky vong")) {
                        mm_col = Some(ci);
                    } else if screen_col.is_none() && (nc.contains("man") || nc.contains("module") || nc.contains("screen")) {
                        screen_col = Some(ci);
                    }
                }
                data_start = 1;
            }
        }

        // Precompute headerless longest non-index text columns across the table when headers weren't matched
        let max_cols = tsv_rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let (fallback_ht_col, fallback_mm_col) = if ht_col.is_none() && max_cols >= 2 {
            let mut col_scores: Vec<(usize, usize)> = (0..max_cols)
                .filter_map(|ci| {
                    let vals: Vec<&str> = tsv_rows[data_start..]
                        .iter()
                        .filter_map(|r| r.get(ci).map(String::as_str))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if vals.is_empty() {
                        return None;
                    }
                    let all_digits = vals.iter().all(|s| s.chars().all(|ch| ch.is_ascii_digit()));
                    if all_digits {
                        return None;
                    }
                    let total_chars: usize = vals.iter().map(|s| s.chars().count()).sum();
                    Some((ci, total_chars))
                })
                .collect();
            col_scores.sort_by(|a, b| b.1.cmp(&a.1));
            if col_scores.len() >= 2 {
                let mut pair = [col_scores[0].0, col_scores[1].0];
                pair.sort_unstable();
                (Some(pair[0]), Some(pair[1]))
            } else if col_scores.len() == 1 {
                (Some(col_scores[0].0), None)
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        for cols in &tsv_rows[data_start..] {
            let (ht, mm, extra) = if let Some(hc) = ht_col {
                let h = cols.get(hc).map(String::as_str).unwrap_or("").to_string();
                let m = mm_col
                    .and_then(|mc| cols.get(mc).map(String::as_str))
                    .unwrap_or("")
                    .to_string();
                let sc = screen_col.and_then(|c| cols.get(c).map(String::as_str)).unwrap_or("");
                (h, m, if sc.is_empty() { String::new() } else { format!("Màn hình: {sc}") })
            } else if let Some(hc) = fallback_ht_col {
                let h = cols.get(hc).map(String::as_str).unwrap_or("").to_string();
                let m = fallback_mm_col
                    .and_then(|mc| cols.get(mc).map(String::as_str))
                    .unwrap_or("")
                    .to_string();
                let meta: Vec<&str> = cols
                    .iter()
                    .enumerate()
                    .filter(|(ci, s)| {
                        Some(*ci) != Some(hc)
                            && Some(*ci) != fallback_mm_col
                            && !s.is_empty()
                            && !s.chars().all(|ch| ch.is_ascii_digit())
                    })
                    .map(|(_, s)| s.as_str())
                    .collect();
                (h, m, meta.join(" · "))
            } else {
                (String::new(), String::new(), String::new())
            };
            if !ht.is_empty() || !mm.is_empty() {
                let cat = classify_bug_category(&ht, &mm, &extra);
                let title = derive_short_title(&ht, &mm);
                drafts.push(ParsedBugDraft { title, ht, mm, category: cat, extra_context: extra });
            }
        }
        if !drafts.is_empty() {
            return drafts;
        }
    }

    // 2. Line-by-line state machine handling multi-bug `HT:` / `MM:` blocks, separators & numbered items
    let mut drafts: Vec<ParsedBugDraft> = Vec::new();
    let mut cur_ht: Vec<String> = Vec::new();
    let mut cur_mm: Vec<String> = Vec::new();
    let mut cur_extra: Vec<String> = Vec::new();
    let mut active_field = "none"; // "ht" | "mm" | "none"

    let flush = |cur_ht: &mut Vec<String>,
                 cur_mm: &mut Vec<String>,
                 cur_extra: &mut Vec<String>,
                 drafts: &mut Vec<ParsedBugDraft>| {
        let mut ht = cur_ht.join("\n").trim().to_string();
        let mut mm = cur_mm.join("\n").trim().to_string();
        let extra = cur_extra.join("\n").trim().to_string();
        cur_ht.clear();
        cur_mm.clear();
        cur_extra.clear();
        if ht.is_empty() && mm.is_empty() {
            return;
        }
        // Handle shorthand inline `HT: ... > Đang hiển thị ... > Chỉ hiện ...` when MM is omitted
        if mm.is_empty() && ht.contains('>') {
            let parts: Vec<&str> = ht.split('>').map(str::trim).filter(|s| !s.is_empty()).collect();
            if parts.len() >= 3 {
                let last = parts.last().copied().unwrap_or("");
                let last_norm = normalize_vi(last);
                if last_norm.starts_with("chi ")
                    || last_norm.starts_with("phai ")
                    || last_norm.starts_with("khong ")
                    || last_norm.starts_with("hien ")
                    || last_norm.starts_with("sua ")
                    || last_norm.starts_with("doi ")
                {
                    mm = last.to_string();
                    ht = parts[..parts.len() - 1].join(" > ");
                }
            }
        }
        let cat = classify_bug_category(&ht, &mm, &extra);
        let title = derive_short_title(&ht, &mm);
        drafts.push(ParsedBugDraft { title, ht, mm, category: cat, extra_context: extra });
    };

    for raw_line in trimmed.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            // Blank line after we already collected BOTH HT and MM starts a clean bug boundary
            if !cur_ht.is_empty() && !cur_mm.is_empty() {
                flush(&mut cur_ht, &mut cur_mm, &mut cur_extra, &mut drafts);
                active_field = "none";
            }
            continue;
        }
        if line == "---" || line == "===" {
            flush(&mut cur_ht, &mut cur_mm, &mut cur_extra, &mut drafts);
            active_field = "none";
            continue;
        }

        if let Some(cap) = RE_HT_PREFIX.captures(line) {
            if !cur_ht.is_empty() || !cur_mm.is_empty() {
                flush(&mut cur_ht, &mut cur_mm, &mut cur_extra, &mut drafts);
            }
            let body = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            if !body.is_empty() {
                cur_ht.push(body.to_string());
            }
            active_field = "ht";
            continue;
        }
        if let Some(cap) = RE_MM_PREFIX.captures(line) {
            let body = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            if !body.is_empty() {
                cur_mm.push(body.to_string());
            }
            active_field = "mm";
            continue;
        }
        // Numbered bug item (`1. ...`, `Bug 2: ...`) when previous bug already has content
        if let Some(cap) = RE_BUG_HEADER.captures(line) {
            if !cur_ht.is_empty() && (!cur_mm.is_empty() || active_field == "none") {
                flush(&mut cur_ht, &mut cur_mm, &mut cur_extra, &mut drafts);
                let rest = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
                if !rest.is_empty() {
                    if let Some(hcap) = RE_HT_PREFIX.captures(rest) {
                        cur_ht.push(hcap.get(1).map(|m| m.as_str().trim()).unwrap_or("").to_string());
                    } else {
                        cur_ht.push(rest.to_string());
                    }
                    active_field = "ht";
                } else {
                    active_field = "none";
                }
                continue;
            }
        }

        match active_field {
            "mm" => cur_mm.push(line.to_string()),
            "ht" => cur_ht.push(line.to_string()),
            _ => {
                cur_ht.push(line.to_string());
                active_field = "ht";
            }
        }
    }
    flush(&mut cur_ht, &mut cur_mm, &mut cur_extra, &mut drafts);

    // Fallback: if no explicit HT/MM markers existed and there were multiple paragraph blocks separated by blank lines, split them
    if drafts.len() == 1
        && drafts[0].mm.is_empty()
        && trimmed.contains("\n\n")
        && !RE_HT_PREFIX.is_match(trimmed)
    {
        let blocks: Vec<&str> = trimmed.split("\n\n").map(str::trim).filter(|b| !b.is_empty()).collect();
        if blocks.len() >= 2 && blocks.len() <= 20 {
            return blocks
                .into_iter()
                .map(|blk| {
                    let cat = classify_bug_category(blk, "", "");
                    ParsedBugDraft {
                        title: derive_short_title(blk, ""),
                        ht: blk.to_string(),
                        mm: String::new(),
                        category: cat,
                        extra_context: String::new(),
                    }
                })
                .collect();
        }
    }

    drafts
}

/// Saves a base64 image attachment onto disk under `<taskDir>/bugfix/bugs/<bugId>/` and returns its metadata.
pub fn save_bug_attachment(
    tasks_dir: &Path,
    task_id: &str,
    bug_id: &str,
    mime_type: &str,
    base64_data: &str,
    label: &str,
) -> Result<BugAttachment> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data.trim())
        .map_err(|e| anyhow!("Ảnh đính kèm base64 không hợp lệ: {e}"))?;
    let ext = match mime_type.trim().to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    };
    let safe_bug = bug_id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_', "_");
    let dir = bugfix_dir(tasks_dir, task_id)?.join("bugs").join(&safe_bug);
    std::fs::create_dir_all(&dir)?;
    let rand_hex = hex::encode(rand::random::<[u8; 2]>());
    let fname = format!("img-{}-{rand_hex}.{ext}", js::base36(js::now_ms()));
    std::fs::write(dir.join(&fname), bytes)?;
    let rel_path = format!("bugfix/bugs/{safe_bug}/{fname}");
    Ok(BugAttachment {
        file_name: fname,
        rel_path,
        mime_type: if mime_type.trim().is_empty() { "image/png".into() } else { mime_type.trim().into() },
        label: label.trim().to_string(),
        added_at: util::now_iso(),
    })
}

pub fn load_attachment_as_prompt_image(tasks_dir: &Path, task_id: &str, att: &BugAttachment) -> Option<PromptImage> {
    let abs = task_dir(tasks_dir, task_id).ok()?.join(&att.rel_path);
    let bytes = std::fs::read(&abs).ok()?;
    Some(PromptImage {
        mime_type: att.mime_type.clone(),
        base64_data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// Extracts meaningful normalized tokens (`len >= 4`) from freeform bug text for snippet anchoring.
fn query_anchor_tokens(text: &str) -> Vec<String> {
    let norm = normalize_vi(text);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for tok in norm.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
        if clean.len() >= 4 && seen.insert(clean.to_string()) {
            out.push(clean.to_string());
        }
        if out.len() >= 14 {
            break;
        }
    }
    out
}

/// Reads bounded ±20-line code slices anchored on `matched_lines`, or dynamically discovers
/// matching lines in `.html`/`.ts` files via `i18n_keys` and `query_tokens`.
pub fn read_smart_code_slice(
    repo_root: &Path,
    rel_path: &str,
    matched_lines: &[usize],
    i18n_keys: &[String],
    query_tokens: &[String],
    max_bytes: usize,
) -> Option<String> {
    if max_bytes < 64 {
        return None;
    }
    let abs = repo_root.join(rel_path);
    let raw = std::fs::read_to_string(&abs).ok()?;
    let all: Vec<&str> = raw.lines().collect();
    if all.is_empty() {
        return None;
    }

    let mut anchors: Vec<usize> = Vec::new();
    for &ln in matched_lines {
        if ln >= 1 && ln <= all.len() && !anchors.contains(&ln) {
            anchors.push(ln);
            if anchors.len() >= 2 {
                break;
            }
        }
    }

    if anchors.is_empty() && !i18n_keys.is_empty() {
        for (idx, line) in all.iter().enumerate() {
            if i18n_keys.iter().any(|k| !k.is_empty() && line.contains(k.as_str())) {
                anchors.push(idx + 1);
                if anchors.len() >= 2 {
                    break;
                }
            }
        }
    }

    if anchors.is_empty() && !query_tokens.is_empty() {
        let mut line_scores: Vec<(usize, usize)> = Vec::new();
        for (idx, line) in all.iter().enumerate() {
            let norm_line = normalize_vi(line);
            let hits = query_tokens.iter().filter(|t| t.len() >= 4 && norm_line.contains(t.as_str())).count();
            if hits > 0 {
                line_scores.push((idx + 1, hits));
            }
        }
        line_scores.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (ln, _) in line_scores.into_iter().take(2) {
            anchors.push(ln);
        }
    }

    let formatted = if anchors.is_empty() {
        if all.len() <= 80 {
            all.iter()
                .enumerate()
                .map(|(i, l)| format!("{:>4} | {l}", i + 1))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            return None;
        }
    } else {
        anchors.sort_unstable();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for ln in anchors {
            let start = ln.saturating_sub(20).max(1);
            let end = (ln + 20).min(all.len());
            if let Some(last) = ranges.last_mut() {
                if start <= last.1 + 2 {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            ranges.push((start, end));
        }
        let mut blocks: Vec<String> = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            let body = (start..=end)
                .map(|i| format!("{:>4} | {}", i, all[i - 1]))
                .collect::<Vec<_>>()
                .join("\n");
            blocks.push(body);
        }
        blocks.join("\n  ...\n")
    };

    if formatted.len() <= max_bytes {
        return Some(formatted);
    }
    let clipped = truncate_utf8_bytes(&formatted, max_bytes);
    if let Some(pos) = clipped.rfind('\n') {
        if pos > 40 {
            return Some(format!("{}\n  ... (truncated)", &clipped[..pos]));
        }
    }
    Some(clipped)
}

fn run_git_output(repo_root: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = std::process::Command::new("git");
    util::no_window(&mut cmd);
    cmd.current_dir(repo_root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let out = cmd.output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("{}", if err.is_empty() { format!("git {:?} thất bại", args) } else { err });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Lists all dirty/untracked file paths in `repo_root` relative to repo root.
pub fn list_git_dirty_files(repo_root: &Path) -> Vec<String> {
    let Ok(out) = run_git_output(repo_root, &["status", "--porcelain", "-uall"]) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for line in out.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw_path = line[3..].trim();
        let clean = raw_path
            .rsplit(" -> ")
            .next()
            .unwrap_or(raw_path)
            .trim_matches('"')
            .replace('\\', "/");
        if !clean.is_empty() && !files.contains(&clean) {
            files.push(clean);
        }
    }
    files
}

fn git_diff_excerpt_for_files(repo_root: &Path, files: &[String], max_chars: usize) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut args = vec!["diff", "HEAD", "--"];
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    args.extend(refs);
    let Ok(diff) = run_git_output(repo_root, &args) else {
        return String::new();
    };
    if diff.trim().is_empty() {
        return String::new();
    }
    if diff.len() <= max_chars {
        diff
    } else {
        format!("{}\n... (rút gọn diff)", js::slice_utf16(&diff, max_chars))
    }
}

/// Clips UTF-8 text on a valid character boundary so truncation never panics on Vietnamese characters.
pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn collect_bug_prompt_images(
    tasks_dir: &Path,
    tid: &str,
    tdir: &Path,
    attachments: &[BugAttachment],
    prompt_images: &mut Vec<PromptImage>,
    max_total_images: usize,
) -> Vec<String> {
    let mut paths = Vec::new();
    for att in attachments {
        paths.push(util::path_str(&tdir.join(&att.rel_path)));
        if prompt_images.len() < max_total_images {
            if let Some(img) = load_attachment_as_prompt_image(tasks_dir, tid, att) {
                prompt_images.push(img);
            }
        }
    }
    paths
}

fn normalize_trace_verdict(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fe" => "fe".into(),
        "be" => "be".into(),
        "both" | "mixed" => "both".into(),
        "need_network" => "need_network".into(),
        _ => "need_network".into(),
    }
}

fn default_trace_headline(verdict: &str) -> String {
    match verdict {
        "fe" => "Lỗi nằm ở phía giao diện / xử lý Frontend".into(),
        "be" => "Lỗi dữ liệu / API từ phía Backend".into(),
        "both" => "Cần phối hợp xử lý cả Frontend và Backend".into(),
        _ => "Chưa đủ dữ liệu kết luận — cần thêm log Network từ DevTools".into(),
    }
}

fn collect_scoped_endpoints(graph: &FeatureCodeGraph, bug: &BugItem) -> Vec<String> {
    let priority_ids: HashSet<&str> = bug
        .matched_node_ids
        .iter()
        .chain(bug.blast_radius_node_ids.iter())
        .map(String::as_str)
        .collect();
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for prioritized in [true, false] {
        for n in &graph.nodes {
            if priority_ids.contains(n.id.as_str()) != prioritized {
                continue;
            }
            for s in &n.symbols {
                if s.kind != "endpoint" {
                    continue;
                }
                let entry = format!("`{}` (`{}:{}`)", s.name, s.file, s.line);
                if seen.insert(entry.clone()) {
                    out.push(entry);
                    if out.len() >= 16 {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Builds a strictly read-only prompt to trace whether a bug belongs to FE, BE, Both, or needs Network JSON.
pub fn build_bug_trace_packet(
    tasks_dir: &Path,
    task: &Value,
    repo_root: &Path,
    ws: &BugfixWorkspace,
    graph: &FeatureCodeGraph,
    bug_id: &str,
) -> Result<(String, Vec<PromptImage>)> {
    let bug = ws
        .bugs
        .iter()
        .find(|b| b.id == bug_id)
        .ok_or_else(|| anyhow!("Không tìm thấy bug `{bug_id}` để soi FE/BE."))?;
    let tid = task_id_of(task);
    let tdir = task_dir(tasks_dir, &tid)?;
    let mut prompt_images: Vec<PromptImage> = Vec::new();

    let mut md: Vec<String> = vec![
        format!("# Kounter Soi FE hay BE — Bug {} ({})", bug.id, bug.title),
        format!(
            "- **Repo**: `{}` · **Phạm vi**: `{}` · **Phân loại**: `{}`",
            util::path_str(repo_root),
            if graph.scope_dir.is_empty() { "repo" } else { &graph.scope_dir },
            bug.category
        ),
        String::new(),
        "## QUY TẮC CHỈ ĐỌC BẮT BUỘC (READ-ONLY)".into(),
        "1. **CHỈ ĐỌC & PHÂN TÍCH — TUYỆT ĐỐI KHÔNG SỬA BẤT KỲ FILE CODE NÀO** trong repo.".into(),
        "2. **KHÔNG** chạy `ng build`, `npm run build`, `tsc`, hoặc `git commit`.".into(),
        "3. Hãy dò từ UI component -> template -> state/store -> service/mapper -> API endpoint để kết luận lỗi do **FE**, **BE**, **Cả hai**, hay **Thiếu log Network**.".into(),
        "4. Viết toàn bộ giải thích và câu nhắn bàn giao bằng **tiếng Việt phổ thông, ngắn gọn, dễ hiểu** cho người không rành kỹ thuật (Tester / BA / PM / BE).".into(),
        String::new(),
        "## THÔNG TIN BUG".into(),
        format!("- **Hiện tại (HT)**: {}", bug.ht.trim()),
        format!(
            "- **Mong muốn (MM)**: {}",
            if bug.mm.trim().is_empty() { "(Xem mô tả HT / ảnh đính kèm)" } else { bug.mm.trim() }
        ),
    ];

    if !bug.extra_context.trim().is_empty() {
        md.push(format!(
            "- **Ngữ cảnh bổ sung**:\n```text\n{}\n```",
            bug.extra_context.trim()
        ));
    }
    if let Some(ref note) = bug.latest_fail_note {
        if !note.trim().is_empty() {
            md.push(format!("- **Phản hồi test chưa đạt trước đó**: {}", note.trim()));
        }
    }
    if let Some(ref sid) = bug.linked_screen_id {
        let sum_path = tdir.join("screens").join(sid).join("design-summary.md");
        if sum_path.is_file() {
            md.push(format!("- **Thiết kế Figma liên quan**: `{}`", util::path_str(&sum_path)));
        }
    }
    if !bug.attachments.is_empty() {
        let paths = collect_bug_prompt_images(tasks_dir, &tid, &tdir, &bug.attachments, &mut prompt_images, 6);
        md.push(format!("- **Ảnh lỗi gốc**: `{}` (đã gửi kèm ảnh)", paths.join("`, `")));
    }
    if !bug.fail_attachments.is_empty() {
        let fpaths = collect_bug_prompt_images(tasks_dir, &tid, &tdir, &bug.fail_attachments, &mut prompt_images, 6);
        md.push(format!("- **Ảnh chụp lần test fail**: `{}` (đã gửi kèm ảnh)", fpaths.join("`, `")));
    }
    md.push(String::new());

    // Bounded Network / DevTools snippet (24 KB UTF-8 safe)
    md.push("## DỮ LIỆU NETWORK / DEVTOOLS DO NGƯỜI DÙNG DÁN".into());
    let trimmed_net = bug.network_snippet.trim();
    if trimmed_net.is_empty() {
        md.push("- *(Chưa có log Network/JSON)*. Hãy kiểm tra code FE & mapping API trước: nếu code FE đang đọc trường từ API mà không thấy response thực tế để xác minh BE có trả thiếu hay không, hãy trả `verdict: \"need_network\"` kèm `networkNeededHint` chỉ rõ tên API cần copy từ tab Network.".into());
    } else {
        let clipped = truncate_utf8_bytes(trimmed_net, 24_000);
        md.push(format!("```json\n{clipped}\n```"));
        if trimmed_net.len() > 24_000 {
            md.push("*(Dữ liệu Network quá dài, đã rút gọn an toàn về tối đa ~24 KB đầu tiên.)*".into());
        }
    }
    md.push(String::new());

    // Graph-localized candidate files & excerpts
    let trace_tokens = query_anchor_tokens(&format!("{} {} {}", bug.ht, bug.mm, bug.extra_context));
    let active_cands: Vec<&BugCandidateFile> = bug.candidates.iter().filter(|c| !c.excluded).take(6).collect();
    if !active_cands.is_empty() {
        md.push("## FILE CODE LIÊN QUAN ĐÃ ĐỊNH VỊ TỪ KNOWLEDGE GRAPH".into());
        let mut snippet_budget = 5_000usize;
        for (idx, c) in active_cands.iter().enumerate() {
            let ln_str = if c.matched_lines.is_empty() {
                String::new()
            } else {
                format!(
                    ":{}",
                    c.matched_lines
                        .iter()
                        .take(4)
                        .map(|l| l.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                )
            };
            let why = if c.reasons.is_empty() {
                String::new()
            } else {
                format!(" — {}", c.reasons.join("; "))
            };
            md.push(format!("- `{}{ln_str}`{why}", c.rel_path));
            if idx < 3 && snippet_budget >= 400 {
                if let Some(snip) = read_smart_code_slice(
                    repo_root,
                    &c.rel_path,
                    &c.matched_lines,
                    &bug.matched_i18n_keys,
                    &trace_tokens,
                    snippet_budget.min(2_200),
                ) {
                    snippet_budget = snippet_budget.saturating_sub(snip.len());
                    md.push(format!("  ```ts\n{snip}\n  ```"));
                }
            }
        }
        md.push(String::new());
    }

    // Component Inspector UI context (texts + action bindings)
    let mut inspected_lines: Vec<String> = Vec::new();
    let comp_nodes: Vec<&str> = bug
        .matched_node_ids
        .iter()
        .map(String::as_str)
        .filter(|nid| graph.nodes.iter().any(|n| n.id == *nid && n.kind == "component"))
        .take(2)
        .collect();
    for nid in comp_nodes {
        if let Ok(info) = crate::component_inspector::inspect_component(repo_root, graph, nid) {
            let label = info.get("label").and_then(Value::as_str).unwrap_or(nid);
            let selector = info.get("selector").and_then(Value::as_str).unwrap_or("");
            let mut line = format!("- **Component `{label}`**");
            if !selector.is_empty() {
                line.push_str(&format!(" (`<{selector}>`)"));
            }
            inspected_lines.push(line);
            if let Some(texts) = info.get("texts").and_then(Value::as_array) {
                let sample: Vec<String> = texts
                    .iter()
                    .take(5)
                    .filter_map(|t| {
                        let val = t.get("text").and_then(Value::as_str)?;
                        let key = t.get("i18nKey").and_then(Value::as_str).unwrap_or("");
                        if key.is_empty() {
                            Some(format!("\"{val}\""))
                        } else {
                            Some(format!("\"{val}\" (`{key}`)"))
                        }
                    })
                    .collect();
                if !sample.is_empty() {
                    inspected_lines.push(format!("  - Text hiển thị: {}", sample.join(", ")));
                }
            }
            if let Some(actions) = info.get("actions").and_then(Value::as_array) {
                let sample: Vec<String> = actions
                    .iter()
                    .take(5)
                    .filter_map(|a| {
                        let ev = a.get("event").and_then(Value::as_str)?;
                        let handler = a.get("handler").and_then(Value::as_str)?;
                        let ts_line = a.get("tsLine").and_then(Value::as_u64).unwrap_or(0);
                        Some(format!("`({ev})` → `{handler}()` (dòng {ts_line})"))
                    })
                    .collect();
                if !sample.is_empty() {
                    inspected_lines.push(format!("  - Tương tác: {}", sample.join(", ")));
                }
            }
        }
    }
    if !inspected_lines.is_empty() {
        md.push("## BẢN ĐỒ GIAO DIỆN & SỰ KIỆN COMPONENT".into());
        md.extend(inspected_lines);
        md.push(String::new());
    }

    // Reverse i18n keys
    if !bug.matched_i18n_keys.is_empty() {
        md.push("## KHÓA CHỮ TIẾNG VIỆT (vi.json) KHỚP VỚI BUG".into());
        for k in bug.matched_i18n_keys.iter().take(10) {
            let val = graph
                .i18n_entries
                .iter()
                .find(|e| &e.key == k)
                .map(|e| format!(" = \"{}\"", e.value))
                .unwrap_or_default();
            md.push(format!("- `{k}`{val}"));
        }
        md.push(String::new());
    }

    // Scoped HTTP endpoints
    let endpoints = collect_scoped_endpoints(graph, bug);
    if !endpoints.is_empty() {
        md.push("## CÁC API ENDPOINT TRONG PHẠM VI FEATURE".into());
        for ep in endpoints {
            md.push(format!("- {ep}"));
        }
        md.push(String::new());
    }

    // Matched Business Handbook context (screen rules, APIs, edge cases, resolved gap notes)
    let hb_query = format!("{} {} {} {}", bug.title, bug.ht, bug.mm, bug.extra_context);
    let cand_paths: Vec<String> = bug
        .candidates
        .iter()
        .filter(|c| !c.excluded)
        .map(|c| c.rel_path.clone())
        .collect();
    if let Some(hb_ctx) =
        crate::bizflow::extract_relevant_handbook_context(tasks_dir, &tid, &hb_query, &cand_paths, 4_500)
    {
        md.push("## NGỮ CẢNH NGHIỆP VỤ TỪ SỔ TAY (TLNV ↔ CODE)".into());
        md.push(hb_ctx);
        md.push(String::new());
    }

    md.push("## ĐỊNH DẠNG KẾT QUẢ SOI FE HAY BE (BẮT BUỘC ĐẶT Ở CUỐI PHẢN HỒI)".into());
    md.push("Chỉ chọn 1 trong 4 giá trị `verdict`:".into());
    md.push("- `\"fe\"`: Lỗi ở Frontend (sai hiển thị, validate, mapping, CSS, i18n, hoặc API trả đủ nhưng FE đọc/xử lý sai).".into());
    md.push("- `\"be\"`: Lỗi ở Backend (API trả thiếu trường, sai giá trị, lỗi 4xx/5xx, hoặc sai nghiệp vụ dù FE gửi/đọc đúng).".into());
    md.push("- `\"both\"`: Cả FE và BE đều cần chỉnh sửa phối hợp.".into());
    md.push("- `\"need_network\"`: Code FE đang đọc trường từ API nhưng chưa có response/request thực tế để chốt lỗi FE hay BE.".into());
    md.push(String::new());
    md.push(
        r#"```kounter-bug-trace
{
  "verdict": "fe | be | both | need_network",
  "verdictHeadline": "1 câu tóm tắt ngắn bằng tiếng Việt dễ hiểu (VD: API thiếu trường tên gói)",
  "uiLocation": "Vị trí trên màn hình nơi xảy ra lỗi (VD: Dropdown chọn gói cước ở bước 2)",
  "codePath": "Tên file và số dòng ngắn gọn (VD: package-form.ts:84)",
  "codeFile": "src/app/features/.../file.ts",
  "codeLine": 84,
  "apiEndpoint": "GET /v1/... (hoặc để trống nếu thuần UI)",
  "apiFields": "FE gửi/đọc trường nào, thực tế API trả gì bằng tiếng Việt dễ hiểu",
  "explanation": [
    "Gạch đầu dòng 1 giải thích rõ nguyên nhân bằng tiếng Việt đời thường",
    "Gạch đầu dòng 2 nêu bằng chứng đối chiếu giữa màn hình, code FE và API"
  ],
  "handoffMessage": "Câu nhắn sẵn sàng copy gửi cho BE / Tester / BA bằng tiếng Việt lịch sự",
  "networkNeededHint": "Chỉ điền khi verdict là need_network: hướng dẫn 1 câu mở DevTools > Network chọn API nào để dán"
}
```"#
            .into(),
    );

    Ok((md.join("\n"), prompt_images))
}

/// Parses the structured `kounter-bug-trace` JSON block from an AI trace response with safe fallback.
pub fn parse_bug_trace_result(response_text: &str, traced_at: &str) -> BugTraceResult {
    let caps: Vec<_> = RE_TRACE_BLOCK.captures_iter(response_text).collect();

    // Prefer explicit `kounter-bug-trace` fence first, then `json` fence containing `verdict`
    let mut chosen: Option<Value> = None;
    for prefer_tag in ["kounter-bug-trace", "json"] {
        for cap in caps.iter().rev() {
            let tag = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if tag != prefer_tag {
                continue;
            }
            let raw_json = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            if let Ok(v) = serde_json::from_str::<Value>(raw_json) {
                if prefer_tag == "kounter-bug-trace" || v.get("verdict").is_some() {
                    chosen = Some(v);
                    break;
                }
            }
        }
        if chosen.is_some() {
            break;
        }
    }

    if let Some(v) = chosen {
        let mut res: BugTraceResult = serde_json::from_value(v).unwrap_or_else(|_| BugTraceResult {
            verdict: "need_network".into(),
            verdict_headline: String::new(),
            ui_location: String::new(),
            code_path: String::new(),
            code_file: None,
            code_line: None,
            api_endpoint: String::new(),
            api_fields: String::new(),
            explanation: Vec::new(),
            handoff_message: String::new(),
            network_needed_hint: None,
            traced_at: traced_at.to_string(),
        });
        res.verdict = normalize_trace_verdict(&res.verdict);
        if res.verdict_headline.trim().is_empty() {
            res.verdict_headline = default_trace_headline(&res.verdict);
        }
        if res.explanation.is_empty() {
            res.explanation.push(res.verdict_headline.clone());
        }
        res.traced_at = traced_at.to_string();
        return res;
    }

    // Fallback when structured JSON block is missing or malformed
    let snippet_lines: Vec<String> = response_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("```"))
        .take(3)
        .map(|l| truncate_utf8_bytes(l, 240))
        .collect();
    let explanation = if snippet_lines.is_empty() {
        vec!["AI chưa trả về kết quả đúng định dạng chuẩn; hãy thử soi lại hoặc dán thêm log Network.".into()]
    } else {
        snippet_lines
    };

    BugTraceResult {
        verdict: "need_network".into(),
        verdict_headline: "Chưa kết luận chắc chắn FE hay BE — cần kiểm tra thêm hoặc dán log Network".into(),
        ui_location: String::new(),
        code_path: String::new(),
        code_file: None,
        code_line: None,
        api_endpoint: String::new(),
        api_fields: String::new(),
        explanation,
        handoff_message: "Vui lòng mở tab Network (DevTools) khi tái hiện lỗi, copy Response JSON của API liên quan và dán vào Kounter để soi lại chính xác.".into(),
        network_needed_hint: Some("Mở DevTools → tab Network → lọc XHR/Fetch → Copy Response JSON rồi dán vào ô Kiểm tra Network.".into()),
        traced_at: traced_at.to_string(),
    }
}

/// Applies the result of a read-only trace run, restoring `prev_status` cleanly on SUCCESS, CANCELLED, or ERROR.
pub fn apply_bug_trace_result(
    tasks_dir: &Path,
    task: &mut Value,
    bug_id: &str,
    run_status: &str,
    response_text: &str,
    prev_status: &str,
) -> Result<()> {
    let tid = task_id_of(task);
    let mut ws = load_workspace(tasks_dir, &tid)?;
    let now = util::now_iso();
    let trimmed_prev = prev_status.trim();
    let restored_status = if trimmed_prev.is_empty() || trimmed_prev == "tracing" {
        "open".to_string()
    } else {
        trimmed_prev.to_string()
    };

    if let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) {
        bug.status = restored_status;
        if run_status == "SUCCESS" {
            bug.trace = Some(parse_bug_trace_result(response_text, &now));
        }
        bug.updated_at = now;
    }

    save_workspace(tasks_dir, &tid, &ws)?;
    sync_task_bugfix_summary(task, &ws);
    Ok(())
}

/// Records an active Fix Bug warm ACP conversation turn for incremental prompt-cache reuse.
pub fn record_warm_session_turn(
    tasks_dir: &Path,
    task_id: &str,
    new_cid: &str,
    was_reset: bool,
) -> Result<()> {
    let cid = new_cid.trim();
    if cid.is_empty() {
        return Ok(());
    }
    let mut ws = load_workspace(tasks_dir, task_id)?;
    ws.warm_conversation_id = Some(cid.to_string());
    ws.warm_session_turns = if was_reset {
        1
    } else {
        ws.warm_session_turns.saturating_add(1)
    };
    save_workspace(tasks_dir, task_id, &ws)
}

/// Clears the persisted Fix Bug warm session so the next run starts completely fresh.
pub fn reset_warm_session(tasks_dir: &Path, task_id: &str) -> Result<BugfixWorkspace> {
    let mut ws = load_workspace(tasks_dir, task_id)?;
    ws.warm_conversation_id = None;
    ws.warm_session_turns = 0;
    save_workspace(tasks_dir, task_id, &ws)?;
    Ok(ws)
}

fn is_typecheck_target_file(rel: &str) -> bool {
    let low = rel.trim().to_ascii_lowercase();
    low.ends_with(".ts") || low.ends_with(".tsx") || low.ends_with(".mts") || low.ends_with(".html")
}

fn extract_tsc_error_file(line_norm: &str) -> String {
    if let Some(pos) = line_norm.find("): error ") {
        let before = &line_norm[..pos];
        if let Some(paren) = before.rfind('(') {
            return before[..paren].trim_start_matches("./").to_ascii_lowercase();
        }
    }
    for pat in [" - error ", ": error "] {
        if let Some(pos) = line_norm.find(pat) {
            let mut before = line_norm[..pos].trim();
            // Strip trailing `:line:col` when present
            for _ in 0..2 {
                if let Some((head, tail)) = before.rsplit_once(':') {
                    if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
                        before = head;
                        continue;
                    }
                }
                break;
            }
            return before.trim_start_matches("./").to_ascii_lowercase();
        }
    }
    String::new()
}

/// Parses `tsc --pretty false` and Angular `ngc --noEmit` diagnostics, ignoring non-fatal warnings,
/// and filters errors to `changed_files` when non-empty.
pub fn parse_tsc_errors(output: &str, changed_files: &[String]) -> (usize, Vec<String>) {
    let norm_changed: Vec<String> = changed_files
        .iter()
        .map(|f| f.trim().trim_start_matches("./").replace('\\', "/").to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect();

    let mut total_errors = 0usize;
    let mut in_changed: Vec<String> = Vec::new();
    let mut other: Vec<String> = Vec::new();

    for raw_line in output.lines() {
        let clean = raw_line.trim();
        if clean.is_empty() {
            continue;
        }
        if clean.contains(": warning ") || clean.contains(" - warning ") {
            continue;
        }
        let is_err = clean.contains(": error TS")
            || clean.contains(" - error TS")
            || clean.contains(" - error NG")
            || clean.contains(": error NG");
        if !is_err {
            continue;
        }
        total_errors += 1;
        let line_norm = clean.replace('\\', "/");
        let file_part = extract_tsc_error_file(&line_norm);
        let belongs = !norm_changed.is_empty()
            && !file_part.is_empty()
            && norm_changed
                .iter()
                .any(|cf| file_part == *cf || file_part.ends_with(cf) || cf.ends_with(&file_part));
        if belongs {
            if in_changed.len() < 12 {
                in_changed.push(line_norm);
            }
        } else if other.len() < 12 {
            other.push(line_norm);
        }
    }

    let relevant = if norm_changed.is_empty() { other } else { in_changed };
    (total_errors, relevant)
}

/// Runs fast TypeScript (`tsc`) or Angular template+TypeScript (`ngc` when `.html` files changed)
/// right after Fix Bug finishes. Returns `None` when inapplicable or tool binaries are missing.
pub fn run_fast_typecheck(repo_root: &Path, changed_files: &[String]) -> Option<BugTypeCheckResult> {
    if !changed_files.iter().any(|f| is_typecheck_target_file(f)) {
        return None;
    }

    let tsconfig = if repo_root.join("tsconfig.app.json").is_file() {
        "tsconfig.app.json"
    } else if repo_root.join("tsconfig.json").is_file() {
        "tsconfig.json"
    } else {
        return None;
    };

    let has_html = changed_files.iter().any(|f| {
        let low = f.trim().to_ascii_lowercase();
        low.ends_with(".html") || low.ends_with(".htm")
    });

    #[cfg(windows)]
    let (ngc_name, tsc_name) = ("ngc.cmd", "tsc.cmd");
    #[cfg(not(windows))]
    let (ngc_name, tsc_name) = ("ngc", "tsc");

    let ngc_bin = repo_root.join("node_modules/.bin").join(ngc_name);
    let tsc_bin = repo_root.join("node_modules/.bin").join(tsc_name);
    let (tool_bin, tool_label, args, timeout_secs): (PathBuf, String, Vec<&str>, u64) =
        if has_html && ngc_bin.is_file() {
            (
                ngc_bin,
                format!("ngc -p {tsconfig}"),
                vec!["-p", tsconfig, "--noEmit"],
                25,
            )
        } else if tsc_bin.is_file() {
            (
                tsc_bin,
                format!("tsc -p {tsconfig}"),
                vec!["-p", tsconfig, "--noEmit", "--skipLibCheck", "--pretty", "false"],
                20,
            )
        } else {
            return None;
        };

    let started = std::time::Instant::now();
    let mut cmd = std::process::Command::new(&tool_bin);
    util::no_window(&mut cmd);
    cmd.args(&args)
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().ok()?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = String::new();
        if let Some(mut p) = stdout_pipe {
            let _ = p.read_to_string(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = String::new();
        if let Some(mut p) = stderr_pipe {
            let _ = p.read_to_string(&mut buf);
        }
        buf
    });

    let deadline = std::time::Duration::from_secs(timeout_secs);
    let mut timed_out = false;
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if started.elapsed() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(_) => break None,
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    let duration_ms = started.elapsed().as_millis() as u64;

    if timed_out {
        return Some(BugTypeCheckResult {
            ok: false,
            tool: tool_label,
            duration_ms,
            total_errors: 1,
            relevant_errors: vec![format!("Type-check vượt quá {timeout_secs}s (đã tự dừng để không treo).")],
            checked_at: util::now_iso(),
            auto_healed: false,
        });
    }

    let combined = format!("{stdout}\n{stderr}");
    let (total_errors, mut relevant_errors) = parse_tsc_errors(&combined, changed_files);
    let exit_ok = exit_status.map(|s| s.success()).unwrap_or(false);

    let ok = if exit_ok {
        true
    } else if !changed_files.is_empty() && total_errors > 0 && relevant_errors.is_empty() {
        true
    } else {
        if relevant_errors.is_empty() {
            let fallback = combined
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("Type-check trả về mã lỗi khác 0.")
                .to_string();
            relevant_errors.push(fallback);
        }
        false
    };

    Some(BugTypeCheckResult {
        ok,
        tool: tool_label,
        duration_ms,
        total_errors,
        relevant_errors,
        checked_at: util::now_iso(),
        auto_healed: false,
    })
}

/// Extracts `(rel_path, line)` from a `tsc` / `ngc` diagnostic line for auto-heal snippet loading.
fn parse_diagnostic_file_line(err_line: &str) -> Option<(String, usize)> {
    let clean = err_line.trim().replace('\\', "/");
    if let Some(pos) = clean.find("): error ") {
        let before = &clean[..pos];
        if let Some(paren) = before.rfind('(') {
            let file = before[..paren].trim_start_matches("./").to_string();
            let line_num = before[paren + 1..]
                .split(',')
                .next()
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(1);
            if !file.is_empty() {
                return Some((file, line_num));
            }
        }
    }
    for pat in [" - error ", ": error "] {
        if let Some(pos) = clean.find(pat) {
            let head = &clean[..pos];
            if let Some((path_and_ln, _col)) = head.rsplit_once(':') {
                if let Some((path_raw, ln_raw)) = path_and_ln.rsplit_once(':') {
                    if let Ok(line_num) = ln_raw.trim().parse::<usize>() {
                        let file = path_raw.trim().trim_start_matches("./").to_string();
                        if !file.is_empty() {
                            return Some((file, line_num));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Builds a lean 1-shot auto-heal prompt targeting only the compile/template errors after a Fix Bug run.
pub fn build_bugfix_auto_heal_packet(
    repo_root: &Path,
    bug_ids: &[String],
    tc: &BugTypeCheckResult,
    changed_files: &[String],
) -> String {
    let mut file_lines: HashMap<String, Vec<usize>> = HashMap::new();
    for err in &tc.relevant_errors {
        if let Some((f, ln)) = parse_diagnostic_file_line(err) {
            let list = file_lines.entry(f).or_default();
            if !list.contains(&ln) {
                list.push(ln);
            }
        }
    }

    let mut md: Vec<String> = vec![
        format!("# [KOUNTER AUTO-HEAL] VÁ LỖI BIÊN DỊCH ({})", tc.tool),
        format!("- **Bug đang sửa**: `{}`", bug_ids.join("`, `")),
        format!(
            "- **File đã sửa gần nhất**: `{}`",
            if changed_files.is_empty() {
                "(xem trong lỗi bên dưới)".to_string()
            } else {
                changed_files.join("`, `")
            }
        ),
        String::new(),
        "## DANH SÁCH LỖI CẦN VÁ NGAY (CHỈ SỬA ĐỂ HẾT LỖI, KHÔNG PHÁ LOGIC VỪA SỬA)".into(),
    ];
    for err in tc.relevant_errors.iter().take(12) {
        md.push(format!("- `{}`", err.trim()));
    }
    md.push(String::new());

    if !file_lines.is_empty() {
        md.push("## ĐOẠN CODE QUANH VỊ TRÍ LỖI".into());
        let mut keys: Vec<String> = file_lines.keys().cloned().collect();
        keys.sort();
        let mut budget = 6_000usize;
        for f in keys.into_iter().take(4) {
            if budget < 400 {
                break;
            }
            if let Some(lines) = file_lines.get(&f) {
                if let Some(snip) = read_smart_code_slice(repo_root, &f, lines, &[], &[], budget.min(1_800)) {
                    budget = budget.saturating_sub(snip.len());
                    md.push(format!("### `{f}`\n```ts\n{snip}\n```"));
                }
            }
        }
        md.push(String::new());
    }

    let first_id = bug_ids.first().cloned().unwrap_or_else(|| "BUG-01".into());
    md.push("## ĐỊNH DẠNG BÁO CÁO KẾT QUẢ (BẮT BUỘC ĐẶT Ở CUỐI PHẢN HỒI)".into());
    md.push(format!(
        r#"```kounter-bug-result
{{
  "bugs": [
    {{
      "id": "{first_id}",
      "status": "fixed",
      "rootCause": "Mô tả ngắn lỗi TS/template đã vá",
      "summary": "Đã vá xong lỗi biên dịch sau khi sửa bug",
      "selfTestHint": "Kiểm tra lại chức năng trên màn hình",
      "whatChanged": ["Vá lỗi biên dịch TypeScript/Angular template"],
      "localTestSteps": ["Mở lại màn hình và thao tác xác nhận chạy ổn định"],
      "testerReply": "Đã xử lý và kiểm tra biên dịch ổn định.",
      "changedFiles": ["..."],
      "suggestedInvariant": ""
    }}
  ]
}}
```"#
    ));
    md.join("\n")
}

/// Auto-saves or updates a regression invariant from `suggestedInvariant` or a resolved re-fix note,
/// deduplicating by normalized rule text and capping at 24 entries.
pub fn upsert_learned_invariant(
    invariants: &mut Vec<BugInvariant>,
    bug: &BugItem,
    suggested: &str,
    now: &str,
) {
    let clean_suggested = suggested.trim();
    let rule = if !clean_suggested.is_empty() {
        clean_suggested.to_string()
    } else {
        let fail_note = bug.latest_fail_note.as_deref().unwrap_or("").trim();
        let root = bug.root_cause.as_deref().unwrap_or("").trim();
        if !fail_note.is_empty() && !root.is_empty() {
            format!(
                "Tránh tái diễn: {} — {}",
                util::js::slice_utf16(fail_note, 110),
                util::js::slice_utf16(root, 140)
            )
        } else {
            return;
        }
    };

    let norm_rule = normalize_vi(&rule);
    if norm_rule.is_empty() {
        return;
    }

    let duplicate_other = invariants
        .iter()
        .any(|inv| inv.bug_id != bug.id && normalize_vi(&inv.rule) == norm_rule);
    if duplicate_other {
        return;
    }

    let is_refix = bug.latest_fail_note.as_deref().is_some_and(|n| !n.trim().is_empty());
    if let Some(existing) = invariants.iter_mut().find(|i| i.bug_id == bug.id) {
        if is_refix || normalize_vi(&existing.rule) != norm_rule {
            existing.rule = rule;
            existing.files = bug.changed_files.clone();
            existing.created_at = now.to_string();
        }
    } else {
        invariants.push(BugInvariant {
            id: format!("inv-{}", js::base36(js::now_ms())),
            bug_id: bug.id.clone(),
            rule,
            files: bug.changed_files.clone(),
            created_at: now.to_string(),
        });
    }

    if invariants.len() > 24 {
        let excess = invariants.len() - 24;
        invariants.drain(..excess);
    }
}

/// Attaches the latest `BugTypeCheckResult` to each targeted bug in the workspace.
pub fn apply_typecheck_to_bugs(
    tasks_dir: &Path,
    task_id: &str,
    bug_ids: &[String],
    tc: &BugTypeCheckResult,
) -> Result<()> {
    let mut ws = load_workspace(tasks_dir, task_id)?;
    let mut changed = false;
    for b in &mut ws.bugs {
        if bug_ids.contains(&b.id) {
            b.type_check = Some(tc.clone());
            changed = true;
        }
    }
    if changed {
        save_workspace(tasks_dir, task_id, &ws)?;
    }
    Ok(())
}

/// Builds the surgical Knowledge-Graph-backed Bugfix / Re-Fix prompt + native ACP image attachments.
pub fn build_bugfix_packet(
    tasks_dir: &Path,
    task: &Value,
    repo_root: &Path,
    ws: &BugfixWorkspace,
    graph: &FeatureCodeGraph,
    bug_ids: &[String],
    strategy: &str,
) -> Result<(String, PathBuf, Vec<PromptImage>)> {
    let tid = task_id_of(task);
    let tdir = task_dir(tasks_dir, &tid)?;
    let selected: Vec<&BugItem> = ws
        .bugs
        .iter()
        .filter(|b| bug_ids.contains(&b.id))
        .collect();
    if selected.is_empty() {
        bail!("Chưa chọn bug nào để sửa.");
    }

    let selected_vals: Vec<Value> = selected
        .iter()
        .filter_map(|b| serde_json::to_value(b).ok())
        .collect();
    let conflict_report = analyze_bug_conflicts(&selected_vals);

    let is_fast = strategy == "fast";
    let mut prompt_images: Vec<PromptImage> = Vec::new();
    let mut md: Vec<String> = vec![
        format!("# Kounter Fix Bug Packet — Feature: {}", js::or_str(task.get("title"), "Feature")),
        format!(
            "- **Repo**: `{}` · **Phạm vi**: `{}` · **Chiến lược**: `{}` · **Số bug**: {}",
            util::path_str(repo_root),
            if graph.scope_dir.is_empty() { "repo" } else { &graph.scope_dir },
            strategy,
            selected.len()
        ),
    ];
    if !is_fast {
        md.push(format!(
            "- **Feature Code Vault (Obsidian Index, chỉ đọc khi thật sự cần)**: `{}`",
            util::path_str(&vault_dir(tasks_dir, &tid)?.join("_INDEX.md"))
        ));
    }
    md.push(String::new());
    md.push("## QUY TẮC THỰC THI BẮT BUỘC".into());
    if is_fast {
        md.push("1. **Chế độ Sửa nhanh (Fast)**: Sửa trực diện vào đúng file & dòng đã định vị bên dưới — **KHÔNG đọc lan man thêm file không liên quan**.".into());
        md.push("2. Sửa đúng `Mong muốn (MM)`, giữ code sạch theo convention của repo (SCSS tokens, i18n `vi.json`, Angular 20 signals).".into());
        md.push("3. **KHÔNG chạy `ng build` / `npm run build` / `tsc` toàn repo** (dev sẽ tự bấm Verify sau). **KHÔNG tự `git commit`**.".into());
        md.push("4. Tuyệt đối không vi phạm các **Regression Invariants** (nếu có) ở bên dưới.".into());
    } else {
        md.push("1. Kounter đã dựng sẵn **Feature Knowledge Graph** và định vị trước các file + đoạn dòng khớp bên dưới. **Đọc thẳng các file đích đã định vị trước**, hạn chế grep mù toàn repo.".into());
        md.push("2. Sửa triệt để từng bug theo đúng `Mong muốn (MM)`, giữ code sạch theo convention của repo (tái sử dụng SCSS tokens, i18n `vi.json`, Angular 20 signals).".into());
        md.push("3. **KHÔNG tự `git commit`** — người dùng sẽ self-test từng bug trên Kounter rồi chủ động chọn các bug `Done` để commit.".into());
        md.push("4. **KHÔNG chạy full `ng build` / test toàn repo sau mỗi bug**; tự rà cú pháp/kiểu TypeScript ngay trên file đã sửa và tuyệt đối không vi phạm **Regression Invariants** ở bên dưới.".into());
    }
    md.push(String::new());

    // 1. Regression Invariants Guard
    if !ws.invariants.is_empty() {
        md.push("## RÀNG BUỘC CHỐNG HỒI QUY (CÁC BUG ĐÃ FIX TRƯỚC ĐÓ — CẤM LÀM GÃY)".into());
        for inv in &ws.invariants {
            let files_hint = if inv.files.is_empty() {
                String::new()
            } else {
                format!(" (`{}`)", inv.files.join("`, `"))
            };
            md.push(format!("- **[{}]**: {}{files_hint}", inv.bug_id, inv.rule));
        }
        md.push(String::new());
    }

    // 2. Cross-Bug Conflict Warnings
    if !conflict_report.conflicts.is_empty() {
        md.push("## CẢNH BÁO XUNG ĐỘT CHUNG FILE / STORE TRONG ĐỢT NÀY".into());
        for c in &conflict_report.conflicts {
            md.push(format!(
                "- **{}**: {} (File chung: `{}`)",
                c.bug_ids.join(" ↔ "),
                c.reason,
                c.shared_files.join("`, `")
            ));
        }
        md.push("→ Hãy thiết kế giải pháp tương thích cho CẢ cụm bug dùng chung state trên, tránh sửa bug sau đè bug trước.".into());
        md.push(String::new());
    }

    // 3. Knowledge Graph Architectural Sub-Context (Relevant Nodes & AI Semantic Notes)
    let mut relevant_node_ids: HashSet<String> = HashSet::new();
    for b in &selected {
        for nid in &b.matched_node_ids {
            relevant_node_ids.insert(nid.clone());
        }
        if !is_fast {
            for nid in &b.blast_radius_node_ids {
                relevant_node_ids.insert(nid.clone());
            }
        }
    }
    let rel_nodes: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| relevant_node_ids.contains(&n.id) && n.kind != "bug")
        .take(if is_fast { 4 } else { 14 })
        .collect();
    if !rel_nodes.is_empty() {
        md.push("## NGỮ CẢNH KIẾN TRÚC TỪ FEATURE KNOWLEDGE GRAPH".into());
        for n in &rel_nodes {
            let ai_part = n
                .ai_note
                .as_deref()
                .map(|s| format!(" — *Ngữ nghĩa: {s}*"))
                .unwrap_or_default();
            let outgoing: Vec<String> = graph
                .edges
                .iter()
                .filter(|e| e.from == n.id && !matches!(e.kind.as_str(), "affected_by" | "displays_text"))
                .map(|e| format!("{}→{}", e.kind, e.to))
                .take(4)
                .collect();
            let edge_str = if outgoing.is_empty() {
                String::new()
            } else {
                format!(" · Liên kết: {}", outgoing.join(", "))
            };
            md.push(format!(
                "- **[{}] `{}`** (`{}`) · {}{edge_str}{ai_part}",
                n.kind, n.label, n.rel_path, n.summary
            ));
        }
        md.push(String::new());
    }

    // 3b. Relevant Business Handbook Context (zero-LLM extract from handbook.json)
    let hb_query = selected
        .iter()
        .map(|b| format!("{} {} {} {}", b.title, b.ht, b.mm, b.extra_context))
        .collect::<Vec<_>>()
        .join(" ");
    let hb_cands: Vec<String> = selected
        .iter()
        .flat_map(|b| b.candidates.iter().filter(|c| !c.excluded).map(|c| c.rel_path.clone()))
        .collect();
    if let Some(hb_ctx) = crate::bizflow::extract_relevant_handbook_context(
        tasks_dir,
        &tid,
        &hb_query,
        &hb_cands,
        if is_fast { 3_600 } else { 5_500 },
    ) {
        md.push("## NGỮ CẢNH NGHIỆP VỤ TỪ SỔ TAY (TLNV ↔ CODE)".into());
        md.push(hb_ctx);
        md.push(String::new());
    }

    // 4. Per-Bug Specifications + Pre-Resolved Files + Re-Fix Feedback & Native Images
    md.push(format!("## DANH SÁCH {} BUG CẦN XỬ LÝ", selected.len()));
    let mut included_snippets: HashSet<String> = HashSet::new();

    for b in &selected {
        let is_refix = b.status == "failed" || b.latest_fail_note.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);
        let badge = if is_refix {
            format!(" [SỬA LẠI — Lần {}]", b.attempts.len() + 1)
        } else {
            String::new()
        };
        md.push(format!("### {} · {} (`{}`){badge}", b.id, b.title, b.category));
        md.push(format!("- **Hiện tại (HT)**: {}", b.ht.trim()));
        md.push(format!(
            "- **Mong muốn (MM)**: {}",
            if b.mm.trim().is_empty() { "(Xem mô tả HT / ảnh đính kèm)" } else { b.mm.trim() }
        ));
        if !b.extra_context.trim().is_empty() {
            md.push(format!("- **Ngữ cảnh bổ sung (API / CSS / Ghi chú)**:\n```text\n{}\n```", b.extra_context.trim()));
        }

        if let Some(ref tr) = b.trace {
            md.push(format!("- **Kết quả đã soi FE/BE trước đó (`{}`)**: {}", tr.verdict, tr.verdict_headline));
            if !tr.ui_location.trim().is_empty() || !tr.code_path.trim().is_empty() {
                md.push(format!("  - **Vị trí**: {} (`{}`)", tr.ui_location, tr.code_path));
            }
            if !tr.api_endpoint.trim().is_empty() || !tr.api_fields.trim().is_empty() {
                md.push(format!("  - **API / Trường dữ liệu**: `{}` — {}", tr.api_endpoint, tr.api_fields));
            }
            if !tr.explanation.is_empty() {
                md.push(format!("  - **Chi tiết soi**: {}", tr.explanation.join("; ")));
            }
        }

        let net_trimmed = b.network_snippet.trim();
        if !net_trimmed.is_empty() {
            let clipped_net = truncate_utf8_bytes(net_trimmed, 16_000);
            md.push(format!("- **Dữ liệu Network / DevTools kèm theo**:\n```json\n{clipped_net}\n```"));
        }

        // Link Figma screen design-summary.md if linked
        if let Some(ref sid) = b.linked_screen_id {
            let sum_path = tdir.join("screens").join(sid).join("design-summary.md");
            if sum_path.is_file() {
                md.push(format!("- **Thiết kế Figma liên quan**: `{}`", util::path_str(&sum_path)));
            }
        }

        // Original bug screenshots (packed as native ACP images + absolute path)
        if !b.attachments.is_empty() {
            let paths = collect_bug_prompt_images(tasks_dir, &tid, &tdir, &b.attachments, &mut prompt_images, 8);
            md.push(format!("- **Ảnh lỗi gốc**: `{}` (đã gửi trực tiếp qua ảnh đính kèm)", paths.join("`, `")));
        }

        // Re-Fix block when user marked Fail!
        if is_refix {
            md.push("- **⚠️ PHẢN HỒI SELF-TEST CHƯA ĐẠT (BẮT BUỘC KHẮC PHỤC)**:".into());
            if let Some(ref note) = b.latest_fail_note {
                if !note.trim().is_empty() {
                    md.push(format!("  - **Mô tả lỗi vẫn còn**: {}", note.trim()));
                }
            }
            if !b.fail_attachments.is_empty() {
                let fpaths = collect_bug_prompt_images(tasks_dir, &tid, &tdir, &b.fail_attachments, &mut prompt_images, 8);
                md.push(format!("  - **Ảnh chụp màn hình sau lần fix trước (Fail)**: `{}` (đã gửi kèm)", fpaths.join("`, `")));
            }
            if !b.changed_files.is_empty() {
                md.push(format!("  - **Các file lần trước đã sửa**: `{}`", b.changed_files.join("`, `")));
                let diff_ex = git_diff_excerpt_for_files(repo_root, &b.changed_files, 3200);
                if !diff_ex.is_empty() {
                    md.push(format!("  - **Diff hiện tại của lần fix trước**:\n```diff\n{diff_ex}\n```"));
                }
            }
        }

        // Pre-resolved target files & smart inline code excerpts
        let max_cands = if is_fast { 3 } else { 6 };
        let bug_tokens = query_anchor_tokens(&format!("{} {} {}", b.ht, b.mm, b.extra_context));
        let mut bug_snippet_budget = if is_fast { 4_800usize } else { 7_200usize };
        let active_cands: Vec<&BugCandidateFile> = b.candidates.iter().filter(|c| !c.excluded).take(max_cands).collect();
        if !active_cands.is_empty() {
            md.push("- **File đích đã định vị từ Knowledge Graph**:".into());
            for (idx, c) in active_cands.iter().enumerate() {
                let ln_str = if c.matched_lines.is_empty() {
                    String::new()
                } else {
                    format!(":{}", c.matched_lines.iter().take(4).map(|l| l.to_string()).collect::<Vec<_>>().join(","))
                };
                let why = if c.reasons.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", c.reasons.join("; "))
                };
                md.push(format!("  - `{}{ln_str}`{why}", c.rel_path));
                if idx < 3 && bug_snippet_budget >= 400 && included_snippets.insert(c.rel_path.clone()) {
                    if let Some(snip) = read_smart_code_slice(
                        repo_root,
                        &c.rel_path,
                        &c.matched_lines,
                        &b.matched_i18n_keys,
                        &bug_tokens,
                        bug_snippet_budget.min(2_400),
                    ) {
                        bug_snippet_budget = bug_snippet_budget.saturating_sub(snip.len());
                        md.push(format!("    ```ts\n{snip}\n    ```"));
                    }
                }
            }
        }
        md.push(String::new());
    }

    // 5. Required Structured Output Footer so Kounter updates every Bug card & Diff attribution automatically
    md.push("## ĐỊNH DẠNG BÁO CÁO KẾT QUẢ (BẮT BUỘC ĐẶT Ở CUỐI PHẢN HỒI)".into());
    md.push("Sau khi sửa xong, hãy kết thúc phản hồi bằng đúng khối JSON sau (không đổi tên khóa) để Kounter tự cập nhật trạng thái Self-Test và file của từng bug:".into());
    md.push(
        r#"```kounter-bug-result
{
  "bugs": [
    {
      "id": "BUG-01",
      "status": "fixed",
      "rootCause": "Mô tả ngắn nguyên nhân gốc (1 câu tiếng Việt)",
      "summary": "Đã sửa gì (1-2 câu ngắn gọn)",
      "selfTestHint": "Các bước nhanh để dev self-test xác nhận đạt MM",
      "whatChanged": [
        "Giải thích ngắn gọn bằng tiếng Việt đời thường đã sửa gì (người không biết code cũng hiểu)"
      ],
      "localTestSteps": [
        "Bước 1 mở màn hình nào, thao tác gì trên máy local",
        "Bước 2 kiểm tra kết quả hiển thị đúng Mong muốn (MM)"
      ],
      "testerReply": "Câu trả lời ngắn gọn, lịch sự bằng tiếng Việt để copy gửi lại cho Tester/BA",
      "changedFiles": ["src/app/features/.../file.ts"],
      "suggestedInvariant": "1 câu ràng buộc ngắn để không bao giờ làm gãy lại bug này"
    }
  ]
}
```"#
            .into(),
    );

    let content = md.join("\n");
    let pkt_dir = bugfix_dir(tasks_dir, &tid)?;
    std::fs::create_dir_all(&pkt_dir)?;
    let pkt_path = pkt_dir.join(format!("packet-{}.md", js::base36(js::now_ms())));
    std::fs::write(&pkt_path, &content)?;

    Ok((content, pkt_path, prompt_images))
}

/// Builds a fast AI prompt to enrich the Feature Knowledge Graph Vault with deep business semantics.
pub fn build_vault_enrich_prompt(tasks_dir: &Path, task: &Value, graph: &FeatureCodeGraph) -> Result<String> {
    let tid = task_id_of(task);
    let idx_path = vault_dir(tasks_dir, &tid)?.join("_INDEX.md");
    let top_nodes: Vec<String> = graph
        .nodes
        .iter()
        .filter(|n| matches!(n.kind.as_str(), "store" | "component" | "service" | "route"))
        .take(20)
        .map(|n| format!("- `{}` ({}) → `{}` ({})", n.id, n.label, n.rel_path, n.summary))
        .collect();

    Ok(format!(
        r#"Hãy đọc nhanh kiến trúc Feature `{scope}` dựa trên Feature Code Vault tại `{idx}` và các node chính dưới đây để tóm tắt **ngữ nghĩa nghiệp vụ & vòng đời state** cho từng node (mỗi node 1-2 câu tiếng Việt thật súc tích, tập trung vào: state nào lưu ở đâu, khi nào bị clear/reset, phụ thuộc nghiệp vụ quan trọng).

KHÔNG sửa bất kỳ file code nào. Chỉ đọc và trả về đúng khối JSON sau ở cuối phản hồi:

Danh sách Node:
{nodes}

```kounter-vault-notes
{{
  "notes": {{
    "store:ten_node": "1-2 câu mô tả vòng đời state & quy tắc quan trọng của node này"
  }}
}}
```"#,
        scope = graph.scope_dir,
        idx = util::path_str(&idx_path),
        nodes = top_nodes.join("\n"),
    ))
}

/// Parses `kounter-vault-notes` from an AI enrichment turn and persists it to `semantic-notes.json`.
pub fn apply_vault_enrich_result(tasks_dir: &Path, task_id: &str, response_text: &str) -> Result<usize> {
    let vdir = vault_dir(tasks_dir, task_id)?;
    let Some(cap) = RE_VAULT_NOTES_BLOCK.captures_iter(response_text).last() else {
        return Ok(0);
    };
    let json_str = cap.get(1).map(|m| m.as_str()).unwrap_or("");
    let parsed: Value = serde_json::from_str(json_str)?;
    let notes_obj = parsed.get("notes").and_then(Value::as_object).or_else(|| parsed.as_object());
    let Some(obj) = notes_obj else {
        return Ok(0);
    };
    // Merge into existing semantic-notes.json
    let existing_path = vdir.join("semantic-notes.json");
    let mut merged: HashMap<String, String> = std::fs::read_to_string(&existing_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("notes").and_then(Value::as_object).cloned())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                .collect()
        })
        .unwrap_or_default();

    let mut count = 0usize;
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            let clean = s.trim();
            if !clean.is_empty() {
                merged.insert(k.clone(), clean.to_string());
                count += 1;
            }
        }
    }
    if count > 0 {
        save_semantic_notes(&vdir, &merged)?;
    }
    Ok(count)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentBugOutcome {
    id: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    root_cause: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    self_test_hint: String,
    #[serde(default)]
    changed_files: Vec<String>,
    #[serde(default)]
    suggested_invariant: String,
    #[serde(default)]
    what_changed: Vec<String>,
    #[serde(default)]
    local_test_steps: Vec<String>,
    #[serde(default)]
    tester_reply: String,
}

fn parse_agent_outcomes(response_text: &str) -> Vec<AgentBugOutcome> {
    for cap in RE_RESULT_BLOCK.captures_iter(response_text).collect::<Vec<_>>().into_iter().rev() {
        let raw = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            if let Some(arr) = v.get("bugs").and_then(Value::as_array) {
                let parsed: Vec<AgentBugOutcome> = arr
                    .iter()
                    .filter_map(|item| serde_json::from_value::<AgentBugOutcome>(item.clone()).ok())
                    .collect();
                if !parsed.is_empty() {
                    return parsed;
                }
            } else if let Some(arr) = v.as_array() {
                let parsed: Vec<AgentBugOutcome> = arr
                    .iter()
                    .filter_map(|item| serde_json::from_value::<AgentBugOutcome>(item.clone()).ok())
                    .collect();
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
    }
    Vec::new()
}

/// Applies Antigravity run outcome to the targeted bugs (`fixing` -> `ready_to_test`),
/// reconciling structured `[KOUNTER_BUG_RESULT]` with actual `git status` dirty files!
pub fn apply_bugfix_run_results(
    tasks_dir: &Path,
    task: &mut Value,
    repo_root: &Path,
    run_id: &str,
    run_status: &str,
    response_text: &str,
    targeted_bug_ids: &[String],
    pre_dirty: &[String],
    mode: &str,
) -> Result<()> {
    let tid = task_id_of(task);
    let mut ws = load_workspace(tasks_dir, &tid)?;
    let now = util::now_iso();
    let post_dirty = list_git_dirty_files(repo_root);
    let pre_set: HashSet<&str> = pre_dirty.iter().map(String::as_str).collect();
    let newly_dirty: Vec<String> = post_dirty
        .iter()
        .filter(|f| !pre_set.contains(f.as_str()))
        .cloned()
        .collect();

    let outcomes = parse_agent_outcomes(response_text);
    let outcome_map: HashMap<String, &AgentBugOutcome> = outcomes
        .iter()
        .map(|o| (o.id.trim().to_ascii_uppercase(), o))
        .collect();

    let is_plan_mode = mode.trim().eq_ignore_ascii_case("plan");
    let run_ok = run_status == "SUCCESS";
    let has_explicit_outcomes = !outcomes.is_empty();

    for bug in &mut ws.bugs {
        if !targeted_bug_ids.contains(&bug.id) {
            continue;
        }
        let key = bug.id.to_ascii_uppercase();
        let matched = outcome_map.get(&key).copied();

        let next_status = if !run_ok {
            if run_status == "CANCELLED" || bug.latest_fail_note.is_none() {
                "open".to_string()
            } else {
                "failed".to_string()
            }
        } else if is_plan_mode {
            if bug.latest_fail_note.is_some() {
                "failed".to_string()
            } else {
                "open".to_string()
            }
        } else if let Some(o) = matched {
            let st_low = o.status.trim().to_ascii_lowercase();
            if st_low == "blocked" || st_low == "failed" {
                "failed".to_string()
            } else if st_low == "be_issue" {
                "be_issue".to_string()
            } else if st_low == "no_change" || st_low == "skipped" {
                "open".to_string()
            } else {
                "ready_to_test".to_string()
            }
        } else if has_explicit_outcomes {
            "open".to_string()
        } else if targeted_bug_ids.len() > 1 && newly_dirty.is_empty() {
            "open".to_string()
        } else {
            "ready_to_test".to_string()
        };

        let mut files: Vec<String> = if is_plan_mode || next_status == "be_issue" || (has_explicit_outcomes && matched.is_none()) {
            Vec::new()
        } else {
            matched
                .map(|o| {
                    o.changed_files
                        .iter()
                        .map(|f| f.trim().replace('\\', "/"))
                        .filter(|f| !f.is_empty())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        if !is_plan_mode
            && files.is_empty()
            && run_ok
            && next_status == "ready_to_test"
        {
            if targeted_bug_ids.len() == 1 {
                files = newly_dirty.clone();
            } else {
                let cand_set: HashSet<&str> = bug
                    .candidates
                    .iter()
                    .filter(|c| !c.excluded)
                    .map(|c| c.rel_path.as_str())
                    .collect();
                files = newly_dirty
                    .iter()
                    .filter(|f| cand_set.contains(f.as_str()))
                    .cloned()
                    .collect();
            }
        }
        files.sort();
        files.dedup();

        // Merge with previous attempt changed_files if this was a re-fix
        for f in &files {
            if !bug.changed_files.contains(f) {
                bug.changed_files.push(f.clone());
            }
        }

        let root_cause = matched.map(|o| o.root_cause.clone()).unwrap_or_default();
        let summary = if has_explicit_outcomes && matched.is_none() && run_ok {
            "Chưa được Agent xử lý trong lượt này".to_string()
        } else {
            matched.map(|o| o.summary.clone()).unwrap_or_default()
        };
        let self_test_hint = matched.map(|o| o.self_test_hint.clone()).unwrap_or_default();

        if !root_cause.is_empty() {
            bug.root_cause = Some(root_cause.clone());
        }
        if !self_test_hint.is_empty() {
            bug.self_test_hint = Some(self_test_hint.clone());
        }

        if run_ok && !is_plan_mode && next_status == "ready_to_test" {
            if let Some(o) = matched {
                let mut what_changed: Vec<String> = o
                    .what_changed
                    .iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if what_changed.is_empty() {
                    if !summary.trim().is_empty() {
                        what_changed.push(summary.trim().to_string());
                    }
                    if !root_cause.trim().is_empty() && root_cause.trim() != summary.trim() {
                        what_changed.push(root_cause.trim().to_string());
                    }
                }

                let mut local_test_steps: Vec<String> = o
                    .local_test_steps
                    .iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if local_test_steps.is_empty() && !self_test_hint.trim().is_empty() {
                    local_test_steps.push(self_test_hint.trim().to_string());
                }

                let tester_reply = if !o.tester_reply.trim().is_empty() {
                    o.tester_reply.trim().to_string()
                } else if !summary.trim().is_empty() {
                    format!("Đã xử lý xong: {}", summary.trim())
                } else if !root_cause.trim().is_empty() {
                    format!("Đã khắc phục nguyên nhân: {}", root_cause.trim())
                } else {
                    String::new()
                };

                if !what_changed.is_empty() || !local_test_steps.is_empty() || !tester_reply.is_empty() {
                    bug.fix_brief = Some(BugFixBrief {
                        what_changed,
                        local_test_steps,
                        tester_reply,
                        updated_at: now.clone(),
                    });
                }
            }
        }

        if let Some(last_att) = bug.attempts.last_mut().filter(|a| a.run_id == run_id) {
            last_att.finished_at = Some(now.clone());
            last_att.outcome = next_status.clone();
            last_att.root_cause = root_cause;
            last_att.summary = summary;
            last_att.self_test_hint = self_test_hint;
            last_att.changed_files = files.clone();
        }

        // Auto-save learned or AI-suggested invariant cleanly (deduplicated & capped at 24)
        if run_ok && !is_plan_mode && next_status == "ready_to_test" {
            let suggested = matched.map(|o| o.suggested_invariant.as_str()).unwrap_or("");
            upsert_learned_invariant(&mut ws.invariants, bug, suggested, &now);
        }

        bug.status = next_status;
        bug.updated_at = now.clone();
    }

    save_workspace(tasks_dir, &tid, &ws)?;
    sync_task_bugfix_summary(task, &ws);
    Ok(())
}

/// Computes a safe selective-commit preview for chosen `done` bugs, flagging any files shared
/// with uncommitted `failed` / `ready_to_test` / `fixing` bugs!
pub fn preview_commit_done_bugs(
    repo_root: &Path,
    ws: &BugfixWorkspace,
    bug_ids: &[String],
) -> Result<Value> {
    let dirty_files = list_git_dirty_files(repo_root);
    let dirty_set: HashSet<&str> = dirty_files.iter().map(String::as_str).collect();

    let selected: Vec<&BugItem> = ws
        .bugs
        .iter()
        .filter(|b| bug_ids.contains(&b.id) && b.status == "done")
        .collect();
    if selected.is_empty() {
        bail!("Hãy chọn ít nhất 1 bug đã đánh dấu Done để commit.");
    }

    // Files belonging to non-done active bugs (failed / ready_to_test / fixing)
    let mut non_done_file_owners: HashMap<String, Vec<String>> = HashMap::new();
    for b in &ws.bugs {
        if bug_ids.contains(&b.id)
            || !matches!(b.status.as_str(), "failed" | "ready_to_test" | "fixing")
        {
            continue;
        }
        for f in &b.changed_files {
            non_done_file_owners.entry(f.clone()).or_default().push(format!("{} ({})", b.id, b.status));
        }
    }

    let mut clean_files: Vec<String> = Vec::new();
    let mut overlap_warnings: Vec<Value> = Vec::new();
    let mut seen_sel: HashSet<String> = HashSet::new();

    for b in &selected {
        let source_files: Vec<&String> = if !b.changed_files.is_empty() {
            b.changed_files.iter().collect()
        } else {
            b.candidates.iter().filter(|c| !c.excluded).map(|c| &c.rel_path).collect()
        };
        for f in source_files {
            if !dirty_set.contains(f.as_str()) {
                continue;
            }
            if !seen_sel.insert(f.clone()) {
                continue;
            }
            if let Some(owners) = non_done_file_owners.get(f) {
                overlap_warnings.push(json!({
                    "file": f,
                    "blockingBugs": owners,
                }));
            } else {
                clean_files.push(f.clone());
            }
        }
    }
    clean_files.sort();

    let other_dirty_files: Vec<String> = dirty_files
        .iter()
        .filter(|f| !seen_sel.contains(*f) && !non_done_file_owners.contains_key(*f))
        .cloned()
        .collect();

    // Auto-generate conventional commit message
    let scope_slug = ws
        .scope_dir
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("feature");
    let ids_joined = selected.iter().map(|b| b.id.as_str()).collect::<Vec<_>>().join(", ");
    let mut msg_lines = vec![
        if selected.len() == 1 {
            format!("fix({scope_slug}): {} ({})", selected[0].title, selected[0].id)
        } else {
            format!("fix({scope_slug}): resolve {} bugs ({ids_joined})", selected.len())
        },
        String::new(),
    ];
    for b in &selected {
        msg_lines.push(format!("- {}: {}", b.id, b.title));
    }

    Ok(json!({
        "ok": true,
        "bugIds": selected.iter().map(|b| b.id.clone()).collect::<Vec<_>>(),
        "cleanFiles": clean_files,
        "overlappingFiles": overlap_warnings,
        "otherDirtyFiles": other_dirty_files,
        "allDirtyCount": dirty_files.len(),
        "suggestedMessage": msg_lines.join("\n"),
    }))
}

/// Stages ONLY the exact selected files and commits them, marking chosen `done` bugs as `committed`.
pub fn execute_commit_done_bugs(
    tasks_dir: &Path,
    task: &mut Value,
    repo_root: &Path,
    bug_ids: &[String],
    files_to_stage: &[String],
    commit_message: &str,
) -> Result<Value> {
    let tid = task_id_of(task);
    let msg = commit_message.trim();
    if msg.is_empty() {
        bail!("Commit message không được để trống.");
    }
    let clean_files: Vec<String> = files_to_stage
        .iter()
        .map(|f| f.trim().replace('\\', "/"))
        .filter(|f| !f.is_empty())
        .collect();
    if clean_files.is_empty() {
        bail!("Chưa có file nào được chọn để stage và commit.");
    }

    // Reset staging area first ONLY if needed? Safer: run `git add -- <files>` and `git commit --only -m <msg> -- <files>`!
    // `--only` guarantees Git commits EXCLUSIVELY those exact file paths, ignoring anything else in the working tree or index!
    let mut add_args = vec!["add", "--"];
    let file_refs: Vec<&str> = clean_files.iter().map(String::as_str).collect();
    add_args.extend(file_refs.iter().copied());
    run_git_output(repo_root, &add_args)?;

    let mut commit_args = vec!["commit", "--only", "-m", msg, "--"];
    commit_args.extend(file_refs);
    run_git_output(repo_root, &commit_args)?;

    let hash = run_git_output(repo_root, &["rev-parse", "--short", "HEAD"])
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut ws = load_workspace(tasks_dir, &tid)?;
    let now = util::now_iso();
    for b in &mut ws.bugs {
        if bug_ids.contains(&b.id) && b.status == "done" {
            b.status = "committed".into();
            b.commit_hash = Some(hash.clone());
            b.commit_message = Some(msg.to_string());
            b.updated_at = now.clone();
        }
    }
    save_workspace(tasks_dir, &tid, &ws)?;
    sync_task_bugfix_summary(task, &ws);

    Ok(json!({
        "ok": true,
        "commitHash": hash,
        "commitMessage": msg,
        "committedFiles": clean_files,
        "workspace": ws,
    }))
}

/// Runs a quick verification command (`build` or `test`) in `repo_root` with clean capped output.
pub fn run_bugfix_verify(repo_root: &Path, kind: &str, custom_cmd: &str) -> Result<Value> {
    let command_str = if !custom_cmd.trim().is_empty() {
        custom_cmd.trim().to_string()
    } else if kind == "test" {
        if repo_root.join("angular.json").is_file() {
            "npx ng test --watch=false --browsers=ChromeHeadless".to_string()
        } else {
            "npm test".to_string()
        }
    } else {
        // Default fast build / typecheck
        if repo_root.join("tsconfig.app.json").is_file() {
            "npx tsc -p tsconfig.app.json --noEmit".to_string()
        } else if repo_root.join("tsconfig.json").is_file() {
            "npx tsc --noEmit".to_string()
        } else {
            "npm run build".to_string()
        }
    };

    let started = std::time::Instant::now();
    #[cfg(unix)]
    let mut cmd = {
        let mut c = std::process::Command::new("sh");
        c.args(["-lc", &command_str]);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", &command_str]);
        c
    };
    util::no_window(&mut cmd);
    let out = cmd
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .stdin(std::process::Stdio::null())
        .output()?;

    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let combined = format!("{stdout}\n{stderr}").trim().to_string();
    let trimmed = if combined.len() > 6000 {
        format!("... (rút gọn)\n{}", &combined[combined.len() - 6000..])
    } else {
        combined
    };

    Ok(json!({
        "ok": true,
        "passed": out.status.success(),
        "exitCode": out.status.code(),
        "command": command_str,
        "durationMs": started.elapsed().as_millis() as u64,
        "output": trimmed,
    }))
}

/// Re-localizes all open/failed bugs in `ws` against an updated `FeatureCodeGraph` (preserving pinned/excluded flags).
pub fn relocalize_workspace_bugs(
    repo_root: &Path,
    ws: &mut BugfixWorkspace,
    graph: &FeatureCodeGraph,
    task: &Value,
) {
    let screens = task.get("screens").and_then(Value::as_array);
    for b in &mut ws.bugs {
        let route_hint = b
            .linked_screen_id
            .as_deref()
            .and_then(|sid| {
                screens?.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(sid))
            })
            .and_then(|s| s.get("routeHint").and_then(Value::as_str))
            .unwrap_or("");

        let pinned: Vec<BugCandidateFile> = b.candidates.iter().filter(|c| c.pinned).cloned().collect();
        let excluded_paths: HashSet<String> = b
            .candidates
            .iter()
            .filter(|c| c.excluded)
            .map(|c| c.rel_path.clone())
            .collect();

        let loc = localize_bug_with_shared_fallback(repo_root, graph, &b.ht, &b.mm, &b.extra_context, route_hint);
        let mut merged = pinned;
        for mut c in loc.candidates {
            if merged.iter().any(|p| p.rel_path == c.rel_path) {
                continue;
            }
            if excluded_paths.contains(&c.rel_path) {
                c.excluded = true;
            }
            merged.push(c);
        }
        b.candidates = merged;
        b.matched_node_ids = loc.matched_node_ids;
        b.blast_radius_node_ids = loc.blast_radius_node_ids;
        b.matched_i18n_keys = loc.matched_i18n_keys;
    }
}

/// Ensures `bugfix_graph` cache is up to date for a task and returns `(workspace, Arc<graph>, response)`.
pub fn build_full_state_response(
    tasks_dir: &Path,
    task: &Value,
    repo_root: &Path,
    requested_scope: Option<&str>,
    force_rebuild: bool,
    cached_graph: Option<Arc<FeatureCodeGraph>>,
) -> Result<(BugfixWorkspace, Arc<FeatureCodeGraph>, Value)> {
    let tid = task_id_of(task);
    let mut ws = load_workspace(tasks_dir, &tid)?;
    let target_dir_default = js::trim_str(task.get("targetFeatureDir"));
    let scope_pref = requested_scope
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| if !ws.scope_dir.is_empty() { Some(ws.scope_dir.as_str()) } else { None })
        .unwrap_or(&target_dir_default);

    let vdir = vault_dir(tasks_dir, &tid)?;
    let bug_vals: Vec<Value> = ws.bugs.iter().filter_map(|b| serde_json::to_value(b).ok()).collect();
    let inv_vals: Vec<Value> = ws.invariants.iter().filter_map(|i| serde_json::to_value(i).ok()).collect();

    let need_build = force_rebuild
        || cached_graph.is_none()
        || cached_graph
            .as_ref()
            .map(|g| g.repo_path != util::path_str(repo_root) || (!scope_pref.is_empty() && g.scope_dir != scope_pref))
            .unwrap_or(true);

    let graph: Arc<FeatureCodeGraph> = if need_build {
        Arc::new(build_feature_code_graph(repo_root, &vdir, scope_pref, &bug_vals, &inv_vals)?)
    } else {
        cached_graph.unwrap()
    };

    if ws.scope_dir != graph.scope_dir {
        ws.scope_dir = graph.scope_dir.clone();
        let _ = save_workspace(tasks_dir, &tid, &ws);
    }

    let active_bug_vals: Vec<Value> = ws
        .bugs
        .iter()
        .filter(|b| !matches!(b.status.as_str(), "done" | "committed"))
        .filter_map(|b| serde_json::to_value(b).ok())
        .collect();
    let conflicts = analyze_bug_conflicts(&active_bug_vals);

    let resp = json!({
        "ok": true,
        "workspace": ws,
        "graph": {
            "scopeDir": graph.scope_dir,
            "headSha": graph.head_sha,
            "builtAt": graph.built_at,
            "buildMs": graph.build_ms,
            "featureDirs": graph.feature_dirs,
            "nodeCount": graph.nodes.len(),
            "edgeCount": graph.edges.len(),
            "i18nCount": graph.i18n_count,
            "fileCount": graph.file_count,
            "vaultDir": graph.vault_dir,
            "aiEnrichedAt": graph.ai_enriched_at,
            "allScopedFiles": graph.all_scoped_files,
            "communities": graph.communities,
            "report": graph.report,
            "nodes": graph.nodes,
            "edges": graph.edges,
        },
        "conflicts": conflicts,
        "dirtyFiles": list_git_dirty_files(repo_root),
    });

    Ok((ws, graph, resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_real_ht_mm_formats_and_excel_tsv() {
        let multi = r#"
1. HT: Bấm btn Thử lại thanh toán màn thanh toán thất bại > giỏ hàng bị clear
MM: Vẫn hiển thị dữ liệu đã nhập + giỏ hàng trước khi bấm thanh toán

2. Hiện tại HT: Thêm các gói chính + Add-on vào giỏ hàng
-> Thoát ra màn khác rồi vào lại module Gói cước
-> Không clear cache màn chọn gói + giỏ hàng
Mong muốn MM: Clear cache

3. HT: Khi thêm gói thuộc dịch vụ Meeting/Miniapp HCC vào giỏ hàng > Đang hiển thị cả tên loại dịch vụ + Tên loại gói cước > Chỉ hiện tên loại gói thôi
"#;
        let parsed = parse_bug_input(multi);
        assert_eq!(parsed.len(), 3);
        assert!(parsed[0].ht.contains("Thử lại thanh toán"));
        assert!(parsed[0].mm.contains("Vẫn hiển thị"));
        assert!(parsed[1].ht.contains("Thoát ra màn khác"));
        assert_eq!(parsed[1].mm, "Clear cache");
        assert_eq!(parsed[1].category, "navigation-guard");
        assert!(parsed[2].mm.contains("Chỉ hiện tên loại gói"));

        // Excel TSV paste
        let tsv = "STT\tMàn hình\tHiện tại (HT)\tMong muốn (MM)\n1\tGiỏ hàng\tSai font size 12px\tĐổi sang 14px\n2\tThanh toán\tLỗi API 500 không báo\tHiện màn thất bại";
        let tsv_parsed = parse_bug_input(tsv);
        assert_eq!(tsv_parsed.len(), 2);
        assert_eq!(tsv_parsed[0].ht, "Sai font size 12px");
        assert_eq!(tsv_parsed[0].mm, "Đổi sang 14px");
        assert_eq!(tsv_parsed[0].category, "ui-style");
        assert_eq!(tsv_parsed[1].category, "api-data");
    }

    #[test]
    fn selective_commit_stages_only_done_bug_files_and_flags_fail_overlap() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let tasks_dir = tmp.path().join("tasks");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&tasks_dir).unwrap();

        run_git_output(&repo, &["init"]).unwrap();
        run_git_output(&repo, &["config", "user.email", "test@kounter.dev"]).unwrap();
        run_git_output(&repo, &["config", "user.name", "Kounter Test"]).unwrap();

        std::fs::write(repo.join("a.ts"), "export const a = 1;\n").unwrap();
        std::fs::write(repo.join("b.ts"), "export const b = 1;\n").unwrap();
        std::fs::write(repo.join("shared.ts"), "export const s = 1;\n").unwrap();
        run_git_output(&repo, &["add", "."]).unwrap();
        run_git_output(&repo, &["commit", "-m", "init"]).unwrap();

        // Simulate edits for BUG-01 (Done: a.ts + shared.ts) and BUG-02 (Failed: b.ts + shared.ts)
        std::fs::write(repo.join("a.ts"), "export const a = 2;\n").unwrap();
        std::fs::write(repo.join("b.ts"), "export const b = 2;\n").unwrap();
        std::fs::write(repo.join("shared.ts"), "export const s = 2;\n").unwrap();

        let ws = BugfixWorkspace {
            scope_dir: "src".into(),
            strategy: "smart-waves".into(),
            next_seq: 3,
            bugs: vec![
                BugItem {
                    id: "BUG-01".into(),
                    title: "Fix A".into(),
                    ht: "ht1".into(),
                    mm: "mm1".into(),
                    category: "logic-state".into(),
                    status: "done".into(),
                    extra_context: String::new(),
                    linked_screen_id: None,
                    attachments: Vec::new(),
                    candidates: Vec::new(),
                    matched_node_ids: Vec::new(),
                    blast_radius_node_ids: Vec::new(),
                    matched_i18n_keys: Vec::new(),
                    attempts: Vec::new(),
                    changed_files: vec!["a.ts".into(), "shared.ts".into()],
                    root_cause: None,
                    self_test_hint: None,
                    latest_fail_note: None,
                    fail_attachments: Vec::new(),
                    commit_hash: None,
                    commit_message: None,
                    created_at: String::new(),
                    updated_at: String::new(),
                    network_snippet: String::new(),
                    trace: None,
                    fix_brief: None,
                    type_check: None,
                },
                BugItem {
                    id: "BUG-02".into(),
                    title: "Fix B".into(),
                    ht: "ht2".into(),
                    mm: "mm2".into(),
                    category: "logic-state".into(),
                    status: "failed".into(),
                    extra_context: String::new(),
                    linked_screen_id: None,
                    attachments: Vec::new(),
                    candidates: Vec::new(),
                    matched_node_ids: Vec::new(),
                    blast_radius_node_ids: Vec::new(),
                    matched_i18n_keys: Vec::new(),
                    attempts: Vec::new(),
                    changed_files: vec!["b.ts".into(), "shared.ts".into()],
                    root_cause: None,
                    self_test_hint: None,
                    latest_fail_note: Some("Vẫn lỗi".into()),
                    fail_attachments: Vec::new(),
                    commit_hash: None,
                    commit_message: None,
                    created_at: String::new(),
                    updated_at: String::new(),
                    network_snippet: String::new(),
                    trace: None,
                    fix_brief: None,
                    type_check: None,
                },
            ],
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };

        let preview = preview_commit_done_bugs(&repo, &ws, &["BUG-01".into()]).unwrap();
        assert_eq!(preview["cleanFiles"], json!(["a.ts"]));
        assert_eq!(preview["overlappingFiles"].as_array().unwrap().len(), 1);
        assert_eq!(preview["overlappingFiles"][0]["file"], "shared.ts");

        // Commit ONLY clean file `a.ts` — verify `b.ts` and `shared.ts` remain untouched & uncommitted!
        let mut task = json!({ "id": "feat-test" });
        save_workspace(&tasks_dir, "feat-test", &ws).unwrap();
        let res = execute_commit_done_bugs(
            &tasks_dir,
            &mut task,
            &repo,
            &["BUG-01".into()],
            &["a.ts".into()],
            "fix(src): Fix A (BUG-01)",
        )
        .unwrap();
        assert!(res["commitHash"].as_str().map(|s| !s.is_empty()).unwrap_or(false));
        let remaining_dirty = list_git_dirty_files(&repo);
        assert!(!remaining_dirty.contains(&"a.ts".to_string()));
        assert!(remaining_dirty.contains(&"b.ts".to_string()));
        assert!(remaining_dirty.contains(&"shared.ts".to_string()));
    }

    #[test]
    fn parses_kounter_bug_result_json_block() {
        let reply = r#"Đã sửa xong 2 bug.
```kounter-bug-result
{
  "bugs": [
    {
      "id": "BUG-01",
      "status": "fixed",
      "rootCause": "Clear cart trước khi restore",
      "summary": "Giữ snapshot khi retry",
      "selfTestHint": "Bấm thử lại thanh toán",
      "changedFiles": ["src/a.ts"],
      "suggestedInvariant": "Retry phải giữ giỏ hàng"
    }
  ]
}
```"#;
        let out = parse_agent_outcomes(reply);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "BUG-01");
        assert_eq!(out[0].changed_files, vec!["src/a.ts"]);
    }

    #[test]
    fn fast_mode_packet_is_slim_and_skips_full_build_and_vault_index() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join("src/app")).unwrap();
        let task = json!({ "id": "feat-fast", "title": "Fast Fix" });
        let candidates: Vec<BugCandidateFile> = (1..=6)
            .map(|i| BugCandidateFile {
                rel_path: format!("src/app/f{i}.ts"),
                node_id: Some(format!("component:f{i}")),
                score: 90 - i as i32,
                reasons: vec!["Khớp tên".into()],
                matched_lines: vec![],
                matched_symbols: vec![],
                pinned: false,
                excluded: false,
            })
            .collect();
        let nodes: Vec<crate::bugfix_graph::GraphNode> = (1..=6)
            .map(|i| crate::bugfix_graph::GraphNode {
                id: format!("component:f{i}"),
                kind: "component".into(),
                label: format!("Comp{i}"),
                rel_path: format!("src/app/f{i}.ts"),
                files: vec![format!("src/app/f{i}.ts")],
                selector: None,
                class_names: vec![],
                symbols: vec![],
                i18n_keys: vec![],
                git_touched: false,
                summary: "UI component".into(),
                ai_note: None,
                vault_note_rel: format!("nodes/f{i}.md"),
                community_id: 0,
                community_label: "Core".into(),
                degree: 1,
                god_score: 0.0,
                is_god_node: false,
            })
            .collect();
        let ws = BugfixWorkspace {
            scope_dir: "src/app".into(),
            strategy: "fast".into(),
            next_seq: 2,
            bugs: vec![BugItem {
                id: "BUG-01".into(),
                title: "Đổi text nút Lưu".into(),
                ht: "Hiện tại ghi Luu".into(),
                mm: "Đổi thành Lưu thay đổi".into(),
                category: "i18n-text".into(),
                status: "open".into(),
                extra_context: String::new(),
                linked_screen_id: None,
                attachments: Vec::new(),
                candidates,
                matched_node_ids: vec!["component:f1".into()],
                blast_radius_node_ids: (2..=6).map(|i| format!("component:f{i}")).collect(),
                matched_i18n_keys: Vec::new(),
                attempts: Vec::new(),
                changed_files: Vec::new(),
                root_cause: None,
                self_test_hint: None,
                latest_fail_note: None,
                fail_attachments: Vec::new(),
                commit_hash: None,
                commit_message: None,
                created_at: String::new(),
                updated_at: String::new(),
                network_snippet: String::new(),
                trace: None,
                fix_brief: None,
                type_check: None,
            }],
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        let graph = FeatureCodeGraph {
            ok: true,
            repo_path: util::path_str(&repo),
            scope_dir: "src/app".into(),
            head_sha: String::new(),
            built_at: String::new(),
            build_ms: 1,
            feature_dirs: vec![],
            nodes,
            edges: vec![],
            i18n_count: 0,
            file_count: 6,
            vault_dir: String::new(),
            ai_enriched_at: None,
            communities: vec![],
            report: Default::default(),
            i18n_entries: vec![],
            all_scoped_files: vec![],
        };

        let (fast_prompt, _, _) =
            build_bugfix_packet(&tasks_dir, &task, &repo, &ws, &graph, &["BUG-01".into()], "fast").unwrap();
        let (full_prompt, _, _) =
            build_bugfix_packet(&tasks_dir, &task, &repo, &ws, &graph, &["BUG-01".into()], "smart-waves").unwrap();

        assert!(!fast_prompt.contains("_INDEX.md"), "fast mode must skip _INDEX.md");
        assert!(fast_prompt.contains("KHÔNG chạy `ng build`"), "fast mode must tell AI to skip full ng build");
        assert!(fast_prompt.contains("f3.ts"));
        assert!(!fast_prompt.contains("f4.ts"), "fast mode must cap candidates to 3");
        assert!(full_prompt.contains("f6.ts"));
        assert!(fast_prompt.len() < full_prompt.len());
    }

    #[test]
    fn deserializes_legacy_bug_item_without_new_fields() {
        let raw = json!({
            "id": "BUG-01",
            "title": "Legacy",
            "ht": "Sai chữ",
            "mm": "Đúng chữ",
            "category": "i18n-text",
            "status": "ready_to_test",
            "extraContext": "Màn thanh toán",
            "attachments": [],
            "candidates": [],
            "matchedNodeIds": [],
            "blastRadiusNodeIds": [],
            "matchedI18nKeys": [],
            "attempts": [],
            "changedFiles": [],
            "failAttachments": [],
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        });
        let item: BugItem = serde_json::from_value(raw).unwrap();
        assert_eq!(item.network_snippet, "");
        assert!(item.trace.is_none());
        assert!(item.fix_brief.is_none());
    }

    #[test]
    fn parse_bug_trace_result_extracts_structured_json_and_need_network() {
        let md = "Kết quả:\n```kounter-bug-trace\n{\"verdict\":\"be\",\"verdictHeadline\":\"API thiếu trường cardPermission\",\"uiLocation\":\"Dropdown Quyền\",\"codePath\":\"filter.ts:84\",\"codeFile\":\"src/app/filter.ts\",\"codeLine\":84,\"apiEndpoint\":\"GET /v1/cards\",\"apiFields\":\"FE đọc data.cardPermission\",\"explanation\":[\"JSON thiếu key\"],\"handoffMessage\":\"Nhờ BE bổ sung cardPermission\"}\n```";
        let res = parse_bug_trace_result(md, "2026-12-06T00:00:00Z");
        assert_eq!(res.verdict, "be");
        assert_eq!(res.code_file.as_deref(), Some("src/app/filter.ts"));
        assert_eq!(res.code_line, Some(84));
        assert_eq!(res.handoff_message, "Nhờ BE bổ sung cardPermission");

        let unknown_md = "```json\n{\"verdict\":\"unknown_side\",\"verdictHeadline\":\"Chưa rõ\",\"uiLocation\":\"Form\",\"codePath\":\"\",\"apiEndpoint\":\"POST /v1/pay\",\"apiFields\":\"\",\"explanation\":[\"Thiếu log\"],\"handoffMessage\":\"Dán log\",\"networkNeededHint\":\"Copy response JSON\"}\n```";
        let res2 = parse_bug_trace_result(unknown_md, "2026-12-06T00:00:00Z");
        assert_eq!(res2.verdict, "need_network");
        assert_eq!(res2.network_needed_hint.as_deref(), Some("Copy response JSON"));
    }

    #[test]
    fn parse_bug_trace_result_falls_back_when_json_missing() {
        let res = parse_bug_trace_result("Đang nghi ngờ API GET /v1/cards trả null.", "2026-12-06T00:00:00Z");
        assert_eq!(res.verdict, "need_network");
        assert!(!res.verdict_headline.is_empty());
        assert!(!res.explanation.is_empty());
    }

    #[test]
    fn build_bug_trace_packet_truncates_large_utf8_network_snippet_safely() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join("src/app")).unwrap();
        let task = json!({ "id": "feat-trace", "title": "Trace Feature" });

        let chunk = "{\"tenGoi\":\"Gói cước đặc biệt ưu đãi tháng 12 — dữ liệu tiếng Việt có dấu đầy đủ\"},";
        let mut big_snippet = String::from("[");
        while big_snippet.len() < 32_000 {
            big_snippet.push_str(chunk);
        }
        big_snippet.push(']');

        let ws = BugfixWorkspace {
            scope_dir: "src/app".into(),
            strategy: "fast".into(),
            next_seq: 2,
            bugs: vec![BugItem {
                id: "BUG-01".into(),
                title: "Thiếu dữ liệu dropdown".into(),
                ht: "Dropdown không hiện tên gói".into(),
                mm: "Hiển thị đầy đủ tên gói".into(),
                category: "api-data".into(),
                status: "open".into(),
                extra_context: String::new(),
                linked_screen_id: None,
                attachments: Vec::new(),
                candidates: vec![],
                matched_node_ids: vec![],
                blast_radius_node_ids: vec![],
                matched_i18n_keys: vec![],
                attempts: Vec::new(),
                changed_files: Vec::new(),
                root_cause: None,
                self_test_hint: None,
                latest_fail_note: None,
                fail_attachments: Vec::new(),
                commit_hash: None,
                commit_message: None,
                created_at: String::new(),
                updated_at: String::new(),
                network_snippet: big_snippet.clone(),
                trace: None,
                fix_brief: None,
                type_check: None,
            }],
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        let graph = FeatureCodeGraph {
            ok: true,
            repo_path: util::path_str(&repo),
            scope_dir: "src/app".into(),
            head_sha: String::new(),
            built_at: String::new(),
            build_ms: 1,
            feature_dirs: vec![],
            nodes: vec![],
            edges: vec![],
            i18n_count: 0,
            file_count: 0,
            vault_dir: String::new(),
            ai_enriched_at: None,
            communities: vec![],
            report: Default::default(),
            i18n_entries: vec![],
            all_scoped_files: vec![],
        };

        let (packet, _imgs) = build_bug_trace_packet(&tasks_dir, &task, &repo, &ws, &graph, "BUG-01").unwrap();
        assert!(packet.contains("KHÔNG SỬA") || packet.contains("KHÔNG sửa"));
        assert!(packet.len() < 28_000, "packet was too large: {}", packet.len());
        assert!(!packet.contains(&big_snippet));
        let snippet_start = packet.find("```json\n[").expect("expected network snippet fence");
        let snippet_body = &packet[snippet_start + "```json\n".len()..];
        let snippet_end = snippet_body.find("\n```").expect("expected closing fence");
        assert!(snippet_end < 26_000, "network snippet exceeded 26_000 bytes: {snippet_end}");

        // Direct multi-byte UTF-8 boundary checks on Vietnamese characters
        assert_eq!(truncate_utf8_bytes("Gói cước", 2), "G");
        assert_eq!(truncate_utf8_bytes("Gói cước", 3), "Gó");
        assert_eq!(truncate_utf8_bytes("Gói cước", 7), "Gói c");
        assert_eq!(truncate_utf8_bytes("Gói cước", 8), "Gói cư");
        assert_eq!(truncate_utf8_bytes("Gói cước", 9), "Gói cư");
    }

    #[test]
    fn apply_bug_trace_result_restores_status_on_cancel_and_error() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let mut task = json!({ "id": "feat-trace-apply", "title": "Trace Apply" });

        let existing_trace = BugTraceResult {
            verdict: "fe".into(),
            verdict_headline: "Trace cũ".into(),
            ui_location: "Màn cũ".into(),
            code_path: "old.ts:10".into(),
            code_file: Some("src/old.ts".into()),
            code_line: Some(10),
            api_endpoint: String::new(),
            api_fields: String::new(),
            explanation: vec!["Lý do cũ".into()],
            handoff_message: String::new(),
            network_needed_hint: None,
            traced_at: "2026-12-05T00:00:00Z".into(),
        };

        let ws = BugfixWorkspace {
            scope_dir: "src/app".into(),
            strategy: "fast".into(),
            next_seq: 2,
            bugs: vec![BugItem {
                id: "BUG-01".into(),
                title: "Bug 1".into(),
                ht: "ht".into(),
                mm: "mm".into(),
                category: "api-data".into(),
                status: "tracing".into(),
                extra_context: String::new(),
                linked_screen_id: None,
                attachments: Vec::new(),
                candidates: vec![],
                matched_node_ids: vec![],
                blast_radius_node_ids: vec![],
                matched_i18n_keys: vec![],
                attempts: Vec::new(),
                changed_files: Vec::new(),
                root_cause: None,
                self_test_hint: None,
                latest_fail_note: None,
                fail_attachments: Vec::new(),
                commit_hash: None,
                commit_message: None,
                created_at: String::new(),
                updated_at: String::new(),
                network_snippet: String::new(),
                trace: Some(existing_trace.clone()),
                fix_brief: None,
                type_check: None,
            }],
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        save_workspace(&tasks_dir, "feat-trace-apply", &ws).unwrap();

        apply_bug_trace_result(&tasks_dir, &mut task, "BUG-01", "CANCELLED", "", "failed").unwrap();
        let ws_after_cancel = load_workspace(&tasks_dir, "feat-trace-apply").unwrap();
        assert_eq!(ws_after_cancel.bugs[0].status, "failed");
        assert_eq!(
            ws_after_cancel.bugs[0].trace.as_ref().map(|t| t.verdict_headline.as_str()),
            Some("Trace cũ")
        );

        let mut ws_retracing = ws_after_cancel;
        ws_retracing.bugs[0].status = "tracing".into();
        save_workspace(&tasks_dir, "feat-trace-apply", &ws_retracing).unwrap();
        apply_bug_trace_result(&tasks_dir, &mut task, "BUG-01", "CANCELLED", "", "tracing").unwrap();
        let ws_after_tracing_prev = load_workspace(&tasks_dir, "feat-trace-apply").unwrap();
        assert_eq!(ws_after_tracing_prev.bugs[0].status, "open");

        let mut ws_err_case = ws_after_tracing_prev;
        ws_err_case.bugs[0].status = "tracing".into();
        save_workspace(&tasks_dir, "feat-trace-apply", &ws_err_case).unwrap();
        apply_bug_trace_result(&tasks_dir, &mut task, "BUG-01", "ERROR", "timeout", "ready_to_test").unwrap();
        let ws_after_err = load_workspace(&tasks_dir, "feat-trace-apply").unwrap();
        assert_eq!(ws_after_err.bugs[0].status, "ready_to_test");
        assert_eq!(
            ws_after_err.bugs[0].trace.as_ref().map(|t| t.verdict_headline.as_str()),
            Some("Trace cũ")
        );

        let mut ws_success = ws_after_err;
        ws_success.bugs[0].status = "tracing".into();
        save_workspace(&tasks_dir, "feat-trace-apply", &ws_success).unwrap();
        let ok_reply = "```kounter-bug-trace\n{\"verdict\":\"be\",\"verdictHeadline\":\"API thiếu trường statusName\",\"uiLocation\":\"Bảng gói cước\",\"codePath\":\"pkg.ts:42\",\"codeFile\":\"src/pkg.ts\",\"codeLine\":42,\"apiEndpoint\":\"GET /v1/packages\",\"apiFields\":\"FE đọc item.statusName\",\"explanation\":[\"Backend chưa trả statusName\"],\"handoffMessage\":\"Nhờ BE bổ sung statusName\"}\n```";
        apply_bug_trace_result(&tasks_dir, &mut task, "BUG-01", "SUCCESS", ok_reply, "open").unwrap();
        let ws_final = load_workspace(&tasks_dir, "feat-trace-apply").unwrap();
        assert_eq!(ws_final.bugs[0].status, "open");
        let tr = ws_final.bugs[0].trace.as_ref().expect("trace must be saved");
        assert_eq!(tr.verdict, "be");
        assert_eq!(tr.verdict_headline, "API thiếu trường statusName");
        assert_eq!(task["bugfixSummary"]["beIssueCount"], json!(1));
    }

    #[test]
    fn apply_bugfix_run_results_populates_fix_brief_and_legacy_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let mut task = json!({ "id": "feat-fix-brief", "title": "Fix Brief" });

        let make_bug = |id: &str| BugItem {
            id: id.into(),
            title: id.into(),
            ht: "ht".into(),
            mm: "mm".into(),
            category: "logic-state".into(),
            status: "fixing".into(),
            extra_context: String::new(),
            linked_screen_id: None,
            attachments: Vec::new(),
            candidates: vec![],
            matched_node_ids: vec![],
            blast_radius_node_ids: vec![],
            matched_i18n_keys: vec![],
            attempts: Vec::new(),
            changed_files: Vec::new(),
            root_cause: None,
            self_test_hint: None,
            latest_fail_note: None,
            fail_attachments: Vec::new(),
            commit_hash: None,
            commit_message: None,
            created_at: String::new(),
            updated_at: String::new(),
            network_snippet: String::new(),
            trace: None,
            fix_brief: None,
            type_check: None,
        };

        let ws = BugfixWorkspace {
            scope_dir: "src".into(),
            strategy: "fast".into(),
            next_seq: 4,
            bugs: vec![make_bug("BUG-01"), make_bug("BUG-02"), make_bug("BUG-03")],
            invariants: Vec::new(),
            last_run_id: Some("run-1".into()),
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        save_workspace(&tasks_dir, "feat-fix-brief", &ws).unwrap();

        let reply = r#"```kounter-bug-result
{
  "bugs": [
    {
      "id": "BUG-01",
      "status": "fixed",
      "rootCause": "Thiếu kiểm tra rỗng",
      "summary": "Đã giữ nguyên giỏ hàng khi bấm thử lại",
      "selfTestHint": "Bấm thử lại thanh toán",
      "whatChanged": ["Giữ lại danh sách sản phẩm trong giỏ khi thanh toán lỗi"],
      "localTestSteps": ["Vào màn thanh toán thất bại", "Bấm Thử lại và kiểm tra giỏ hàng vẫn còn"],
      "testerReply": "Em đã sửa lỗi mất giỏ hàng khi bấm Thử lại, nhờ anh/chị test lại giúp em ạ.",
      "changedFiles": ["src/cart.ts"]
    },
    {
      "id": "BUG-02",
      "status": "fixed",
      "rootCause": "Sai nhãn nút bấm",
      "summary": "Đổi nhãn nút Lưu thành Lưu thay đổi",
      "selfTestHint": "Mở modal chỉnh sửa và kiểm tra chữ trên nút Lưu",
      "changedFiles": ["src/assets/i18n/vi.json"]
    },
    {
      "id": "BUG-03",
      "status": "blocked",
      "rootCause": "API backend đang trả lỗi 500",
      "summary": "Chưa sửa được do thiếu API",
      "selfTestHint": "Đợi BE xử lý"
    }
  ]
}
```"#;

        apply_bugfix_run_results(
            &tasks_dir,
            &mut task,
            &repo,
            "run-1",
            "SUCCESS",
            reply,
            &["BUG-01".into(), "BUG-02".into(), "BUG-03".into()],
            &[],
            "accept-edits",
        )
        .unwrap();

        let ws_after = load_workspace(&tasks_dir, "feat-fix-brief").unwrap();
        let brief1 = ws_after.bugs[0].fix_brief.as_ref().expect("BUG-01 must have fix_brief");
        assert_eq!(brief1.what_changed, vec!["Giữ lại danh sách sản phẩm trong giỏ khi thanh toán lỗi"]);
        assert_eq!(brief1.local_test_steps.len(), 2);
        assert!(brief1.tester_reply.contains("Em đã sửa"));

        let brief2 = ws_after.bugs[1].fix_brief.as_ref().expect("BUG-02 legacy fallback must synthesize fix_brief");
        assert!(!brief2.what_changed.is_empty());
        assert!(brief2.what_changed.iter().any(|s| s.contains("Đổi nhãn nút Lưu")));
        assert_eq!(brief2.local_test_steps, vec!["Mở modal chỉnh sửa và kiểm tra chữ trên nút Lưu"]);
        assert!(!brief2.tester_reply.trim().is_empty());

        assert_eq!(ws_after.bugs[2].status, "failed");
        assert!(ws_after.bugs[2].fix_brief.is_none(), "blocked/failed outcome must not synthesize fix_brief");
    }

    #[test]
    fn be_issue_status_is_accepted_and_excluded_from_commit_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let run_git = |args: &[&str]| {
            let o = std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap();
            assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        };
        run_git(&["init", "-q", "-b", "master"]);
        run_git(&["config", "user.email", "t@kounter.local"]);
        run_git(&["config", "user.name", "Tester"]);
        std::fs::write(repo.join("a.ts"), "export const a = 1;\n").unwrap();
        std::fs::write(repo.join("shared.ts"), "export const s = 1;\n").unwrap();
        run_git(&["add", "-A"]);
        run_git(&["commit", "-q", "-m", "init"]);

        std::fs::write(repo.join("a.ts"), "export const a = 2;\n").unwrap();
        std::fs::write(repo.join("shared.ts"), "export const s = 2;\n").unwrap();

        let make_bug = |id: &str, status: &str, changed: Vec<&str>| BugItem {
            id: id.into(),
            title: id.into(),
            ht: "ht".into(),
            mm: "mm".into(),
            category: "logic-state".into(),
            status: status.into(),
            extra_context: String::new(),
            linked_screen_id: None,
            attachments: Vec::new(),
            candidates: Vec::new(),
            matched_node_ids: Vec::new(),
            blast_radius_node_ids: Vec::new(),
            matched_i18n_keys: Vec::new(),
            attempts: Vec::new(),
            changed_files: changed.into_iter().map(String::from).collect(),
            root_cause: None,
            self_test_hint: None,
            latest_fail_note: None,
            fail_attachments: Vec::new(),
            commit_hash: None,
            commit_message: None,
            created_at: String::new(),
            updated_at: String::new(),
            network_snippet: String::new(),
            trace: None,
            fix_brief: None,
            type_check: None,
        };

        let ws = BugfixWorkspace {
            scope_dir: "src".into(),
            strategy: "smart-waves".into(),
            next_seq: 3,
            bugs: vec![
                make_bug("BUG-01", "done", vec!["a.ts", "shared.ts"]),
                make_bug("BUG-02", "be_issue", vec!["shared.ts"]),
            ],
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };

        let preview = preview_commit_done_bugs(&repo, &ws, &["BUG-01".into()]).unwrap();
        assert_eq!(preview["overlappingFiles"], json!([]));
        assert_eq!(preview["cleanFiles"], json!(["a.ts", "shared.ts"]));
    }

    #[test]
    fn handbook_context_warm_session_and_tsc_parser_work_together() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join("src/app")).unwrap();

        let hb = crate::bizflow::BusinessHandbook {
            schema_version: crate::bizflow::SCHEMA_VERSION,
            feature_name: "Đơn hàng".into(),
            summary: "Xử lý duyệt đơn.".into(),
            screens: vec![crate::bizflow::HandbookScreen {
                id: "scr-1".into(),
                name: "Chi tiết đơn".into(),
                summary: "Duyệt đơn hàng".into(),
                component_file: Some("src/app/order-detail.component.ts".into()),
                actions: vec![crate::bizflow::HandbookAction {
                    id: "act-1".into(),
                    name: "Duyệt đơn".into(),
                    trigger: "Click Duyệt".into(),
                    rules: vec!["Kiểm tra trạng thái WAIT_APPROVE trước khi gửi.".into()],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            gaps: vec![crate::bizflow::HandbookGap {
                id: "gap-1".into(),
                title: "Thiếu thông báo khi đơn đã hủy".into(),
                screen_id: Some("scr-1".into()),
                action_id: Some("act-1".into()),
                resolved: true,
                resolution_note: "Hiện toast Lỗi trạng thái".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        crate::bizflow::save(&tasks_dir, "feat-up", &hb).unwrap();

        let task = json!({ "id": "feat-up", "title": "Đơn hàng" });
        let mut ws = BugfixWorkspace {
            scope_dir: "src/app".into(),
            strategy: "fast".into(),
            next_seq: 2,
            bugs: vec![BugItem {
                id: "BUG-01".into(),
                title: "Duyệt đơn không báo lỗi".into(),
                ht: "Bấm Duyệt đơn nhưng im lặng".into(),
                mm: "Hiện toast Lỗi trạng thái".into(),
                category: "logic-state".into(),
                status: "open".into(),
                extra_context: String::new(),
                linked_screen_id: None,
                attachments: Vec::new(),
                candidates: vec![BugCandidateFile {
                    rel_path: "src/app/order-detail.component.ts".into(),
                    node_id: None,
                    score: 90,
                    reasons: vec![],
                    matched_lines: vec![],
                    matched_symbols: vec![],
                    pinned: false,
                    excluded: false,
                }],
                matched_node_ids: vec![],
                blast_radius_node_ids: vec![],
                matched_i18n_keys: vec![],
                attempts: vec![],
                changed_files: vec![],
                root_cause: None,
                self_test_hint: None,
                latest_fail_note: None,
                fail_attachments: Vec::new(),
                commit_hash: None,
                commit_message: None,
                created_at: String::new(),
                updated_at: String::new(),
                network_snippet: String::new(),
                trace: None,
                fix_brief: None,
                type_check: None,
            }],
            invariants: vec![],
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        save_workspace(&tasks_dir, "feat-up", &ws).unwrap();

        let graph = FeatureCodeGraph {
            ok: true,
            repo_path: util::path_str(&repo),
            scope_dir: "src/app".into(),
            head_sha: String::new(),
            built_at: String::new(),
            build_ms: 1,
            feature_dirs: vec![],
            nodes: vec![],
            edges: vec![],
            i18n_count: 0,
            file_count: 1,
            vault_dir: String::new(),
            ai_enriched_at: None,
            communities: vec![],
            report: Default::default(),
            i18n_entries: vec![],
            all_scoped_files: vec![],
        };

        let (trace_pkt, _) = build_bug_trace_packet(&tasks_dir, &task, &repo, &ws, &graph, "BUG-01").unwrap();
        assert!(trace_pkt.contains("NGỮ CẢNH NGHIỆP VỤ TỪ SỔ TAY"));
        assert!(trace_pkt.contains("WAIT_APPROVE"));
        assert!(trace_pkt.contains("Hiện toast Lỗi trạng thái"));

        let (fix_pkt, _, _) = build_bugfix_packet(&tasks_dir, &task, &repo, &ws, &graph, &["BUG-01".into()], "fast").unwrap();
        assert!(fix_pkt.contains("NGỮ CẢNH NGHIỆP VỤ TỪ SỔ TAY"));
        assert!(fix_pkt.contains("WAIT_APPROVE"));

        // Warm session tracking & reset
        record_warm_session_turn(&tasks_dir, "feat-up", "sess-warm-1", true).unwrap();
        record_warm_session_turn(&tasks_dir, "feat-up", "sess-warm-1", false).unwrap();
        ws = load_workspace(&tasks_dir, "feat-up").unwrap();
        assert_eq!(ws.warm_conversation_id.as_deref(), Some("sess-warm-1"));
        assert_eq!(ws.warm_session_turns, 2);

        let reset_ws = reset_warm_session(&tasks_dir, "feat-up").unwrap();
        assert!(reset_ws.warm_conversation_id.is_none());
        assert_eq!(reset_ws.warm_session_turns, 0);

        // TSC output parser filters to changed files cleanly
        let tsc_out = "\
src/app/legacy.ts(12,5): error TS2322: Legacy unrelated\n\
src/app/order-detail.component.ts(44,10): error TS2339: Property 'approve' does not exist.\n";
        let (total, relevant) = parse_tsc_errors(tsc_out, &["src/app/order-detail.component.ts".into()]);
        assert_eq!(total, 2);
        assert_eq!(relevant.len(), 1);
        assert!(relevant[0].contains("order-detail.component.ts(44,10)"));

        let (total2, relevant2) = parse_tsc_errors(tsc_out, &["src/app/clean.component.ts".into()]);
        assert_eq!(total2, 2);
        assert!(relevant2.is_empty());
    }

    #[test]
    fn ngc_parser_smart_slice_and_learned_invariants_work() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join("src/app/orders")).unwrap();

        let mut html_lines = String::new();
        for i in 1..=65 {
            html_lines.push_str(&format!("<!-- line {i} -->\n"));
        }
        html_lines.push_str("<button (click)=\"onApprove()\">{{ 'ORDERS.APPROVE_BTN' | translate }}</button>\n");
        html_lines.push_str("<span>Trang thai don</span>\n");
        std::fs::write(repo.join("src/app/orders/order-detail.component.html"), &html_lines).unwrap();
        std::fs::write(
            repo.join("src/app/orders/order-detail.component.ts"),
            "export class OrderDetailComponent {\n  onApprove() {}\n}\n",
        )
        .unwrap();

        // 1. parse_tsc_errors handles Angular ngc template errors and skips NG8107 warnings
        let ngc_out = "\
src/app/orders/order-detail.component.html:66:5 - warning NG8107: The left side of optional chain does not include null\n\
src/app/orders/order-detail.component.html:66:33 - error NG8002: Can't bind to 'ngModel' since it isn't a known property.\n\
src/app/legacy.ts(9,1): error TS2304: Cannot find name 'legacyVar'.\n";
        let (tot_ngc, rel_ngc) = parse_tsc_errors(
            ngc_out,
            &["src/app/orders/order-detail.component.html".into()],
        );
        assert_eq!(tot_ngc, 2);
        assert_eq!(rel_ngc.len(), 1);
        assert!(rel_ngc[0].contains("error NG8002"));

        // 2. read_smart_code_slice discovers .html lines dynamically when matched_lines is empty
        let slice = read_smart_code_slice(
            &repo,
            "src/app/orders/order-detail.component.html",
            &[],
            &["ORDERS.APPROVE_BTN".into()],
            &[],
            2400,
        )
        .expect("should find line via i18n key");
        assert!(slice.contains("ORDERS.APPROVE_BTN"));
        assert!(slice.contains("66 |"));

        // 3. build_bugfix_auto_heal_packet includes TS/NG errors and code slice around failing line
        let tc = BugTypeCheckResult {
            ok: false,
            tool: "ngc -p tsconfig.app.json".into(),
            duration_ms: 1200,
            total_errors: 2,
            relevant_errors: rel_ngc.clone(),
            checked_at: "2026-12-06T00:00:00Z".into(),
            auto_healed: false,
        };
        let heal_pkt = build_bugfix_auto_heal_packet(
            &repo,
            &["BUG-01".into()],
            &tc,
            &["src/app/orders/order-detail.component.html".into()],
        );
        assert!(heal_pkt.contains("KOUNTER AUTO-HEAL"));
        assert!(heal_pkt.contains("NG8002"));
        assert!(heal_pkt.contains("onApprove"));

        // 4. upsert_learned_invariant synthesizes from fail_note + root_cause, updates on re-fix, and caps at 24
        let mut invs: Vec<BugInvariant> = (1..=24)
            .map(|idx| BugInvariant {
                id: format!("inv-{idx}"),
                bug_id: format!("BUG-OLD-{idx}"),
                rule: format!("Rule cu {idx}"),
                files: vec![],
                created_at: "2026-12-01T00:00:00Z".into(),
            })
            .collect();
        let mut bug = BugItem {
            id: "BUG-01".into(),
            title: "Duyet don loi".into(),
            ht: "Bam duyet don 500".into(),
            mm: "Hien loi ro rang".into(),
            category: "logic-state".into(),
            status: "failed".into(),
            extra_context: String::new(),
            linked_screen_id: None,
            attachments: vec![],
            candidates: vec![BugCandidateFile {
                rel_path: "src/app/orders/order-detail.component.html".into(),
                node_id: None,
                score: 80,
                reasons: vec!["Khớp UI".into()],
                matched_lines: vec![],
                matched_symbols: vec![],
                pinned: false,
                excluded: false,
            }],
            matched_node_ids: vec![],
            blast_radius_node_ids: vec![],
            matched_i18n_keys: vec!["ORDERS.APPROVE_BTN".into()],
            attempts: vec![],
            changed_files: vec!["src/app/orders/order-detail.component.ts".into()],
            root_cause: Some("Chua check null payload order".into()),
            self_test_hint: None,
            latest_fail_note: Some("Bam duyet van undefined".into()),
            fail_attachments: vec![],
            commit_hash: None,
            commit_message: None,
            created_at: String::new(),
            updated_at: String::new(),
            network_snippet: String::new(),
            trace: None,
            fix_brief: None,
            type_check: None,
        };
        upsert_learned_invariant(&mut invs, &bug, "", "2026-12-06T12:05:00Z");
        assert_eq!(invs.len(), 24);
        assert!(invs.iter().any(|i| i.bug_id == "BUG-01" && i.rule.contains("Tránh tái diễn")));

        upsert_learned_invariant(&mut invs, &bug, "Luon guard payload truoc khi approve", "2026-12-06T12:06:00Z");
        assert_eq!(invs.iter().filter(|i| i.bug_id == "BUG-01").count(), 1);
        assert!(invs.iter().any(|i| i.bug_id == "BUG-01" && i.rule.contains("guard payload")));

        // 5. Smart code slice injects .html lines into trace & fix packets
        let task = json!({ "id": "feat-rt", "title": "Orders" });
        let ws = BugfixWorkspace {
            scope_dir: "src/app/orders".into(),
            strategy: "fast".into(),
            next_seq: 2,
            bugs: vec![bug.clone()],
            invariants: vec![],
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        save_workspace(&tasks_dir, "feat-rt", &ws).unwrap();
        let graph = FeatureCodeGraph {
            ok: true,
            repo_path: util::path_str(&repo),
            scope_dir: "src/app/orders".into(),
            head_sha: String::new(),
            built_at: String::new(),
            build_ms: 1,
            feature_dirs: vec![],
            nodes: vec![],
            edges: vec![],
            i18n_count: 0,
            file_count: 2,
            vault_dir: String::new(),
            ai_enriched_at: None,
            communities: vec![],
            report: Default::default(),
            i18n_entries: vec![],
            all_scoped_files: vec![],
        };
        let (trace_pkt, _) = build_bug_trace_packet(&tasks_dir, &task, &repo, &ws, &graph, "BUG-01").unwrap();
        assert!(trace_pkt.contains("ORDERS.APPROVE_BTN"));

        let (fix_pkt, _, _) = build_bugfix_packet(&tasks_dir, &task, &repo, &ws, &graph, &["BUG-01".into()], "fast").unwrap();
        assert!(fix_pkt.contains("ORDERS.APPROVE_BTN"));
        bug.status = "ready_to_test".into();
        let _ = bug.status;
    }

    #[test]
    fn parse_bug_input_handles_multiline_quoted_single_row_and_six_column_tsv() {
        let single = "1\t\"Dòng 1: Bấm Lưu bị đứng\nDòng 2: Hiện lỗi 500\"\t\"Màn hình hiển thị toast thành công\"";
        let d1 = parse_bug_input(single);
        assert_eq!(d1.len(), 1);
        assert!(d1[0].ht.contains("Dòng 2"));
        assert_eq!(d1[0].mm, "Màn hình hiển thị toast thành công");

        let table = "1\tBUG-11\tOrders\tCao\tKhi chọn nhiều hơn 50 bản ghi thì bảng bị lệch cột\tCác cột phải căn thẳng hàng";
        let d2 = parse_bug_input(table);
        assert_eq!(d2.len(), 1);
        assert!(d2[0].ht.contains("bị lệch cột"));
        assert!(d2[0].mm.contains("căn thẳng hàng"));
    }

    #[test]
    fn apply_bugfix_run_results_respects_plan_be_issue_omissions_and_no_post_dirty_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::process::Command::new("git").args(["init", "-b", "master"]).current_dir(&repo).output().unwrap();
        std::fs::write(repo.join("unrelated.ts"), "export const a = 1;\n").unwrap();

        let tdir = tasks_dir.join("feat-edge");
        std::fs::create_dir_all(&tdir).unwrap();
        let mut task = json!({ "id": "feat-edge", "title": "Edge", "repoPath": util::path_str(&repo) });
        let pre_dirty = list_git_dirty_files(&repo);

        let ws = BugfixWorkspace {
            scope_dir: String::new(),
            strategy: "fast".into(),
            next_seq: 4,
            bugs: vec![
                BugItem {
                    id: "BUG-01".into(),
                    title: "B1".into(),
                    ht: "HT1".into(),
                    status: "fixing".into(),
                    ..Default::default()
                },
                BugItem {
                    id: "BUG-02".into(),
                    title: "B2".into(),
                    ht: "HT2".into(),
                    status: "fixing".into(),
                    ..Default::default()
                },
            ],
            invariants: vec![],
            last_run_id: Some("r1".into()),
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        save_workspace(&tasks_dir, "feat-edge", &ws).unwrap();

        apply_bugfix_run_results(
            &tasks_dir,
            &mut task,
            &repo,
            "r1",
            "SUCCESS",
            "Plan only summary",
            &["BUG-01".into()],
            &pre_dirty,
            "plan",
        )
        .unwrap();
        let ws_plan = load_workspace(&tasks_dir, "feat-edge").unwrap();
        assert_eq!(ws_plan.bugs[0].status, "open");
        assert!(ws_plan.bugs[0].changed_files.is_empty());

        let reply = "```json\n{\"bugs\":[{\"id\":\"BUG-01\",\"status\":\"be_issue\",\"summary\":\"Lỗi BE 500\"}]}\n```";
        apply_bugfix_run_results(
            &tasks_dir,
            &mut task,
            &repo,
            "r2",
            "SUCCESS",
            reply,
            &["BUG-01".into(), "BUG-02".into()],
            &pre_dirty,
            "accept-edits",
        )
        .unwrap();
        let ws_after = load_workspace(&tasks_dir, "feat-edge").unwrap();
        assert_eq!(ws_after.bugs[0].status, "be_issue");
        assert!(ws_after.bugs[0].changed_files.is_empty());
        assert_eq!(ws_after.bugs[1].status, "open");
    }
}
