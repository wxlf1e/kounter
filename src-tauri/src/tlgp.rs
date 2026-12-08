//! TLGP (Tai lieu giai phap) helpers: environment status, unified TLGP prompt, output file listing.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::prompts::{abs_path_list, compile_tlnv_digest, file_list};
use crate::tasks::{screen_dir, task_dir, task_id_of};
use crate::util::{self, js, path_str};

const TLGP_GIT_DELTA_PY: &str = include_str!("scripts/tlgp_git_delta.py");
const TLGP_AUTO_GENERATE_PY: &str = include_str!("scripts/tlgp_auto_generate.py");
const TLGP_LIVE_CAPTURE_MJS: &str = include_str!("scripts/tlgp_live_capture.mjs");

static RE_DOCX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\.docx$").unwrap());
static RE_DOC_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"/document/d/([a-zA-Z0-9_-]+)").unwrap());
static RE_DOC_ID: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-zA-Z0-9_-]{20,}$").unwrap());
static RE_TLGP_FILE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\.(docx|json)$").unwrap());
static RE_SPLIT_BRANCHES: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\r\n,]+").unwrap());
static RE_STORAGE_KEY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(localStorage|sessionStorage)\.(?:getItem|setItem)\(\s*['"]([^'"]{1,80})['"]"#).unwrap());
static RE_HTTP_CALL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\.(get|post|put|patch|delete)\s*(?:<[^>]{0,120}>)?\s*\(\s*[`'"]([^`'"\r\n]{2,160})[`'"]"#).unwrap()
});
static RE_ROUTE_PATH: Lazy<Regex> = Lazy::new(|| Regex::new(r#"path\s*:\s*['"]([^'"]*)['"]"#).unwrap());
static RE_I18N_PIPE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"['"]([a-zA-Z0-9_.-]{3,90})['"]\s*\|\s*translate\b"#).unwrap());
static RE_I18N_CALL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"translate\.(?:instant|get)\(\s*['"]([a-zA-Z0-9_.-]{3,90})['"]"#).unwrap());
static RE_SELECTOR: Lazy<Regex> = Lazy::new(|| Regex::new(r#"selector\s*:\s*['"]([^'"]+)['"]"#).unwrap());
static RE_APP_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r#"<(app-[a-z0-9-]+)\b"#).unwrap());
static RE_SERVICE_IMPORT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"from\s+['"]([^'"]*service[^'"]*)['"]"#).unwrap());
static RE_CLICK_HANDLER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\(click\)\s*=\s*"([a-zA-Z0-9_.$]+)\("#).unwrap());

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

/// `~/.gemini/config/skills/skill_tlgp`
pub fn skill_tlgp_dir() -> PathBuf {
    home().join(".gemini").join("config").join("skills").join("skill_tlgp")
}
pub fn skill_tlgp_path() -> PathBuf {
    skill_tlgp_dir().join("SKILL.md")
}
pub fn skill_tlgp_readme() -> PathBuf {
    skill_tlgp_dir().join("README.md")
}
/// `~/.gemini/config/plugins/gdocs`
pub fn gdocs_plugin_dir() -> PathBuf {
    home().join(".gemini").join("config").join("plugins").join("gdocs")
}
pub fn gdocs_skill_path() -> PathBuf {
    gdocs_plugin_dir().join("skills").join("gdocs").join("SKILL.md")
}

fn python_can_import(bin: &str, code: &str) -> bool {
    std::process::Command::new(bin)
        .args(["-c", code])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Port of `resolveDocxPython`: first python able to `import docx, PIL` ("" if none).
pub fn resolve_docx_python() -> String {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(v) = std::env::var("TLGP_PYTHON_BIN") {
        if !v.is_empty() {
            candidates.push(v);
        }
    }
    candidates.push(path_str(&home().join("tlgp-tools").join(".venv").join("bin").join("python")));
    candidates.push("python3".into());
    candidates
        .into_iter()
        .find(|bin| python_can_import(bin, "import docx, PIL"))
        .unwrap_or_default()
}

fn write_if_changed(path: &Path, content: &str) -> Result<()> {
    let need_write = match std::fs::read_to_string(path) {
        Ok(existing) => existing != content,
        Err(_) => true,
    };
    if need_write {
        std::fs::write(path, content)?;
    }
    Ok(())
}

/// Materializes the complete sibling Auto-TLGP toolkit into `dir`:
/// - `tlgp_auto_generate.py` (orchestrator: unit optimizer, red-box PNG renderer, `.docx`, `spec.json`, preview `.md`)
/// - `tlgp_live_capture.mjs` (zero-dep Chrome CDP headless live screenshot + pixel-exact DOM rect measurer)
/// - `tlgp_git_delta.py` (git branch/component/API delta analyzer for Upgrade mode)
/// - `tlgp_gdocs_push.py` (Google Docs direct publisher)
/// All 4 MUST live in the same directory because `tlgp_auto_generate.py` resolves siblings via `Path(__file__).parent`.
pub fn materialize_tlgp_toolkit(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let auto_py = dir.join("tlgp_auto_generate.py");
    write_if_changed(&auto_py, TLGP_AUTO_GENERATE_PY)?;
    write_if_changed(&dir.join("tlgp_live_capture.mjs"), TLGP_LIVE_CAPTURE_MJS)?;
    write_if_changed(&dir.join("tlgp_git_delta.py"), TLGP_GIT_DELTA_PY)?;
    let _ = crate::tlgp_gdocs::materialize_push_script(dir);
    Ok(auto_py)
}

/// Fast native TLGP status (zero Python subprocesses — all TLGP rendering, .docx & GDocs run in Rust `tlgp-engine`).
pub fn get_tlgp_skill_status() -> Value {
    let gdocs = crate::tlgp_gdocs::get_gdocs_status();
    let gdocs_skill_exists = gdocs_skill_path().exists();
    let gdocs_cli_ready = gdocs.get("gdocsCliReady").and_then(Value::as_bool).unwrap_or(false);
    json!({
        "annotatorInstalled": !crate::annotator::resolve_annotator_bin().is_empty(),
        "skillInstalled": skill_tlgp_path().exists(),
        "skillPath": path_str(&skill_tlgp_path()),
        "readmePath": path_str(&skill_tlgp_readme()),
        "gdocsInstalled": gdocs_skill_exists && gdocs_cli_ready,
        "gdocsSkillPath": path_str(&gdocs_skill_path()),
        "gdocsBin": gdocs["gdocsBin"],
        "gdocsCliReady": gdocs_cli_ready,
        "gdocsAuthenticated": gdocs["gdocsAuthenticated"],
        "gdocsAccount": gdocs["gdocsAccount"],
        "gdocsTokenFile": gdocs["gdocsTokenFile"],
        "gdocsAuthSource": gdocs["gdocsAuthSource"],
        "gdocsAuthError": gdocs["gdocsAuthError"],
        "nativeRustEngine": true,
        "pythonDocxAvailable": true,
        "pythonBin": "native-rust (tlgp-engine)",
        "pillowAvailable": true,
    })
}

/// Port of `extractGoogleDocId(urlOrId)`.
pub fn extract_google_doc_id(url_or_id: &str) -> String {
    let s = url_or_id.trim();
    if s.is_empty() {
        return String::new();
    }
    if let Some(c) = RE_DOC_URL.captures(s) {
        return c[1].to_string();
    }
    if RE_DOC_ID.is_match(s) {
        return s.to_string();
    }
    String::new()
}

fn skill_path_to_use() -> Option<String> {
    let p = skill_tlgp_path();
    if p.exists() {
        Some(path_str(&p))
    } else {
        None
    }
}

fn esc_quotes(s: &str) -> String {
    s.replace('"', "\\\"")
}

fn join_non_empty(parts: Vec<String>) -> String {
    parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Write the bundled `tlgp_git_delta.py` script into `dir` so both Studio and agents can invoke it.
pub fn materialize_git_delta_script(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let script_path = dir.join("tlgp_git_delta.py");
    std::fs::write(&script_path, TLGP_GIT_DELTA_PY.as_bytes())?;
    Ok(script_path)
}

/// Fast Git-only helper (<30ms) that inspects a target branch vs base ref and returns
/// grouped feature directories (`scopes`) so users can pick a branch & click a feature scope pill
/// without typing long file paths manually.
pub fn list_branch_feature_scopes(repo_path: &str, base_ref: &str, target_branch: &str) -> Value {
    let repo = util::resolve_abs(repo_path);
    if repo_path.trim().is_empty() || !repo.is_dir() {
        return json!({
            "ok": true,
            "currentBranch": "",
            "targetBranch": "",
            "baseRef": base_ref,
            "isCheckedOut": true,
            "totalChangedFiles": 0,
            "scopes": [],
        });
    }

    let git_out = |args: &[&str]| -> Option<String> {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .ok()?;
        if !o.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&o.stdout).to_string())
    };

    let current_branch = git_out(&["branch", "--show-current"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let raw_base = if base_ref.trim().is_empty() { "master" } else { base_ref.trim() };
    let mut resolved_base = String::new();
    for cand in [
        raw_base.to_string(),
        format!("origin/{raw_base}"),
        "main".to_string(),
        "origin/main".to_string(),
    ] {
        if git_out(&["rev-parse", "--verify", &cand]).is_some() {
            resolved_base = cand;
            break;
        }
    }
    if resolved_base.is_empty() {
        return json!({
            "ok": true,
            "currentBranch": current_branch,
            "targetBranch": if target_branch.trim().is_empty() { current_branch.clone() } else { target_branch.trim().to_string() },
            "baseRef": raw_base,
            "isCheckedOut": true,
            "totalChangedFiles": 0,
            "scopes": [],
        });
    }

    let req_target = target_branch.trim();
    let is_checked_out = req_target.is_empty() || req_target == "HEAD" || req_target == current_branch;
    let effective_target = if is_checked_out { "HEAD" } else { req_target };
    let display_target = if is_checked_out { current_branch.clone() } else { req_target.to_string() };

    let Some(mb_raw) = git_out(&["merge-base", &resolved_base, effective_target]) else {
        return json!({
            "ok": true,
            "currentBranch": current_branch,
            "targetBranch": display_target,
            "baseRef": resolved_base,
            "isCheckedOut": is_checked_out,
            "totalChangedFiles": 0,
            "scopes": [],
        });
    };
    let merge_base = mb_raw.trim().to_string();

    let mut changed_files: Vec<String> = Vec::new();
    let diff_spec = if is_checked_out {
        merge_base.clone()
    } else {
        format!("{merge_base}..{effective_target}")
    };
    if let Some(out) = git_out(&["-c", "core.quotepath=false", "diff", "--name-only", &diff_spec]) {
        for line in out.lines() {
            let p = line.trim().replace('\\', "/");
            if !p.is_empty() && !changed_files.contains(&p) {
                changed_files.push(p);
            }
        }
    }
    if is_checked_out {
        if let Some(out) = git_out(&["-c", "core.quotepath=false", "ls-files", "--others", "--exclude-standard"]) {
            for line in out.lines() {
                let p = line.trim().replace('\\', "/");
                if !p.is_empty() && !changed_files.contains(&p) {
                    changed_files.push(p);
                }
            }
        }
    }

    // Group UI/code files into clean feature folder scopes
    let mut scope_counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for rel in &changed_files {
        let lower = rel.to_ascii_lowercase();
        if lower.ends_with(".spec.ts") || lower.ends_with(".test.ts") {
            continue;
        }
        let is_code = lower.ends_with(".html")
            || lower.ends_with(".ts")
            || lower.ends_with(".tsx")
            || lower.ends_with(".scss")
            || lower.ends_with(".css")
            || lower.ends_with(".svelte")
            || lower.ends_with(".vue");
        if !is_code {
            continue;
        }
        let segs: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() < 2 {
            continue;
        }
        let dir_segs = &segs[..segs.len() - 1];
        let scope_path = if dir_segs.len() >= 5
            && dir_segs[0] == "src"
            && dir_segs[1] == "app"
            && matches!(dir_segs[2], "features" | "pages" | "modules")
        {
            // e.g. src/app/features/oa-management/employee-management/...
            dir_segs[..5].join("/")
        } else if dir_segs.len() >= 4
            && dir_segs[0] == "src"
            && dir_segs[1] == "app"
            && matches!(dir_segs[2], "features" | "pages" | "modules" | "shared")
        {
            dir_segs[..4].join("/")
        } else if dir_segs.len() >= 3 && dir_segs[0] == "src" && matches!(dir_segs[1], "features" | "pages" | "views" | "modules") {
            dir_segs[..3].join("/")
        } else {
            let take = dir_segs.len().min(3);
            dir_segs[..take].join("/")
        };
        if scope_path.is_empty() || scope_path == "src/assets/i18n" {
            continue;
        }
        *scope_counts.entry(scope_path).or_insert(0) += 1;
    }

    let mut ranked: Vec<(String, usize)> = scope_counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    // Detect duplicate basenames so labels stay unambiguous
    let mut base_freq: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (p, _) in &ranked {
        let leaf = p.rsplit('/').next().unwrap_or(p).to_string();
        *base_freq.entry(leaf).or_insert(0) += 1;
    }

    let scopes: Vec<Value> = ranked
        .into_iter()
        .take(10)
        .map(|(p, cnt)| {
            let parts: Vec<&str> = p.split('/').collect();
            let leaf = parts.last().copied().unwrap_or(p.as_str());
            let label = if base_freq.get(leaf).copied().unwrap_or(0) > 1 && parts.len() >= 2 {
                format!("{}/{}", parts[parts.len() - 2], leaf)
            } else {
                leaf.to_string()
            };
            json!({
                "path": p,
                "label": label,
                "fileCount": cnt,
            })
        })
        .collect();

    json!({
        "ok": true,
        "currentBranch": current_branch,
        "targetBranch": display_target,
        "baseRef": resolved_base,
        "isCheckedOut": is_checked_out,
        "totalChangedFiles": changed_files.len(),
        "scopes": scopes,
    })
}

/// Run native Rust `tlgp_engine::git_delta` against `repo_path` comparing `target_branch` (default `HEAD` + working tree) vs `base_ref`.
pub fn run_git_delta_analysis(
    tasks_dir: &Path,
    task_id: &str,
    repo_path: &str,
    base_ref: &str,
    target_branch: &str,
    scope: &str,
) -> Result<Value> {
    let repo = util::resolve_abs(repo_path);
    if repo_path.trim().is_empty() || !repo.exists() {
        bail!("Thư mục repo không tồn tại: {}", repo.display());
    }
    let tlgp_dir = task_dir(tasks_dir, task_id)?.join("tlgp");
    let _ = materialize_git_delta_script(&tlgp_dir);
    let out_json = tlgp_dir.join("delta_report.json");
    let out_md = tlgp_dir.join("delta_summary.md");
    let base = {
        let b = base_ref.trim();
        if b.is_empty() { "master" } else { b }
    };
    let target = {
        let t = target_branch.trim();
        if t.is_empty() { "HEAD" } else { t }
    };
    let mut parsed = tlgp_engine::git_delta::analyze_git_delta_and_write(
        &repo,
        base,
        target,
        scope.trim(),
        Some(&out_json),
        Some(&out_md),
    )
    .map_err(|e| anyhow!("Phân tích git delta thất bại: {e}"))?;
    if let Some(obj) = parsed.as_object_mut() {
        obj.insert("reportPath".into(), json!(path_str(&out_json)));
        obj.insert("summaryPath".into(), json!(path_str(&out_md)));
        obj.insert("engine".into(), json!("rust"));
    }
    Ok(parsed)
}

fn flatten_i18n_json(val: &Value, prefix: &str, out: &mut std::collections::HashMap<String, String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_i18n_json(v, &next, out);
            }
        }
        Value::String(s) => {
            if !prefix.is_empty() {
                out.insert(prefix.to_string(), s.clone());
            }
        }
        _ => {}
    }
}

fn probe_local_port(port: u16) -> bool {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
    use std::time::Duration;
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

fn parse_url_port(url: &str) -> Option<u16> {
    let after_scheme = url.split("://").nth(1)?;
    let host_port = after_scheme.split('/').next()?;
    let port_str = host_port.rsplit(':').next()?;
    if host_port.contains(':') {
        port_str.parse::<u16>().ok()
    } else if url.starts_with("https://") {
        Some(443)
    } else {
        Some(80)
    }
}

fn parse_diff_scopes(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split([',', '\n', ';']) {
        let cleaned = part.trim().replace('\\', "/").trim_matches('/').to_string();
        if !cleaned.is_empty() && !out.contains(&cleaned) {
            out.push(cleaned);
        }
    }
    out
}

fn derive_scopes_leaf(scopes: &[String]) -> String {
    if scopes.is_empty() {
        return String::new();
    }
    if scopes.len() == 1 {
        return scopes[0].rsplit('/').next().unwrap_or("").to_string();
    }
    let split_all: Vec<Vec<&str>> = scopes.iter().map(|s| s.split('/').collect()).collect();
    let mut common: Vec<&str> = Vec::new();
    let min_len = split_all.iter().map(Vec::len).min().unwrap_or(0);
    for idx in 0..min_len {
        let cand = split_all[0][idx];
        if split_all.iter().all(|v| v[idx] == cand) {
            common.push(cand);
        } else {
            break;
        }
    }
    if let Some(&last) = common.last() {
        if !matches!(last, "src" | "app" | "features" | "pages" | "modules" | "views") {
            return last.to_string();
        }
    }
    scopes[0].rsplit('/').next().unwrap_or("").to_string()
}

/// Zero-LLM fast pre-scanner (< 100ms) that extracts routes, auth localStorage keys,
/// API endpoints (for `mockApis`), component/template inventory, resolved `vi.json` labels,
/// and live devServer probe into `<out_dir>/feature_prescan.md`.
/// Works both on the checked-out working tree AND on any other Git branch via `git show`.
pub fn generate_feature_prescan(
    repo_path: &str,
    target_branch: &str,
    diff_scope: &str,
    live_app_url: &str,
    out_path: &Path,
) -> Option<PathBuf> {
    let repo = util::resolve_abs(repo_path);
    if repo_path.trim().is_empty() || !repo.is_dir() {
        return None;
    }

    let git_out = |args: &[&str]| -> Option<String> {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .ok()?;
        if !o.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&o.stdout).to_string())
    };

    let current_branch = git_out(&["branch", "--show-current"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let req_target = target_branch.trim();
    let is_checked_out = req_target.is_empty() || req_target == "HEAD" || req_target == current_branch;
    let effective_ref = if is_checked_out { "" } else { req_target };

    // Helper: read a repo-relative file from working tree (when checked out) or `git show <ref>:<rel>`
    let read_rel = |rel: &str| -> Option<String> {
        let clean = rel.trim_start_matches('/');
        if is_checked_out {
            std::fs::read_to_string(repo.join(clean)).ok()
        } else {
            let spec = format!("{effective_ref}:{clean}");
            git_out(&["show", &spec])
        }
    };

    // Helper: list files under a repo-relative prefix
    let list_rel_files = |prefix: &str| -> Vec<String> {
        let clean = prefix.trim().trim_matches('/').replace('\\', "/");
        if clean.is_empty() {
            return Vec::new();
        }
        if !is_checked_out {
            if let Some(out) = git_out(&["-c", "core.quotepath=false", "ls-tree", "-r", "--name-only", effective_ref, &clean]) {
                return out
                    .lines()
                    .map(|l| l.trim().replace('\\', "/"))
                    .filter(|l| !l.is_empty())
                    .collect();
            }
            return Vec::new();
        }
        let base_dir = repo.join(&clean);
        if !base_dir.is_dir() {
            return Vec::new();
        }
        let mut stack = vec![base_dir];
        let mut res: Vec<String> = Vec::new();
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    let nm = e.file_name().to_string_lossy().to_string();
                    if nm != "node_modules" && !nm.starts_with('.') {
                        stack.push(p);
                    }
                } else if let Ok(rel) = p.strip_prefix(&repo) {
                    res.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        res.sort();
        res
    };

    let scopes = parse_diff_scopes(diff_scope);
    let clean_scope = scopes.first().cloned().unwrap_or_default();
    let scope_leaves: Vec<String> = scopes
        .iter()
        .filter_map(|s| s.rsplit('/').next().filter(|l| !l.is_empty()).map(str::to_string))
        .collect();
    let scope_leaf = derive_scopes_leaf(&scopes);

    // 1. Live local dev-server fast TCP probe (< 120ms)
    let probe_port = parse_url_port(live_app_url).unwrap_or(4200);
    let server_alive = probe_local_port(probe_port);

    // 2. Load Vietnamese i18n dictionary once
    let mut i18n_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for cand in ["src/assets/i18n/vi.json", "public/assets/i18n/vi.json", "src/i18n/vi.json"] {
        if let Some(raw) = read_rel(cand) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                flatten_i18n_json(&val, "", &mut i18n_map);
                break;
            }
        }
    }

    // 3. Extract matching routes from `app.routes.ts` & all selected scope routing files
    let mut route_hits: Vec<String> = Vec::new();
    let mut route_files = vec!["src/app/app.routes.ts".to_string()];
    for sc in &scopes {
        for f in list_rel_files(sc) {
            if (f.ends_with(".routes.ts") || f.ends_with("-routing.module.ts")) && !route_files.contains(&f) {
                route_files.push(f);
            }
        }
        if let Some(parent_scope) = sc.rsplit_once('/').map(|(p, _)| p) {
            for f in list_rel_files(parent_scope) {
                if (f.ends_with(".routes.ts") || f.ends_with("-routing.module.ts")) && !route_files.contains(&f) {
                    route_files.push(f);
                }
            }
        }
    }
    for rf in &route_files {
        let Some(txt) = read_rel(rf) else { continue };
        let lines: Vec<&str> = txt.lines().collect();
        for (li, line) in lines.iter().enumerate() {
            let matches_scope = if !scope_leaves.is_empty() {
                scope_leaves.iter().any(|leaf| line.contains(leaf.as_str()))
                    || (!scope_leaf.is_empty() && line.contains(&scope_leaf))
            } else {
                line.contains("path:")
            };
            if !matches_scope {
                continue;
            }
            let start = li.saturating_sub(3);
            let end = (li + 3).min(lines.len());
            let snippet = lines[start..end].join(" ");
            for cap in RE_ROUTE_PATH.captures_iter(&snippet) {
                let p = cap[1].trim();
                if !p.is_empty() {
                    let entry = format!("`/{}` (từ `{}`)", p.trim_start_matches('/'), rf);
                    if !route_hits.contains(&entry) && route_hits.len() < 12 {
                        route_hits.push(entry);
                    }
                }
            }
        }
    }

    // 4. Extract Auth & Permission localStorage/sessionStorage keys (for `initStorage`)
    let mut local_keys: Vec<String> = Vec::new();
    let mut session_keys: Vec<String> = Vec::new();
    let mut auth_files = list_rel_files("src/app/core/auth");
    auth_files.push("src/app/shared/services/permission.service.ts".into());
    auth_files.push("src/app/shared/guards/permission.guard.ts".into());
    for af in &auth_files {
        if af.ends_with(".spec.ts") {
            continue;
        }
        let Some(txt) = read_rel(af) else { continue };
        for cap in RE_STORAGE_KEY.captures_iter(&txt) {
            let kind = &cap[1];
            let key = cap[2].to_string();
            if kind == "localStorage" {
                if !local_keys.contains(&key) && local_keys.len() < 16 {
                    local_keys.push(key);
                }
            } else if !session_keys.contains(&key) && session_keys.len() < 10 {
                session_keys.push(key);
            }
        }
    }

    // 5. Scan scope files across all selected screen paths: components, child modals/drawers, click handlers, i18n labels, API endpoints for mockApis
    let mut scope_files: Vec<String> = Vec::new();
    for sc in &scopes {
        for f in list_rel_files(sc) {
            if !scope_files.contains(&f) {
                scope_files.push(f);
            }
        }
    }
    scope_files.sort();
    let mut api_endpoints: Vec<String> = Vec::new();
    let mut imported_services: Vec<String> = Vec::new();
    let mut comp_summaries: Vec<String> = Vec::new();
    let mut resolved_i18n: Vec<(String, String)> = Vec::new();
    let mut seen_i18n: std::collections::HashSet<String> = std::collections::HashSet::new();

    for rel in &scope_files {
        let lower = rel.to_ascii_lowercase();
        if lower.ends_with(".spec.ts") || lower.ends_with(".test.ts") {
            continue;
        }
        if !(lower.ends_with(".ts") || lower.ends_with(".html")) {
            continue;
        }
        let Some(txt) = read_rel(rel) else { continue };

        // Collect i18n keys -> Vietnamese text
        for re in [&*RE_I18N_PIPE, &*RE_I18N_CALL] {
            for cap in re.captures_iter(&txt) {
                let k = cap[1].to_string();
                if seen_i18n.insert(k.clone()) {
                    if let Some(vi) = i18n_map.get(&k) {
                        if resolved_i18n.len() < 60 {
                            resolved_i18n.push((k, vi.clone()));
                        }
                    }
                }
            }
        }

        // Collect API endpoints & imported shared services
        if lower.ends_with(".ts") {
            for cap in RE_HTTP_CALL.captures_iter(&txt) {
                let ep = format!("{} {}", cap[1].to_ascii_uppercase(), cap[2].trim());
                if !api_endpoints.contains(&ep) && api_endpoints.len() < 25 {
                    api_endpoints.push(ep);
                }
            }
            for cap in RE_SERVICE_IMPORT.captures_iter(&txt) {
                let imp = cap[1].trim();
                let resolved_imp = if let Some(rest) = imp.strip_prefix("@/") {
                    format!("src/{rest}.ts")
                } else if imp.starts_with("src/") {
                    format!("{imp}.ts")
                } else {
                    String::new()
                };
                if !resolved_imp.is_empty() && !imported_services.contains(&resolved_imp) {
                    imported_services.push(resolved_imp);
                }
            }
            if let Some(sel) = RE_SELECTOR.captures(&txt).map(|c| c[1].to_string()) {
                let short_rel = rel.strip_prefix(&clean_scope).unwrap_or(rel).trim_start_matches('/');
                comp_summaries.push(format!("- `{short_rel}` (selector: `<{sel}>`)"));
            }
        } else if lower.ends_with(".html") {
            let mut tags: Vec<String> = Vec::new();
            for cap in RE_APP_TAG.captures_iter(&txt) {
                let t = cap[1].to_string();
                if !tags.contains(&t) && tags.len() < 10 {
                    tags.push(t);
                }
            }
            let mut clicks: Vec<String> = Vec::new();
            for cap in RE_CLICK_HANDLER.captures_iter(&txt) {
                let fn_name = cap[1].to_string();
                if !clicks.contains(&fn_name) && clicks.len() < 12 {
                    clicks.push(fn_name);
                }
            }
            let short_rel = rel.strip_prefix(&clean_scope).unwrap_or(rel).trim_start_matches('/');
            let mut parts: Vec<String> = Vec::new();
            if !tags.is_empty() {
                parts.push(format!("child components: {}", tags.iter().map(|t| format!("<{t}>")).collect::<Vec<_>>().join(", ")));
            }
            if !clicks.is_empty() {
                parts.push(format!("click handlers: {}", clicks.join(", ")));
            }
            if !parts.is_empty() {
                comp_summaries.push(format!("- `{short_rel}` -> {}", parts.join(" | ")));
            }
        }
    }

    // Also scan imported shared services (e.g. imployee.service.ts) for exact API URLs to put in `mockApis`
    for srv_rel in imported_services.iter().take(6) {
        let Some(txt) = read_rel(srv_rel) else { continue };
        for cap in RE_HTTP_CALL.captures_iter(&txt) {
            let ep = format!("{} {}", cap[1].to_ascii_uppercase(), cap[2].trim());
            if !api_endpoints.contains(&ep) && api_endpoints.len() < 25 {
                api_endpoints.push(ep);
            }
        }
    }

    // Build compact markdown digest (<= 14 KB)
    let mut md: Vec<String> = vec![
        "# TLGP Feature Pre-Scan Digest (Zero-LLM Auto-Extracted)".into(),
        format!(
            "- **Git branch:** `{}` (repo dang checkout: `{}`{})",
            if is_checked_out { current_branch.as_str() } else { effective_ref },
            current_branch,
            if is_checked_out { " — khop nhanh, dung truc tiep" } else { " — KHAC NHANH, dung git worktree tam" }
        ),
        format!(
            "- **Pham vi tinh nang (`diffScope`):** `{}` ({} file)",
            if clean_scope.is_empty() { "(toan nhanh)" } else { clean_scope.as_str() },
            scope_files.len()
        ),
        format!(
            "- **Local Dev Server (port {probe_port}):** {}",
            if server_alive && is_checked_out {
                format!("DANG CHAY SAN tai `http://localhost:{probe_port}` -> TAI SU DUNG NGAY (khong can khoi dong ng serve moi!)")
            } else {
                "Chua chay (hoac khac nhanh) -> dung `devServer.command: \"npx ng serve --port 4299\"` trong `capture_plan.json`".to_string()
            }
        ),
        String::new(),
    ];

    if !route_hits.is_empty() {
        md.push("## Routes lien quan".into());
        for r in &route_hits {
            md.push(format!("- {r}"));
        }
        md.push(String::new());
    }

    if !local_keys.is_empty() || !session_keys.is_empty() {
        md.push("## Khoa Storage cho `initStorage` (vuot Auth/Permission Guard)".into());
        if !local_keys.is_empty() {
            md.push(format!(
                "- `localStorage`: {}",
                local_keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
            ));
        }
        if !session_keys.is_empty() {
            md.push(format!(
                "- `sessionStorage`: {}",
                session_keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
            ));
        }
        md.push(String::new());
    }

    if !api_endpoints.is_empty() {
        md.push("## Endpoints can gia lap trong `mockApis` (CHI DUNG DE CHUP LIVE APP, KHONG XUAT VAO TLGP)".into());
        for ep in &api_endpoints {
            md.push(format!("- `{ep}`"));
        }
        md.push(String::new());
    }

    if !comp_summaries.is_empty() {
        md.push("## Danh sach Component & Template trong `diffScope`".into());
        for c in comp_summaries.iter().take(40) {
            md.push(c.clone());
        }
        md.push(String::new());
    }

    if !resolved_i18n.is_empty() {
        md.push("## Nhan tieng Viet da giai ma tu `vi.json`".into());
        for (k, v) in &resolved_i18n {
            let clean_v = v.replace('\n', " ");
            md.push(format!("- `{k}`: \"{clean_v}\""));
        }
        md.push(String::new());
    }

    let content = md.join("\n");
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_path, content.as_bytes()).ok()?;
    Some(out_path.to_path_buf())
}

/// Port of the unified `buildTlgpPrompt(task, options)` (`action: annotator | plan | compile`).
pub fn build_tlgp_prompt(tasks_dir: &Path, task: &Value, options: &Value) -> Result<String> {
    let id = task_id_of(task);
    let opt = |k: &str| options.get(k);
    let action = match opt("action").and_then(Value::as_str) {
        Some("annotator") => "annotator",
        Some("plan") => "plan",
        _ => "compile",
    };
    let screens: Vec<Value> = task.get("screens").and_then(Value::as_array).cloned().unwrap_or_default();
    let screen_id = if js::truthy(opt("screenId")) {
        opt("screenId").cloned()
    } else {
        screens.first().and_then(|s| s.get("id")).cloned()
    };
    let screen: Option<Value> = screens
        .iter()
        .find(|s| s.get("id").is_some() && s.get("id") == screen_id.as_ref())
        .or_else(|| screens.first())
        .cloned();
    let section_prefix = {
        let s = js::or_str(opt("sectionPrefix"), "1.4").trim().to_string();
        if s.is_empty() { "1.4".to_string() } else { s }
    };
    let section_title = js::or_str(opt("sectionTitle"), "").trim().to_string();
    let module_title = {
        let explicit = js::or_str(opt("moduleTitle"), "").trim().to_string();
        if explicit.is_empty() {
            js::trim_str(task.get("title"))
        } else {
            explicit
        }
    };
    let prev_doc_ref = js::or_str(opt("prevDocRef"), "").trim().to_string();
    let target_doc_url = js::or_str(opt("targetDocUrl"), "").trim().to_string();
    let (target_doc_id, url_tab_id) = crate::tlgp_gdocs::extract_google_doc_target(&target_doc_url);
    let target_tab_id = {
        let explicit = crate::tlgp_gdocs::normalize_google_doc_tab_id(&js::or_str(opt("targetTabId"), ""));
        if explicit.is_empty() { url_tab_id } else { explicit }
    };
    let gdocs_insert_mode = match js::or_str(opt("gdocsInsertMode"), "upsert_module").trim() {
        "replace_section" => "replace_section",
        "append_section" => "append_section",
        "append" => "append",
        _ => "upsert_module",
    };
    let number_headings = opt("numberHeadings") == Some(&Value::Bool(true));
    let gdocs_create_backup = opt("gdocsCreateBackup") == Some(&Value::Bool(true));
    let tlgp_mode = match js::or_str(opt("tlgpMode"), "full").trim() {
        "upgrade" => "upgrade",
        _ => "full",
    };
    let diff_base = {
        let s = js::or_str(opt("diffBase"), "master").trim().to_string();
        if s.is_empty() { "master".to_string() } else { s }
    };
    let target_branch = js::or_str(opt("targetBranch"), "").trim().to_string();
    let diff_scope = js::or_str(opt("diffScope"), "").trim().to_string();
    let diff_scopes = parse_diff_scopes(&diff_scope);
    let capture_mode = match js::or_str(opt("captureMode"), "auto").trim().to_ascii_lowercase().as_str() {
        "live" => "live",
        "figma" => "figma",
        _ => "auto",
    };
    let live_app_url = js::or_str(opt("liveAppUrl"), "").trim().to_string();
    let live_login_hint = js::or_str(opt("liveLoginHint"), "").trim().to_string();
    let auto_mode = opt("autoMode") == Some(&Value::Bool(true));
    let fast_mode = opt("fastMode").and_then(Value::as_bool).unwrap_or(true);
    let mut branches: Vec<String> = RE_SPLIT_BRANCHES
        .split(&js::or_str(opt("branches"), ""))
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty())
        .collect();
    if !target_branch.is_empty() && !branches.contains(&target_branch) {
        branches.insert(0, target_branch.clone());
    }

    let screen_name = screen.as_ref().and_then(|s| s.get("name"));
    let has_repo_path = !js::trim_str(task.get("repoPath")).is_empty();
    let branch_live_target =
        auto_mode && capture_mode != "figma" && (has_repo_path || !target_branch.is_empty() || !diff_scope.is_empty());
    let scope_leaf = derive_scopes_leaf(&diff_scopes);
    let slug_src = if auto_mode && capture_mode != "figma" {
        if !scope_leaf.is_empty() {
            scope_leaf.clone()
        } else if !target_branch.is_empty() {
            target_branch.clone()
        } else if !module_title.is_empty() {
            module_title.clone()
        } else if js::truthy(screen_name) {
            js::or_str(screen_name, "")
        } else {
            js::or_str(task.get("title"), "")
        }
    } else if js::truthy(screen_name) {
        js::or_str(screen_name, "")
    } else {
        js::or_str(task.get("title"), "")
    };
    let default_out_dir = path_str(
        &task_dir(tasks_dir, &id)?
            .join("tlgp")
            .join(util::sanitize_slug(&slug_src, "screen")),
    );
    let raw_output = if js::truthy(opt("outputPath")) {
        js::or_str(opt("outputPath"), "")
    } else {
        js::or_str(opt("outputDir"), "")
    }
    .trim()
    .to_string();
    let is_docx_target = RE_DOCX.is_match(&raw_output);
    let export_dir = if is_docx_target || raw_output.is_empty() {
        default_out_dir.clone()
    } else {
        raw_output.clone()
    };
    let docx_out_path = if is_docx_target { raw_output.clone() } else { String::new() };
    let extra_note = js::or_str(opt("extraNote"), "").trim().to_string();

    let s_dir = match &screen {
        Some(s) => Some(screen_dir(tasks_dir, &id, &js::tpl(s.get("id")))?),
        None => None,
    };
    let opt_img = js::trim_str(opt("imagePath"));
    let ref_png_path = if !opt_img.is_empty() {
        opt_img
    } else {
        s_dir.as_ref().map(|d| path_str(&d.join("reference.png"))).unwrap_or_default()
    };
    let ir_path = s_dir.as_ref().map(|d| path_str(&d.join("design-ir.json"))).unwrap_or_default();
    let digest_path = path_str(&compile_tlnv_digest(tasks_dir, task)?);
    let tlnv_list = abs_path_list(task, "tlnvFiles", "(Chua co file TLNV)");
    let api_list = abs_path_list(task, "apiFiles", "(Chua co file API)");
    let branch_block = if branches.is_empty() {
        "  (Chua chi dinh branch cu the — kiem tra nhanh hien tai va working tree trong repo)".to_string()
    } else {
        branches
            .iter()
            .enumerate()
            .map(|(i, b)| format!("  {}. {}", i + 1, b))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let skill_path = skill_path_to_use();
    let skill_ref_line = match &skill_path {
        Some(sp) => format!("1. Tham khao quy chuan noi dung / git branch / Google Docs tai `{sp}` (neu co MCP `tlgp-tools` thi co the tham khao them `tlgp://spec/writing-guide`; LUU Y: KHONG xuat phan API / bang 6 cot API vao output TLGP)."),
        None => "1. Tuan thu dung quy chuan TLGP Viettel OA duoc liet ke duoi day (Bottom-Up, toi da hoa <= 20 don vi/component, Times New Roman, bang 7 cot / bang 2 cot tuong tac — KHONG xuat phan API).".to_string(),
    };
    let task_title = js::tpl(task.get("title"));
    let display_name = if branch_live_target {
        if !module_title.is_empty() {
            module_title.clone()
        } else if !scope_leaf.is_empty() {
            scope_leaf.clone()
        } else if !target_branch.is_empty() {
            target_branch.clone()
        } else {
            task_title.clone()
        }
    } else if js::truthy(screen_name) {
        js::tpl(screen_name)
    } else {
        task_title.clone()
    };

    if action == "annotator" {
        return Ok([
            "Su dung MCP server `tlgp-tools` de mo cong cu khoanh vung giao dien TLGP.".to_string(),
            "1. Truoc tien doc resource `tlgp://spec/workflow` tu MCP `tlgp-tools`.".to_string(),
            if !ref_png_path.is_empty() {
                format!(
                    "2. Goi tool `launch_annotator` voi `path: \"{ref_png_path}\"` de mo anh man hinh \"{display_name}\"."
                )
            } else {
                "2. Goi tool `launch_annotator` de mo giao dien Annotator.".to_string()
            },
            "3. Thong bao ngan gon cho user khi Annotator da san sang de user khoanh box va danh so component roi luu lai.".to_string(),
        ]
        .join("\n"));
    }

    let route_hint = screen.as_ref().and_then(|s| s.get("routeHint"));
    let has_tlnv = !file_list(task, "tlnvFiles").is_empty();
    let tlnv_note = js::trim_str(task.get("tlnvNote"));
    let api_note = js::trim_str(task.get("apiNote"));
    let upgrade_mode_block = if tlgp_mode == "upgrade" {
        let tlgp_dir = task_dir(tasks_dir, &id)?.join("tlgp");
        let delta_md_path = tlgp_dir.join("delta_summary.md");
        let delta_json_path = tlgp_dir.join("delta_report.json");
        let delta_script = materialize_git_delta_script(&tlgp_dir).ok();
        let mut lines = vec![
            format!("=== CHE DO TLGP NANG CAP (DELTA-ONLY SO VOI NHANH `{diff_base}`) ==="),
            format!("   - TUYET DOI CHI VIET NHUNG THAY DOI SO VOI NHANH GOC `{diff_base}` (KHONG viet lai cac thanh phan/cot bang/modal cu khong thay doi)."),
            "   - Component THEM MOI (khong ton tai tren base): boc tach & danh so 100% thanh phan theo quy tac toi da hoa <= 20 don vi.".into(),
            "   - Component / Man hinh CHINH SUA: CHI khoanh box do & mo ta cac thanh phan UI/cot bang/nut bam/thong bao MOI THEM hoac THAY DOI; gan nhan `[Thêm mới]` / `[Nâng cấp]` vao cot Mo ta va ghi 1 dong `Phạm vi nâng cấp:` ngay duoi `Vai trò nghiệp vụ:`.".into(),
            "   - Component KHONG DOI (vd popup/cot cu khong sua): LOAI BO HOAN TOAN khoi TLGP nang cap.".into(),
            "   - LUONG TUONG TAC & LOGIC: Mo ta day du cac luong tuong tac nghiep vu BA thay doi trong bang 2 cot (`interactions[]`); KHONG xuat phan chi tiet API / bang 6 cot API vao output TLGP (`apis: []`).".into(),
        ];
        if !diff_scope.is_empty() {
            lines.push(format!("   - Pham vi thu muc tinh nang: `{diff_scope}`"));
        }
        if delta_json_path.is_file() {
            lines.push(format!(
                "   - Bao cao Git Delta da phan tich san: `{}` (tom tat: `{}`)",
                path_str(&delta_json_path),
                path_str(&delta_md_path)
            ));
        } else if let Some(sp) = delta_script {
            let scope_flag = if diff_scope.is_empty() {
                String::new()
            } else {
                format!(" --scope \"{}\"", esc_quotes(&diff_scope))
            };
            let target_flag = if target_branch.is_empty() {
                String::new()
            } else {
                format!(" --target \"{}\"", esc_quotes(&target_branch))
            };
            lines.push(format!(
                "   - Chay script phan tich delta truoc khi lap bang: `python3 \"{}\" --repo \"{}\" --base \"{diff_base}\"{target_flag}{scope_flag}`",
                path_str(&sp),
                esc_quotes(&js::tpl(task.get("repoPath")))
            ));
        }
        lines.join("\n")
    } else {
        String::new()
    };
    let intro_line = if auto_mode {
        "Su dung QUY TRINH TU DONG CHUP ANH LIVE DOM + DANH SO + SINH TLGP CHUAN VIETTEL OA (Kounter Auto-TLGP Engine + `skill_tlgp` / `format.md`).".to_string()
    } else {
        "Su dung QUY TRINH HOP NHAT TLGP 1 (Annotator tich hop) + FORMAT TLGP 2 (`skill_tlgp` / `format.md`).".to_string()
    };
    let numbering_rule_line = if auto_mode && capture_mode != "figma" {
        "   - BUOC CHUP ANH & DANH SO TU DONG BANG LIVE APP THAT (BAT BUOC): Chay ung dung that cua dung nhanh Git dich qua `tlgp_live_capture.mjs` (tu dong bat `devServer` + tiem `initStorage` vuot auth + `mockApis` gia lap du lieu cho fetch/XHR + `autoWidenSelector` chup du cot bang) de chup DA TRANG THAI (man hinh chinh, bang rong, thanh thao tac, bo loc, popup/modal), sau do ve khung do `#EE0033` + badge tranh de chu bang `tlgp_auto_generate.py` (TUYET DOI KHONG bat user khoanh tay Annotator, va TUYET DOI KHONG luoi bo qua Live App de cat tu 1 anh Figma tinh hay lay nham anh cua tinh nang khac).".to_string()
    } else if auto_mode {
        "   - BUOC DANH SO TU DONG TU ANH TINH / FIGMA: Ve khung do `#EE0033` + badge tranh de chu bang `tlgp_auto_generate.py` (TUYET DOI KHONG bat user khoanh tay Annotator).".to_string()
    } else {
        "   - BUOC DANH SO CHI DUNG TLGP 1 ANNOTATOR: toan bo khung box va so STT (1, 2, 3...) tren anh lay truc tiep tu workspace Annotator (`annotated/`), KHONG tu ve lai anh bang Pillow.".to_string()
    };
    let shared_context = join_non_empty(vec![
        intro_line,
        skill_ref_line,
        upgrade_mode_block,
        "2. NGUYEN TAC BAT BUOC:".into(),
        if diff_scopes.is_empty() {
            String::new()
        } else if diff_scopes.len() == 1 {
            format!(
                "   - GIOI HAN PHAM VI TUYET DOI (`diffScope`): CHI viet TLGP cho DUNG tinh nang/man hinh nam trong thu muc `{}`! Tieu de Phan he (`moduleTitle` = \"{}\") CHI la ten tieu de muc cha (Heading 3) trong file Word/Docs — TUYET DOI KHONG mo rong viet cho cac man hinh/tinh nang khac cung phan he (khong thuoc `{}`).",
                diff_scopes[0],
                if module_title.is_empty() { "mac dinh" } else { module_title.as_str() },
                diff_scopes[0],
            )
        } else {
            let numbered = diff_scopes
                .iter()
                .enumerate()
                .map(|(i, s)| format!("     {}. `{s}`", i + 1))
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "   - GIOI HAN PHAM VI DA MAN HINH (`diffScope` — {} duong dan tren cung nhanh): Viet 1 tai lieu TLGP thong nhat bao phu DAY DU tat ca cac man hinh nam trong {} thu muc sau (moi man hinh co muc/anh chup & bang mo ta rieng theo dung thu tu):\n{numbered}\n     Tieu de Phan he (`moduleTitle` = \"{}\") la muc cha chung — KHONG mo rong ra cac man hinh khac nam ngoai danh sach tren.",
                diff_scopes.len(),
                diff_scopes.len(),
                if module_title.is_empty() { "mac dinh" } else { module_title.as_str() },
            )
        },
        numbering_rule_line,
        "   - OUTPUT THEO FORMAT TLGP CHUAN (`skill_tlgp`):".into(),
        "     * Tieu de Heading 2 / Heading 3 / Heading 4 / Heading 5 KHONG danh so cung trong text de file Google Docs / Word goc tu dong danh so (Times New Roman Bold Black #000000). Trinh bay theo thu tu Bottom-Up (Component con -> Khoi cha -> Man hinh tong o cuoi cung).".into(),
        "     * QUY TAC TOI DA HOA DON VI <= 20 / COMPONENT: chia chi tiet nhat co the de dat so luong don vi cao nhat nhung KHONG vuot qua 20 don vi/component. `Divider` (duong ke phan tach) uu tien thap nhat (them neu tong <= 20, bo qua neu vuot 20). Neu component nhieu field (> 20) thi gop Label + Input thanh 1 `TextField` hoac tach Component con.".into(),
        "     * Phan 1 (`Thông tin chung về chức năng`): dung 1 dong **Vai trò nghiệp vụ:** (`description`), khong chen bang 2x2 va khong bat buoc dong Vi tri man hinh.".into(),
        "     * Phan 2 (`Mô tả các thành phần trên màn hình`): anh da danh so STT, bang 7 cot `STT | Tên | Loại Control | Bắt buộc | Độ dài tối đa | Chỉnh sửa | Mô tả` (DIEN DAY DU `Có`/`Không` cho MOI dong; Loai Control chuan: Text, TextField, Button, Checkbox, Tabbar, Select, Datepicker, Switch, Radio, Table, Icon, Image, Divider, Card, Component).".into(),
        "     * Phan 3 (`Xử lý luồng sự kiện tương tác`): CHI gom bang 2 cot `Hành động của tác nhân | Phản ứng của hệ thống` viet theo ngon ngu nghiep vu BA (goi dung ten control trong bang 7 cot, neu ro validation, loi inline/toast va cac nhanh/tab phu). TUYET DOI KHONG xuat phan API / bang 6 cot tham so API / Request-Response vao output TLGP (de `apis: []`; chi doc service API trong code de hieu nghiep vu va gia lap `mockApis` khi chup Live App).".into(),
        "3. Thong tin dau vao:".into(),
        format!("- Ten tinh nang: {task_title}"),
        if branch_live_target {
            "- Nguon su that (SOURCE OF TRUTH): CODE THUC TE tren nhanh Git dich + giao dien Live App chay truc tiep tu nhanh do (BO QUA cac man hinh Figma cu dinh kem trong task neu khong khop nhanh Git dang chon).".to_string()
        } else {
            match &screen {
                Some(s) => format!(
                    "- Man hinh dang viet TLGP: {} (route: {})",
                    js::tpl(s.get("name")),
                    js::or_str(route_hint, "chua ro")
                ),
                None => String::new(),
            }
        },
        if live_app_url.is_empty() { String::new() } else { format!("- URL Live App local: {live_app_url}") },
        if live_login_hint.is_empty() { String::new() } else { format!("- Ghi chu dang nhap / trang thai Live App: {live_login_hint}") },
        if branch_live_target || ref_png_path.is_empty() { String::new() } else { format!("- Anh chup man hinh: {ref_png_path}") },
        if branch_live_target || ir_path.is_empty() { String::new() } else { format!("- Layout IR Figma: {ir_path}") },
        format!("- Repo code thuc te: {}", js::tpl(task.get("repoPath"))),
        if target_branch.is_empty() {
            String::new()
        } else {
            format!("- Nhanh Git dich viet TLGP: `{target_branch}` (so voi nhanh goc `{diff_base}`)")
        },
        if diff_scope.is_empty() {
            String::new()
        } else {
            format!("- Pham vi thu muc tinh nang can viet TLGP: `{diff_scope}`")
        },
        format!("- Git branches can tong hop:\n{branch_block}"),
        if prev_doc_ref.is_empty() {
            String::new()
        } else {
            format!("- TLGP ky truoc / tai lieu tham khao (tranh viet trung delta): {prev_doc_ref}")
        },
        if has_tlnv {
            format!("- TLNV Digest:\n{digest_path}\n{tlnv_list}")
        } else {
            format!("- File TLNV:\n{tlnv_list}")
        },
        if tlnv_note.is_empty() { String::new() } else { format!("- Ghi chu TLNV: {tlnv_note}") },
        format!("- Tai lieu API (chi tham khao nghiep vu / mock Live App, KHONG xuat vao output TLGP):\n{api_list}"),
        if api_note.is_empty() { String::new() } else { format!("- Ghi chu API: {api_note}") },
        if section_title.is_empty() {
            String::new()
        } else {
            format!("- Tieu de Muc (Heading 2, khong danh so): {section_title}")
        },
        if module_title.is_empty() {
            String::new()
        } else {
            format!("- Tieu de Phan he (Heading 3, khong danh so): {module_title}")
        },
        if target_doc_url.is_empty() {
            String::new()
        } else {
            format!(
                "- File Google Docs dich den: {target_doc_url} (DOC_ID={}, muc can chen: {section_prefix})",
                if target_doc_id.is_empty() { "trich xuat tu URL" } else { target_doc_id.as_str() }
            )
        },
        format!("- Thu muc scaffold Annotator: {export_dir}"),
        if docx_out_path.is_empty() { String::new() } else { format!("- File .docx dich den: {docx_out_path}") },
    ]);

    let annotator_url = task.get("tlgpAnnotatorUrl");
    let has_ann_url = js::truthy(annotator_url);
    let ann_url = js::or_str(annotator_url, "");
    let embedded_ready = opt("embeddedReady") == Some(&Value::Bool(true));
    let embedded_export_dir = {
        let s = js::or_str(opt("embeddedExportDir"), "").trim().to_string();
        if s.is_empty() { export_dir.clone() } else { s }
    };

    if action == "plan" {
        let step_inspect = if embedded_ready {
            format!(
                "- Cong cu TLGP tich hop trong app DA XUAT SAN `{embedded_export_dir}/spec.json` cung anh danh so (`annotated/`) va anh crop (`raw/`). Doc truc tiep `{embedded_export_dir}/spec.json` (KHONG can goi `launch_annotator` hay `connect_to_annotator`)."
            )
        } else if has_ann_url {
            format!("Ket noi `connect_to_annotator(url=\"{ann_url}\")` (hoac kiem tra workspace Annotator dang mo) de doc danh sach component da khoanh va danh so.")
        } else {
            "Kiem tra anh + Figma + Git branches (neu Annotator da mo thi ket noi doc box).".to_string()
        };
        return Ok(join_non_empty(vec![
            shared_context,
            String::new(),
            "=== CHE DO LAP PLAN (CHUA SUA CODE HAY TAO FILE .docx / DOCS) ===".into(),
            if embedded_ready {
                step_inspect
            } else {
                format!("- {step_inspect}")
            },
            "- Phan tich nhánh git (`git merge-base master <branch>`, `git diff`), HTML/TS/`src/assets/i18n/vi.json`, TLNV, API.".into(),
            format!(
                "- Trinh bay Plan chi tiet: cau truc Heading (H2 -> H3 -> H4 -> 3 muc H5 khong danh so), danh sach control theo bang <= 20 dong (canh bao neu component nao > 20 item can tach tren Annotator), noi dung Vai tro nghiep vu / Luong tuong tac (KHONG gom phan API), va ke hoach xuat `.docx`{}",
                if target_doc_url.is_empty() { "." } else { " + cap nhat Google Docs dich." }
            ),
            if extra_note.is_empty() { String::new() } else { format!("Yeu cau bo sung: {extra_note}") },
        ]));
    }

    let scaffold_args = vec![
        format!("output_dir=\"{export_dir}\""),
        format!("section_prefix=\"{section_prefix}\""),
        if section_title.is_empty() { String::new() } else { format!("section_title=\"{}\"", esc_quotes(&section_title)) },
        if module_title.is_empty() { String::new() } else { format!("module_title=\"{}\"", esc_quotes(&module_title)) },
        if js::truthy(route_hint) {
            format!(
                "screen_location=\"{}\"",
                esc_quotes(&format!("{} ({})", js::tpl(screen_name), js::tpl(route_hint)))
            )
        } else {
            String::new()
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(", ");

    let active_export_dir = if embedded_ready { &embedded_export_dir } else { &export_dir };
    let spec_path = path_str(&util::normalize_path(&Path::new(active_export_dir).join("spec.json")));
    let gdocs_step = if target_doc_url.is_empty() {
        String::new()
    } else {
        let doc_id_disp = if target_doc_id.is_empty() { "<trich xuat tu URL>" } else { target_doc_id.as_str() };
        let gdocs_script_path = path_str(&util::normalize_path(&tasks_dir.join(&id).join("tlgp").join("tlgp_gdocs_push.py")));
        let _ = crate::tlgp_gdocs::materialize_push_script(&tasks_dir.join(&id).join("tlgp"));
        let tab_flag = if target_tab_id.is_empty() {
            String::new()
        } else {
            format!(" --tab \"{}\"", esc_quotes(&target_tab_id))
        };
        let multi_specs_gdocs = opt("embeddedSpecs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let specs_arg = if embedded_ready && multi_specs_gdocs.len() > 1 {
            multi_specs_gdocs
                .iter()
                .filter_map(|item| item.get("specPath").and_then(Value::as_str))
                .map(|p| format!("\"{}\"", esc_quotes(p)))
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            format!("\"{}\"", esc_quotes(&spec_path))
        };
        let py_for_gdocs = {
            let p = resolve_docx_python();
            if p.is_empty() { "python3".to_string() } else { p }
        };
        [
            format!("7. CAP NHAT THANG LEN FILE GOOGLE DOCS DICH DEN ({target_doc_url}):"),
            format!(
                "   - Doc huong dan `{}`{}.",
                path_str(&gdocs_skill_path()),
                skill_path.as_deref().map(|sp| format!(" va ky thuat Muc 3 & Muc 4 trong `{sp}`")).unwrap_or_default()
            ),
            format!("   - Su dung DOC_ID = \"{doc_id_disp}\" (Tab = \"{}\", Mode = {gdocs_insert_mode}) voi lenh `gdocs` bare trong PATH (KHONG tro thang binary trong `bin/` hay bypass OAuth).", if target_tab_id.is_empty() { "mac dinh" } else { target_tab_id.as_str() }),
            format!(
                "   - CACH NHANH VA CHUAN XAC NHAT (Zero Index Drift — giu HEADING_2/3/4/5, `indentStart: 0 PT`, bang 7 cot/2 cot reverse order, chen anh trong `annotated/`, `auto-fit-tables --target-width 450`): sau khi dien xong `{spec_path}` (khong con TODO), chay:\n     `\"{}\" \"{gdocs_script_path}\" --doc-id \"{doc_id_disp}\"{tab_flag} --mode {gdocs_insert_mode} --section-prefix \"{}\" --section-title \"{}\" --module-title \"{}\" --number-headings {} --specs {specs_arg}`",
                esc_quotes(&py_for_gdocs),
                esc_quotes(&section_prefix),
                esc_quotes(&section_title),
                esc_quotes(&module_title),
                if number_headings { "true" } else { "false" },
            ),
            "   - Script tu dong kiem tra dinh dang Google Docs native (`readonly dump-body` trong Muc 1.4). Neu Google Drive bao Office file `.docx` thi DUNG lai va nhac user mo Drive -> File -> Lưu dưới dạng Google Tài liệu (`Save as Google Docs`).".to_string(),
            "   - Neu `gdocs` bao can sign-in / chua dang nhap, DUNG lai va bao ro cho user sign-in plugin `gdocs` (hoac bam 'Đăng nhập gdocs' trong app) — TUYET DOI KHONG bypass.".to_string(),
            format!("   - Kiem tra lai outline bang `gdocs readonly toc \"{doc_id_disp}\"{tab_flag}` sau khi day xong."),
        ]
        .join("\n")
    };

    if embedded_ready {
        let py_bin = {
            let p = resolve_docx_python();
            if p.is_empty() { "python3".to_string() } else { p }
        };
        let multi_specs = opt("embeddedSpecs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let bridge_port = opt("bridgePort").and_then(Value::as_u64).unwrap_or(4789);
        if multi_specs.len() > 1 {
            let specs_block = multi_specs
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let nm = js::or_str(item.get("name"), "Màn hình");
                    let ed = js::or_str(item.get("exportDir"), "");
                    let sp = js::or_str(item.get("specPath"), "");
                    format!("   {}. {} -> spec: `{}` | raw: `{}/raw/` | annotated: `{}/annotated/`", i + 1, nm, sp, ed, ed)
                })
                .collect::<Vec<_>>()
                .join("\n");
            let bridge_compile = format!(
                "curl -s -X POST http://127.0.0.1:{bridge_port}/api/tasks/{id}/tlgp-compile-docx -H 'Content-Type: application/json' -d '{{\"scope\":\"all\",\"autoFillDefaults\":false}}'"
            );
            return Ok(join_non_empty(vec![
                shared_context,
                String::new(),
                format!("=== CHE DO VIET TLGP DA MAN HINH TRONG APP ({} ANH DA DANH SO) ===", multi_specs.len()),
                format!(
                    "4. QUAN TRONG: Cong cu TLGP tich hop trong app DA KHOANH VUNG & XUAT SAN {} bo anh + `spec.json` sau day (TUYET DOI KHONG goi MCP `launch_annotator`, `connect_to_annotator` hay `scaffold_spec`):\n{}",
                    multi_specs.len(),
                    specs_block
                ),
                "5. Lan luot doc tung file `spec.json` o tren, quan sat anh crop trong `raw/`, doi chieu Git branch / HTML / TS / `src/assets/i18n/vi.json` / Figma IR / TLNV / API va cap nhat day du tat ca node trong moi file `spec.json` (khong de sot `TODO`; node goc `Screen`, node cha `Component`, node la control cu the va `interactions: []`).".into(),
                format!(
                    "6. Sau khi dien xong tat ca `spec.json`, chay lenh gop va xuat 1 file `.docx` duy nhat cho toan bo cac anh:\n   `{bridge_compile}`\n   (Kiem tra JSON tra ve `ok: true`; neu bao loi schema o man hinh nao thi sua `spec.json` cua man hinh do roi chay lai)."
                ),
                gdocs_step,
                "8. Bao cao ro duong dan file `.docx` tong hop da tao (va trang thai cap nhat Google Docs neu co).".into(),
                if extra_note.is_empty() { String::new() } else { format!("Yeu cau bo sung: {extra_note}") },
            ]));
        }

        let standalone_engine = crate::tlgp_embedded::materialize_standalone_engine(&tasks_dir.join(&id).join("tlgp"))
            .map(|p| path_str(&p))
            .unwrap_or_else(|_| path_str(&tasks_dir.join(&id).join("tlgp").join("tlgp_standalone_engine.py")));
        let single_docx_target = if !docx_out_path.is_empty() {
            docx_out_path.clone()
        } else {
            path_str(&Path::new(active_export_dir).join(format!("{}.docx", util::sanitize_file_name(&display_name, "TLGP"))))
        };
        return Ok(join_non_empty(vec![
            shared_context,
            String::new(),
            "=== CHE DO VIET TLGP TRONG APP (DA CO SAN ANH DANH SO & SPEC.JSON) ===".into(),
            format!(
                "4. QUAN TRONG: Cong cu TLGP tich hop san trong app DA KHOANH VUNG & XUAT SAN `{spec_path}`, `{active_export_dir}/annotated/*.png`, `{active_export_dir}/raw/*.png` va `{active_export_dir}/mapping.json`. TUYET DOI KHONG goi MCP `launch_annotator`, `connect_to_annotator` hay `scaffold_spec`! (Neu khung goi y tu Figma IR chua toi uu theo quy tac <= 20 don vi, ban co the tinh chinh `workspace.json` roi chay lai `\"{py_bin}\" \"{standalone_engine}\" scaffold ...` truoc khi dien `spec.json`)."
            ),
            format!(
                "5. Doc `{spec_path}`, quan sat anh crop trong `{active_export_dir}/raw/`, va doi chieu `git merge-base master <branch>` / `git diff`, HTML, TS, `src/assets/i18n/vi.json`, Figma IR, TLNV de cap nhat truc tiep file `{spec_path}` (giu nguyen `id`, `childrenIds`, `rawImage`, `annotatedImages`):
   - Node goc (`id == \"root\"`): `controlType: \"Screen\"`, `label` khong danh so, `description` = Vai trò nghiệp vụ, `interactions` 2 cot, de `apis: []` (KHONG xuat phan API).
   - Node khoi con (`childrenIds` khac rong): `controlType: \"Component\"`, `label` khong danh so, `description` = Vai trò nghiệp vụ, `interactions` 2 cot, de `apis: []` (KHONG xuat phan API).
   - Node la (`childrenIds` rong): `controlType` cu the (`Text`, `TextField`, `Button`, `Checkbox`, `Tabbar`, `Select`, `Datepicker`, `Switch`, `Radio`, `Table`, `Icon`, `Image`, `Divider`, `Card` — KHONG duoc la `Screen`/`Component`), `required`, `editable`, `maxLength`, `description` chi tiet, va de `interactions: []`, `apis: []`.
   - Khong de sot bat ky chuoi `TODO` nao trong `spec.json`."
            ),
            format!(
                "6. Chay truc tiep lenh CLI sau de kiem tra schema va xuat file `.docx` chuan TLGP 2:\n   `\"{py_bin}\" \"{standalone_engine}\" compile \"{}\" \"{spec_path}\"`\n   (Neu CLI bao `valid: false`, sua ngay cac loi trong `{spec_path}` va chay lai den khi `valid: true`).",
                esc_quotes(&single_docx_target)
            ),
            gdocs_step,
            "8. Bao cao ro duong dan file `.docx` da tao (va trang thai cap nhat Google Docs neu co).".into(),
            if extra_note.is_empty() { String::new() } else { format!("Yeu cau bo sung: {extra_note}") },
        ]));
    }

    if auto_mode {
        let py_bin = {
            let p = resolve_docx_python();
            if p.is_empty() { "python3".to_string() } else { p }
        };
        let tlgp_root = task_dir(tasks_dir, &id)?.join("tlgp");
        let auto_script = materialize_tlgp_toolkit(&tlgp_root)
            .map(|p| path_str(&p))
            .unwrap_or_else(|_| path_str(&tlgp_root.join("tlgp_auto_generate.py")));
        let live_capture_script = path_str(&tlgp_root.join("tlgp_live_capture.mjs"));

        let auto_out_dir = if !docx_out_path.is_empty() {
            Path::new(&docx_out_path)
                .parent()
                .map(path_str)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| export_dir.clone())
        } else {
            export_dir.clone()
        };
        let output_name_hint = if !docx_out_path.is_empty() {
            Path::new(&docx_out_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("TLGP_feature")
                .to_string()
        } else if !scope_leaf.is_empty() {
            format!("TLGP_{}", util::sanitize_slug(&scope_leaf, "feature"))
        } else if !target_branch.is_empty() {
            format!("TLGP_{}", util::sanitize_slug(&target_branch, "feature"))
        } else {
            format!("TLGP_{}", util::sanitize_slug(&display_name, "feature"))
        };
        let capture_plan_path = path_str(&Path::new(&auto_out_dir).join("capture_plan.json"));
        let blueprint_path = path_str(&Path::new(&auto_out_dir).join("blueprint.json"));
        let chrome_ready = util::discover_chrome_bin().is_some();

        let repo_for_delta = js::trim_str(task.get("repoPath"));
        let delta_flags = if tlgp_mode == "upgrade" && !repo_for_delta.is_empty() {
            let target_f = if target_branch.is_empty() {
                String::new()
            } else {
                format!(" --git-delta-target \"{}\"", esc_quotes(&target_branch))
            };
            let scope_f = if diff_scope.is_empty() {
                String::new()
            } else {
                format!(" --git-delta-scope \"{}\"", esc_quotes(&diff_scope))
            };
            format!(
                " --git-delta-repo \"{}\" --git-delta-base \"{}\"{target_f}{scope_f}",
                esc_quotes(&repo_for_delta),
                esc_quotes(&diff_base)
            )
        } else {
            String::new()
        };
        let gdocs_flags = if !target_doc_id.is_empty() {
            let tab_f = if target_tab_id.is_empty() {
                String::new()
            } else {
                format!(" --gdocs-tab \"{}\"", esc_quotes(&target_tab_id))
            };
            let backup_f = if gdocs_create_backup { " --create-backup" } else { "" };
            let num_f = if number_headings { "true" } else { "false" };
            format!(
                " --gdocs-id \"{}\" --gdocs-mode {gdocs_insert_mode}{tab_f}{backup_f} --number-headings {num_f}",
                esc_quotes(&target_doc_id)
            )
        } else {
            String::new()
        };

        let target_url_hint = if !live_app_url.is_empty() {
            live_app_url.clone()
        } else if !branch_live_target {
            if let Some(rh) = route_hint.and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                let r = rh.trim();
                if r.starts_with("http://") || r.starts_with("https://") {
                    r.to_string()
                } else {
                    format!("http://localhost:4200/{}", r.trim_start_matches('/'))
                }
            } else {
                "http://localhost:4299".to_string()
            }
        } else {
            "http://localhost:4299/<route-cua-nhanh-dich>".to_string()
        };

        let dev_server_ready_url = if !live_app_url.is_empty() {
            if let Some(pos) = live_app_url.find("://") {
                let after = &live_app_url[pos + 3..];
                if let Some(slash) = after.find('/') {
                    live_app_url[..pos + 3 + slash].to_string()
                } else {
                    live_app_url.clone()
                }
            } else {
                "http://localhost:4200".to_string()
            }
        } else {
            "http://localhost:4299".to_string()
        };
        let repo_cwd_example = if repo_for_delta.is_empty() {
            "<repo-path>".to_string()
        } else {
            esc_quotes(&repo_for_delta)
        };
        let branch_worktree_guidance = if !target_branch.is_empty() {
            let wt_slug = util::sanitize_slug(&target_branch, "branch");
            format!(
                "   - Kiem tra nhanh dang checkout bang `git -C \"{repo_cwd_example}\" branch --show-current`:
     * Neu dang o DUNG nhanh `{target_branch}`: dung `devServer.cwd = \"{repo_cwd_example}\"`.
     * Neu dang o nhanh KHAC `{target_branch}`: TUYET DOI KHONG checkout de len working tree cua user! Hay tao git worktree tam:
       `git -C \"{repo_cwd_example}\" worktree add /tmp/kounter-live-{wt_slug} \"{target_branch}\" && ln -s \"{repo_cwd_example}/node_modules\" \"/tmp/kounter-live-{wt_slug}/node_modules\"`
       roi dat `devServer.cwd = \"/tmp/kounter-live-{wt_slug}\"` (nho don dep `git -C \"{repo_cwd_example}\" worktree remove --force /tmp/kounter-live-{wt_slug}` sau khi chup xong).
   - Doc route, HTML/TS/SCSS, auth guard/interceptor (khoa token `localStorage`) va cac service API trong code cua nhanh `{target_branch}`{} de biet CHINH XAC URL trang, key auth va danh sach endpoint can gia lap.",
                if diff_scope.is_empty() {
                    String::new()
                } else {
                    format!(" (pham vi `{diff_scope}`)")
                }
            )
        } else {
            "   - Doc route, HTML/TS/SCSS, auth guard/interceptor (khoa token `localStorage`) va cac service API trong repo de biet CHINH XAC URL trang, key auth va danh sach endpoint can gia lap.".to_string()
        };

        let capture_step = if capture_mode == "figma" {
            format!(
                "5. CHUAN BI ANH DAU VAO (Che do anh tinh / Figma): Doc anh man hinh trong task (`{ref_png_path}`) + Figma IR (`{ir_path}`) + codebase, xac dinh chinh xac `sourceImage`, `crop` `[x1,y1,x2,y2]` va `bounds` `[x1,y1,x2,y2]` cua tung don vi UI de dien vao `{blueprint_path}` (khong can tao `capture_plan.json`)."
            )
        } else {
            format!(
                "5. CHAY LIVE APP CUA NHANH GIT DICH & CHUP DA TRANG THAI + DO DOM PIXEL-EXACT (`{live_capture_script}` — Chrome tren may: {}):
{branch_worktree_guidance}
   - Soan file `{capture_plan_path}` cho `tlgp_live_capture.mjs` (DA TICH HOP SAN `devServer` tu khoi chay & tat server, `initStorage` vuot login guard, va `mockApis` chan ca `fetch` lan Angular `HttpClient` `XMLHttpRequest` — KHONG can VPN/staging va KHONG tu viet script Selenium/Playwright):
     ```json
     {{
       \"dpr\": 2,
       \"devServer\": {{
         \"cwd\": \"{repo_cwd_example}\",
         \"command\": \"npx ng serve --port 4299\",
         \"readyUrl\": \"{dev_server_ready_url}\",
         \"timeoutMs\": 120000
       }},
       \"initStorage\": {{
         \"localStorage\": {{ \"access_token\": \"mock-jwt-token\", \"user_info\": \"{{\\\"name\\\":\\\"Admin\\\"}}\" }}
       }},
       \"mockApis\": [
         {{ \"urlIncludes\": \"/api/v1/example-list\", \"method\": \"GET\", \"status\": 200, \"body\": {{ \"code\": 200, \"data\": {{ \"content\": [], \"totalElements\": 5 }} }} }}
       ],
       \"captures\": [
         {{
           \"id\": \"main_screen\",
           \"filename\": \"01_main_screen.png\",
           \"viewport\": {{ \"width\": 1440, \"height\": 900 }},
           \"actions\": [
             {{ \"type\": \"navigate\", \"url\": \"{target_url_hint}\" }},
             {{ \"type\": \"waitFor\", \"selector\": \"table, .main-content\" }},
             {{ \"type\": \"sleep\", \"ms\": 600 }}
           ],
           \"rects\": {{
             \"header_box\": {{ \"selector\": \".page-header\", \"pad\": 4 }},
             \"title_txt\": {{ \"selector\": \"h1\", \"textTight\": true, \"pad\": 2 }}
           }}
         }},
         {{
           \"id\": \"table_widened\",
           \"filename\": \"02_table_widened.png\",
           \"viewport\": {{ \"width\": 1440, \"height\": 900 }},
           \"autoWidenSelector\": \".table-scroll-container\",
           \"autoWidenPad\": 48,
           \"rects\": {{
             \"table_box\": {{ \"selector\": \"table\", \"pad\": 4 }},
             \"col_actions\": {{ \"union\": [\"th.col-actions\", \"td.col-actions\"], \"pad\": 2 }}
           }},
           \"cleanup\": []
         }}
       ]
     }}
     ```
     * `devServer`: Neu `readyUrl` da chay dung nhanh, script tu tai su dung; neu chua chay, script TU BAT `command`, doi `readyUrl` san sang, chup het moi trang thai roi tu tat server. (Co the dung port rieng vd `--port 4299` de khong xung dot voi server khac dang mo).
     * `mockApis`: Dien du lieu mock tieng Viet chan that (5-8 dong mau day du truong) de bang, bo loc, bulk action bar, popup/modal hien thi dep va day du.
     * `actions` ho tro: `navigate`, `waitFor`, `sleep`, `click` (`selector`, `index`), `clickAll` (`selector`, `limit`), `fill` (`selector`, `value`), `eval` (`expression`), kem `afterMs`. Dung `autoWidenSelector` chup DAY DU 100% cot bang cuon ngang; mo rieng tung trang thai con (Bulk Action Bar, Filter Sidebar, Cai dat cot, Modal/Popup) thanh tung capture doc lap va `cleanup` dong lai.
   - BAT BUOC: TUYET DOI KHONG bo qua Live App de cat ghep tu 1 anh Figma tinh hay lay nham anh Figma cua man hinh khac! Neu project khong the build/serve sau khi kiem tra (vd thieu `node_modules` hoac chua cai Chrome), hay dung lai va bao ro nguyen nhan cho user.",
                if chrome_ready { "SAN SANG" } else { "CHUA THAY (dat CHROME_BIN hoac cai Google Chrome)" }
            )
        };

        let native_kounter_cli = std::env::current_exe().ok().and_then(|exe| {
            let name = exe.file_name()?.to_string_lossy().to_lowercase();
            if name == "figma-agy-studio" || name == "figma-agy-studio.exe" {
                Some(path_str(&exe))
            } else {
                None
            }
        });
        let run_prefix = match native_kounter_cli {
            Some(exe) => format!("\"{exe}\" tlgp-auto-generate"),
            None => format!("\"{py_bin}\" \"{auto_script}\""),
        };
        let run_cmd_live = format!(
            "{run_prefix} --blueprint \"{blueprint_path}\" --capture-plan \"{capture_plan_path}\" --out-dir \"{auto_out_dir}\" --doc-mode {tlgp_mode}{delta_flags}{gdocs_flags}"
        );
        let run_cmd_static = format!(
            "{run_prefix} --blueprint \"{blueprint_path}\" --out-dir \"{auto_out_dir}\" --doc-mode {tlgp_mode}{delta_flags}{gdocs_flags}"
        );

        let gdocs_note = if target_doc_url.is_empty() {
            String::new()
        } else if !target_doc_id.is_empty() {
            format!(
                "8. GOOGLE DOCS DICH DEN ({target_doc_url}): Co `--gdocs-id \"{target_doc_id}\"` trong lenh tren se TU DONG day len Google Docs sau khi sinh `spec.json`: phan he moi duoc chen ngay TREN muc \"Chi tiet cac nghiep vu anh huong\", danh so theo chinh danh so tu dong cua file goc (`gdocsPush.nativeModuleNumber`), va tu dong tai lai Muc luc qua Chrome neu Chrome da ket noi (`gdocsPush.tocRefreshed`). Kiem tra lai outline bang `gdocs readonly toc \"{target_doc_id}\"` (neu `gdocs` bao chua dang nhap hoac Office `.docx` thi DUNG va bao user — khong bypass). Chi khi `gdocsPush.tocRefreshed` != true va `gdocsPush.tocNeedsRefresh` == true moi nhac user bam nut ↻ Cap nhat muc luc tren Google Docs."
            )
        } else {
            gdocs_step
        };

        let run_step_7 = if capture_mode == "figma" {
            format!(
                "7. CHAY DUNG 1 LENH DE DANH SO KHUNG DO + SINH `.docx` + `spec.json` + `TLGP_preview.md` + ANH LUOI KIEM TRA `_verify_grid.png` + DONG BO NGUOC VAO `Chỉnh khung`:
   `{run_cmd_static}`
   - KIEM TRA NHANH 1 PHAT: Chi mo **1 anh duy nhat `{auto_out_dir}/_verify_grid.png`** de soi toan bo cac man hinh da danh so cung luc (KHONG mo tung file `annotated/*.png` mot tru khi phat hien 1 o cu the bi lech/de chu can chinh `pad`/`cropPad`/`rectTrim` roi chay lai)."
            )
        } else {
            format!(
                "7. CHAY DUNG 1 LENH DE TU BAT LIVE APP + CHUP ANH DA TRANG THAI + DANH SO KHUNG DO + SINH `.docx` + `spec.json` + ANH LUOI KIEM TRA `_verify_grid.png` + DONG BO NGUOC VAO `Chỉnh khung`:
   `{run_cmd_live}`
   - KHONG bo co `--capture-plan`! KIEM TRA NHANH 1 PHAT: Chi mo **1 anh duy nhat `{auto_out_dir}/_verify_grid.png`** de nghiem thu toan bo anh chup cua nhanh `{}` cung luc (KHONG mo tuan tu 10-12 anh `annotated/*.png` rieng le — chi zoom vao file le neu o nao tren luoi bi cat cot/de chu can tinh chinh).",
                if target_branch.is_empty() { "hien tai" } else { target_branch.as_str() }
            )
        };

        let prescan_file = generate_feature_prescan(
            &repo_for_delta,
            &target_branch,
            &diff_scope,
            &live_app_url,
            &Path::new(&auto_out_dir).join("feature_prescan.md"),
        );
        let prescan_block = match &prescan_file {
            Some(p) => format!(
                "4b. BAN QUET NHANH CODEBASE SAN CO (PRE-SCAN DIGEST — TIET KIEM 30+ BUOC DO CODE):
   - Kounter da quet san route, khoa `localStorage` vuot auth, danh sach endpoint cho `mockApis`, danh sach component/click-handler va nhan tieng Viet tu `vi.json` tai:
     `{}`
   - HAY DOC FILE NAY DAU TIEN! Chi doc them cac file HTML/TS can thiet trong `diffScope` (doc song song trong 1-2 luot) — KHONG grep/duyet lai toan bo repo.",
                path_str(p)
            ),
            None => String::new(),
        };
        let fast_mode_block = if fast_mode {
            "=== GIAO THUC TOC DO CAO (FAST TLGP — TOI UU 2-4 PHUT, GIU 100% CHAT LUONG) ===
   - Doc `feature_prescan.md` truoc, gom cac lenh `read_file` doc song song trong 1-2 luot, KHONG chay cac buoc tham do du thua.
   - Viet cot `description` va bang `interactions[]` theo van phong BA **suc tich, ro nghiep vu (1-2 cau ngan gon/dong, KHONG lap lai dai dong)** de giam 60% luong token dau ra ma van day du quy tac validate, trang thai va thong bao loi.
   - Viet `capture_plan.json` + `blueprint.json` gon sach trong 1 luot -> chay 1 lenh `tlgp_auto_generate.py` -> chi doc **1 anh `_verify_grid.png`** de nghiem thu.".to_string()
        } else {
            String::new()
        };

        return Ok(join_non_empty(vec![
            shared_context,
            String::new(),
            "=== CHE DO TU DONG HOA HOAN TOAN TLGP (LIVE CHROME DOM CAPTURE + AUTO-GENERATE ENGINE) ===".into(),
            fast_mode_block,
            format!(
                "4. QUAN TRONG: Kounter da chuan bi san bo 4 script dong bo trong `{}` (`tlgp_auto_generate.py`, `tlgp_live_capture.mjs`, `tlgp_git_delta.py`, `tlgp_gdocs_push.py`). TUYET DOI KHONG bat user khoanh tay hay goi MCP `launch_annotator` / `connect_to_annotator`.",
                path_str(&tlgp_root)
            ),
            prescan_block,
            capture_step,
            format!(
                "6. SOAN `{blueprint_path}` THEO DUNG SCHEMA `tlgp_auto_generate.py` VA BO QUY TAC DANH SO TINH CHINH:
   - Phan tich codebase (`HTML`, `TS`, `SCSS`, `src/assets/i18n/vi.json`), TLNV va bao cao Git Delta (neu `docMode == \"upgrade\"` thi TUYET DOI chi dua Component them moi + phan UI/logic thay doi).
   - QUY TAC DANH SO & GOP COMPONENT BAT BUOC:
     1) **Thu tu Bottom-Up**: Component con co trang thai rieng (Bulk Bar / Filter Sidebar / Dropdown Menu / Popup / Modal / Bang mo rong cot) -> Man hinh tong o cuoi (`isScreen: true`).
     2) **KHONG TACH VUN COMPONENT TINH NHO (< 8 don vi) TREN MAN HINH CHINH**:
        * Cac khoi tinh nho hien san tren man hinh chinh va KHONG co trang thai mo rong rieng (khong click ra giao dien/popup/drawer/menu khac — VD: `Thanh tiêu đề` 4 don vi, `Thanh tìm kiếm và công cụ` 5 don vi): TUYET DOI KHONG tach thanh Component rieng le!
        * **Uu tien 1 (Gop thang vao Man hinh chinh)**: Dua truc tiep cac don vi do len Man hinh chinh de toi da hoa mat do <= 20 don vi/man hinh.
        * **Uu tien 2 (Gop 2 khoi tinh lien ke)**: Chi khi Man hinh chinh vuot qua 20 don vi khong nhung duoc het, hay GOP cac khoi tinh nho lien ke (VD: `Thanh tiêu đề` + `Thanh tìm kiếm & công cụ` -> 1 Component >= 8 don vi, <= 20).
        * **Chi tach Component rieng** cho: (a) khoi co trang thai mo rong/giao dien rieng (Popup, Modal, Drawer/Sidebar loc, Dropdown/Menu, Thanh thao tac hang loat dong, Bang cuon ngang mo rong cot) hoac (b) khoi tinh lon (>= 8 don vi) khong vua man hinh chinh. (`tlgp_auto_generate.py` cung tu chay thuat toan `optimize_section_hierarchy` 2 pha de tu dong toi uu & gop lai).
     3) **Toi da hoa <= 20 don vi / component**: chi tiet nhat co the nhung <= 20; `Divider` gan `priority: 3` (thap nhat, tu bo truoc neu vuot 20); cap Label+Input gan chung `mergeGroup` de engine tu gop neu vuot 20.
     4) **Lap lai giong het nhau**: nhieu checkbox chon dong hoac icon lap lai tren nhieu hang -> CHI khoanh & danh so **1 dai dien duy nhat**.
     5) **Switch + Text**: cum nut gat Switch + nhan chu (vd cai dat an/hien cot) -> **tach thanh 2 don vi rieng** (`Switch` va `Text`).
     6) **Cot Thao tac trong bang**: khoanh **ca cot Thao tac (1 don vi)** + **khoanh rieng tung icon hanh dong ben trong** (vd 2 icon -> tong 3 don vi).
     7) **Component cao/nhieu truong**: dung `imageSlices` chia thanh `part1`, `part2` (STT tu dong danh lien tiep khong trung).
     8) **Bang 7 cot + Bang 2 cot tuong tac (KHONG co phan API)**: dien DAY DU `required` (`true`/`false`), `editable` (`true`/`false`), `maxLength`, `controlType`, `description` chi tiet; `interactions[]` theo ngon ngu BA; de `apis: []` va KHONG viet bang 6 cot API vao output TLGP.
     9) **Lien ket cay cha-con (`refSectionId`) de Tab `Chỉnh khung` di sau duoc**: Voi moi item loai `Component` tren Man hinh tong (`isScreen: true`), gan `\"refSectionId\": \"<id-cua-section-con>\"` trung `id` cua section con o tren. Khi component con va man hinh tong dung chung 1 anh chup (`captureRef`), engine se TU DONG long toan bo box con (1..N) vao `childrenIds` cua khoi cha de user bam `Đi sâu` trong `Chỉnh khung` thay du so (khong bi rong va khong trung lap); cac modal/drawer/bang rong chup o anh rieng se hien thanh muc doc lap ngay ben canh.
   - Mau cau truc `{blueprint_path}`:
     ```json
     {{
       \"moduleTitle\": \"{}\",
       \"sectionTitle\": \"{}\",
       \"sectionPrefix\": \"{section_prefix}\",
       \"outputName\": \"{}\",
       \"docMode\": \"{tlgp_mode}\",
       \"baseRef\": \"{diff_base}\",
       \"maxUnits\": 20,
       \"minComponentUnits\": 8,
       \"sections\": [
         {{
           \"id\": \"data_table\",
           \"title\": \"Component Bảng dữ liệu\",
           \"isScreen\": false,
           \"hasExpandedState\": true,
           \"changeType\": \"added\",
           \"description\": \"Hiển thị đầy đủ các cột của bảng sau khi mở rộng chiều ngang...\",
           \"captureRef\": \"table_widened\",
           \"cropRef\": \"table_box\",
           \"cropPad\": 12,
           \"items\": [
             {{
               \"label\": \"Cột Thao tác\",
               \"controlType\": \"Component\",
               \"required\": false,
               \"editable\": false,
               \"maxLength\": null,
               \"description\": \"...\",
               \"rectRef\": \"col_actions\",
               \"priority\": 1
             }}
           ],
           \"interactions\": [{{ \"action\": \"...\", \"reaction\": \"...\" }}],
           \"apis\": []
         }},
         {{
           \"id\": \"main_screen\",
           \"title\": \"Màn hình chính\",
           \"isScreen\": true,
           \"description\": \"Vai trò nghiệp vụ màn hình...\",
           \"captureRef\": \"main_screen\",
           \"crop\": [0, 0, 2880, 1800],
           \"items\": [
             {{
               \"label\": \"Tiêu đề màn hình\",
               \"controlType\": \"Text\",
               \"required\": false,
               \"editable\": false,
               \"maxLength\": null,
               \"description\": \"...\",
               \"rectRef\": \"title_txt\"
             }},
             {{
               \"label\": \"Bảng dữ liệu\",
               \"controlType\": \"Component\",
               \"refSectionId\": \"data_table\",
               \"required\": false,
               \"editable\": false,
               \"maxLength\": null,
               \"description\": \"Khối bảng dữ liệu (xem chi tiết tại Component Bảng dữ liệu).\",
               \"rectRef\": \"table_box\"
             }}
           ],
           \"interactions\": [],
           \"apis\": []
         }}
       ]
     }}
     ```",
                esc_quotes(if module_title.is_empty() { &display_name } else { &module_title }),
                esc_quotes(&section_title),
                esc_quotes(&output_name_hint),
            ),
            run_step_7,
            gdocs_note,
            "9. Bao cao ro duong dan file `.docx`, `spec.json`, `TLGP_preview.md` va danh sach anh trong `annotated/*.png` vua tao (kem trang thai Google Docs neu co).".into(),
            if extra_note.is_empty() { String::new() } else { format!("Yeu cau bo sung: {extra_note}") },
        ]));
    }

    let connect = if has_ann_url {
        format!("`connect_to_annotator(url=\"{ann_url}\")`")
    } else {
        "`connect_to_annotator` (hoac workspace Annotator dang mo)".to_string()
    };
    Ok(join_non_empty(vec![
        shared_context,
        String::new(),
        "=== CHE DO VIET TLGP & XUAT FILE DICH ===".into(),
        format!("4. Ket noi {connect} -> goi `scaffold_spec({scaffold_args})`."),
        "5. Doi chieu `git merge-base master <branch>` / `git diff`, HTML, TS, `src/assets/i18n/vi.json`, Figma IR, TLNV va anh tho `raw/` -> goi `update_spec_node` cho tat ca node (`label` khong danh so, `description` = Vai trò nghiệp vụ, `screen_location` = Vị trí màn hình + route URL, `control_type`, `required`, `editable`, `max_length`, `interactions` 2 cot theo ngon ngu BA — KHONG xuat phan API).".into(),
        format!(
            "6. Chay `validate_spec` den khi het loi, roi goi `compile_spec(spec_path=\"{spec_path}\"{})` de xuat file `.docx` theo chuan TLGP 2.",
            if docx_out_path.is_empty() { String::new() } else { format!(", output_path=\"{docx_out_path}\"") }
        ),
        gdocs_step,
        "8. Bao cao ro duong dan file `.docx` da tao (va trang thai cap nhat Google Docs neu co).".into(),
        if extra_note.is_empty() { String::new() } else { format!("Yeu cau bo sung: {extra_note}") },
    ]))
}

/// Port of `listTlgpFiles(taskId, repoPath, task)`: `.docx` first, then newest first.
pub fn list_tlgp_files(tasks_dir: &Path, task_id: &str, repo_path: &str, task: Option<&Value>) -> Result<Vec<Value>> {
    let tdir = task_dir(tasks_dir, task_id)?;
    let mut dirs_to_scan = vec![tdir.join("tlgp"), tdir.join("tlgp-skill")];
    if !repo_path.is_empty() {
        dirs_to_scan.push(Path::new(repo_path).join("docs").join("tlgp"));
    }
    let cfg_out = task
        .and_then(|t| t.pointer("/tlgpConfig/outputPath"))
        .map(|v| js::or_str(Some(v), ""))
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut seen: Vec<PathBuf> = Vec::new();
    let mut results: Vec<Value> = Vec::new();

    fn push_file(full: &Path, seen: &mut Vec<PathBuf>, results: &mut Vec<Value>) {
        let resolved = util::resolve_abs(&full.to_string_lossy());
        if seen.contains(&resolved) || !resolved.exists() {
            return;
        }
        let Ok(st) = std::fs::metadata(&resolved) else { return };
        if !st.is_file() {
            return;
        }
        seen.push(resolved.clone());
        let name = resolved.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let kind = if resolved.to_string_lossy().to_lowercase().ends_with(".docx") { "docx" } else { "spec" };
        results.push(json!({
            "name": name,
            "absPath": path_str(&resolved),
            "kind": kind,
            "sizeBytes": st.len(),
            "updatedAt": util::mtime_iso(&st),
        }));
    }
    fn walk(d: &Path, seen: &mut Vec<PathBuf>, results: &mut Vec<Value>) {
        if d.as_os_str().is_empty() || !d.exists() {
            return;
        }
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let full = e.path();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                let dname = e.file_name().to_string_lossy().to_string();
                if dname != "editable" && dname != "raw" && dname != "annotated" {
                    walk(&full, seen, results);
                }
            } else {
                let fname = e.file_name().to_string_lossy().to_string();
                let lower = fname.to_lowercase();
                let is_internal_meta = matches!(
                    lower.as_str(),
                    "workspace.json"
                        | "mapping.json"
                        | "schema.json"
                        | "manifest.json"
                        | "delta_report.json"
                        | "capture_plan.json"
                        | "blueprint.json"
                        | "captured_dom_rects.json"
                );
                if !is_internal_meta && RE_TLGP_FILE.is_match(&fname) {
                    push_file(&full, seen, results);
                }
            }
        }
    }

    for d in &dirs_to_scan {
        walk(d, &mut seen, &mut results);
    }
    if !cfg_out.is_empty() {
        let p = Path::new(&cfg_out);
        if let Ok(st) = std::fs::metadata(p) {
            if st.is_file() {
                push_file(p, &mut seen, &mut results);
            } else if st.is_dir() {
                walk(p, &mut seen, &mut results);
            }
        }
    }
    results.sort_by(|a, b| {
        let a_doc = if a["kind"] == "docx" { 0 } else { 1 };
        let b_doc = if b["kind"] == "docx" { 0 } else { 1 };
        a_doc.cmp(&b_doc).then_with(|| {
            let au = a["updatedAt"].as_str().unwrap_or("");
            let bu = b["updatedAt"].as_str().unwrap_or("");
            bu.cmp(au)
        })
    });
    Ok(results)
}

/// Discover all auto-generated annotated PNG images under `<taskDir>/tlgp/**/annotated/*.png`
/// so Kounter's TLGP gallery displays images produced by `tlgp_auto_generate.py` as well as embedded Annotator.
pub fn list_auto_annotated_groups(tasks_dir: &Path, task_id: &str) -> Result<Vec<Value>> {
    let tdir = task_dir(tasks_dir, task_id)?;
    let tlgp_root = tdir.join("tlgp");
    if !tlgp_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    fn walk_ann(base_task_dir: &Path, dir: &Path, groups: &mut Vec<(String, Vec<String>)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let full = e.path();
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name == "annotated" {
                // If an `editable/editable_index.json` sibling exists, those annotated images
                // are already promoted to first-class editable mediaItems (with `Sửa khung`) — skip to avoid duplicates!
                if dir.join("editable").join("editable_index.json").is_file() {
                    continue;
                }
                let mut rels: Vec<String> = std::fs::read_dir(&full)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|fe| fe.file_type().map(|t| t.is_file()).unwrap_or(false))
                    .filter_map(|fe| {
                        let p = fe.path();
                        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                            return None;
                        }
                        p.strip_prefix(base_task_dir)
                            .ok()
                            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    })
                    .collect();
                rels.sort();
                if !rels.is_empty() {
                    let group_name = dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("tlgp")
                        .to_string();
                    groups.push((group_name, rels));
                }
            } else if name != "raw" && name != "editable" && !name.starts_with('.') {
                walk_ann(base_task_dir, &full, groups);
            }
        }
    }
    walk_ann(&tdir, &tlgp_root, &mut groups);
    Ok(groups
        .into_iter()
        .map(|(group, rel_paths)| json!({ "group": group, "relPaths": rel_paths }))
        .collect())
}

/// Locate the newest `_verify_grid.png` contact sheet under `<taskDir>/tlgp/` (depth 0..2).
pub fn find_latest_verify_grid(tasks_dir: &Path, task_id: &str) -> Option<String> {
    let tdir = task_dir(tasks_dir, task_id).ok()?;
    let tlgp_root = tdir.join("tlgp");
    if !tlgp_root.is_dir() {
        return None;
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    let direct = tlgp_root.join("_verify_grid.png");
    if direct.is_file() {
        cands.push(direct);
    }
    if let Ok(rd) = std::fs::read_dir(&tlgp_root) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                let g = p.join("_verify_grid.png");
                if g.is_file() {
                    cands.push(g);
                }
            }
        }
    }
    cands.sort_by(|a, b| {
        let ma = std::fs::metadata(a).and_then(|m| m.modified()).ok();
        let mb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
        mb.cmp(&ma).then_with(|| a.cmp(b))
    });
    cands.first().and_then(|p| {
        p.strip_prefix(&tdir)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_google_doc_id() {
        assert_eq!(
            extract_google_doc_id("https://docs.google.com/document/d/1AbC_def-GHIjklMNOpqrSTUvwxYZ/edit#heading=h.x"),
            "1AbC_def-GHIjklMNOpqrSTUvwxYZ"
        );
        assert_eq!(extract_google_doc_id("  1AbC_def-GHIjklMNOpqrSTU  "), "1AbC_def-GHIjklMNOpqrSTU");
        assert_eq!(extract_google_doc_id("short"), "");
        assert_eq!(extract_google_doc_id(""), "");
        assert_eq!(extract_google_doc_id("https://example.com/x"), "");
    }

    fn sample_task(dir: &Path) -> Value {
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý nhân viên")).unwrap();
        task["screens"] = json!([
            {"id": "scr-1", "name": "Danh sach", "routeHint": "/employees", "included": true},
            {"id": "scr-2", "name": "Chi tiet \"A\"", "routeHint": "", "included": true}
        ]);
        task
    }

    #[test]
    fn tlgp_prompt_compile_contains_key_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = sample_task(dir);
        task["tlgpAnnotatorUrl"] = json!("http://127.0.0.1:5123");
        let id = task_id_of(&task);
        let opts = json!({
            "action": "compile", "branches": "feat/a, feat/b\nfeat/c", "sectionTitle": "Muc \"X\"",
            "moduleTitle": "Phan he", "targetDocUrl": "https://docs.google.com/document/d/1AbC_def-GHIjklMNOpqrSTUvwxYZ/edit",
            "sectionPrefix": "", "outputPath": "/out/TLGP.docx", "extraNote": "  note  "
        });
        let p = build_tlgp_prompt(dir, &task, &opts).unwrap();
        let tdir_path = dir.join(&id);
        let ref_png = path_str(&tdir_path.join("screens").join("scr-1").join("reference.png"));
        let export_dir = path_str(&tdir_path.join("tlgp").join("danh-sach"));
        let spec_json = path_str(&tdir_path.join("tlgp").join("danh-sach").join("spec.json"));
        assert!(p.starts_with("Su dung QUY TRINH HOP NHAT TLGP 1"));
        assert!(p.contains("- Ten tinh nang: Quản lý nhân viên"));
        assert!(p.contains("- Man hinh dang viet TLGP: Danh sach (route: /employees)"));
        assert!(p.contains(&format!("- Anh chup man hinh: {ref_png}")));
        assert!(p.contains("- Git branches can tong hop:\n  1. feat/a\n  2. feat/b\n  3. feat/c"));
        assert!(p.contains("(DOC_ID=1AbC_def-GHIjklMNOpqrSTUvwxYZ, muc can chen: 1.4)"));
        assert!(p.contains(&format!("- Thu muc scaffold Annotator: {export_dir}")));
        assert!(p.contains("- File .docx dich den: /out/TLGP.docx"));
        assert!(p.contains(&format!(
            "4. Ket noi `connect_to_annotator(url=\"http://127.0.0.1:5123\")` -> goi `scaffold_spec(output_dir=\"{export_dir}\", section_prefix=\"1.4\", section_title=\"Muc \\\"X\\\"\", module_title=\"Phan he\", screen_location=\"Danh sach (/employees)\")`."
        )));
        assert!(p.contains(&format!("compile_spec(spec_path=\"{spec_json}\", output_path=\"/out/TLGP.docx\")")));
        assert!(p.contains("7. CAP NHAT THANG LEN FILE GOOGLE DOCS DICH DEN"));
        assert!(p.ends_with("Yeu cau bo sung: note"));
        assert!(!p.contains("\n\n\n"));
    }

    #[test]
    fn tlgp_prompt_plan_and_annotator() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = sample_task(dir);
        let plan = build_tlgp_prompt(dir, &task, &json!({"action": "plan", "screenId": "scr-2", "outputPath": "/out/dir"})).unwrap();
        assert!(plan.contains("=== CHE DO LAP PLAN (CHUA SUA CODE HAY TAO FILE .docx / DOCS) ==="));
        assert!(plan.contains("- Kiem tra anh + Figma + Git branches"));
        assert!(plan.contains("- Man hinh dang viet TLGP: Chi tiet \"A\" (route: chua ro)"));
        assert!(plan.contains("- Thu muc scaffold Annotator: /out/dir"));
        assert!(plan.contains("ke hoach xuat `.docx`."));
        assert!(plan.contains("(Chua chi dinh branch cu the"));
        let ann = build_tlgp_prompt(dir, &task, &json!({"action": "annotator", "imagePath": " /img/a.png "})).unwrap();
        assert_eq!(
            ann,
            "Su dung MCP server `tlgp-tools` de mo cong cu khoanh vung giao dien TLGP.\n1. Truoc tien doc resource `tlgp://spec/workflow` tu MCP `tlgp-tools`.\n2. Goi tool `launch_annotator` voi `path: \"/img/a.png\"` de mo anh man hinh \"Danh sach\".\n3. Thong bao ngan gon cho user khi Annotator da san sang de user khoanh box va danh so component roi luu lai."
        );
    }

    #[test]
    fn lists_tlgp_files_docx_first() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = sample_task(dir);
        let id = task_id_of(&task);
        let tdir = dir.join(&id).join("tlgp").join("x");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("spec.json"), b"{}").unwrap();
        std::fs::write(tdir.join("out.docx"), b"d").unwrap();
        std::fs::write(tdir.join("note.txt"), b"t").unwrap();
        let files = list_tlgp_files(dir, &id, "", Some(&task)).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["kind"], "docx");
        assert_eq!(files[1]["kind"], "spec");
        assert_eq!(files[1]["name"], "spec.json");
    }

    #[test]
    fn tlgp_prompt_upgrade_mode_includes_delta_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = sample_task(dir);
        let p = build_tlgp_prompt(
            dir,
            &task,
            &json!({
                "action": "compile",
                "tlgpMode": "upgrade",
                "diffBase": "master",
                "diffScope": "src/app/features/oa-management/employee-management"
            }),
        )
        .unwrap();
        assert!(p.contains("CHE DO TLGP NANG CAP (DELTA-ONLY SO VOI NHANH `master`)"));
        assert!(p.contains("TUYET DOI CHI VIET NHUNG THAY DOI SO VOI NHANH GOC `master`"));
        assert!(p.contains("src/app/features/oa-management/employee-management"));
        assert!(p.contains("tlgp_git_delta.py"));
    }

    #[test]
    fn tlgp_prompt_autonomous_mode_uses_auto_generate_without_annotator() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = sample_task(dir);
        let id = task_id_of(&task);
        let p = build_tlgp_prompt(
            dir,
            &task,
            &json!({
                "action": "compile",
                "autoMode": true,
                "captureMode": "live",
                "liveAppUrl": "http://localhost:4200/employees",
                "sectionPrefix": "1.4",
                "moduleTitle": "Quản lý nhân sự"
            }),
        )
        .unwrap();
        assert!(p.contains("CHE DO TU DONG HOA HOAN TOAN TLGP"));
        assert!(p.contains("tlgp_auto_generate.py"));
        assert!(p.contains("tlgp_live_capture.mjs"));
        assert!(p.contains("--blueprint"));
        assert!(p.contains("--capture-plan"));
        assert!(p.contains("--out-dir"));
        assert!(!p.contains(" --plan "));
        assert!(p.contains("autoWidenSelector"));
        assert!(p.contains("Switch + Text"));
        assert!(p.contains("http://localhost:4200/employees"));
        assert!(!p.contains("connect_to_annotator(url="));
        assert!(!p.contains("KHONG tu ve lai anh bang Pillow"));

        // Verify all 4 sibling scripts materialized in <task>/tlgp/
        let tlgp_root = dir.join(&id).join("tlgp");
        assert!(tlgp_root.join("tlgp_auto_generate.py").is_file());
        assert!(tlgp_root.join("tlgp_live_capture.mjs").is_file());
        assert!(tlgp_root.join("tlgp_git_delta.py").is_file());
        assert!(tlgp_root.join("tlgp_gdocs_push.py").is_file());

        // Verify list_auto_annotated_groups discovers PNGs in tlgp/**/annotated/
        let ann_dir = tlgp_root.join("danh-sach").join("annotated");
        std::fs::create_dir_all(&ann_dir).unwrap();
        std::fs::write(ann_dir.join("01_table.png"), b"png").unwrap();
        let groups = list_auto_annotated_groups(dir, &id).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["group"], "danh-sach");
        assert_eq!(groups[0]["relPaths"], json!(["tlgp/danh-sach/annotated/01_table.png"]));
    }

    #[test]
    fn tlgp_prompt_branch_live_mode_blocks_stale_figma_leak_and_enforces_dev_server() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = sample_task(dir);
        let id = task_id_of(&task);
        let p = build_tlgp_prompt(
            dir,
            &task,
            &json!({
                "action": "compile",
                "autoMode": true,
                "captureMode": "auto",
                "targetBranch": "feat/pyc_employee_management",
                "diffBase": "master",
                "diffScope": "src/app/features/oa-management/employee-management",
                "moduleTitle": "Quản lý",
                "sectionPrefix": "1.4"
            }),
        )
        .unwrap();
        // Must NOT leak unrelated attached Figma screen (`Danh sach` / `reference.png` / `design-ir.json`)
        assert!(!p.contains("- Man hinh dang viet TLGP: Danh sach"));
        assert!(!p.contains("screens/scr-1/reference.png"));
        assert!(!p.contains("screens/scr-1/design-ir.json"));
        // Output dir & filename must follow branch/scope (`employee-management`), NOT parent module (`quan-ly`) or stale Figma screen (`danh-sach`)
        let tdir_path = dir.join(&id);
        let capture_plan = path_str(
            &tdir_path
                .join("tlgp")
                .join("employee-management")
                .join("capture_plan.json"),
        );
        let blueprint = path_str(
            &tdir_path
                .join("tlgp")
                .join("employee-management")
                .join("blueprint.json"),
        );
        assert!(p.contains(&capture_plan));
        assert!(p.contains(&blueprint));
        assert!(p.contains("\"outputName\": \"TLGP_employee-management\""));
        assert!(p.contains("GIOI HAN PHAM VI TUYET DOI (`diffScope`)"));
        assert!(p.contains("KHONG TACH VUN COMPONENT TINH NHO"));
        // Must enforce real Live App execution via devServer + initStorage + mockApis + git worktree + refSectionId
        assert!(p.contains("\"devServer\""));
        assert!(p.contains("\"initStorage\""));
        assert!(p.contains("\"mockApis\""));
        assert!(p.contains("worktree add /tmp/kounter-live-feat-pyc-employee-management"));
        assert!(p.contains("\"refSectionId\""));
        assert!(p.contains("--capture-plan"));
        assert!(p.contains("TUYET DOI KHONG bo qua Live App"));
        assert!(p.contains("TUYET DOI KHONG xuat phan API"));
        assert!(!p.contains("bang 6 cot chi tiet API"));
        assert!(p.contains("GIAO THUC TOC DO CAO (FAST TLGP"));
        assert!(p.contains("_verify_grid.png"));
    }

    #[test]
    fn generates_zero_llm_feature_prescan_with_routes_auth_apis_and_i18n() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let out_md = tmp.path().join("out").join("feature_prescan.md");

        std::fs::create_dir_all(repo.join("src/app/core/auth")).unwrap();
        std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();
        std::fs::create_dir_all(repo.join("src/app/shared/services")).unwrap();
        let feat = repo.join("src/app/features/oa-management/employee-management");
        std::fs::create_dir_all(&feat).unwrap();

        std::fs::write(
            repo.join("src/app/app.routes.ts"),
            "export const routes = [{ path: 'oa-management/employee-management', loadComponent: () => import('./features/oa-management/employee-management/employee-management') }];",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/core/auth/auth.guard.ts"),
            "const t = localStorage.getItem('access_token'); const oa = localStorage.getItem('oaAccountId');",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/assets/i18n/vi.json"),
            r#"{"employee_management": {"title": "Quản lý danh sách nhân sự", "btn_add": "Thêm nhân sự mới"}}"#,
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/shared/services/emp.service.ts"),
            "export class EmpService { list() { return this.http.get('/oa/contacts'); } }",
        )
        .unwrap();
        std::fs::write(
            feat.join("employee-management.ts"),
            "import { EmpService } from '@/app/shared/services/emp.service';\n@Component({ selector: 'app-employee-management' })\nexport class EmployeeManagement { x() { this.translate.instant('employee_management.btn_add'); } }",
        )
        .unwrap();
        std::fs::write(
            feat.join("employee-management.html"),
            "<h1>{{ 'employee_management.title' | translate }}</h1><button (click)=\"openAddModal()\">Add</button><app-filter-sidebar></app-filter-sidebar>",
        )
        .unwrap();

        let written = generate_feature_prescan(
            &path_str(&repo),
            "",
            "src/app/features/oa-management/employee-management",
            "",
            &out_md,
        )
        .expect("prescan should succeed");
        let content = std::fs::read_to_string(&written).unwrap();
        assert!(content.contains("/oa-management/employee-management"), "{content}");
        assert!(content.contains("`access_token`"), "{content}");
        assert!(content.contains("`oaAccountId`"), "{content}");
        assert!(content.contains("GET /oa/contacts"), "{content}");
        assert!(content.contains("<app-employee-management>"), "{content}");
        assert!(content.contains("<app-filter-sidebar>"), "{content}");
        assert!(content.contains("openAddModal"), "{content}");
        assert!(content.contains("Quản lý danh sách nhân sự"), "{content}");
        assert!(content.contains("Thêm nhân sự mới"), "{content}");
    }

    #[test]
    fn detects_branch_feature_scopes_for_checked_out_and_other_branches() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        let git = |args: &[&str]| {
            let st = std::process::Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(args)
                .status()
                .unwrap();
            assert!(st.success(), "git {args:?} failed");
        };
        git(&["init", "-b", "master"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(repo.join("README.md"), "base").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "init"]);

        git(&["checkout", "-b", "feat/employee-upgrade"]);
        let feat_dir = repo.join("src/app/features/oa-management/employee-management/components/bulk-bar");
        std::fs::create_dir_all(&feat_dir).unwrap();
        std::fs::write(feat_dir.join("bulk-bar.html"), "<div></div>").unwrap();
        std::fs::write(feat_dir.join("bulk-bar.ts"), "export class BulkBar {}").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "add bulk bar"]);

        // Switch back to master and inspect `feat/employee-upgrade` WITHOUT checking it out!
        git(&["checkout", "master"]);
        let info = list_branch_feature_scopes(&path_str(repo), "master", "feat/employee-upgrade");
        assert_eq!(info["currentBranch"], "master");
        assert_eq!(info["targetBranch"], "feat/employee-upgrade");
        assert_eq!(info["isCheckedOut"], false);
        assert_eq!(info["totalChangedFiles"], 2);
        let scopes = info["scopes"].as_array().unwrap();
        assert_eq!(scopes.len(), 1);
        assert_eq!(scopes[0]["path"], "src/app/features/oa-management/employee-management");
        assert_eq!(scopes[0]["label"], "employee-management");
        assert_eq!(scopes[0]["fileCount"], 2);
    }
}
