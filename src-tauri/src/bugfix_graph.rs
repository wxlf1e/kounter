//! Feature Knowledge Graph & Obsidian-style Code Vault builder for Kounter Fix Bug.
//!
//! Deterministically builds a deep structural graph of a target feature in <150ms:
//! Routes -> Components (.ts/.html/.scss/.spec.ts) -> Signal/State Stores -> Services/APIs/Mappers -> Reverse i18n (`vi.json`) -> Bugs/Invariants.
//! Emits Obsidian-compatible Markdown notes (`[[wikilinks]]` + backlinks) into `<taskDir>/bugfix/vault/`
//! and performs 2-hop graph localization + cross-bug conflict detection.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::util;

static RE_SELECTOR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"selector\s*:\s*['"]([a-zA-Z0-9_-]+)['"]"#).unwrap());
static RE_CLASS_DECL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:export\s+)?class\s+([A-Z][A-Za-z0-9_]+)").unwrap());
static RE_INJECT_CALL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"inject\s*\(\s*([A-Z][A-Za-z0-9_]+)").unwrap());
static RE_INJECT_FIELD: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:private|public|protected)?\s*(?:readonly\s+)?([a-zA-Z0-9_$]+)\s*=\s*inject\s*\(\s*([A-Z][A-Za-z0-9_]+)").unwrap()
});
static RE_CTOR_INJECT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:private|public|protected)\s+(?:readonly\s+)?([a-zA-Z0-9_$]+)\s*:\s*([A-Z][A-Za-z0-9_]+(?:Store|Service|Facade|Guard|Api|Client|Router))").unwrap()
});
static RE_THIS_DEP_CALL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\bthis\.([a-zA-Z0-9_$]+)\.([a-zA-Z0-9_$]+)\s*(?:\.\s*(set|update|next|emit)\s*)?\(").unwrap()
});
static RE_TEMPLATE_EVENT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\(([a-zA-Z0-9_.-]+)\)\s*=\s*["']\s*([a-zA-Z0-9_$]+)\s*\("#).unwrap()
});
static RE_IMPORT_SPEC: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"import\s+(?:type\s+)?(?:\{[^}]+\}|[A-Za-z0-9_*$]+)\s+from\s+['"]([^'"]+)['"]"#).unwrap());
static RE_SIGNAL_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\s*(?:readonly\s+|private\s+|protected\s+|public\s+)?([a-zA-Z0-9_$]+)\s*=\s*(signal|computed|linkedSignal|input|output|viewChild|model)\s*[<(]").unwrap());
static RE_METHOD_DECL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\s*(?:(?:public|private|protected|async|override)\s+)*([a-z][A-Za-z0-9_]{2,})\s*\([^)]*\)\s*(?::[^{=]+)?\{").unwrap());
static RE_HTTP_CALL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\.\s*(get|post|put|patch|delete)\s*(?:<[^>]+>)?\s*\(\s*[`'"]([^`'"]{3,140})[`'"]"#).unwrap());
static RE_I18N_KEY_REF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"['"]([A-Za-z][A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+){1,6})['"]"#).unwrap());
static RE_CUSTOM_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"<([a-z][a-z0-9]*-[a-z0-9-]+)\b").unwrap());
static RE_IMPORT_NAMES: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"import\s*\{([^}]+)\}\s*from\s*['"]([^'"]+)['"]"#).unwrap());
static RE_ROUTE_PATH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"path\s*:\s*['"]([^'"]*)['"]"#).unwrap());
static RE_ROUTE_COMP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?:component\s*:\s*([A-Z][A-Za-z0-9_]+)|import\s*\(\s*['"]([^'"]+)['"]\s*\))"#).unwrap());
static RE_I18N_JSON_KV: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"^\s*"([^"]+)"\s*:\s*"((?:\\.|[^"\\])*)"\s*,?\s*$"#).unwrap());
static RE_I18N_JSON_OBJ_START: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"^\s*"([^"]+)"\s*:\s*\{\s*$"#).unwrap());
static RE_WORD_TOKEN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[a-z0-9_./-]{2,}").unwrap());
static RE_CODE_IDENT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b([A-Za-z][A-Za-z0-9_]{2,}(?:\.[A-Za-z0-9_]+)*)\b").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphSymbol {
    pub name: String,
    pub kind: String,
    pub line: usize,
    pub file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub rel_path: String,
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    pub class_names: Vec<String>,
    pub symbols: Vec<GraphSymbol>,
    pub i18n_keys: Vec<String>,
    pub git_touched: bool,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_note: Option<String>,
    pub vault_note_rel: String,
    #[serde(default)]
    pub community_id: usize,
    #[serde(default)]
    pub community_label: String,
    #[serde(default)]
    pub degree: usize,
    #[serde(default)]
    pub god_score: f64,
    #[serde(default)]
    pub is_god_node: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub label: String,
    #[serde(default = "default_extracted")]
    pub confidence: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default)]
    pub is_bridge: bool,
}

fn default_extracted() -> String {
    "EXTRACTED".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphCommunity {
    pub id: usize,
    pub label: String,
    pub node_ids: Vec<String>,
    pub size: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub god_node_id: Option<String>,
    pub color_idx: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GraphReport {
    pub communities: Vec<GraphCommunity>,
    pub god_nodes: Vec<String>,
    pub bridges: Vec<String>,
    pub extracted_edge_count: usize,
    pub inferred_edge_count: usize,
    pub cache_hits: usize,
    pub cache_misses: usize,
}

#[derive(Debug, Clone)]
struct DepCallSite {
    target_class: String,
    method: String,
    is_mutation: bool,
    line: usize,
}

#[derive(Debug, Clone)]
struct ExtractedTsMeta {
    selector: Option<String>,
    class_names: Vec<String>,
    symbols: Vec<GraphSymbol>,
    injected: Vec<String>,
    imported_idents: Vec<String>,
    i18n_keys: Vec<String>,
    call_sites: Vec<DepCallSite>,
}

static EXTRACT_CACHE: OnceLock<Mutex<HashMap<String, (String, ExtractedTsMeta)>>> = OnceLock::new();

fn sha256_short(raw: &str) -> String {
    let mut h = Sha256::new();
    h.update(raw.as_bytes());
    let hex_s = hex::encode(h.finalize());
    hex_s[..16].to_string()
}

#[derive(Debug, Clone)]
pub struct I18nIndexEntry {
    pub key: String,
    pub value: String,
    pub norm_value: String,
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureCodeGraph {
    pub ok: bool,
    pub repo_path: String,
    pub scope_dir: String,
    pub head_sha: String,
    pub built_at: String,
    pub build_ms: u64,
    pub feature_dirs: Vec<String>,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub i18n_count: usize,
    pub file_count: usize,
    pub vault_dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_enriched_at: Option<String>,
    #[serde(default)]
    pub communities: Vec<GraphCommunity>,
    #[serde(default)]
    pub report: GraphReport,
    #[serde(skip)]
    pub i18n_entries: Vec<I18nIndexEntry>,
    #[serde(skip)]
    pub all_scoped_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugCandidateFile {
    pub rel_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub score: i32,
    pub reasons: Vec<String>,
    pub matched_lines: Vec<usize>,
    pub matched_symbols: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub excluded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugLocalization {
    pub candidates: Vec<BugCandidateFile>,
    pub matched_node_ids: Vec<String>,
    pub blast_radius_node_ids: Vec<String>,
    pub matched_i18n_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugConflictGroup {
    pub bug_ids: Vec<String>,
    pub shared_files: Vec<String>,
    pub shared_stores: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugWavePlan {
    pub wave_index: usize,
    pub bug_ids: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchConflictReport {
    pub conflicts: Vec<BugConflictGroup>,
    pub waves: Vec<BugWavePlan>,
}

/// Normalizes Vietnamese text (diacritics stripped, lowercase, single spaces) for fuzzy matching.
pub fn normalize_vi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ'
            | 'Á' | 'À' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ắ' | 'Ằ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â' | 'Ấ' | 'Ầ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ'
            | 'É' | 'È' | 'Ẻ' | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ế' | 'Ề' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' | 'Í' | 'Ì' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ'
            | 'Ó' | 'Ò' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ố' | 'Ồ' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ' | 'Ớ' | 'Ờ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự'
            | 'Ú' | 'Ù' | 'Ủ' | 'Ũ' | 'Ụ' | 'Ư' | 'Ứ' | 'Ừ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ý' | 'Ỳ' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
            'đ' | 'Đ' => 'd',
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
            '_' | '-' | '/' | '.' => ch,
            _ => ' ',
        };
        if mapped == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    out.trim().to_string()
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

fn collect_git_touched_files(repo_root: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    // Working tree + staged + last 15 commits on branch
    for args in [
        vec!["diff", "--name-only", "HEAD"],
        vec!["diff", "--cached", "--name-only"],
        vec!["ls-files", "--others", "--exclude-standard"],
        vec!["log", "-n", "12", "--name-only", "--pretty=format:"],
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

pub fn discover_feature_dirs(repo_root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let stack = crate::stack_profile::detect_stack_profile(repo_root);
    let mut seen_roots: HashSet<&str> = HashSet::new();
    let extra_roots = [
        "src/app/features",
        "src/features",
        "src/modules",
        "src/app/pages",
        "src/pages",
        "src/views",
        "src/lib/views",
        "lib/features",
        "lib/modules",
    ];
    for root in stack.feature_roots.iter().copied().chain(extra_roots) {
        if !seen_roots.insert(root) {
            continue;
        }
        let abs = repo_root.join(root);
        if !abs.is_dir() {
            continue;
        }
        collect_dirs_depth(repo_root, &abs, 0, 2, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

fn collect_dirs_depth(repo_root: &Path, dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.starts_with('.')
            || matches!(
                name,
                "components" | "services" | "models" | "utils" | "constants" | "enums" | "pipes" | "modals" | "guards" | "styles"
            )
        {
            continue;
        }
        let rel = p
            .strip_prefix(repo_root)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if !rel.is_empty() {
            out.push(rel);
        }
        if depth + 1 < max_depth {
            collect_dirs_depth(repo_root, &p, depth + 1, max_depth, out);
        }
    }
}

/// Auto-detects the best default feature directory for a task when `scope_dir` is omitted.
pub fn resolve_default_scope_dir(repo_root: &Path, preferred: &str, git_touched: &HashSet<String>) -> String {
    let p = preferred.trim().trim_matches('/').replace('\\', "/");
    if !p.is_empty() && repo_root.join(&p).is_dir() {
        return p;
    }
    // Infer hottest feature directory from git-touched files across stack feature roots
    let stack = crate::stack_profile::detect_stack_profile(repo_root);
    let mut counts: HashMap<String, usize> = HashMap::new();
    for rel in git_touched {
        let parts: Vec<&str> = rel.split('/').collect();
        if parts.len() >= 4 && parts[0] == "src" && parts[1] == "app" && parts[2] == "features" {
            let key = if parts[3] == "oa-management" && parts.len() >= 5 {
                format!("src/app/features/oa-management/{}", parts[4])
            } else {
                format!("src/app/features/{}", parts[3])
            };
            if repo_root.join(&key).is_dir() {
                *counts.entry(key).or_insert(0) += 1;
            }
            continue;
        }
        for root in stack.feature_roots {
            let prefix = format!("{root}/");
            if let Some(rest) = rel.strip_prefix(&prefix) {
                if let Some(seg) = rest.split('/').next().filter(|s| !s.is_empty() && !s.contains('.')) {
                    let key = format!("{root}/{seg}");
                    if repo_root.join(&key).is_dir() {
                        *counts.entry(key).or_insert(0) += 1;
                        break;
                    }
                }
            }
        }
    }
    if let Some((best, _)) = counts.into_iter().max_by_key(|(_, c)| *c) {
        return best;
    }
    for fallback in stack
        .feature_roots
        .iter()
        .copied()
        .chain(["src/app/features", "src/features", "lib/features", "src"])
    {
        if repo_root.join(fallback).is_dir() {
            return fallback.to_string();
        }
    }
    String::new()
}

/// Parses JSON i18n files line-by-line to capture exact `dot.key.path` and 1-based line numbers.
pub fn parse_i18n_file_with_lines(repo_root: &Path, rel_path: &str) -> Vec<I18nIndexEntry> {
    let abs = repo_root.join(rel_path);
    let Ok(raw) = std::fs::read_to_string(&abs) else {
        return Vec::new();
    };
    let mut stack: Vec<String> = Vec::new();
    let mut entries: Vec<I18nIndexEntry> = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(cap) = RE_I18N_JSON_OBJ_START.captures(trimmed) {
            if let Some(k) = cap.get(1) {
                stack.push(k.as_str().to_string());
            }
            continue;
        }
        if let Some(cap) = RE_I18N_JSON_KV.captures(trimmed) {
            let k = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let v_raw = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            if !k.is_empty() && !v_raw.is_empty() {
                let v = v_raw.replace("\\\"", "\"").replace("\\n", " ");
                let full_key = if stack.is_empty() {
                    k.to_string()
                } else {
                    format!("{}.{}", stack.join("."), k)
                };
                let norm = normalize_vi(&v);
                if norm.len() >= 2 {
                    entries.push(I18nIndexEntry {
                        key: full_key,
                        value: v,
                        norm_value: norm,
                        file: rel_path.to_string(),
                        line: line_no,
                    });
                }
            }
            continue;
        }
        if trimmed.starts_with('}') && !stack.is_empty() {
            stack.pop();
        }
    }
    entries
}

fn collect_source_files(repo_root: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= limit {
            break;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.starts_with('.') || matches!(name, "node_modules" | "dist" | "target" | ".angular" | "figma-agy-studio-rs") {
            continue;
        }
        if p.is_dir() {
            collect_source_files(repo_root, &p, out, limit);
        } else if p.is_file() {
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if matches!(ext.as_str(), "ts" | "tsx" | "html" | "scss" | "css" | "svelte" | "vue") {
                if let Ok(rel) = p.strip_prefix(repo_root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
}

fn stem_group_key(rel_path: &str) -> String {
    let lower = rel_path.to_ascii_lowercase();
    for suf in [
        ".component.spec.ts",
        ".component.ts",
        ".component.html",
        ".component.scss",
        ".component.css",
        ".spec.ts",
        ".html",
        ".scss",
        ".css",
        ".ts",
    ] {
        if lower.ends_with(suf) {
            return rel_path[..rel_path.len() - suf.len()].to_string();
        }
    }
    rel_path.to_string()
}

fn safe_vault_slug(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn load_semantic_notes(vault_dir: &Path) -> (HashMap<String, String>, Option<String>) {
    let p = vault_dir.join("semantic-notes.json");
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return (HashMap::new(), None);
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return (HashMap::new(), None);
    };
    let enriched_at = v.get("updatedAt").and_then(Value::as_str).map(String::from);
    let mut map = HashMap::new();
    if let Some(obj) = v.get("notes").and_then(Value::as_object) {
        for (k, val) in obj {
            if let Some(s) = val.as_str() {
                if !s.trim().is_empty() {
                    map.insert(k.clone(), s.trim().to_string());
                }
            }
        }
    }
    (map, enriched_at)
}

pub fn save_semantic_notes(vault_dir: &Path, notes: &HashMap<String, String>) -> Result<String> {
    std::fs::create_dir_all(vault_dir)?;
    let now = util::now_iso();
    let payload = json!({
        "updatedAt": now,
        "notes": notes,
    });
    std::fs::write(vault_dir.join("semantic-notes.json"), serde_json::to_string_pretty(&payload)?)?;
    Ok(now)
}

fn classify_node_kind(primary_ts: &str, has_html: bool, ts_content: &str) -> &'static str {
    let low = primary_ts.to_ascii_lowercase();
    if low.ends_with(".routes.ts") || low.ends_with("routes.ts") {
        return "route";
    }
    if has_html || ts_content.contains("@Component") || low.ends_with(".svelte") || low.ends_with(".vue") || low.ends_with(".tsx") {
        return "component";
    }
    if low.contains(".store.")
        || (ts_content.contains("@Injectable") && (ts_content.contains("signal(") || ts_content.contains("BehaviorSubject")))
    {
        return "store";
    }
    if low.contains(".service.") || low.contains(".guard.") || low.contains(".mapper.") || low.contains(".utils.") || low.contains(".pipe.") || low.contains(".interceptor.") {
        return "service";
    }
    if low.contains(".model.") || low.contains(".constants.") || low.contains(".enum.") || low.contains(".types.") {
        return "model";
    }
    "service"
}

fn extract_ts_metadata_cached(
    cache_key: &str,
    rel_path: &str,
    content: &str,
) -> (ExtractedTsMeta, bool) {
    let hash = sha256_short(content);
    let cache = EXTRACT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((prev_hash, meta)) = guard.get(cache_key) {
            if prev_hash == &hash {
                return (meta.clone(), true);
            }
        }
    }
    let meta = extract_ts_metadata_fresh(rel_path, content);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 4000 {
            guard.clear();
        }
        guard.insert(cache_key.to_string(), (hash, meta.clone()));
    }
    (meta, false)
}

fn extract_ts_metadata_fresh(rel_path: &str, content: &str) -> ExtractedTsMeta {
    let mut selector: Option<String> = None;
    let mut class_names: Vec<String> = Vec::new();
    let mut symbols: Vec<GraphSymbol> = Vec::new();
    let mut injected: Vec<String> = Vec::new();
    let mut field_to_class: HashMap<String, String> = HashMap::new();
    let mut imported_idents: Vec<String> = Vec::new();
    let mut i18n_keys: Vec<String> = Vec::new();
    let mut call_sites: Vec<DepCallSite> = Vec::new();
    let mut seen_sym: HashSet<String> = HashSet::new();

    if let Some(cap) = RE_SELECTOR.captures(content) {
        if let Some(m) = cap.get(1) {
            selector = Some(m.as_str().to_string());
        }
    }
    for cap in RE_CLASS_DECL.captures_iter(content) {
        if let Some(m) = cap.get(1) {
            let cn = m.as_str().to_string();
            if !class_names.contains(&cn) {
                class_names.push(cn);
            }
        }
    }
    for cap in RE_INJECT_FIELD.captures_iter(content) {
        if let (Some(f), Some(cls)) = (cap.get(1), cap.get(2)) {
            field_to_class.insert(f.as_str().to_string(), cls.as_str().to_string());
            let dep = cls.as_str().to_string();
            if !injected.contains(&dep) {
                injected.push(dep);
            }
        }
    }
    for cap in RE_INJECT_CALL.captures_iter(content) {
        if let Some(m) = cap.get(1) {
            let dep = m.as_str().to_string();
            if !injected.contains(&dep) {
                injected.push(dep);
            }
        }
    }
    for cap in RE_CTOR_INJECT.captures_iter(content) {
        if let (Some(f), Some(cls)) = (cap.get(1), cap.get(2)) {
            field_to_class.insert(f.as_str().to_string(), cls.as_str().to_string());
            let dep = cls.as_str().to_string();
            if !injected.contains(&dep) {
                injected.push(dep);
            }
        }
    }
    for cap in RE_IMPORT_NAMES.captures_iter(content) {
        if let Some(names) = cap.get(1) {
            for part in names.as_str().split(',') {
                let id = part.split(" as ").next().unwrap_or("").trim();
                if id.len() >= 3 && !imported_idents.iter().any(|x| x == id) {
                    imported_idents.push(id.to_string());
                }
            }
        }
    }
    for cap in RE_I18N_KEY_REF.captures_iter(content) {
        if let Some(m) = cap.get(1) {
            let k = m.as_str().to_string();
            if !i18n_keys.contains(&k) {
                i18n_keys.push(k);
            }
        }
    }

    let mut seen_call: HashSet<String> = HashSet::new();
    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        // Extract exact call-sites `this.<dep>.<method>(` and signal/subject mutations
        if !field_to_class.is_empty() && line.contains("this.") {
            for cap in RE_THIS_DEP_CALL.captures_iter(line) {
                let field = cap.get(1).map(|m| m.as_str()).unwrap_or("");
                let member = cap.get(2).map(|m| m.as_str()).unwrap_or("");
                let mut_op = cap.get(3).map(|m| m.as_str());
                if let Some(target_cls) = field_to_class.get(field) {
                    let is_mut = mut_op.is_some()
                        || member.starts_with("set")
                        || member.starts_with("update")
                        || member.starts_with("reset")
                        || member.starts_with("clear")
                        || member.starts_with("delete")
                        || member.starts_with("save")
                        || member.starts_with("patch");
                    let sym_name = match mut_op {
                        Some(op) => format!("{member}.{op}()"),
                        None => format!("{member}()"),
                    };
                    let ck = format!("{target_cls}:{sym_name}");
                    if seen_call.insert(ck) && call_sites.len() < 40 {
                        call_sites.push(DepCallSite {
                            target_class: target_cls.clone(),
                            method: sym_name,
                            is_mutation: is_mut,
                            line: line_no,
                        });
                    }
                }
            }
        }

        if symbols.len() >= 56 {
            continue;
        }
        if let Some(cap) = RE_SIGNAL_PROP.captures(line) {
            let name = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let kind = cap.get(2).map(|m| m.as_str()).unwrap_or("signal");
            if !name.is_empty() && seen_sym.insert(format!("{kind}:{name}")) {
                symbols.push(GraphSymbol {
                    name: name.to_string(),
                    kind: kind.to_string(),
                    line: line_no,
                    file: rel_path.to_string(),
                });
            }
            continue;
        }
        if let Some(cap) = RE_METHOD_DECL.captures(line) {
            let name = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if !matches!(name, "if" | "for" | "while" | "switch" | "catch" | "constructor" | "return")
                && seen_sym.insert(format!("method:{name}"))
            {
                symbols.push(GraphSymbol {
                    name: name.to_string(),
                    kind: "method".to_string(),
                    line: line_no,
                    file: rel_path.to_string(),
                });
            }
        }
        if let Some(cap) = RE_HTTP_CALL.captures(line) {
            let verb = cap.get(1).map(|m| m.as_str().to_ascii_uppercase()).unwrap_or_default();
            let url = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            let label = format!("{verb} {url}");
            if seen_sym.insert(format!("endpoint:{label}")) {
                symbols.push(GraphSymbol {
                    name: label,
                    kind: "endpoint".to_string(),
                    line: line_no,
                    file: rel_path.to_string(),
                });
            }
        }
    }

    ExtractedTsMeta {
        selector,
        class_names,
        symbols,
        injected,
        imported_idents,
        i18n_keys,
        call_sites,
    }
}

/// Resolves 1-hop external shared/core TS imports (e.g. `../../shared/foo` or `@shared/foo`) to repo-relative files.
fn resolve_external_import(repo_root: &Path, from_rel: &str, spec: &str) -> Option<String> {
    let base_candidate = if spec.starts_with('.') {
        let parent = Path::new(from_rel).parent().unwrap_or_else(|| Path::new(""));
        parent.join(spec)
    } else if let Some(rest) = spec.strip_prefix("@shared/").or_else(|| spec.strip_prefix("@app/shared/")) {
        PathBuf::from("src/app/shared").join(rest)
    } else if let Some(rest) = spec.strip_prefix("@core/").or_else(|| spec.strip_prefix("@app/core/")) {
        PathBuf::from("src/app/core").join(rest)
    } else if spec.starts_with("src/app/shared/") || spec.starts_with("src/app/core/") {
        PathBuf::from(spec)
    } else {
        return None;
    };

    // Normalize relative segments without touching disk first
    let mut parts: Vec<String> = Vec::new();
    for comp in base_candidate.components() {
        match comp {
            std::path::Component::Normal(s) => parts.push(s.to_string_lossy().to_string()),
            std::path::Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    let norm = parts.join("/");
    if !(norm.contains("/shared/") || norm.contains("/core/") || norm.starts_with("src/shared/") || norm.starts_with("src/core/")) {
        return None;
    }
    for cand in [format!("{norm}.ts"), format!("{norm}/index.ts"), norm.clone()] {
        if cand.ends_with(".ts") && !cand.ends_with(".spec.ts") && repo_root.join(&cand).is_file() {
            return Some(cand);
        }
    }
    None
}

/// Graphify-style Louvain/Label-Propagation Community Detection + God Nodes + Cross-Cluster Bridges.
fn analyze_graph_topology(nodes: &mut [GraphNode], edges: &mut [GraphEdge], cache_hits: usize, cache_misses: usize) -> GraphReport {
    let idx_by_id: HashMap<String, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
    let n_len = nodes.len();
    let mut in_deg = vec![0usize; n_len];
    let mut out_deg = vec![0usize; n_len];
    let mut weighted_adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n_len];

    let mut extracted_cnt = 0usize;
    let mut inferred_cnt = 0usize;

    for e in edges.iter() {
        if e.confidence == "EXTRACTED" {
            extracted_cnt += 1;
        } else {
            inferred_cnt += 1;
        }
        let Some(&u) = idx_by_id.get(&e.from) else { continue };
        let Some(&v) = idx_by_id.get(&e.to) else { continue };
        out_deg[u] += 1;
        in_deg[v] += 1;
        // Skip bug nodes during architectural community clustering
        if nodes[u].kind == "bug" || nodes[v].kind == "bug" {
            continue;
        }
        let w = if e.confidence == "EXTRACTED" { 3 } else { 1 };
        weighted_adj[u].push((v, w));
        weighted_adj[v].push((u, w));
    }

    // 1. Deterministic weighted label propagation (8 iterations)
    let mut labels: Vec<usize> = (0..n_len).collect();
    for _ in 0..8 {
        let mut changed = false;
        for u in 0..n_len {
            if nodes[u].kind == "bug" || weighted_adj[u].is_empty() {
                continue;
            }
            let mut votes: HashMap<usize, usize> = HashMap::new();
            for &(v, w) in &weighted_adj[u] {
                *votes.entry(labels[v]).or_insert(0) += w;
            }
            if let Some((&best_lbl, _)) = votes
                .iter()
                .max_by(|(la, wa), (lb, wb)| wa.cmp(wb).then_with(|| lb.cmp(la)))
            {
                if best_lbl != labels[u] {
                    labels[u] = best_lbl;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Group non-bug nodes by converged label and re-index densely 0..K
    let mut raw_groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.kind == "bug" {
            continue;
        }
        raw_groups.entry(labels[i]).or_default().push(i);
    }
    let mut sorted_groups: Vec<Vec<usize>> = raw_groups.into_values().collect();
    sorted_groups.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a[0].cmp(&b[0])));

    let mut communities: Vec<GraphCommunity> = Vec::new();
    for (cid, members) in sorted_groups.into_iter().enumerate() {
        // Pick highest-degree non-i18n node as community anchor & label
        let hub_idx = members
            .iter()
            .copied()
            .max_by_key(|&i| (in_deg[i] + out_deg[i], if nodes[i].kind == "store" || nodes[i].kind == "component" { 1 } else { 0 }))
            .unwrap_or(members[0]);
        let anchor_label = nodes[hub_idx]
            .label
            .trim_end_matches("Component")
            .trim_end_matches("Service")
            .trim_end_matches("Store")
            .trim()
            .to_string();
        let comm_label = if anchor_label.is_empty() {
            format!("Cụm #{}", cid + 1)
        } else {
            anchor_label
        };
        let node_ids: Vec<String> = members.iter().map(|&i| nodes[i].id.clone()).collect();
        for &i in &members {
            nodes[i].community_id = cid;
            nodes[i].community_label = comm_label.clone();
        }
        communities.push(GraphCommunity {
            id: cid,
            label: comm_label,
            size: members.len(),
            god_node_id: Some(nodes[hub_idx].id.clone()),
            node_ids,
            color_idx: cid % 5,
        });
    }

    // 2. Detect Cross-Cluster Bridges ("Surprising Connections")
    let mut bridge_count_by_node = vec![0usize; n_len];
    let mut bridge_edge_ids: Vec<String> = Vec::new();
    for e in edges.iter_mut() {
        e.is_bridge = false;
        let (Some(&u), Some(&v)) = (idx_by_id.get(&e.from), idx_by_id.get(&e.to)) else {
            continue;
        };
        if nodes[u].kind == "bug" || nodes[v].kind == "bug" || nodes[u].kind == "i18n" || nodes[v].kind == "i18n" {
            continue;
        }
        if nodes[u].community_id != nodes[v].community_id {
            e.is_bridge = true;
            bridge_count_by_node[u] += 1;
            bridge_count_by_node[v] += 1;
            bridge_edge_ids.push(e.id.clone());
        }
    }

    // 3. Rank God Nodes (weighted degree + cross-cluster bridge centrality)
    let mut god_candidates: Vec<(usize, f64)> = Vec::new();
    for i in 0..n_len {
        let deg = in_deg[i] + out_deg[i];
        nodes[i].degree = deg;
        if matches!(nodes[i].kind.as_str(), "bug" | "i18n") {
            nodes[i].god_score = 0.0;
            nodes[i].is_god_node = false;
            continue;
        }
        let score = (in_deg[i] as f64) * 1.6 + (out_deg[i] as f64) + (bridge_count_by_node[i] as f64) * 1.5;
        nodes[i].god_score = (score * 10.0).round() / 10.0;
        if deg >= 3 {
            god_candidates.push((i, score));
        }
    }
    god_candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut god_nodes: Vec<String> = Vec::new();
    for (idx, _) in god_candidates.into_iter().take(5) {
        nodes[idx].is_god_node = true;
        god_nodes.push(nodes[idx].id.clone());
    }

    GraphReport {
        communities,
        god_nodes,
        bridges: bridge_edge_ids,
        extracted_edge_count: extracted_cnt,
        inferred_edge_count: inferred_cnt,
        cache_hits,
        cache_misses,
    }
}

/// Builds the full Feature Knowledge Graph and writes Obsidian-style Wiki Vault notes.
pub fn build_feature_code_graph(
    repo_root: &Path,
    vault_dir: &Path,
    requested_scope: &str,
    bugs: &[Value],
    invariants: &[Value],
) -> Result<FeatureCodeGraph> {
    let started = Instant::now();
    let head_sha = run_git_quick(repo_root, &["rev-parse", "--short", "HEAD"]);
    let git_touched = collect_git_touched_files(repo_root);
    let feature_dirs = discover_feature_dirs(repo_root);
    let scope_dir = resolve_default_scope_dir(repo_root, requested_scope, &git_touched);

    let (ai_notes, ai_enriched_at) = load_semantic_notes(vault_dir);

    // 1. Parse i18n files with exact line numbers
    let mut i18n_entries: Vec<I18nIndexEntry> = Vec::new();
    for cand in [
        "src/assets/i18n/vi.json",
        "src/assets/i18n/en.json",
        "public/locales/vi/common.json",
        "src/i18n/vi.json",
    ] {
        if repo_root.join(cand).is_file() {
            i18n_entries.extend(parse_i18n_file_with_lines(repo_root, cand));
        }
    }
    let known_i18n_keys: HashSet<String> = i18n_entries.iter().map(|e| e.key.clone()).collect();

    // 2. Collect scoped source files + git-touched shared files
    let mut scoped_files: Vec<String> = Vec::new();
    let scan_root = if scope_dir.is_empty() {
        repo_root.to_path_buf()
    } else {
        repo_root.join(&scope_dir)
    };
    if scan_root.is_dir() {
        collect_source_files(repo_root, &scan_root, &mut scoped_files, 420);
    }
    // Also include key git-touched files outside scope_dir (guards, main-layout, routes)
    for gt in &git_touched {
        if scoped_files.len() >= 480 {
            break;
        }
        let low = gt.to_ascii_lowercase();
        if (low.ends_with(".ts") || low.ends_with(".html") || low.ends_with(".scss"))
            && !low.starts_with("figma-agy-studio")
            && repo_root.join(gt).is_file()
            && !scoped_files.contains(gt)
        {
            scoped_files.push(gt.clone());
        }
    }
    // 2b. Discover 1-hop shared/core imports so bugs originating in shared modals/guards/stores are visible
    let mut external_shared: Vec<String> = Vec::new();
    for rel in &scoped_files {
        if external_shared.len() >= 40 {
            break;
        }
        if !(rel.ends_with(".ts") || rel.ends_with(".tsx") || rel.ends_with(".svelte")) || rel.ends_with(".spec.ts") {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(repo_root.join(rel)) {
            for cap in RE_IMPORT_SPEC.captures_iter(&raw) {
                if let Some(spec) = cap.get(1) {
                    if let Some(ext_rel) = resolve_external_import(repo_root, rel, spec.as_str()) {
                        if !scoped_files.contains(&ext_rel) && !external_shared.contains(&ext_rel) {
                            external_shared.push(ext_rel);
                            if external_shared.len() >= 40 {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    scoped_files.extend(external_shared);
    let file_count = scoped_files.len();

    // 3. Group sibling component files (.ts/.html/.scss/.spec.ts) into logical nodes
    let mut groups: HashMap<String, Vec<String>> = HashMap::new();
    let mut group_order: Vec<String> = Vec::new();
    for rel in &scoped_files {
        let key = stem_group_key(rel);
        if !groups.contains_key(&key) {
            group_order.push(key.clone());
        }
        groups.entry(key).or_default().push(rel.clone());
    }

    let mut nodes: Vec<GraphNode> = Vec::new();
    let mut node_injected: HashMap<String, Vec<String>> = HashMap::new();
    let mut node_imports: HashMap<String, Vec<String>> = HashMap::new();
    let mut node_html_tags: HashMap<String, Vec<String>> = HashMap::new();
    let mut node_call_sites: HashMap<String, Vec<DepCallSite>> = HashMap::new();
    let mut class_to_node: HashMap<String, String> = HashMap::new();
    let mut selector_to_node: HashMap<String, String> = HashMap::new();
    let mut file_to_node: HashMap<String, String> = HashMap::new();
    let mut i18n_namespaces: HashMap<String, Vec<String>> = HashMap::new();
    let mut cache_hits = 0usize;
    let mut cache_misses = 0usize;
    let repo_prefix = util::path_str(repo_root);

    for key in group_order {
        let Some(mut files) = groups.remove(&key) else {
            continue;
        };
        files.sort();

        // Pick primary TS file (non-spec) or first file
        let primary = files
            .iter()
            .find(|f| f.ends_with(".ts") && !f.ends_with(".spec.ts"))
            .or_else(|| files.iter().find(|f| f.ends_with(".svelte") || f.ends_with(".vue") || f.ends_with(".tsx")))
            .or_else(|| files.first())
            .cloned()
            .unwrap_or_default();

        // Skip standalone `.spec.ts` files that have no implementation sibling
        if files.len() == 1 && primary.ends_with(".spec.ts") {
            continue;
        }

        let html_file = files.iter().find(|f| f.ends_with(".html")).cloned();
        let ts_raw = std::fs::read_to_string(repo_root.join(&primary)).unwrap_or_default();
        let html_raw = html_file
            .as_ref()
            .and_then(|h| std::fs::read_to_string(repo_root.join(h)).ok())
            .unwrap_or_default();

        let kind = classify_node_kind(&primary, html_file.is_some(), &ts_raw);
        let cache_key = format!("{repo_prefix}::{primary}");
        let (meta, hit) = extract_ts_metadata_cached(&cache_key, &primary, &ts_raw);
        if hit {
            cache_hits += 1;
        } else {
            cache_misses += 1;
        }
        let ExtractedTsMeta {
            selector,
            class_names,
            mut symbols,
            injected,
            imported_idents,
            mut i18n_keys,
            call_sites,
        } = meta;

        // Extract child custom tags, template `(event)="handler()"` bindings & i18n keys from `.html` template
        let mut child_tags: Vec<String> = Vec::new();
        if !html_raw.is_empty() {
            let html_rel = html_file.as_deref().unwrap_or(&primary);
            for (h_idx, h_line) in html_raw.lines().enumerate() {
                for cap in RE_TEMPLATE_EVENT.captures_iter(h_line) {
                    if symbols.len() >= 64 {
                        break;
                    }
                    let ev = cap.get(1).map(|m| m.as_str()).unwrap_or("");
                    let handler = cap.get(2).map(|m| m.as_str()).unwrap_or("");
                    if !ev.is_empty() && !handler.is_empty() {
                        let ev_lbl = format!("({ev}) → {handler}()");
                        if !symbols.iter().any(|s| s.kind == "event" && s.name == ev_lbl) {
                            symbols.push(GraphSymbol {
                                name: ev_lbl,
                                kind: "event".to_string(),
                                line: h_idx + 1,
                                file: html_rel.to_string(),
                            });
                        }
                    }
                }
            }
            for cap in RE_CUSTOM_TAG.captures_iter(&html_raw) {
                if let Some(m) = cap.get(1) {
                    let tag = m.as_str().to_string();
                    if !child_tags.contains(&tag) {
                        child_tags.push(tag);
                    }
                }
            }
            for cap in RE_I18N_KEY_REF.captures_iter(&html_raw) {
                if let Some(m) = cap.get(1) {
                    let k = m.as_str().to_string();
                    if !i18n_keys.contains(&k) {
                        i18n_keys.push(k);
                    }
                }
            }
        }
        if !known_i18n_keys.is_empty() {
            i18n_keys.retain(|k| known_i18n_keys.contains(k));
        } else {
            i18n_keys.retain(|k| k.chars().next().is_some_and(|c| c.is_ascii_uppercase()));
        }

        let short_name = Path::new(&primary)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&key)
            .to_string();
        let label = class_names.first().cloned().unwrap_or_else(|| short_name.clone());
        let node_id = format!("{kind}:{}", safe_vault_slug(&short_name));
        let final_id = if nodes.iter().any(|n| n.id == node_id) {
            format!("{node_id}_{}", nodes.len())
        } else {
            node_id
        };

        let touched = files.iter().any(|f| git_touched.contains(f));
        let sig_count = symbols.iter().filter(|s| matches!(s.kind.as_str(), "signal" | "computed" | "linkedSignal")).count();
        let method_count = symbols.iter().filter(|s| s.kind == "method").count();
        let ep_count = symbols.iter().filter(|s| s.kind == "endpoint").count();

        let mut summary_parts: Vec<String> = Vec::new();
        if let Some(ref sel) = selector {
            summary_parts.push(format!("<{sel}>"));
        }
        if sig_count > 0 {
            summary_parts.push(format!("{sig_count} signals/computed"));
        }
        if method_count > 0 {
            summary_parts.push(format!("{method_count} methods"));
        }
        if ep_count > 0 {
            summary_parts.push(format!("{ep_count} API"));
        }
        if !i18n_keys.is_empty() {
            summary_parts.push(format!("{} i18n keys", i18n_keys.len()));
        }
        let summary = if summary_parts.is_empty() {
            format!("{} file", files.len())
        } else {
            summary_parts.join(" · ")
        };

        for cn in &class_names {
            class_to_node.insert(cn.clone(), final_id.clone());
        }
        if let Some(ref sel) = selector {
            selector_to_node.insert(sel.clone(), final_id.clone());
        }
        for f in &files {
            file_to_node.insert(f.clone(), final_id.clone());
        }
        for k in &i18n_keys {
            if let Some(ns) = k.split('.').next() {
                let list = i18n_namespaces.entry(ns.to_string()).or_default();
                if !list.contains(&final_id) {
                    list.push(final_id.clone());
                }
            }
        }

        node_injected.insert(final_id.clone(), injected);
        node_imports.insert(final_id.clone(), imported_idents);
        node_html_tags.insert(final_id.clone(), child_tags);
        node_call_sites.insert(final_id.clone(), call_sites);

        let vault_note_rel = format!("nodes/{}.md", safe_vault_slug(&final_id));
        let ai_note = ai_notes.get(&final_id).cloned();

        nodes.push(GraphNode {
            id: final_id,
            kind: kind.to_string(),
            label,
            rel_path: primary,
            files,
            selector,
            class_names,
            symbols,
            i18n_keys,
            git_touched: touched,
            summary,
            ai_note,
            vault_note_rel,
            community_id: 0,
            community_label: String::new(),
            degree: 0,
            god_score: 0.0,
            is_god_node: false,
        });
    }

    // 4. Parse Angular routes (`src/app/app.routes.ts` + feature `*.routes.ts`)
    let mut edges: Vec<GraphEdge> = Vec::new();
    let mut seen_edges: HashSet<String> = HashSet::new();
    let mut push_edge_rich = |from: &str, to: &str, kind: &str, label: &str, confidence: &str, line: Option<usize>, symbol: Option<String>| {
        if from == to || from.is_empty() || to.is_empty() {
            return;
        }
        let sym_key = symbol.as_deref().unwrap_or("");
        let ek = format!("{from}->{to}:{kind}:{sym_key}");
        if seen_edges.insert(ek) {
            edges.push(GraphEdge {
                id: format!("e-{}", edges.len() + 1),
                from: from.to_string(),
                to: to.to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                confidence: confidence.to_string(),
                line,
                symbol,
                is_bridge: false,
            });
        }
    };

    let mut route_files: Vec<String> = vec!["src/app/app.routes.ts".to_string()];
    for f in &scoped_files {
        if f.ends_with(".routes.ts") && !route_files.contains(f) {
            route_files.push(f.clone());
        }
    }
    let mut added_routes: HashSet<String> = HashSet::new();
    for rf in route_files {
        let abs = repo_root.join(&rf);
        let Ok(raw) = std::fs::read_to_string(&abs) else {
            continue;
        };
        let lines: Vec<&str> = raw.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            let Some(pcap) = RE_ROUTE_PATH.captures(line) else {
                continue;
            };
            let route_path = pcap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
            if route_path.is_empty() || route_path == "**" {
                continue;
            }
            // Look ahead up to 10 lines for target component/import
            let window = lines[idx..(idx + 10).min(lines.len())].join("\n");
            let mut target_node: Option<String> = None;
            for ccap in RE_ROUTE_COMP.captures_iter(&window) {
                if let Some(cname) = ccap.get(1) {
                    if let Some(nid) = class_to_node.get(cname.as_str()) {
                        target_node = Some(nid.clone());
                        break;
                    }
                }
                if let Some(imp) = ccap.get(2) {
                    let seg = imp.as_str().rsplit('/').next().unwrap_or("");
                    if let Some(found) = nodes.iter().find(|n| n.rel_path.contains(seg)) {
                        target_node = Some(found.id.clone());
                        break;
                    }
                }
            }
            if let Some(tnid) = target_node {
                let rid = format!("route:{}", safe_vault_slug(route_path));
                if added_routes.insert(rid.clone()) {
                    nodes.push(GraphNode {
                        id: rid.clone(),
                        kind: "route".to_string(),
                        label: format!("/{route_path}"),
                        rel_path: rf.clone(),
                        files: vec![rf.clone()],
                        selector: None,
                        class_names: Vec::new(),
                        symbols: vec![GraphSymbol {
                            name: format!("/{route_path}"),
                            kind: "route".to_string(),
                            line: idx + 1,
                            file: rf.clone(),
                        }],
                        i18n_keys: Vec::new(),
                        git_touched: git_touched.contains(&rf),
                        summary: format!("Route /{route_path} ({rf}:{})", idx + 1),
                        ai_note: ai_notes.get(&rid).cloned(),
                        vault_note_rel: format!("nodes/{}.md", safe_vault_slug(&rid)),
                        community_id: 0,
                        community_label: String::new(),
                        degree: 0,
                        god_score: 0.0,
                        is_god_node: false,
                    });
                }
                push_edge_rich(&rid, &tnid, "routes_to", &format!("/{route_path}"), "EXTRACTED", Some(idx + 1), Some(format!("/{route_path}")));
            }
        }
    }

    // 5. Wire structural & call-site edges (`calls`, `mutates_state`, `renders`, `injects`, `uses`)
    let existing_ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
    for nid in &existing_ids {
        if let Some(sites) = node_call_sites.get(nid) {
            for site in sites {
                if let Some(target_nid) = class_to_node.get(&site.target_class) {
                    let ekind = if site.is_mutation { "mutates_state" } else { "calls" };
                    push_edge_rich(
                        nid,
                        target_nid,
                        ekind,
                        &site.method,
                        "EXTRACTED",
                        Some(site.line),
                        Some(site.method.clone()),
                    );
                }
            }
        }
        if let Some(tags) = node_html_tags.get(nid) {
            for tag in tags {
                if let Some(child_nid) = selector_to_node.get(tag) {
                    push_edge_rich(nid, child_nid, "renders", &format!("<{tag}>"), "EXTRACTED", None, Some(format!("<{tag}>")));
                }
            }
        }
        if let Some(deps) = node_injected.get(nid) {
            for dep in deps {
                if let Some(dep_nid) = class_to_node.get(dep) {
                    push_edge_rich(nid, dep_nid, "injects", "inject", "EXTRACTED", None, None);
                }
            }
        }
        if let Some(imps) = node_imports.get(nid) {
            for imp in imps {
                if let Some(imp_nid) = class_to_node.get(imp) {
                    push_edge_rich(nid, imp_nid, "uses", "import", "EXTRACTED", None, None);
                }
            }
        }
    }

    // 6. Add i18n namespace summary nodes when namespaces link to >=1 scoped component
    let mut ns_list: Vec<(String, Vec<String>)> = i18n_namespaces.into_iter().collect();
    ns_list.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    for (ns, comp_ids) in ns_list.into_iter().take(6) {
        let key_cnt = i18n_entries.iter().filter(|e| e.key.starts_with(&format!("{ns}."))).count();
        if key_cnt == 0 {
            continue;
        }
        let nid = format!("i18n:{}", safe_vault_slug(&ns));
        nodes.push(GraphNode {
            id: nid.clone(),
            kind: "i18n".to_string(),
            label: format!("i18n:{ns}"),
            rel_path: "src/assets/i18n/vi.json".to_string(),
            files: vec!["src/assets/i18n/vi.json".to_string()],
            selector: None,
            class_names: Vec::new(),
            symbols: Vec::new(),
            i18n_keys: Vec::new(),
            git_touched: git_touched.contains("src/assets/i18n/vi.json"),
            summary: format!("{key_cnt} nhãn tiếng Việt"),
            ai_note: ai_notes.get(&nid).cloned(),
            vault_note_rel: format!("nodes/{}.md", safe_vault_slug(&nid)),
            community_id: 0,
            community_label: String::new(),
            degree: 0,
            god_score: 0.0,
            is_god_node: false,
        });
        for cid in comp_ids {
            push_edge_rich(&cid, &nid, "displays_text", "i18n", "EXTRACTED", None, None);
        }
    }

    // 7. Attach active Bug nodes onto the Knowledge Graph so Graphify view shows live Blast Radius
    for b in bugs {
        let bid = b.get("id").and_then(Value::as_str).unwrap_or("");
        if bid.is_empty() {
            continue;
        }
        let title = b.get("title").and_then(Value::as_str).unwrap_or(bid);
        let status = b.get("status").and_then(Value::as_str).unwrap_or("open");
        let b_nid = format!("bug:{}", safe_vault_slug(bid));
        nodes.push(GraphNode {
            id: b_nid.clone(),
            kind: "bug".to_string(),
            label: format!("{bid}: {}", util::js::slice_utf16(title, 34)),
            rel_path: String::new(),
            files: Vec::new(),
            selector: None,
            class_names: Vec::new(),
            symbols: Vec::new(),
            i18n_keys: Vec::new(),
            git_touched: false,
            summary: format!("Trạng thái: {status}"),
            ai_note: None,
            vault_note_rel: format!("nodes/{}.md", safe_vault_slug(&b_nid)),
            community_id: 0,
            community_label: String::new(),
            degree: 0,
            god_score: 0.0,
            is_god_node: false,
        });
        if let Some(cands) = b.get("candidates").and_then(Value::as_array) {
            for c in cands {
                if c.get("excluded").and_then(Value::as_bool).unwrap_or(false) {
                    continue;
                }
                if let Some(tnid) = c.get("nodeId").and_then(Value::as_str) {
                    if nodes.iter().any(|n| n.id == tnid) {
                        push_edge_rich(&b_nid, tnid, "affected_by", status, "INFERRED", None, None);
                    }
                } else if let Some(rp) = c.get("relPath").and_then(Value::as_str) {
                    if let Some(tnid) = file_to_node.get(rp) {
                        push_edge_rich(&b_nid, tnid, "affected_by", status, "INFERRED", None, None);
                    }
                }
            }
        }
    }

    // 7b. Run Graphify topology analysis: Community Detection, God Nodes, Cross-Cluster Bridges
    let report = analyze_graph_topology(&mut nodes, &mut edges, cache_hits, cache_misses);
    let communities = report.communities.clone();

    let graph = FeatureCodeGraph {
        ok: true,
        repo_path: util::path_str(repo_root),
        scope_dir,
        head_sha,
        built_at: util::now_iso(),
        build_ms: started.elapsed().as_millis() as u64,
        feature_dirs,
        nodes,
        edges,
        i18n_count: i18n_entries.len(),
        file_count,
        vault_dir: util::path_str(vault_dir),
        ai_enriched_at,
        communities,
        report,
        i18n_entries,
        all_scoped_files: scoped_files,
    };

    // 8. Emit Obsidian-style Markdown Vault (`_INDEX.md` + `GRAPH_REPORT.md` + per-node `[[wikilink]]` notes)
    let _ = write_obsidian_vault(vault_dir, &graph, invariants);

    Ok(graph)
}

/// Writes Obsidian-compatible Markdown wiki notes with `[[wikilinks]]` and backlinks.
pub fn write_obsidian_vault(vault_dir: &Path, graph: &FeatureCodeGraph, invariants: &[Value]) -> Result<()> {
    let nodes_dir = vault_dir.join("nodes");
    std::fs::create_dir_all(&nodes_dir)?;

    let by_id: HashMap<&str, &GraphNode> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    // _INDEX.md
    let mut idx_md = vec![
        format!("# Feature Code Vault — `{}`", if graph.scope_dir.is_empty() { "repo" } else { &graph.scope_dir }),
        format!(
            "- **Git HEAD**: `{}` · **Nodes**: {} · **Edges**: {} · **i18n**: {} keys · **Build**: {}ms",
            if graph.head_sha.is_empty() { "—" } else { &graph.head_sha },
            graph.nodes.len(),
            graph.edges.len(),
            graph.i18n_count,
            graph.build_ms,
        ),
        String::new(),
    ];

    for (sec_kind, heading) in [
        ("route", "## Routes"),
        ("store", "## State Stores (Critical Shared State)"),
        ("component", "## Components"),
        ("service", "## Services / Mappers / Guards"),
    ] {
        let matched: Vec<&GraphNode> = graph.nodes.iter().filter(|n| n.kind == sec_kind).collect();
        if matched.is_empty() {
            continue;
        }
        idx_md.push(heading.to_string());
        for n in matched {
            let note_link = format!("[[{}|{}]]", safe_vault_slug(&n.id), n.label);
            let ai_tail = n
                .ai_note
                .as_deref()
                .map(|s| format!(" — *{s}*"))
                .unwrap_or_default();
            idx_md.push(format!("- {note_link} (`{}`) · {}{ai_tail}", n.rel_path, n.summary));
        }
        idx_md.push(String::new());
    }

    if !invariants.is_empty() {
        idx_md.push("## Regression Invariants (BẮT BUỘC BẢO TOÀN)".into());
        for inv in invariants {
            let bid = inv.get("bugId").and_then(Value::as_str).unwrap_or("");
            let rule = inv.get("rule").and_then(Value::as_str).unwrap_or("");
            if !rule.trim().is_empty() {
                idx_md.push(format!("- **{bid}**: {rule}"));
            }
        }
        idx_md.push(String::new());
    }

    std::fs::write(vault_dir.join("_INDEX.md"), idx_md.join("\n"))?;

    // GRAPH_REPORT.md (Graphify-style architecture report: God Nodes, Communities, Cross-Cluster Bridges)
    let mut rep_md = vec![
        format!("# GRAPH REPORT — `{}`", if graph.scope_dir.is_empty() { "repo" } else { &graph.scope_dir }),
        format!(
            "- **Nodes**: {} · **Edges**: {} (`EXTRACTED`: {}, `INFERRED`: {}) · **Communities**: {} · **Bridges**: {}",
            graph.nodes.len(),
            graph.edges.len(),
            graph.report.extracted_edge_count,
            graph.report.inferred_edge_count,
            graph.report.communities.len(),
            graph.report.bridges.len(),
        ),
        String::new(),
        "## God Nodes (Trung tâm kết nối & rủi ro blast radius cao)".to_string(),
    ];
    if graph.report.god_nodes.is_empty() {
        rep_md.push("- *(Chưa có node vượt ngưỡng kết nối cao)*".into());
    } else {
        for gid in &graph.report.god_nodes {
            if let Some(n) = by_id.get(gid.as_str()) {
                rep_md.push(format!("- **{}** (`{}`) — degree {}, score {:.1}, cụm *{}*", n.label, n.rel_path, n.degree, n.god_score, n.community_label));
            }
        }
    }
    rep_md.push(String::new());
    rep_md.push("## Communities (Phân cụm chức năng)".into());
    for c in &graph.report.communities {
        rep_md.push(format!("- **{}** ({} nodes)", c.label, c.size));
    }
    if !graph.report.bridges.is_empty() {
        rep_md.push(String::new());
        rep_md.push("## Cross-Cluster Bridges (Liên kết xuyên cụm cần chú ý khi fix bug)".into());
        for eid in graph.report.bridges.iter().take(20) {
            if let Some(e) = graph.edges.iter().find(|x| &x.id == eid) {
                let fl = by_id.get(e.from.as_str()).map(|n| n.label.as_str()).unwrap_or(&e.from);
                let tl = by_id.get(e.to.as_str()).map(|n| n.label.as_str()).unwrap_or(&e.to);
                rep_md.push(format!("- **{fl}** `--[{} {}]-->` **{tl}**", e.kind, e.label));
            }
        }
    }
    let _ = std::fs::write(vault_dir.join("GRAPH_REPORT.md"), rep_md.join("\n"));

    // Per-node Obsidian Markdown files
    for n in &graph.nodes {
        if n.kind == "bug" {
            continue;
        }
        let outgoing: Vec<&GraphEdge> = graph.edges.iter().filter(|e| e.from == n.id).collect();
        let incoming: Vec<&GraphEdge> = graph.edges.iter().filter(|e| e.to == n.id).collect();

        let mut md = vec![
            format!("# {} (`{}`)", n.label, n.kind),
            format!("- **File chính**: `{}`", n.rel_path),
        ];
        if n.files.len() > 1 {
            md.push(format!("- **Tệp liên quan**: {}", n.files.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ")));
        }
        if let Some(ref sel) = n.selector {
            md.push(format!("- **Selector**: `<{sel}>`"));
        }
        if let Some(ref ai) = n.ai_note {
            md.push(String::new());
            md.push("## Ngữ nghĩa nghiệp vụ (AI Enriched)".into());
            md.push(ai.clone());
        }
        if !outgoing.is_empty() {
            md.push(String::new());
            md.push("## Phụ thuộc / Gọi tới (Outgoing)".into());
            for e in outgoing {
                let target_lbl = by_id.get(e.to.as_str()).map(|t| t.label.as_str()).unwrap_or(&e.to);
                md.push(format!("- `{}` → [[{}|{}]]", e.kind, safe_vault_slug(&e.to), target_lbl));
            }
        }
        if !incoming.is_empty() {
            md.push(String::new());
            md.push("## Được tham chiếu bởi (Backlinks)".into());
            for e in incoming {
                let src_lbl = by_id.get(e.from.as_str()).map(|t| t.label.as_str()).unwrap_or(&e.from);
                md.push(format!("- [[{}|{}]] (`{}`)", safe_vault_slug(&e.from), src_lbl, e.kind));
            }
        }
        if !n.symbols.is_empty() {
            md.push(String::new());
            md.push("## Ký hiệu chính (Signals / Methods / API)".into());
            for s in n.symbols.iter().take(28) {
                md.push(format!("- `{}` **{}** (`{}:{}`)", s.kind, s.name, s.file, s.line));
            }
        }
        let _ = std::fs::write(vault_dir.join(&n.vault_note_rel), md.join("\n"));
    }

    Ok(())
}

/// Extracts Vietnamese 2..4-word phrases + code identifiers for graph localization.
fn extract_query_phrases(raw_text: &str) -> (Vec<String>, Vec<String>) {
    let norm = normalize_vi(raw_text);
    let stop: HashSet<&str> = [
        "ht", "mm", "hien", "tai", "mong", "muon", "khi", "vao", "man", "hinh", "bam", "nut", "btn",
        "cua", "cho", "voi", "cac", "nhung", "khong", "duoc", "van", "dang", "thi", "roi", "lai",
        "theo", "nhu", "anh", "sau", "truoc", "tu", "den", "va", "hoac", "bi", "co", "la", "de",
        "ve", "ra", "tai", "trong", "ngoai", "tren", "duoi", "day", "nay", "kia", "se", "phai",
        "chi", "mot", "hai", "nhieu", "it", "het", "toan", "bo", "can", "sua", "fix", "bug", "loi",
    ]
    .into_iter()
    .collect();

    let words: Vec<&str> = norm.split_whitespace().collect();
    let mut phrases: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 4-grams, 3-grams, 2-grams for matching Vietnamese UI labels cleanly
    for n in [4usize, 3, 2] {
        if words.len() < n {
            continue;
        }
        for win in words.windows(n) {
            let meaningful = win.iter().filter(|w| w.len() >= 2 && !stop.contains(**w)).count();
            if meaningful == 0 {
                continue;
            }
            let phrase = win.join(" ");
            if phrase.len() >= 5 && seen.insert(phrase.clone()) {
                phrases.push(phrase);
            }
        }
    }

    let mut tokens: Vec<String> = Vec::new();
    let mut seen_tok: HashSet<String> = HashSet::new();
    for m in RE_WORD_TOKEN.find_iter(&norm) {
        let w = m.as_str();
        if w.len() >= 3 && !stop.contains(w) && seen_tok.insert(w.to_string()) {
            tokens.push(w.to_string());
        }
    }
    for cap in RE_CODE_IDENT.captures_iter(raw_text) {
        if let Some(m) = cap.get(1) {
            let low = m.as_str().to_ascii_lowercase();
            if low.len() >= 3 && !stop.contains(low.as_str()) && seen_tok.insert(low.clone()) {
                tokens.push(low);
            }
        }
    }

    (phrases, tokens)
}

/// Localizes a bug (`HT`, `MM`, `extra_context`) onto the Feature Knowledge Graph using
/// Reverse i18n -> Component -> 2-hop Store/Service/Sibling expansion.
pub fn localize_bug_on_graph(
    graph: &FeatureCodeGraph,
    ht: &str,
    mm: &str,
    extra_context: &str,
    route_hint: &str,
) -> BugLocalization {
    let combined = format!("{ht}\n{mm}\n{extra_context}\n{route_hint}");
    let norm_all = normalize_vi(&combined);
    let (phrases, tokens) = extract_query_phrases(&combined);

    let mut node_scores: HashMap<String, i32> = HashMap::new();
    let mut node_reasons: HashMap<String, Vec<String>> = HashMap::new();
    let mut node_lines: HashMap<String, Vec<usize>> = HashMap::new();
    let mut node_symbols: HashMap<String, Vec<String>> = HashMap::new();
    let mut matched_i18n_keys: Vec<String> = Vec::new();
    let mut i18n_file_lines: HashMap<String, Vec<usize>> = HashMap::new();

    let add_hit = |scores: &mut HashMap<String, i32>,
                   reasons: &mut HashMap<String, Vec<String>>,
                   nid: &str,
                   pts: i32,
                   reason: String| {
        *scores.entry(nid.to_string()).or_insert(0) += pts;
        let rlist = reasons.entry(nid.to_string()).or_default();
        if !rlist.contains(&reason) && rlist.len() < 4 {
            rlist.push(reason);
        }
    };

    // 1. Reverse i18n match: Vietnamese UI text in HT/MM -> vi.json key & line -> Components using that key
    let mut matched_keys_set: HashSet<String> = HashSet::new();
    for entry in &graph.i18n_entries {
        if entry.norm_value.len() < 4 {
            continue;
        }
        let exact_in_bug = norm_all.contains(&entry.norm_value);
        let phrase_hit = !exact_in_bug
            && entry.norm_value.len() <= 80
            && phrases
                .iter()
                .any(|p| p.len() >= 8 && entry.norm_value.contains(p.as_str()));
        if exact_in_bug || phrase_hit {
            if matched_keys_set.insert(entry.key.clone()) {
                matched_i18n_keys.push(entry.key.clone());
                let lines = i18n_file_lines.entry(entry.file.clone()).or_default();
                if lines.len() < 6 {
                    lines.push(entry.line);
                }
                let pts = if exact_in_bug { 45 } else { 24 };
                for n in &graph.nodes {
                    if n.kind == "bug" {
                        continue;
                    }
                    if n.i18n_keys.iter().any(|k| k == &entry.key) {
                        add_hit(
                            &mut node_scores,
                            &mut node_reasons,
                            &n.id,
                            pts,
                            format!("Khớp chữ UI \"{}\"", util::js::slice_utf16(&entry.value, 28)),
                        );
                    }
                }
            }
        }
    }

    // 2. Direct node matching (label, route, selector, file path, symbols, AI semantic note)
    for n in &graph.nodes {
        if n.kind == "bug" || n.kind == "i18n" {
            continue;
        }
        let norm_label = normalize_vi(&n.label);
        let norm_path = normalize_vi(&n.rel_path);
        let norm_ai = n.ai_note.as_deref().map(normalize_vi).unwrap_or_default();

        if !route_hint.trim().is_empty() && n.kind == "route" && norm_label.contains(&normalize_vi(route_hint)) {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 35, format!("Khớp route {}", n.label));
        }

        let mut token_hits = 0usize;
        for tok in &tokens {
            if tok.len() < 3 {
                continue;
            }
            if norm_path.contains(tok.as_str()) || norm_label.contains(tok.as_str()) {
                token_hits += 1;
                if token_hits <= 3 {
                    add_hit(&mut node_scores, &mut node_reasons, &n.id, 18, format!("Khớp tên `{tok}`"));
                }
            } else if !norm_ai.is_empty() && norm_ai.contains(tok.as_str()) {
                add_hit(&mut node_scores, &mut node_reasons, &n.id, 14, format!("Khớp ngữ nghĩa Vault `{tok}`"));
            }
        }

        for sym in &n.symbols {
            let s_norm = normalize_vi(&sym.name);
            if tokens.iter().any(|t| t.len() >= 4 && s_norm.contains(t.as_str())) {
                add_hit(&mut node_scores, &mut node_reasons, &n.id, 22, format!("Hàm `{}`", sym.name));
                node_lines.entry(n.id.clone()).or_default().push(sym.line);
                let sl = node_symbols.entry(n.id.clone()).or_default();
                if !sl.contains(&sym.name) && sl.len() < 5 {
                    sl.push(sym.name.clone());
                }
            }
        }

        // Domain keyword boosts common in Viettel OA & Angular apps
        let is_cart_bug = norm_all.contains("gio hang") || norm_all.contains("cart");
        if is_cart_bug && norm_path.contains("cart") {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 30, "Khớp miền Giỏ hàng".into());
        }
        let is_payment_bug = norm_all.contains("thanh toan") || norm_all.contains("payment");
        if is_payment_bug && norm_path.contains("payment") {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 26, "Khớp miền Thanh toán".into());
        }
        let is_addon_bug = norm_all.contains("add-on") || norm_all.contains("addon") || norm_all.contains("goi bo sung");
        if is_addon_bug && norm_path.contains("addon") {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 26, "Khớp miền Add-on".into());
        }
        let is_cache_or_state_bug =
            norm_all.contains("clear") || norm_all.contains("cache") || norm_all.contains("reset") || norm_all.contains("du lieu");
        if is_cache_or_state_bug && n.kind == "store" {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 20, "Store quản lý state/cache".into());
        }
        let is_style_bug = norm_all.contains("padding")
            || norm_all.contains("margin")
            || norm_all.contains("font")
            || norm_all.contains("border")
            || norm_all.contains("mau")
            || norm_all.contains("style")
            || norm_all.contains("spacing");
        if is_style_bug && n.kind == "component" && node_scores.get(&n.id).copied().unwrap_or(0) > 0 {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 10, "Lỗi UI/SCSS của component".into());
        }

        if n.git_touched && node_scores.get(&n.id).copied().unwrap_or(0) > 0 {
            add_hit(&mut node_scores, &mut node_reasons, &n.id, 8, "File mới sửa trên nhánh".into());
        }
    }

    // 3. 2-hop Knowledge Graph expansion (Seeds -> 1-hop Stores/Children/Parents -> 2-hop linked Stores/Mappers)
    let mut seed_ids: Vec<(String, i32)> = node_scores
        .iter()
        .filter(|(_, s)| **s >= 18)
        .map(|(id, s)| (id.clone(), *s))
        .collect();
    seed_ids.sort_by(|a, b| b.1.cmp(&a.1));
    let matched_node_ids: Vec<String> = seed_ids.iter().take(4).map(|(id, _)| id.clone()).collect();

    let mut blast_set: HashSet<String> = matched_node_ids.iter().cloned().collect();
    let by_id: HashMap<&str, &GraphNode> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    // Hop 1
    let mut hop1_nodes: Vec<String> = Vec::new();
    for sid in &matched_node_ids {
        for e in &graph.edges {
            if matches!(e.kind.as_str(), "affected_by" | "displays_text") {
                continue;
            }
            let neighbor = if &e.from == sid {
                Some((&e.to, format!("Phụ thuộc từ {} ({})", by_id.get(sid.as_str()).map(|n| n.label.as_str()).unwrap_or(sid), e.kind)))
            } else if &e.to == sid {
                Some((&e.from, format!("Dùng chung {} ({})", by_id.get(sid.as_str()).map(|n| n.label.as_str()).unwrap_or(sid), e.kind)))
            } else {
                None
            };
            if let Some((nid, why)) = neighbor {
                if let Some(target_n) = by_id.get(nid.as_str()) {
                    if target_n.kind != "bug" && target_n.kind != "i18n" {
                        let pts = if target_n.kind == "store" { 18 } else { 12 };
                        add_hit(&mut node_scores, &mut node_reasons, nid, pts, why);
                        blast_set.insert(nid.clone());
                        hop1_nodes.push(nid.clone());
                    }
                }
            }
        }
    }
    // Hop 2 (Store/Service neighbors only — prevents graph explosion)
    for hid in hop1_nodes.iter().take(6) {
        for e in &graph.edges {
            if e.kind == "injects" && &e.from == hid {
                if let Some(target_n) = by_id.get(e.to.as_str()) {
                    if matches!(target_n.kind.as_str(), "store" | "service") {
                        add_hit(&mut node_scores, &mut node_reasons, &e.to, 8, "Liên kết 2-hop trên Graph".into());
                        blast_set.insert(e.to.clone());
                    }
                }
            }
        }
    }

    // 4. Materialize ranked file candidates (prefer exact .ts/.html/.scss siblings of top nodes + vi.json)
    let mut ranked_nodes: Vec<(String, i32)> = node_scores.into_iter().filter(|(_, s)| *s > 0).collect();
    ranked_nodes.sort_by(|a, b| b.1.cmp(&a.1));

    let is_style_query = norm_all.contains("padding")
        || norm_all.contains("margin")
        || norm_all.contains("font")
        || norm_all.contains("border")
        || norm_all.contains("mau")
        || norm_all.contains("style")
        || norm_all.contains("spacing");

    let mut candidates: Vec<BugCandidateFile> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();

    for (nid, score) in ranked_nodes.into_iter().take(6) {
        let Some(n) = by_id.get(nid.as_str()) else {
            continue;
        };
        let reasons = node_reasons.get(&nid).cloned().unwrap_or_default();
        let mut lines = node_lines.get(&nid).cloned().unwrap_or_default();
        lines.sort_unstable();
        lines.dedup();
        let syms = node_symbols.get(&nid).cloned().unwrap_or_default();

        if !n.rel_path.is_empty() && seen_files.insert(n.rel_path.clone()) {
            candidates.push(BugCandidateFile {
                rel_path: n.rel_path.clone(),
                node_id: Some(n.id.clone()),
                score,
                reasons: reasons.clone(),
                matched_lines: lines.clone(),
                matched_symbols: syms.clone(),
                pinned: false,
                excluded: false,
            });
        }
        // Include `.html` (or `.scss` for UI bugs) sibling of top component nodes
        if n.kind == "component" && candidates.len() < 7 {
            for sib in &n.files {
                let want = sib.ends_with(".html") || (is_style_query && sib.ends_with(".scss"));
                if want && seen_files.insert(sib.clone()) {
                    candidates.push(BugCandidateFile {
                        rel_path: sib.clone(),
                        node_id: Some(n.id.clone()),
                        score: score.saturating_sub(2),
                        reasons: vec![format!("Template/Style của {}", n.label)],
                        matched_lines: Vec::new(),
                        matched_symbols: Vec::new(),
                        pinned: false,
                        excluded: false,
                    });
                }
            }
        }
    }

    // Add matched `vi.json` if i18n keys hit
    for (file, mut lines) in i18n_file_lines {
        lines.sort_unstable();
        lines.dedup();
        if seen_files.insert(file.clone()) {
            candidates.push(BugCandidateFile {
                rel_path: file,
                node_id: None,
                score: 26,
                reasons: vec![format!("{} key i18n khớp chữ UI", lines.len())],
                matched_lines: lines,
                matched_symbols: matched_i18n_keys.iter().take(4).cloned().collect(),
                pinned: false,
                excluded: false,
            });
        }
    }

    candidates.sort_by(|a, b| b.score.cmp(&a.score));
    candidates.truncate(8);

    let mut blast_radius_node_ids: Vec<String> = blast_set.into_iter().collect();
    blast_radius_node_ids.sort();

    BugLocalization {
        candidates,
        matched_node_ids,
        blast_radius_node_ids,
        matched_i18n_keys,
    }
}

/// Extends `localize_bug_on_graph` with a scoped fallback scan over `shared/` and `core/`
/// when in-scope localization has fewer than 2 non-i18n candidates or top score `< 24`.
pub fn localize_bug_with_shared_fallback(
    repo_root: &Path,
    graph: &FeatureCodeGraph,
    ht: &str,
    mm: &str,
    extra_context: &str,
    route_hint: &str,
) -> BugLocalization {
    let mut loc = localize_bug_on_graph(graph, ht, mm, extra_context, route_hint);
    let top_score = loc.candidates.first().map(|c| c.score).unwrap_or(0);
    let non_i18n_count = loc
        .candidates
        .iter()
        .filter(|c| !c.rel_path.to_ascii_lowercase().ends_with(".json"))
        .count();
    let is_weak = loc.candidates.is_empty() || top_score < 24 || non_i18n_count < 2;
    if !is_weak || !repo_root.is_dir() {
        return loc;
    }

    let combined = format!("{ht}\n{mm}\n{extra_context}\n{route_hint}");
    let (_, all_tokens) = extract_query_phrases(&combined);
    let query_tokens: Vec<String> = all_tokens.into_iter().filter(|t| t.len() >= 4).take(12).collect();
    if loc.matched_i18n_keys.is_empty() && query_tokens.is_empty() {
        return loc;
    }

    let mut shared_files: Vec<String> = Vec::new();
    for sub in ["src/app/shared", "src/app/core", "src/shared", "src/core"] {
        let dir = repo_root.join(sub);
        if dir.is_dir() {
            collect_source_files(repo_root, &dir, &mut shared_files, 400);
        }
    }
    if shared_files.is_empty() {
        return loc;
    }

    let existing: HashSet<String> = loc.candidates.iter().map(|c| c.rel_path.clone()).collect();
    let mut extras: Vec<BugCandidateFile> = Vec::new();

    for rel in shared_files {
        if existing.contains(&rel) {
            continue;
        }
        let low = rel.to_ascii_lowercase();
        if low.ends_with(".spec.ts") || !(low.ends_with(".ts") || low.ends_with(".html") || low.ends_with(".scss")) {
            continue;
        }
        let abs = repo_root.join(&rel);
        let Ok(meta) = std::fs::metadata(&abs) else {
            continue;
        };
        if meta.len() > 160_000 {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&abs) else {
            continue;
        };

        let mut score = 0i32;
        let mut hit_reasons: Vec<String> = Vec::new();
        let mut hit_lines: Vec<usize> = Vec::new();
        let mut hit_keys: HashSet<String> = HashSet::new();
        let mut hit_tokens: HashSet<String> = HashSet::new();

        let norm_path = normalize_vi(&rel);
        for tok in &query_tokens {
            if norm_path.contains(tok.as_str()) && hit_tokens.insert(tok.clone()) {
                score += 14;
                if hit_reasons.len() < 3 {
                    hit_reasons.push(format!("Khớp ngoài scope (shared/core): `{tok}`"));
                }
            }
        }

        for (idx, line) in content.lines().enumerate() {
            let line_no = idx + 1;
            let mut line_matched = false;

            for key in &loc.matched_i18n_keys {
                if line.contains(key.as_str()) {
                    line_matched = true;
                    if hit_keys.insert(key.clone()) {
                        score += 36;
                        if hit_reasons.len() < 3 {
                            hit_reasons.push(format!("Khớp ngoài scope (shared/core): `{key}`"));
                        }
                    }
                }
            }

            let norm_line = normalize_vi(line);
            for tok in &query_tokens {
                if norm_line.contains(tok.as_str()) {
                    line_matched = true;
                    if hit_tokens.insert(tok.clone()) {
                        score += 8;
                        if hit_reasons.len() < 3 {
                            hit_reasons.push(format!("Khớp ngoài scope (shared/core): {tok}"));
                        }
                    }
                }
            }

            if line_matched && hit_lines.len() < 4 {
                hit_lines.push(line_no);
            }
        }

        if score >= 16 {
            extras.push(BugCandidateFile {
                rel_path: rel,
                node_id: None,
                score,
                reasons: hit_reasons,
                matched_lines: hit_lines,
                matched_symbols: hit_keys.into_iter().take(4).collect(),
                pinned: false,
                excluded: false,
            });
        }
    }

    extras.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.rel_path.cmp(&b.rel_path)));
    for c in extras.into_iter().take(3) {
        loc.candidates.push(c);
    }
    loc.candidates.sort_by(|a, b| b.score.cmp(&a.score));
    loc.candidates.truncate(8);
    loc
}

/// Detects overlapping files/stores across bugs and groups them into conflict-safe execution waves.
pub fn analyze_bug_conflicts(bugs: &[Value]) -> BatchConflictReport {
    let mut bug_files: HashMap<String, HashSet<String>> = HashMap::new();
    let mut bug_stores: HashMap<String, HashSet<String>> = HashMap::new();
    let mut bug_order: Vec<String> = Vec::new();

    for b in bugs {
        let bid = b.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if bid.is_empty() {
            continue;
        }
        bug_order.push(bid.clone());
        let mut fset = HashSet::new();
        let mut sset = HashSet::new();
        if let Some(arr) = b.get("candidates").and_then(Value::as_array) {
            for c in arr {
                if c.get("excluded").and_then(Value::as_bool).unwrap_or(false) {
                    continue;
                }
                if let Some(rp) = c.get("relPath").and_then(Value::as_str) {
                    if !rp.is_empty() {
                        fset.insert(rp.to_string());
                        if rp.to_ascii_lowercase().contains(".store.") {
                            sset.insert(rp.to_string());
                        }
                    }
                }
                if let Some(nid) = c.get("nodeId").and_then(Value::as_str) {
                    if nid.starts_with("store:") {
                        sset.insert(nid.to_string());
                    }
                }
            }
        }
        bug_files.insert(bid.clone(), fset);
        bug_stores.insert(bid, sset);
    }

    // Build connected components for overlapping bugs (union-find via BFS)
    let mut adj: HashMap<String, HashSet<String>> = HashMap::new();
    let mut conflicts: Vec<BugConflictGroup> = Vec::new();

    for i in 0..bug_order.len() {
        for j in (i + 1)..bug_order.len() {
            let a = &bug_order[i];
            let b = &bug_order[j];
            let shared_f: Vec<String> = bug_files[a]
                .intersection(&bug_files[b])
                .cloned()
                .collect();
            let shared_s: Vec<String> = bug_stores[a]
                .intersection(&bug_stores[b])
                .cloned()
                .collect();
            if !shared_f.is_empty() || !shared_s.is_empty() {
                adj.entry(a.clone()).or_default().insert(b.clone());
                adj.entry(b.clone()).or_default().insert(a.clone());
                let mut sf_sorted = shared_f;
                sf_sorted.sort();
                let mut ss_sorted = shared_s;
                ss_sorted.sort();
                let reason = if !ss_sorted.is_empty() {
                    format!("Cùng tác động State Store ({}) — nên fix chung 1 đợt để tránh hồi quy.", ss_sorted.join(", "))
                } else {
                    format!("Cùng sửa chung {} file — nên fix chung 1 đợt.", sf_sorted.len())
                };
                conflicts.push(BugConflictGroup {
                    bug_ids: vec![a.clone(), b.clone()],
                    shared_files: sf_sorted,
                    shared_stores: ss_sorted,
                    reason,
                });
            }
        }
    }

    // Group connected conflicting bugs into the same wave; pack independent bugs in waves of up to 4
    let mut visited: HashSet<String> = HashSet::new();
    let mut waves: Vec<BugWavePlan> = Vec::new();
    let mut solo_pool: Vec<String> = Vec::new();

    for bid in &bug_order {
        if visited.contains(bid) {
            continue;
        }
        if adj.contains_key(bid) {
            let mut comp: Vec<String> = Vec::new();
            let mut stack = vec![bid.clone()];
            while let Some(cur) = stack.pop() {
                if !visited.insert(cur.clone()) {
                    continue;
                }
                comp.push(cur.clone());
                if let Some(nbs) = adj.get(&cur) {
                    for nb in nbs {
                        if !visited.contains(nb) {
                            stack.push(nb.clone());
                        }
                    }
                }
            }
            comp.sort();
            waves.push(BugWavePlan {
                wave_index: waves.len() + 1,
                bug_ids: comp,
                reason: "Cụm bug chung file / Store (gom chung để bảo toàn logic lẫn nhau)".into(),
            });
        } else {
            visited.insert(bid.clone());
            solo_pool.push(bid.clone());
        }
    }

    for chunk in solo_pool.chunks(4) {
        waves.push(BugWavePlan {
            wave_index: waves.len() + 1,
            bug_ids: chunk.to_vec(),
            reason: "Các bug độc lập (không trùng file)".into(),
        });
    }

    BatchConflictReport { conflicts, waves }
}

/// Locates the exact template/source line where a component references an i18n key.
fn find_key_usage_in_node(repo_root: &Path, node: &GraphNode, key: &str) -> (String, usize) {
    let mut ordered: Vec<&String> = Vec::new();
    for f in &node.files {
        if f.ends_with(".html") {
            ordered.push(f);
        }
    }
    for f in &node.files {
        if !f.ends_with(".html") && !f.ends_with(".spec.ts") {
            ordered.push(f);
        }
    }
    for rel in ordered {
        if let Ok(raw) = std::fs::read_to_string(repo_root.join(rel)) {
            for (idx, line) in raw.lines().enumerate() {
                if line.contains(key) {
                    return (rel.clone(), idx + 1);
                }
            }
        }
    }
    (node.rel_path.clone(), 0)
}

/// Searches the cached Feature Knowledge Graph for visible Vietnamese/English UI text (`vi.json` +
/// hardcoded `.html`/`.ts`/`.scss`), functions, HTTP endpoints, and graph nodes using accent-insensitive matching.
pub fn search_code_graph(graph: &FeatureCodeGraph, query: &str, limit: usize) -> Value {
    let trimmed_q = query.trim();
    if trimmed_q.is_empty() {
        return json!({ "ok": true, "query": "", "total": 0, "hits": [] });
    }
    let norm_q = normalize_vi(trimmed_q);
    if norm_q.is_empty() {
        return json!({ "ok": true, "query": trimmed_q, "total": 0, "hits": [] });
    }
    let max_hits = limit.clamp(1, 50);

    let mut i18n_key_to_nodes: HashMap<&str, Vec<&GraphNode>> = HashMap::new();
    let mut file_to_node: HashMap<&str, &GraphNode> = HashMap::new();
    for node in &graph.nodes {
        if node.kind == "bug" {
            continue;
        }
        if !node.rel_path.is_empty() {
            file_to_node.entry(node.rel_path.as_str()).or_insert(node);
        }
        for f in &node.files {
            file_to_node.entry(f.as_str()).or_insert(node);
        }
        if node.kind != "i18n" {
            for k in &node.i18n_keys {
                let list = i18n_key_to_nodes.entry(k.as_str()).or_default();
                if !list.iter().any(|existing| existing.id == node.id) {
                    list.push(node);
                }
            }
        }
    }

    let node_ref_json = |n: &GraphNode, usage_file: String, usage_line: usize| {
        json!({
            "nodeId": n.id,
            "label": n.label,
            "relPath": n.rel_path,
            "kind": n.kind,
            "usageFile": usage_file,
            "usageLine": usage_line,
        })
    };

    struct RawHit {
        kind: &'static str,
        id: String,
        title: String,
        subtitle: String,
        file: String,
        line: usize,
        snippet: String,
        primary_node_id: Option<String>,
        used_by: Vec<Value>,
        shared_count: usize,
        score: i32,
    }

    let repo_root = Path::new(&graph.repo_path);
    let mut raw_hits: Vec<RawHit> = Vec::new();
    let mut seen_keys: HashSet<(String, String, usize)> = HashSet::new();

    // 1. Reverse i18n UI text search (accent-insensitive value or key match + shared usage check)
    for entry in &graph.i18n_entries {
        let value_match = entry.norm_value.contains(&norm_q);
        let key_norm = normalize_vi(&entry.key);
        let key_match = !value_match && key_norm.contains(&norm_q);
        if !value_match && !key_match {
            continue;
        }
        let mut score = if entry.norm_value == norm_q {
            100
        } else if value_match {
            80
        } else {
            68
        };

        let users = i18n_key_to_nodes
            .get(entry.key.as_str())
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        if !users.is_empty() {
            score += 60;
        }
        let shared_count = users.len();
        let used_by: Vec<Value> = users
            .iter()
            .take(12)
            .map(|n| {
                let (uf, ul) = find_key_usage_in_node(repo_root, n, &entry.key);
                node_ref_json(n, uf, ul)
            })
            .collect();
        let primary_node_id = users.first().map(|n| n.id.clone());
        let dedup = ("i18n".to_string(), entry.file.clone(), entry.line);
        if !seen_keys.insert(dedup) {
            continue;
        }
        let snippet_raw = format!("\"{}\": \"{}\"", entry.key, entry.value);
        raw_hits.push(RawHit {
            kind: "i18n",
            id: format!("i18n:{}:{}", entry.file, entry.line),
            title: entry.value.clone(),
            subtitle: entry.key.clone(),
            file: entry.file.clone(),
            line: entry.line,
            snippet: util::js::slice_utf16(&snippet_raw, 160),
            primary_node_id,
            used_by,
            shared_count,
            score,
        });
    }

    // 2. Hardcoded HTML / TS / SCSS text inside scoped repo files (down-rank pure comments)
    for rel in graph.all_scoped_files.iter().take(250) {
        let low = rel.to_ascii_lowercase();
        if low.ends_with(".spec.ts") || low.ends_with(".json") {
            continue;
        }
        let ext_score = if low.ends_with(".html") {
            86
        } else if low.ends_with(".ts") || low.ends_with(".tsx") || low.ends_with(".svelte") {
            66
        } else if low.ends_with(".scss") || low.ends_with(".css") {
            55
        } else {
            continue;
        };

        let abs = repo_root.join(rel);
        let Ok(meta) = std::fs::metadata(&abs) else {
            continue;
        };
        if !meta.is_file() || meta.len() > 262_144 {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&abs) else {
            continue;
        };
        let owner = file_to_node.get(rel.as_str()).copied();
        let mut hits_in_file = 0usize;

        for (idx, line_raw) in content.lines().enumerate() {
            if hits_in_file >= 3 {
                break;
            }
            let trimmed = line_raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !normalize_vi(trimmed).contains(&norm_q) {
                continue;
            }
            let line_no = idx + 1;
            let dedup = ("text".to_string(), rel.clone(), line_no);
            if !seen_keys.insert(dedup) {
                continue;
            }
            hits_in_file += 1;
            let is_comment = trimmed.starts_with("<!--")
                || trimmed.starts_with("//")
                || trimmed.starts_with("/*")
                || trimmed.starts_with('*');
            let looks_like_ui = !is_comment && (trimmed.contains('>') || trimmed.contains('\'') || trimmed.contains('"'));
            let score = if is_comment {
                ext_score - 35
            } else {
                ext_score + if looks_like_ui { 8 } else { 0 }
            };
            let used_by = owner
                .map(|n| vec![node_ref_json(n, rel.clone(), line_no)])
                .unwrap_or_default();
            raw_hits.push(RawHit {
                kind: "text",
                id: format!("text:{rel}:{line_no}"),
                title: util::js::slice_utf16(trimmed, 96),
                subtitle: rel.clone(),
                file: rel.clone(),
                line: line_no,
                snippet: util::js::slice_utf16(trimmed, 160),
                primary_node_id: owner.map(|n| n.id.clone()),
                shared_count: used_by.len(),
                used_by,
                score,
            });
        }
    }

    // 3. Graph Nodes & Extracted Symbols (methods, endpoints, signals, events)
    for node in &graph.nodes {
        if node.kind == "bug" || node.kind == "i18n" {
            continue;
        }
        for sym in &node.symbols {
            let s_norm = normalize_vi(&sym.name);
            if !s_norm.contains(&norm_q) {
                continue;
            }
            let dedup = ("symbol".to_string(), sym.file.clone(), sym.line);
            if !seen_keys.insert(dedup) {
                continue;
            }
            let score = if s_norm == norm_q { 92 } else { 78 };
            raw_hits.push(RawHit {
                kind: "symbol",
                id: format!("sym:{}:{}:{}", node.id, sym.name, sym.line),
                title: sym.name.clone(),
                subtitle: format!("{} · {}", node.label, sym.kind),
                file: sym.file.clone(),
                line: sym.line,
                snippet: format!("{} {}", sym.kind, sym.name),
                primary_node_id: Some(node.id.clone()),
                used_by: vec![node_ref_json(node, sym.file.clone(), sym.line)],
                shared_count: 1,
                score,
            });
        }

        let norm_label = normalize_vi(&node.label);
        let norm_path = normalize_vi(&node.rel_path);
        let norm_sel = node.selector.as_deref().map(normalize_vi).unwrap_or_default();
        let norm_ai = node.ai_note.as_deref().map(normalize_vi).unwrap_or_default();
        let node_matched = norm_label.contains(&norm_q)
            || norm_path.contains(&norm_q)
            || (!norm_sel.is_empty() && norm_sel.contains(&norm_q))
            || (!norm_ai.is_empty() && norm_ai.contains(&norm_q));
        if node_matched && !node.rel_path.is_empty() {
            let dedup = ("node".to_string(), node.rel_path.clone(), 1);
            if seen_keys.insert(dedup) {
                let score = if norm_label == norm_q { 94 } else { 74 };
                raw_hits.push(RawHit {
                    kind: "node",
                    id: format!("node:{}", node.id),
                    title: node.label.clone(),
                    subtitle: node.rel_path.clone(),
                    file: node.rel_path.clone(),
                    line: 1,
                    snippet: node.summary.clone(),
                    primary_node_id: Some(node.id.clone()),
                    used_by: vec![node_ref_json(node, node.rel_path.clone(), 1)],
                    shared_count: 1,
                    score,
                });
            }
        }
    }

    raw_hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.shared_count.cmp(&a.shared_count))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
    });

    let total = raw_hits.len();
    let hits: Vec<Value> = raw_hits
        .into_iter()
        .take(max_hits)
        .map(|h| {
            json!({
                "kind": h.kind,
                "id": h.id,
                "title": h.title,
                "subtitle": h.subtitle,
                "file": h.file,
                "line": h.line,
                "snippet": h.snippet,
                "primaryNodeId": h.primary_node_id,
                "usedBy": h.used_by,
                "sharedCount": h.shared_count,
                "score": h.score,
            })
        })
        .collect();

    json!({
        "ok": true,
        "query": trimmed_q,
        "total": total,
        "hits": hits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_graph_and_localizes_vietnamese_ht_mm_bugs_across_2_hops() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/subscription-package");
        std::fs::create_dir_all(feat.join("components/payment-status")).unwrap();
        std::fs::create_dir_all(feat.join("services")).unwrap();
        std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();

        std::fs::write(
            repo.join("src/assets/i18n/vi.json"),
            r#"{
  "SUBSCRIPTION_PACKAGE": {
    "PAYMENT_STATUS": {
      "RETRY_BTN": "Thử lại thanh toán"
    }
  }
}"#,
        )
        .unwrap();

        std::fs::write(
            feat.join("services/subscription-cart.store.ts"),
            r#"
@Injectable({ providedIn: 'root' })
export class SubscriptionCartStore {
  readonly items = signal<any[]>([]);
  resetCart() { this.items.set([]); }
  restoreSnapshot() {}
}
"#,
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-status/payment-status.ts"),
            r#"
@Component({ selector: 'app-payment-status', templateUrl: './payment-status.html' })
export class PaymentStatusComponent {
  private readonly cartStore = inject(SubscriptionCartStore);
  onRetryPayment() { this.cartStore.restoreSnapshot(); }
}
"#,
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-status/payment-status.html"),
            r#"<button (click)="onRetryPayment()">{{ 'SUBSCRIPTION_PACKAGE.PAYMENT_STATUS.RETRY_BTN' | translate }}</button>"#,
        )
        .unwrap();

        let graph = build_feature_code_graph(&repo, &vault, "src/app/features/subscription-package", &[], &[]).unwrap();
        assert!(graph.nodes.iter().any(|n| n.kind == "component" && n.label == "PaymentStatusComponent"));
        assert!(graph.nodes.iter().any(|n| n.kind == "store" && n.label == "SubscriptionCartStore"));
        assert!(graph.edges.iter().any(|e| e.kind == "injects"));
        assert!(vault.join("_INDEX.md").is_file());

        // Localize real Vietnamese HT/MM bug
        let loc = localize_bug_on_graph(
            &graph,
            "Bấm btn Thử lại thanh toán màn thanh toán thất bại > giỏ hàng bị clear",
            "Vẫn hiển thị dữ liệu + giỏ hàng trước khi bấm thanh toán",
            "",
            "",
        );
        assert!(loc.matched_i18n_keys.contains(&"SUBSCRIPTION_PACKAGE.PAYMENT_STATUS.RETRY_BTN".to_string()));
        assert!(loc.candidates.iter().any(|c| c.rel_path.ends_with("payment-status.ts")));
        assert!(loc.candidates.iter().any(|c| c.rel_path.ends_with("subscription-cart.store.ts")));
    }

    #[test]
    fn extracts_call_sites_with_line_symbol_confidence_report_and_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/cart");
        std::fs::create_dir_all(feat.join("components/checkout")).unwrap();
        std::fs::create_dir_all(feat.join("services")).unwrap();
        std::fs::write(
            feat.join("services/cart.store.ts"),
            "@Injectable({ providedIn: 'root' })\nexport class CartStore {\n  readonly items = signal<any[]>([]);\n  restoreSnapshot() {}\n}\n",
        )
        .unwrap();
        std::fs::write(
            feat.join("components/checkout/checkout.ts"),
            "@Component({ selector: 'app-checkout', templateUrl: './checkout.html' })\nexport class CheckoutComponent {\n  private readonly cartStore = inject(CartStore);\n\n  onRetry() {\n    this.cartStore.restoreSnapshot();\n  }\n}\n",
        )
        .unwrap();
        std::fs::write(
            feat.join("components/checkout/checkout.html"),
            r#"<button (click)="onRetry()">Retry</button>"#,
        )
        .unwrap();

        let graph = build_feature_code_graph(&repo, &vault, "src/app/features/cart", &[], &[]).unwrap();
        let call = graph
            .edges
            .iter()
            .find(|e| e.symbol.as_deref().is_some_and(|s| s.contains("restoreSnapshot")))
            .unwrap_or_else(|| panic!("missing restoreSnapshot call-site edge: {:?}", graph.edges));
        assert_eq!(call.confidence, "EXTRACTED");
        assert_eq!(call.line, Some(6), "call-site must point at the exact line");
        assert!(graph.report.extracted_edge_count >= 1);
        assert!(!graph.communities.is_empty());
        assert!(graph.nodes.iter().all(|n| !n.community_label.is_empty()));
        assert!(vault.join("GRAPH_REPORT.md").is_file());

        // Incremental rebuild: unchanged files are served from the SHA-256 extract cache
        let again = build_feature_code_graph(&repo, &vault, "src/app/features/cart", &[], &[]).unwrap();
        assert!(again.report.cache_hits >= 1, "expected cache hits on 2nd build: {:?}", again.report.cache_hits);
        assert_eq!(again.edges.len(), graph.edges.len());

        // Edge: empty scope dir builds an empty-but-valid graph
        let empty_repo = tmp.path().join("empty");
        std::fs::create_dir_all(empty_repo.join("src/app/features/none")).unwrap();
        let empty = build_feature_code_graph(&empty_repo, &tmp.path().join("v2"), "src/app/features/none", &[], &[]);
        if let Ok(g) = empty {
            assert!(g.edges.is_empty());
        }
    }

    #[test]
    fn detects_shared_store_conflict_between_two_bugs() {
        let bugs = vec![
            json!({
                "id": "BUG-01",
                "candidates": [
                    { "relPath": "src/app/features/sub/services/subscription-cart.store.ts", "nodeId": "store:subscription-cart_store", "excluded": false }
                ]
            }),
            json!({
                "id": "BUG-02",
                "candidates": [
                    { "relPath": "src/app/features/sub/services/subscription-cart.store.ts", "nodeId": "store:subscription-cart_store", "excluded": false }
                ]
            }),
            json!({
                "id": "BUG-03",
                "candidates": [
                    { "relPath": "src/app/features/sub/components/header.scss", "nodeId": "component:header", "excluded": false }
                ]
            }),
        ];
        let rep = analyze_bug_conflicts(&bugs);
        assert_eq!(rep.conflicts.len(), 1);
        assert_eq!(rep.conflicts[0].bug_ids, vec!["BUG-01", "BUG-02"]);
        assert_eq!(rep.waves.len(), 2);
        assert_eq!(rep.waves[0].bug_ids, vec!["BUG-01", "BUG-02"]);
        assert_eq!(rep.waves[1].bug_ids, vec!["BUG-03"]);
    }

    #[test]
    fn search_code_graph_finds_accent_insensitive_ui_text_html_and_symbols() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/subscription-package");
        std::fs::create_dir_all(feat.join("components/payment-status")).unwrap();
        std::fs::create_dir_all(feat.join("components/checkout")).unwrap();
        std::fs::create_dir_all(feat.join("services")).unwrap();
        std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();

        std::fs::write(
            repo.join("src/assets/i18n/vi.json"),
            r#"{
  "SUBSCRIPTION_PACKAGE": {
    "PAYMENT_STATUS": {
      "RETRY_BTN": "Thử lại thanh toán"
    },
    "COMMON": {
      "CONFIRM_BUY": "Xác nhận đăng ký"
    }
  },
  "subscription_package": {
    "checkout": "Thanh toán"
  }
}"#,
        )
        .unwrap();

        std::fs::write(
            feat.join("services/cart.store.ts"),
            "@Injectable({ providedIn: 'root' })\nexport class CartStore {\n  restoreSnapshot() {}\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-status/payment-status.ts"),
            "@Component({ selector: 'app-payment-status', templateUrl: './payment-status.html' })\nexport class PaymentStatusComponent {\n  private readonly cart = inject(CartStore);\n  onRetry() { this.cart.restoreSnapshot(); }\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-status/payment-status.html"),
            "<!-- Thanh toán -->\n<div>\n  <span>Gói cước ưu đãi hôm nay</span>\n  <button (click)=\"onRetry()\">{{ 'SUBSCRIPTION_PACKAGE.PAYMENT_STATUS.RETRY_BTN' | translate }}</button>\n  <button>{{ 'SUBSCRIPTION_PACKAGE.COMMON.CONFIRM_BUY' | translate }}</button>\n  <button>{{ 'subscription_package.checkout' | translate }}</button>\n</div>\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/checkout/checkout.ts"),
            "@Component({ selector: 'app-checkout', templateUrl: './checkout.html' })\nexport class CheckoutComponent {}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/checkout/checkout.html"),
            "<button>{{ 'SUBSCRIPTION_PACKAGE.COMMON.CONFIRM_BUY' | translate }}</button>\n",
        )
        .unwrap();

        let graph = build_feature_code_graph(&repo, &vault, "src/app/features/subscription-package", &[], &[]).unwrap();

        // Empty / whitespace query -> empty hits
        let empty = search_code_graph(&graph, "   ", 20);
        assert_eq!(empty["total"], 0);
        assert_eq!(empty["hits"], json!([]));

        // Accent-insensitive Vietnamese i18n search -> exact vi.json line + usedBy PaymentStatusComponent
        let i18n_res = search_code_graph(&graph, "thu lai thanh toan", 20);
        let i18n_hit = i18n_res["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["kind"] == "i18n" && h["subtitle"] == "SUBSCRIPTION_PACKAGE.PAYMENT_STATUS.RETRY_BTN")
            .expect("must find matching i18n hit");
        assert_eq!(i18n_hit["file"], "src/assets/i18n/vi.json");
        assert_eq!(i18n_hit["line"], 4);
        assert_eq!(i18n_hit["sharedCount"], 1);
        assert_eq!(i18n_hit["usedBy"][0]["label"], "PaymentStatusComponent");
        assert!(i18n_hit["usedBy"][0]["usageFile"].as_str().unwrap().ends_with("payment-status.html"));
        assert_eq!(i18n_hit["usedBy"][0]["usageLine"], 4);

        // Lowercase snake_case i18n (`subscription_package.checkout`) must link to PaymentStatusComponent & outrank HTML comment
        let lower_res = search_code_graph(&graph, "thanh toan", 20);
        let top_hit = lower_res["hits"].as_array().unwrap().first().unwrap();
        assert_eq!(top_hit["kind"], "i18n");
        assert_eq!(top_hit["subtitle"], "subscription_package.checkout");
        assert_eq!(top_hit["sharedCount"], 1);
        assert_eq!(top_hit["usedBy"][0]["label"], "PaymentStatusComponent");
        assert!(top_hit["usedBy"][0]["usageFile"].as_str().unwrap().ends_with("payment-status.html"));
        assert_eq!(top_hit["usedBy"][0]["usageLine"], 6);

        // Shared i18n key across 2 screens -> sharedCount == 2
        let shared_res = search_code_graph(&graph, "xac nhan dang ky", 20);
        let shared_hit = shared_res["hits"].as_array().unwrap().first().unwrap();
        assert_eq!(shared_hit["sharedCount"], 2);

        // Hardcoded HTML UI text -> finds exact .html file + line + owner node
        let html_res = search_code_graph(&graph, "goi cuoc uu dai", 20);
        let html_hit = html_res["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["kind"] == "text" && h["file"].as_str().unwrap().ends_with("payment-status.html"))
            .expect("must find hardcoded HTML hit");
        assert_eq!(html_hit["line"], 3);
        assert!(html_hit["primaryNodeId"].is_string());

        // Method symbol search -> finds exact .ts line
        let sym_res = search_code_graph(&graph, "restoreSnapshot", 20);
        let sym_hit = sym_res["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["kind"] == "symbol" && h["title"] == "restoreSnapshot")
            .expect("must find symbol hit");
        assert!(sym_hit["file"].as_str().unwrap().ends_with("cart.store.ts"));
        assert_eq!(sym_hit["line"], 3);
    }

    #[test]
    fn fallback_localizes_shared_component_outside_feature_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/orders");
        let shared = repo.join("src/app/shared/components/confirm-modal");
        std::fs::create_dir_all(&feat).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(
            feat.join("orders.component.ts"),
            "export class OrdersComponent {}\n",
        )
        .unwrap();
        std::fs::write(
            shared.join("confirm-modal.component.ts"),
            "export class ConfirmModalComponent {\n  handleConfirmSubmit(): void {}\n}\n",
        )
        .unwrap();

        let graph = build_feature_code_graph(&repo, &vault, "src/app/features/orders", &[], &[]).unwrap();
        let loc = localize_bug_with_shared_fallback(
            &repo,
            &graph,
            "Bấm ConfirmModalComponent handleConfirmSubmit bị kẹt",
            "Đóng modal xác nhận",
            "",
            "",
        );
        let hit = loc
            .candidates
            .iter()
            .find(|c| c.rel_path == "src/app/shared/components/confirm-modal/confirm-modal.component.ts")
            .expect("should localize shared component outside feature scope");
        assert!(!hit.matched_lines.is_empty());
        assert!(hit.reasons.iter().any(|r| r.contains("shared/core")));
    }
}
