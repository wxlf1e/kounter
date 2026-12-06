//! Single API router shared by the Tauri `api_request` command and the HTTP bridge.
//! Port of the legacy Node `handleApiRoute` (same routes, same JSON shapes).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};

use crate::agy::{self, RunOptions};
use crate::state::AppState;
use crate::tasks::{self, obj_mut, read_task, task_dir, write_task};
use crate::util::{self, js, path_str};

pub struct ApiResponse {
    pub status: u16,
    pub data: Value,
}

impl ApiResponse {
    fn ok(data: Value) -> Self {
        ApiResponse { status: 200, data }
    }
    fn status(status: u16, data: Value) -> Self {
        ApiResponse { status, data }
    }
    fn not_found(msg: &str) -> Self {
        ApiResponse { status: 404, data: json!({ "ok": false, "error": msg }) }
    }
}

static RE_SCREEN_DIFF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/api/tasks/([^/]+)/screens/([^/]+)/state-diff$").unwrap());
static RE_SCREEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"^/api/tasks/([^/]+)/screens/([^/]+)$").unwrap());
static RE_TASK: Lazy<Regex> = Lazy::new(|| Regex::new(r"^/api/tasks/([^/]+)(/.*)?$").unwrap());
static RE_VDI_FILE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^vdi-apply.*\.ps1$").unwrap());
static RE_DOCX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\.docx$").unwrap());

pub async fn handle(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: Value,
) -> ApiResponse {
    let body = if body.is_object() { body } else { json!({}) };
    match route(state, &method.to_uppercase(), path, query, body).await {
        Ok(Some(r)) => r,
        Ok(None) => ApiResponse::not_found("Route not found"),
        Err(e) => ApiResponse::status(500, json!({ "ok": false, "error": e.to_string() })),
    }
}

/// Run blocking work on the blocking thread pool.
async fn blocking<T, F>(f: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|e| anyhow!("task failed: {e}"))?
}

/// `{ ok: true, ...extra }`.
fn ok_with(extra: Value) -> Value {
    let mut m = Map::new();
    m.insert("ok".into(), json!(true));
    if let Value::Object(o) = extra {
        for (k, v) in o {
            m.insert(k, v);
        }
    }
    Value::Object(m)
}

/// `{ ...a, ...b }`.
fn merge(a: &Value, b: &Value) -> Value {
    let mut m = a.as_object().cloned().unwrap_or_default();
    if let Value::Object(o) = b {
        for (k, v) in o {
            m.insert(k.clone(), v.clone());
        }
    }
    Value::Object(m)
}

/// `path.basename(String(x || fallback))` validated against `^vdi-apply.*\.ps1$`.
fn vdi_file_name(v: Option<&Value>, fallback: &str) -> Result<String> {
    let raw = js::or_str(v, fallback);
    let name = Path::new(&raw)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if !RE_VDI_FILE.is_match(&name) {
        bail!("Ten file .ps1 khong hop le");
    }
    Ok(name)
}

fn list_vdi_files(repo: &str) -> Vec<Value> {
    if repo.is_empty() || !Path::new(repo).exists() {
        return Vec::new();
    }
    crate::vdi::list_vdi_files(Path::new(repo))
}

fn read_branch_vdi_checkpoint(task_dir: &Path, repo_path: &str) -> (String, String) {
    let branch = crate::git::current_branch_name(repo_path);
    let branch_state_path = task_dir.join("vdi-branch-state.json");
    if branch_state_path.exists() {
        if branch.is_empty() || branch == "HEAD" {
            return (String::new(), String::new());
        }
        let parsed = std::fs::read_to_string(&branch_state_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());
        if let Some(entry) = parsed.as_ref().and_then(|v| v.get(&branch)) {
            let sha = entry
                .get("headSha")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let packed_at = entry
                .get("packedAt")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if !sha.is_empty() && crate::git::is_ancestor_of_head(repo_path, &sha) {
                return (sha, packed_at);
            }
        }
        return (String::new(), String::new());
    }

    // Legacy fallback before per-branch state exists: reuse `vdi-state.json` if it is an ancestor of HEAD.
    let state_path = task_dir.join("vdi-state.json");
    let legacy = std::fs::read_to_string(&state_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let sha = legacy
        .as_ref()
        .and_then(|v| v.get("headSha"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let packed_at = legacy
        .as_ref()
        .and_then(|v| v.get("packedAt"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !sha.is_empty() && crate::git::is_ancestor_of_head(repo_path, &sha) {
        return (sha, packed_at);
    }
    (String::new(), String::new())
}

fn write_branch_vdi_checkpoint(
    task_dir: &Path,
    branch: &str,
    head_sha: &str,
    packed_at: &str,
    label: &str,
) {
    if branch.is_empty() || branch == "HEAD" || head_sha.is_empty() {
        return;
    }
    let path = task_dir.join("vdi-branch-state.json");
    let mut map = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
        .unwrap_or_default();
    map.insert(
        branch.to_string(),
        json!({
            "headSha": head_sha,
            "packedAt": packed_at,
            "label": label,
        }),
    );
    if let Ok(json_str) = serde_json::to_string_pretty(&Value::Object(map)) {
        let _ = std::fs::write(&path, json_str);
    }
}

async fn route(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: Value,
) -> Result<Option<ApiResponse>> {
    let tasks_dir = state.tasks_dir.clone();
    let default_repo = state.effective_default_repo();

    if method == "GET" && path == "/api/health" {
        return Ok(Some(ApiResponse::ok(json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "defaultRepoPath": path_str(&default_repo),
        }))));
    }

    if method == "GET" && path == "/api/git/status" {
        let mut rp = query.get("repo").map(|s| s.trim().to_string()).unwrap_or_default();
        if rp.is_empty() {
            if let Some(tid) = query.get("taskId").map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if let Ok(Some(resolved)) = state.resolve_task_repo_fast(tid) {
                    rp = resolved;
                }
            }
        }
        if rp.is_empty() {
            rp = path_str(&default_repo);
        }
        let rp_clone = rp.clone();
        let data = blocking(move || Ok(crate::git::get_git_workspace_status(&rp_clone))).await?;
        return Ok(Some(ApiResponse::ok(data)));
    }

    if method == "POST" && path == "/api/git/switch" {
        let mut rp = js::trim_str(body.get("repoPath"));
        let tid = js::trim_str(body.get("taskId"));
        if rp.is_empty() && !tid.is_empty() {
            if let Ok(Some(resolved)) = state.resolve_task_repo_fast(&tid) {
                rp = resolved;
            }
        }
        if rp.is_empty() {
            rp = path_str(&default_repo);
        }
        if rp.is_empty() || !Path::new(&rp).is_dir() {
            bail!("Chua chon thu muc Repo hop le de chuyen nhanh.");
        }
        // Pre-switch safety gate: refuse switching branch while Antigravity is actively editing this repo.
        let target_norm = path_str(&util::resolve_abs(&rp));
        let running_on_repo = state
            .active_runs
            .lock()
            .map(|runs| {
                runs.keys().any(|active_tid| {
                    state
                        .resolve_task_repo_fast(active_tid)
                        .ok()
                        .flatten()
                        .map(|r| !r.is_empty() && path_str(&util::resolve_abs(&r)) == target_norm)
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        if running_on_repo {
            return Ok(Some(ApiResponse::status(
                409,
                json!({
                    "ok": false,
                    "error": "Antigravity đang chạy trên repo này. Hãy dừng Agent trước khi chuyển nhánh.",
                }),
            )));
        }

        let target_branch = js::trim_str(body.get("branch"));
        let create_new = js::truthy(body.get("createNew"));
        let base_ref = js::trim_str(body.get("baseRef"));
        let dirty_strategy = js::or_str(body.get("dirtyStrategy"), "block");
        let rp_clone = rp.clone();
        let res = blocking(move || {
            let base_opt = if base_ref.is_empty() { None } else { Some(base_ref.as_str()) };
            crate::git::switch_git_branch(&rp_clone, &target_branch, create_new, base_opt, &dirty_strategy)
                .map_err(|e| anyhow!(e))
        })
        .await?;

        if res.get("switched").and_then(Value::as_bool) == Some(true) {
            state.close_acp_sessions_for_repo(&rp);
            let rp_buf = PathBuf::from(&rp);
            state.repo_index.invalidate(&rp_buf);
            state.repo_index.prewarm(rp_buf);
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.retain(|_, g| path_str(&util::resolve_abs(&g.repo_path)) != target_norm);
            }
            let ts = util::now_iso();
            state.broadcast(
                "branch-switched",
                json!({
                    "repoPath": rp,
                    "fromBranch": res.get("fromBranch").cloned().unwrap_or(json!("")),
                    "toBranch": res.get("toBranch").cloned().unwrap_or(json!("")),
                    "headSha": res.get("headSha").cloned().unwrap_or(json!("")),
                    "hasAutoStash": res.get("hasAutoStash").cloned().unwrap_or(json!(false)),
                    "ts": ts,
                }),
            );
            state.broadcast(
                "git-updated",
                json!({ "repoPath": rp, "fingerprint": ts, "ts": ts }),
            );
        }
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/git/stash-pop" {
        let mut rp = js::trim_str(body.get("repoPath"));
        let tid = js::trim_str(body.get("taskId"));
        if rp.is_empty() && !tid.is_empty() {
            if let Ok(Some(resolved)) = state.resolve_task_repo_fast(&tid) {
                rp = resolved;
            }
        }
        if rp.is_empty() {
            rp = path_str(&default_repo);
        }
        let stash_ref = js::trim_str(body.get("stashRef"));
        let rp_clone = rp.clone();
        let res = blocking(move || crate::git::pop_git_stash(&rp_clone, &stash_ref).map_err(|e| anyhow!(e))).await?;
        state.repo_index.invalidate(Path::new(&rp));
        let ts = util::now_iso();
        state.broadcast("git-updated", json!({ "repoPath": rp, "fingerprint": ts, "ts": ts }));
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/git/discard-whitespace" {
        let mut rp = js::trim_str(body.get("repoPath"));
        let tid = js::trim_str(body.get("taskId"));
        if rp.is_empty() && !tid.is_empty() {
            if let Ok(Some(resolved)) = state.resolve_task_repo_fast(&tid) {
                rp = resolved;
            }
        }
        if rp.is_empty() {
            rp = path_str(&default_repo);
        }
        let rp_clone = rp.clone();
        let res =
            blocking(move || crate::git::discard_whitespace_only_files(&rp_clone).map_err(|e| anyhow!(e))).await?;
        state.repo_index.invalidate(Path::new(&rp));
        let ts = util::now_iso();
        state.broadcast("git-updated", json!({ "repoPath": rp, "fingerprint": ts, "ts": ts }));
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "GET" && path == "/api/settings" {
        let s = state.current_settings();
        let s_clone = s.clone();
        let (detected_agents, active_agent) = blocking(move || {
            let detected: Vec<Value> = util::discover_all_agents(&s_clone.agy_bin)
                .into_iter()
                .map(|a| json!({
                    "provider": a.provider,
                    "label": a.label,
                    "bin": path_str(&a.bin),
                }))
                .collect();
            let active = util::resolve_active_agent(&s_clone.agent_provider, &s_clone.agy_bin)
                .map(|(provider, bin)| json!({ "provider": provider, "bin": path_str(&bin) }));
            Ok((detected, active))
        })
        .await?;
        return Ok(Some(ApiResponse::ok(json!({
            "ok": true,
            "settings": s,
            "detectedAgents": detected_agents,
            "activeAgent": active_agent,
            "effectiveDefaultRepo": path_str(&default_repo),
            "tasksDir": path_str(&tasks_dir),
            "settingsPath": path_str(&state.settings_path),
            "bridgePort": state.bridge_port,
            "bridgeOnline": state.bridge_online.load(std::sync::atomic::Ordering::Relaxed),
            "bridgeError": state.bridge_error_string(),
        }))));
    }

    if (method == "PATCH" || method == "POST") && path == "/api/settings" {
        let mut next = state.current_settings();
        if let Some(v) = body.get("defaultRepoPath").and_then(Value::as_str) {
            next.default_repo_path = v.trim().to_string();
        }
        if let Some(v) = body.get("pythonBin").and_then(Value::as_str) {
            next.python_bin = v.trim().to_string();
        }
        if let Some(v) = body.get("agyBin").and_then(Value::as_str) {
            next.agy_bin = v.trim().to_string();
        }
        if let Some(v) = body.get("agentProvider").and_then(Value::as_str) {
            let p = v.trim().to_ascii_lowercase();
            next.agent_provider = match p.as_str() {
                "agy" | "claude" | "codex" | "gemini" | "custom" => p,
                _ => "auto".to_string(),
            };
        }
        if let Some(v) = body.get("customAgentArgs").and_then(Value::as_str) {
            next.custom_agent_args = v.trim().to_string();
        }
        if let Some(v) = body.get("agyTransport").and_then(Value::as_str) {
            let t = v.trim().to_ascii_lowercase();
            next.agy_transport = if t == "headless" { "headless".into() } else { "acp".into() };
        }
        if let Some(v) = body.get("agySandbox").and_then(Value::as_bool) {
            next.agy_sandbox = v;
        }
        if let Some(v) = body.get("agyAgent").and_then(Value::as_str) {
            next.agy_agent = v.trim().to_string();
        }
        state.acp_manager.invalidate_caps_cache();
        let saved = state.update_settings(next)?;
        let eff = state.effective_default_repo();
        let s_clone = saved.clone();
        let (detected_agents, active_agent) = blocking(move || {
            let detected: Vec<Value> = util::discover_all_agents(&s_clone.agy_bin)
                .into_iter()
                .map(|a| json!({
                    "provider": a.provider,
                    "label": a.label,
                    "bin": path_str(&a.bin),
                }))
                .collect();
            let active = util::resolve_active_agent(&s_clone.agent_provider, &s_clone.agy_bin)
                .map(|(provider, bin)| json!({ "provider": provider, "bin": path_str(&bin) }));
            Ok((detected, active))
        })
        .await?;
        state.broadcast("settings-updated", json!({ "settings": saved, "defaultRepoPath": path_str(&eff), "activeAgent": active_agent }));
        return Ok(Some(ApiResponse::ok(json!({
            "ok": true,
            "settings": saved,
            "detectedAgents": detected_agents,
            "activeAgent": active_agent,
            "effectiveDefaultRepo": path_str(&eff),
        }))));
    }

    if method == "GET" && path == "/api/agy/capabilities" {
        let force_refresh = query
            .get("refresh")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let st = state.clone();
        let report = blocking(move || Ok(crate::acp::inspect_agy_capabilities(&st, force_refresh))).await?;
        return Ok(Some(ApiResponse::ok(report)));
    }

    if method == "GET" && path == "/api/agy/conversations" {
        let limit = query
            .get("limit")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(40);
        let sort = query.get("sort").cloned().unwrap_or_else(|| "age".into());
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::list_conversations(&st, limit, &sort)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/conversations/compact" {
        let ids: Vec<String> = body
            .get("ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::compact_conversations(&st, &ids)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/conversations/clean" {
        let ids: Vec<String> = body
            .get("ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let older_than = js::or_str(body.get("olderThan"), "");
        let keep_recent = body
            .get("keepRecent")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::clean_conversations(&st, &ids, &older_than, keep_recent)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "GET" && path == "/api/agy/extensions" {
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::list_extensions(&st)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/mcp/toggle" {
        let name = js::trim_str(body.get("name"));
        let enable = body.get("enable").and_then(Value::as_bool).unwrap_or(true);
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::toggle_mcp(&st, &name, enable)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/plugins/toggle" {
        let name = js::trim_str(body.get("name"));
        let enable = body.get("enable").and_then(Value::as_bool).unwrap_or(true);
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::toggle_plugin(&st, &name, enable)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/login" {
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::launch_agy_login_terminal(&st)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "GET" && path == "/api/agy/remote-control" {
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::get_remote_control_status(&st)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/remote-control" {
        let action = js::trim_str(body.get("action"));
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::set_remote_control(&st, &action)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "GET" && path == "/api/terminal/list" {
        let items = state.terminal_manager.list();
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "sessions": items }))));
    }

    if method == "POST" && path == "/api/terminal/open" {
        let term_id = js::or_str(body.get("termId"), "term-1");
        let req_cwd = js::trim_str(body.get("cwd"));
        let cwd = if !req_cwd.is_empty() && Path::new(&req_cwd).is_dir() {
            PathBuf::from(req_cwd)
        } else {
            default_repo.clone()
        };
        let cols = body.get("cols").and_then(Value::as_u64).unwrap_or(100) as u16;
        let rows = body.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
        let st = state.clone();
        let res = blocking(move || st.terminal_manager.open_or_attach(&st, &term_id, &cwd, cols, rows)).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/terminal/input" {
        let term_id = js::or_str(body.get("termId"), "term-1");
        let data = body.get("data").and_then(Value::as_str).unwrap_or("").to_string();
        let ok = state.terminal_manager.write(&term_id, &data)?;
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "written": ok }))));
    }

    if method == "POST" && path == "/api/terminal/resize" {
        let term_id = js::or_str(body.get("termId"), "term-1");
        let cols = body.get("cols").and_then(Value::as_u64).unwrap_or(100) as u16;
        let rows = body.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
        let ok = state.terminal_manager.resize(&term_id, cols, rows)?;
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "resized": ok }))));
    }

    if method == "POST" && path == "/api/terminal/kill" {
        let term_id = js::or_str(body.get("termId"), "term-1");
        let killed = state.terminal_manager.kill(&term_id);
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "killed": killed }))));
    }

    if method == "GET" && path == "/api/env-check" {
        let cur_settings = state.current_settings();
        let eff_repo = default_repo.clone();
        let bridge_online = state.bridge_online.load(std::sync::atomic::Ordering::Relaxed);
        let bridge_port = state.bridge_port;
        let bridge_error = state.bridge_error_string();
        let report = blocking(move || Ok(run_environment_health_check(&cur_settings, &eff_repo, bridge_online, bridge_port, &bridge_error))).await?;
        return Ok(Some(ApiResponse::ok(report)));
    }

    if method == "POST" && path == "/api/open-system-path" {
        let target = js::trim_str(body.get("target"));
        let (path_to_open, reveal) = match target.as_str() {
            "tasksDir" => (tasks_dir.clone(), false),
            "defaultRepo" => (default_repo.clone(), false),
            "figmaPlugin" => (util::ensure_figma_plugin_extracted()?, true),
            _ => bail!("Target khong hop le (chi ho tro tasksDir | defaultRepo | figmaPlugin)"),
        };
        if path_to_open.as_os_str().is_empty() || !path_to_open.exists() {
            bail!("Thu muc hoac tep chua ton tai: {}", path_to_open.display());
        }
        open_in_file_manager(&path_to_open, reveal)?;
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "path": path_str(&path_to_open) }))));
    }

    if method == "GET" && path == "/api/app/update-check" {
        let info = check_app_update().await;
        return Ok(Some(ApiResponse::ok(info)));
    }

    if method == "POST" && path == "/api/app/update-install" {
        trigger_app_self_update()?;
        return Ok(Some(ApiResponse::ok(json!({
            "ok": true,
            "started": true,
            "message": "Dang tai va cai dat ban moi. Kounter se tu khoi dong lai sau vai giay."
        }))));
    }

    if method == "GET" && path == "/api/live-chrome/status" {
        let probe_main = query
            .get("probeMain")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let status = crate::live_parity::get_live_chrome_status(probe_main).await;
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "chrome": status }))));
    }

    if method == "POST" && path == "/api/live-chrome/launch" {
        let initial_url = body.get("url").and_then(Value::as_str);
        let res = crate::live_parity::launch_live_chrome(initial_url).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/figma-bundle" {
        let target = match query.get("taskId").filter(|s| !s.is_empty()) {
            Some(q) => q.clone(),
            None => js::or_str(body.get("taskId"), ""),
        };
        let _guard = state.task_lock.lock().await;
        let (task, screen) = blocking(move || {
            let mut task = if target.is_empty() { None } else { read_task(&tasks_dir, &target)? };
            if task.is_none() {
                let meta = body.get("meta");
                let file_name = meta.and_then(|m| m.get("fileName"));
                let node_name = meta.and_then(|m| m.get("nodeName"));
                let title = if js::truthy(file_name) {
                    file_name.cloned().unwrap_or(Value::Null)
                } else if js::truthy(node_name) {
                    node_name.cloned().unwrap_or(Value::Null)
                } else {
                    json!("New Feature")
                };
                task = Some(tasks::create_empty_task(&tasks_dir, &default_repo, title)?);
            }
            let mut task = task.unwrap_or(Value::Null);
            let screen = crate::figma::ingest_figma_bundle(&tasks_dir, &mut task, &body)?;
            Ok((task, screen))
        })
        .await?;
        state.broadcast("figma-received", json!({ "task": task, "screen": screen }));
        return Ok(Some(ApiResponse::ok(json!({
            "ok": true,
            "taskId": task["id"],
            "screenId": screen["id"],
            "task": task,
        }))));
    }

    if method == "POST" && path == "/api/export-assets" {
        let task_id = js::trim_str(body.get("taskId"));
        let req_repo = js::trim_str(body.get("repoPath"));
        let raw_target_dir = js::trim_str(body.get("targetDir"));
        let raw_icon_dir = js::trim_str(body.get("iconDir"));
        let raw_image_dir = js::trim_str(body.get("imageDir"));
        let add_prefix = body.get("addPrefix").and_then(Value::as_bool).unwrap_or(true);
        let svg_opts: crate::svg_export::SvgExportOptions = body
            .get("options")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let assets = body
            .get("assets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if assets.is_empty() {
            return Ok(Some(ApiResponse::status(
                400,
                json!({ "ok": false, "error": "Danh sach assets rong" }),
            )));
        }

        let td = tasks_dir.clone();
        let dr = default_repo.clone();
        let saved = blocking(move || {
            let repo_root = if !task_id.is_empty() {
                let task_repo = read_task(&td, &task_id)?
                    .and_then(|t| t.get("repoPath").and_then(Value::as_str).map(String::from))
                    .unwrap_or_default();
                if !task_repo.is_empty() {
                    util::resolve_abs(&task_repo)
                } else {
                    dr.clone()
                }
            } else if !req_repo.is_empty() {
                util::resolve_abs(&req_repo)
            } else {
                dr.clone()
            };

            let home_dir = dirs::home_dir();
            let is_home_root = home_dir.as_deref() == Some(repo_root.as_path());
            if repo_root.as_os_str().is_empty() || !repo_root.is_dir() || is_home_root {
                bail!("Chua chon thu muc Repo hop le. Hay mo Kounter -> Cai dat de chon thu muc du an truoc khi luu asset.");
            }

            let detected = detect_repo_asset_dirs(&repo_root);
            let default_icon_dir = detected["iconDir"]
                .as_str()
                .unwrap_or("src/assets/icon")
                .to_string();
            let default_image_dir = detected["imageDir"]
                .as_str()
                .unwrap_or("src/assets/images")
                .to_string();

            // If caller passed iconDir/imageDir, route icons and images to separate folders.
            // If caller only passed legacy targetDir, keep backwards-compatible single target.
            let use_split_dirs = !raw_icon_dir.is_empty() || !raw_image_dir.is_empty() || raw_target_dir.is_empty();
            let icon_rel = if !raw_icon_dir.is_empty() {
                sanitize_rel_dir(&raw_icon_dir, "iconDir")?
            } else if use_split_dirs {
                sanitize_rel_dir(&default_icon_dir, "iconDir")?
            } else {
                sanitize_rel_dir(&raw_target_dir, "targetDir")?
            };
            let image_rel = if !raw_image_dir.is_empty() {
                sanitize_rel_dir(&raw_image_dir, "imageDir")?
            } else if use_split_dirs {
                sanitize_rel_dir(&default_image_dir, "imageDir")?
            } else {
                sanitize_rel_dir(&raw_target_dir, "targetDir")?
            };

            let icon_out_dir = repo_root.join(&icon_rel);
            let image_out_dir = repo_root.join(&image_rel);

            let mut results: Vec<Value> = Vec::new();
            let mut used_paths_ci: std::collections::HashSet<(PathBuf, String)> =
                std::collections::HashSet::new();
            let mut icon_count: usize = 0;
            let mut image_count: usize = 0;

            for asset in &assets {
                let raw_name = js::or_str(asset.get("fileName"), "asset.svg");
                let safe = util::sanitize_file_name(&raw_name, "asset.svg");
                let kind_s = asset.get("kind").and_then(Value::as_str);
                let mime_s = asset.get("mimeType").and_then(Value::as_str);
                let is_svg = matches!(kind_s, Some(k) if k.eq_ignore_ascii_case("svg"))
                    || matches!(mime_s, Some(m) if m.eq_ignore_ascii_case("image/svg+xml"))
                    || (kind_s.is_none() && safe.to_ascii_lowercase().ends_with(".svg"));

                let (bytes, width, height, prefixed_id_count, current_color_applied) = if is_svg {
                    let raw_svg = if let Some(Value::String(s)) = asset.get("svg") {
                        s.clone()
                    } else if let Some(Value::String(b64)) = asset.get("base64") {
                        String::from_utf8(js::decode_base64(b64))
                            .map_err(|_| anyhow!("SVG \"{safe}\" khong hop le UTF-8"))?
                    } else {
                        bail!("Asset \"{safe}\" thieu du lieu svg/base64");
                    };
                    let opt = crate::svg_export::optimize_svg(&raw_svg, &safe, &svg_opts);
                    (
                        opt.svg.into_bytes(),
                        opt.width.or_else(|| asset.get("width").and_then(Value::as_f64)),
                        opt.height.or_else(|| asset.get("height").and_then(Value::as_f64)),
                        opt.prefixed_id_count,
                        opt.current_color_applied,
                    )
                } else {
                    let b64 = asset
                        .get("base64")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("Asset \"{safe}\" thieu base64"))?;
                    let raw = js::decode_base64(b64);
                    let w = asset.get("width").and_then(Value::as_f64);
                    let h = asset.get("height").and_then(Value::as_f64);
                    (raw, w, h, 0, false)
                };

                let category = crate::figma::classify_export_category(
                    asset.get("category").and_then(Value::as_str),
                    &safe,
                    is_svg,
                    width,
                    height,
                );
                let mut final_name = if add_prefix {
                    crate::figma::ensure_category_prefix(&safe, category, is_svg)
                } else {
                    // Enforce matching extension even when addPrefix is false
                    let stem = match safe.rsplit_once('.') {
                        Some((s, _)) if !s.is_empty() => s,
                        _ => safe.as_str(),
                    };
                    let ext = match safe.rsplit_once('.') {
                        Some((_, e)) if !e.is_empty() => format!(".{}", e.to_ascii_lowercase()),
                        _ => String::new(),
                    };
                    if is_svg {
                        format!("{stem}.svg")
                    } else if ext.is_empty() || ext == ".svg" {
                        format!("{stem}.png")
                    } else {
                        format!("{stem}{ext}")
                    }
                };

                let (target_rel, out_dir) = if category == "icon" {
                    icon_count += 1;
                    (&icon_rel, &icon_out_dir)
                } else {
                    image_count += 1;
                    (&image_rel, &image_out_dir)
                };
                // Deduplicate case-insensitive collisions within the same batch
                if used_paths_ci.contains(&(out_dir.clone(), final_name.to_ascii_lowercase())) {
                    let (stem, ext) = match final_name.rsplit_once('.') {
                        Some((s, e)) => (s.to_string(), format!(".{e}")),
                        None => (final_name.clone(), String::new()),
                    };
                    let mut n = 2;
                    loop {
                        let cand = format!("{stem}-{n}{ext}");
                        if !used_paths_ci.contains(&(out_dir.clone(), cand.to_ascii_lowercase())) {
                            final_name = cand;
                            break;
                        }
                        n += 1;
                    }
                }
                used_paths_ci.insert((out_dir.clone(), final_name.to_ascii_lowercase()));
                std::fs::create_dir_all(out_dir)?;

                let abs_file = out_dir.join(&final_name);
                std::fs::write(&abs_file, &bytes)?;
                let rel_file = format!("{}/{}", target_rel.trim_end_matches('/'), final_name);
                results.push(json!({
                    "fileName": final_name,
                    "category": category,
                    "relPath": rel_file,
                    "absPath": path_str(&abs_file),
                    "sizeBytes": bytes.len(),
                    "width": width,
                    "height": height,
                    "kind": if is_svg { "svg" } else { kind_s.unwrap_or("png@2x") },
                    "prefixedIdCount": prefixed_id_count,
                    "currentColorApplied": current_color_applied,
                }));
            }

            Ok(json!({
                "ok": true,
                "targetDir": icon_rel,
                "iconDir": icon_rel,
                "imageDir": image_rel,
                "iconCount": icon_count,
                "imageCount": image_count,
                "absIconDir": path_str(&icon_out_dir),
                "absImageDir": path_str(&image_out_dir),
                "repoPath": path_str(&repo_root),
                "saved": results,
            }))
        })
        .await?;

        return Ok(Some(ApiResponse::ok(saved)));
    }

    if method == "GET" && path == "/api/tasks" {
        let _guard = state.task_lock.lock().await;
        let td = tasks_dir.clone();
        let dr = default_repo.clone();
        let (tasks, focus, asset_dirs) = blocking(move || {
            let focus_path = td.join(".focus.json");
            let focus: Option<Value> = if focus_path.exists() {
                std::fs::read_to_string(&focus_path)
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            } else {
                None
            };
            Ok((tasks::list_tasks(&td)?, focus, detect_repo_asset_dirs(&dr)))
        })
        .await?;
        return Ok(Some(ApiResponse::ok(json!({
            "ok": true,
            "tasks": tasks,
            "focus": focus,
            "defaultRepoPath": path_str(&state.effective_default_repo()),
            "assetDirs": asset_dirs,
        }))));
    }

    if method == "POST" && path == "/api/studio/focus" {
        let _guard = state.task_lock.lock().await;
        let task_id = js::trim_str(body.get("taskId"));
        let tab = js::or_str(body.get("tab"), "inputs");
        let task_opt = if task_id.is_empty() {
            None
        } else {
            read_task(&tasks_dir, &task_id)?
        };
        let focus_obj = json!({
            "taskId": if task_id.is_empty() { Value::Null } else { json!(task_id) },
            "tab": tab,
        });
        let focus_path = tasks_dir.join(".focus.json");
        let _ = std::fs::create_dir_all(&tasks_dir);
        let _ = std::fs::write(&focus_path, serde_json::to_string_pretty(&focus_obj)?);

        let mut payload = focus_obj.clone();
        if let Some(ref t) = task_opt {
            obj_mut(&mut payload).insert("task".into(), t.clone());
        }
        state.broadcast("studio-focus", payload.clone());
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "focus": focus_obj }))));
    }

    if method == "POST" && path == "/api/tlgp/gdocs-auth" {
        let data = crate::tlgp_gdocs::start_gdocs_auth_login(state.clone()).await?;
        return Ok(Some(ApiResponse::ok(data)));
    }

    if method == "POST" && path == "/api/tlgp/gdocs-logout" {
        let data = blocking(crate::tlgp_gdocs::logout_gdocs_auth).await?;
        return Ok(Some(ApiResponse::ok(data)));
    }

    if method == "POST" && path == "/api/tlgp/gdocs-inspect" {
        let target_doc_url = js::or_str(body.get("targetDocUrl"), "");
        let tab_id = js::or_str(body.get("tabId"), "");
        let data = blocking(move || crate::tlgp_gdocs::inspect_google_doc(&target_doc_url, &tab_id)).await?;
        return Ok(Some(ApiResponse::ok(data)));
    }

    if method == "POST" && path == "/api/tasks" {
        let _guard = state.task_lock.lock().await;
        let title = if js::truthy(body.get("title")) { body["title"].clone() } else { json!("New Feature") };
        let mut task = tasks::create_empty_task(&tasks_dir, &default_repo, title)?;
        if js::truthy(body.get("repoPath")) {
            obj_mut(&mut task).insert("repoPath".into(), body["repoPath"].clone());
        }
        if js::truthy(body.get("gitBranch")) {
            obj_mut(&mut task).insert("gitBranch".into(), body["gitBranch"].clone());
        } else {
            let rp_now = js::or_str(task.get("repoPath"), "");
            if !rp_now.is_empty() && Path::new(&rp_now).is_dir() {
                let info = crate::git::get_git_preflight_info(&rp_now);
                let cur_b = js::trim_str(info.get("currentBranch"));
                if !cur_b.is_empty() && cur_b != "HEAD" {
                    obj_mut(&mut task).insert("gitBranch".into(), json!(cur_b));
                }
            }
        }
        write_task(&tasks_dir, &mut task)?;
        let tid = tasks::task_id_of(&task);
        let rp = js::or_str(task.get("repoPath"), "");
        state.set_task_repo_cache(&tid, Some(&rp));
        state.broadcast("task-updated", task.clone());
        return Ok(Some(ApiResponse::status(201, json!({ "ok": true, "task": task }))));
    }

    if method == "DELETE" && path == "/api/tasks" {
        let _guard = state.task_lock.lock().await;
        let ids: Vec<String> = blocking({
            let td = tasks_dir.clone();
            move || Ok(tasks::list_tasks(&td)?.into_iter().map(|t| tasks::task_id_of(&t)).collect::<Vec<_>>())
        })
        .await?;
        for id in &ids {
            state.cleanup_task_caches(id);
            agy::stop_run(&state, id);
            state.acp_manager.shutdown_task(id);
            crate::annotator::stop_annotator(&state, id);
            let _ = std::fs::remove_dir_all(task_dir(&tasks_dir, id)?);
            state.broadcast("task-deleted", json!({ "taskId": id }));
        }
        let _ = std::fs::remove_file(tasks_dir.join(".focus.json"));
        return Ok(Some(ApiResponse::ok(json!({ "ok": true, "deleted": ids.len() }))));
    }

    if method == "GET" {
        if let Some(c) = RE_SCREEN_DIFF.captures(path) {
            let task_id = c[1].to_string();
            let screen_id = c[2].to_string();
            let base_q = query.get("baseId").map(|s| s.trim().to_string()).unwrap_or_default();
            let Some(task) = read_task(&tasks_dir, &task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            let screens = task.get("screens").and_then(Value::as_array);
            let var_scr = screens.and_then(|a| {
                a.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(screen_id.as_str()))
            });
            let Some(var_scr) = var_scr else {
                return Ok(Some(ApiResponse::not_found("Screen khong ton tai")));
            };
            let base_id = if !base_q.is_empty() {
                base_q
            } else {
                let p = js::trim_str(var_scr.get("parentScreenId"));
                if !p.is_empty() { p } else { js::trim_str(var_scr.get("stateOfScreenId")) }
            };
            let base_scr = if base_id.is_empty() || base_id == screen_id {
                None
            } else {
                screens.and_then(|a| {
                    a.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(base_id.as_str()))
                })
            };
            let Some(base_scr) = base_scr else {
                return Ok(Some(ApiResponse::ok(json!({
                    "ok": true,
                    "baseScreenId": "",
                    "baseScreenName": "",
                    "variantChanges": [],
                    "styleChanges": [],
                    "assetChanges": [],
                    "addedTexts": [],
                    "removedTexts": [],
                    "addedNodes": [],
                    "removedNodes": [],
                    "newAssets": [],
                    "sharedAssetCount": 0,
                    "totalChangeCount": 0,
                }))));
            };
            let res = crate::prompts::compute_state_diff_json(&tasks_dir, &task_id, base_scr, var_scr);
            return Ok(Some(ApiResponse::ok(res)));
        }
    }

    if let Some(c) = RE_SCREEN.captures(path) {
        let task_id = c[1].to_string();
        let screen_id = c[2].to_string();
        let guard = state.task_lock.lock().await;
        let Some(mut task) = read_task(&tasks_dir, &task_id)? else {
            return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
        };
        let idx = task
            .get("screens")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().position(|s| s.get("id").and_then(Value::as_str) == Some(screen_id.as_str())));
        let Some(idx) = idx else {
            return Ok(Some(ApiResponse::not_found("Screen khong ton tai")));
        };
        if method == "PATCH" {
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                let scr = obj_mut(&mut screens[idx]);
                for k in [
                    "name",
                    "screenName",
                    "routeHint",
                    "notes",
                    "included",
                    "stateOfScreenId",
                    "parentScreenId",
                    "frameRole",
                    "componentName",
                    "displayCondition",
                    "sharedInScreenIds",
                    "stateLabel",
                    "progressStatus",
                    "captureSelector",
                    "liveDiffPct",
                    "hasLiveDiff",
                ] {
                    if let Some(v) = body.get(k) {
                        scr.insert(k.into(), v.clone());
                    }
                }
                // Keep parentScreenId and stateOfScreenId synchronized
                if body.get("parentScreenId").is_some() && body.get("stateOfScreenId").is_none() {
                    let p = js::trim_str(scr.get("parentScreenId"));
                    scr.insert("stateOfScreenId".into(), json!(p));
                } else if body.get("stateOfScreenId").is_some() && body.get("parentScreenId").is_none() {
                    let p = js::trim_str(scr.get("stateOfScreenId"));
                    scr.insert("parentScreenId".into(), json!(p));
                }
                // Reference frames are excluded from code prompt by default
                if js::trim_str(scr.get("frameRole")) == "reference" && body.get("included").is_none() {
                    scr.insert("included".into(), json!(false));
                }
            }
            // Cycle-safe 3-level hierarchy validation (Screen -> Component -> State/Responsive)
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                let role = js::trim_str(screens[idx].get("frameRole"));
                let raw_parent = {
                    let p = js::trim_str(screens[idx].get("parentScreenId"));
                    if !p.is_empty() { p } else { js::trim_str(screens[idx].get("stateOfScreenId")) }
                };
                let mut valid_parent = raw_parent;
                if role == "screen" || role == "shared-component" || role == "reference" || valid_parent == screen_id {
                    valid_parent.clear();
                } else if !valid_parent.is_empty() {
                    let mut cur = valid_parent.clone();
                    let mut visited = std::collections::HashSet::new();
                    visited.insert(screen_id.clone());
                    let mut has_cycle_or_missing = false;
                    while !cur.is_empty() {
                        if !visited.insert(cur.clone()) {
                            has_cycle_or_missing = true;
                            break;
                        }
                        let Some(p_scr) = screens
                            .iter()
                            .find(|s| s.get("id").and_then(Value::as_str) == Some(cur.as_str()))
                        else {
                            has_cycle_or_missing = true;
                            break;
                        };
                        let next = {
                            let np = js::trim_str(p_scr.get("parentScreenId"));
                            if !np.is_empty() { np } else { js::trim_str(p_scr.get("stateOfScreenId")) }
                        };
                        cur = next;
                    }
                    if has_cycle_or_missing {
                        valid_parent.clear();
                    }
                }
                let scr = obj_mut(&mut screens[idx]);
                scr.insert("parentScreenId".into(), json!(valid_parent));
                scr.insert("stateOfScreenId".into(), json!(valid_parent));
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            return Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))));
        }
        if method == "DELETE" {
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                screens.remove(idx);
                // Promote first orphan child (if any) to top-level and re-link siblings
                let mut promoted_id: Option<String> = None;
                for s in screens.iter_mut() {
                    let matches_deleted = s.get("parentScreenId").and_then(Value::as_str) == Some(screen_id.as_str())
                        || s.get("stateOfScreenId").and_then(Value::as_str) == Some(screen_id.as_str());
                    if matches_deleted {
                        if let Some(ref pid) = promoted_id {
                            obj_mut(s).insert("parentScreenId".into(), json!(pid));
                            obj_mut(s).insert("stateOfScreenId".into(), json!(pid));
                        } else {
                            promoted_id = s.get("id").and_then(Value::as_str).map(String::from);
                            obj_mut(s).insert("parentScreenId".into(), json!(""));
                            obj_mut(s).insert("stateOfScreenId".into(), json!(""));
                            if js::trim_str(s.get("frameRole")) == "state" {
                                obj_mut(s).insert("frameRole".into(), json!("screen"));
                            }
                        }
                    }
                }
            }
            let _ = std::fs::remove_dir_all(tasks::screen_dir(&tasks_dir, &task_id, &screen_id)?);
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            return Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))));
        }
        drop(guard);
    }

    let Some(c) = RE_TASK.captures(path) else {
        return Ok(None);
    };
    let task_id = c[1].to_string();
    let sub = c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default();

    // =========================================================================
    // Lock-free Fast Path: hot Workbench, Search, Diff & ACP polling routes
    // Never wait on `task_lock` and never parse multi-MB `task.json` files!
    // =========================================================================
    match (method, sub.as_str()) {
        ("GET", "/acp-session") => {
            let snap = state.acp_manager.session_snapshot(&task_id);
            return Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "active": snap.is_some(),
                "session": snap.unwrap_or_else(|| json!({ "connected": false })),
            }))));
        }
        ("POST", "/acp-permission") => {
            let request_id = js::trim_str(body.get("requestId"));
            let option_id = body
                .get("optionId")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let cancelled = js::truthy(body.get("cancelled"));
            let delivered = state
                .acp_manager
                .respond_permission(&task_id, request_id, option_id, cancelled)?;
            return Ok(Some(ApiResponse::ok(json!({ "ok": true, "delivered": delivered }))));
        }
        ("POST", "/acp-config") => {
            let config_id = js::trim_str(body.get("configId"));
            let value = js::trim_str(body.get("value"));
            let applied = if !config_id.is_empty() && !value.is_empty() {
                state.acp_manager.set_config(&task_id, config_id, value)
            } else {
                false
            };
            return Ok(Some(ApiResponse::ok(json!({ "ok": true, "applied": applied }))));
        }
        ("GET", "/repo-files") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            let q = query.get("q").cloned().unwrap_or_default();
            let limit = query.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(20);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                return Ok(Some(ApiResponse::ok(json!({ "ok": true, "files": [] }))));
            }
            let rp = PathBuf::from(&repo_path);
            let idx = state.repo_index.clone();
            let files = blocking(move || Ok(idx.search(&rp, &q, limit))).await?;
            return Ok(Some(ApiResponse::ok(json!({ "ok": true, "files": files }))));
        }
        ("GET", "/changed-files-diff") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            let summary_only = query
                .get("summary")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let no_diff = query
                .get("noDiff")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let target = query.get("file").cloned();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                return Ok(Some(ApiResponse::ok(json!({
                    "ok": true,
                    "count": 0,
                    "files": [],
                    "selectedFile": null,
                    "diff": "",
                }))));
            }
            let rp = PathBuf::from(&repo_path);
            if summary_only {
                let idx = state.repo_index.clone();
                let count = blocking(move || Ok(idx.git_status_snapshot(&rp, false).len())).await?;
                return Ok(Some(ApiResponse::ok(json!({ "ok": true, "count": count }))));
            }
            let res = blocking(move || {
                crate::agy_ext::get_repo_changed_files_diff(&rp, target.as_deref(), !no_diff)
            })
            .await?;
            return Ok(Some(ApiResponse::ok(res)));
        }
        ("GET", "/repo-tree") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                return Ok(Some(ApiResponse::ok(json!({ "ok": true, "dir": "", "entries": [] }))));
            }
            let dir = query.get("dir").cloned().unwrap_or_default();
            let force = query
                .get("refresh")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let rp = PathBuf::from(&repo_path);
            let idx = state.repo_index.clone();
            let res = blocking(move || {
                let status_map = idx.git_status_snapshot(&rp, force);
                crate::workbench::list_repo_tree(&rp, &dir, &status_map)
            })
            .await?;
            return Ok(Some(ApiResponse::ok(res)));
        }
        ("GET", "/repo-file") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let rel = query.get("path").cloned().unwrap_or_default();
            let rp = PathBuf::from(&repo_path);
            let idx = state.repo_index.clone();
            let res = blocking(move || {
                let status_map = idx.git_status_snapshot(&rp, false);
                crate::workbench::read_repo_file_with_base(&rp, &rel, &status_map)
            })
            .await?;
            return Ok(Some(ApiResponse::ok(res)));
        }
        ("POST", "/repo-file") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let rel = js::trim_str(body.get("path"));
            let content = body.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            let rp = PathBuf::from(&repo_path);
            let rp_inv = rp.clone();
            let res = blocking(move || crate::workbench::write_repo_file(&rp, &rel, &content)).await?;
            state.repo_index.invalidate_status(&rp_inv);
            state.broadcast(
                "git-updated",
                json!({ "repoPath": repo_path, "fingerprint": util::now_iso(), "ts": util::now_iso() }),
            );
            return Ok(Some(ApiResponse::ok(res)));
        }
        ("POST", "/revert-file") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let rel = js::trim_str(body.get("path"));
            let rp = PathBuf::from(&repo_path);
            let rp_inv = rp.clone();
            let res = blocking(move || crate::workbench::revert_repo_file(&rp, &rel)).await?;
            state.repo_index.invalidate(&rp_inv);
            state.broadcast(
                "git-updated",
                json!({ "repoPath": repo_path, "fingerprint": util::now_iso(), "ts": util::now_iso() }),
            );
            return Ok(Some(ApiResponse::ok(res)));
        }
        ("POST", "/git-quick-commit") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let paths: Vec<String> = body
                .get("paths")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let msg = js::or_str(body.get("message"), "");
            let rp = PathBuf::from(&repo_path);
            let rp_inv = rp.clone();
            let res = blocking(move || crate::workbench::git_quick_commit(&rp, &paths, &msg)).await?;
            state.repo_index.invalidate(&rp_inv);
            state.broadcast(
                "git-updated",
                json!({ "repoPath": repo_path, "fingerprint": util::now_iso(), "ts": util::now_iso() }),
            );
            return Ok(Some(ApiResponse::ok(res)));
        }
        _ => {}
    }

    let task_mu = state.task_lock_for(&task_id);
    let guard = task_mu.lock().await;
    let Some(mut task) = read_task(&tasks_dir, &task_id)? else {
        return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
    };
    let repo_path = js::or_str(task.get("repoPath"), "");
    state.set_task_repo_cache(&task_id, Some(&repo_path));

    match (method, sub.as_str()) {
        ("PATCH", "") => {
            for key in [
                "title",
                "repoPath",
                "gitBranch",
                "mode",
                "model",
                "effort",
                "autoApprove",
                "tlnvNote",
                "tlnvScope",
                "apiNote",
                "extraPrompt",
                "tlgpConfig",
                "tlgpSkillConfig",
                "conversationId",
                "chatSessionStartIdx",
                "targetFeatureDir",
                "apiMode",
                "selectedSharedComponents",
                "selectedUcSections",
                "behaviorNotes",
                "activeWaveLabel",
            ] {
                if let Some(v) = body.get(key) {
                    obj_mut(&mut task).insert(key.into(), v.clone());
                }
            }
            let has_tlnv = task.get("tlnvFiles").and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false);
            if body.get("tlnvScope").is_some() && has_tlnv {
                crate::prompts::compile_tlnv_digest(&tasks_dir, &task)?;
            }
            write_task(&tasks_dir, &mut task)?;
            let next_repo = js::or_str(task.get("repoPath"), "");
            state.set_task_repo_cache(&task_id, Some(&next_repo));
            if !next_repo.is_empty() && Path::new(&next_repo).is_dir() {
                state.repo_index.prewarm(PathBuf::from(&next_repo));
            }
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("DELETE", "") => {
            if !repo_path.trim().is_empty() {
                crate::checkpoint::cleanup_task_checkpoints(Path::new(&repo_path), &task_id);
            }
            state.cleanup_task_caches(&task_id);
            agy::stop_run(&state, &task_id);
            state.acp_manager.shutdown_task(&task_id);
            crate::annotator::stop_annotator(&state, &task_id);
            let dir = task_dir(&tasks_dir, &task_id)?;
            if let Err(err) = std::fs::remove_dir_all(&dir) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    return Err(err.into());
                }
            }
            let focus_path = tasks_dir.join(".focus.json");
            if let Ok(raw) = std::fs::read_to_string(&focus_path) {
                let matches_deleted = serde_json::from_str::<Value>(&raw)
                    .ok()
                    .and_then(|v| v.get("taskId").and_then(Value::as_str).map(|s| s == task_id))
                    .unwrap_or(false);
                if matches_deleted {
                    let _ = std::fs::remove_file(&focus_path);
                }
            }
            state.broadcast("task-deleted", json!({ "taskId": task_id }));
            Ok(Some(ApiResponse::ok(json!({ "ok": true }))))
        }

        ("POST", "/docs") => {
            tasks::add_docs(&tasks_dir, &mut task, &body)?;
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("DELETE", "/docs") => {
            tasks::remove_docs(&tasks_dir, &mut task, &body)?;
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("POST", "/run") => {
            let result = agy::start_agy_run(&state, &mut task, RunOptions::from_value(&body))?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("POST", "/acp-close") => {
            let closed = state.acp_manager.close_session(&task_id);
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "closed": closed }))))
        }

        ("POST", "/checkpoints/preview") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo hop le.");
            }
            let target_tree = js::trim_str(body.get("targetTree"));
            let ckpt_branch = js::trim_str(body.get("checkpointBranch"));
            let rp = PathBuf::from(&repo_path);
            let res = blocking(move || {
                crate::checkpoint::preview_revert_to_tree(&rp, &target_tree, &ckpt_branch)
            })
            .await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/checkpoints/revert") => {
            if state.active_runs.lock().map(|r| r.contains_key(&task_id)).unwrap_or(false) {
                return Ok(Some(ApiResponse::status(
                    409,
                    json!({ "ok": false, "error": "Antigravity đang chạy. Hãy dừng Agent trước khi Revert code." }),
                )));
            }
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo hop le.");
            }
            let target_tree = js::trim_str(body.get("targetTree"));
            let run_id = js::trim_str(body.get("runId"));
            let rewind_chat = js::truthy(body.get("rewindChat"));
            let rp = PathBuf::from(&repo_path);
            let tid_c = task_id.clone();
            let res = blocking(move || {
                crate::checkpoint::revert_workspace_to_tree(&rp, &tid_c, &target_tree, true)
            })
            .await?;

            state.repo_index.invalidate(Path::new(&repo_path));
            let ts = util::now_iso();
            state.broadcast("git-updated", json!({ "repoPath": repo_path, "fingerprint": ts, "ts": ts }));

            if rewind_chat && !run_id.is_empty() {
                state.acp_manager.close_session(&task_id);
                let mut runs: Vec<Value> = task
                    .get("runs")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if let Some(pos) = runs
                    .iter()
                    .position(|r| r.get("runId").and_then(Value::as_str) == Some(run_id.as_str()))
                {
                    runs.truncate(pos);
                    let cur_start = task.get("chatSessionStartIdx").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if cur_start > runs.len() {
                        obj_mut(&mut task).insert("chatSessionStartIdx".into(), json!(runs.len()));
                    }
                    obj_mut(&mut task).insert("runs".into(), Value::Array(runs));
                    obj_mut(&mut task).insert("conversationId".into(), Value::Null);
                    write_task(&tasks_dir, &mut task)?;
                    state.broadcast("task-updated", task.clone());
                }
            }
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/checkpoints/undo") => {
            drop(guard);
            if state.active_runs.lock().map(|r| r.contains_key(&task_id)).unwrap_or(false) {
                return Ok(Some(ApiResponse::status(
                    409,
                    json!({ "ok": false, "error": "Antigravity đang chạy. Hãy dừng Agent trước khi hoàn tác Revert." }),
                )));
            }
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo hop le.");
            }
            let rp = PathBuf::from(&repo_path);
            let tid_c = task_id.clone();
            let res = blocking(move || crate::checkpoint::undo_last_revert(&rp, &tid_c)).await?;
            state.repo_index.invalidate(Path::new(&repo_path));
            let ts = util::now_iso();
            state.broadcast("git-updated", json!({ "repoPath": repo_path, "fingerprint": ts, "ts": ts }));
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/acp-resume") => {
            let cid = js::trim_str(body.get("conversationId"));
            if cid.is_empty() {
                bail!("Thieu conversationId de resume.");
            }
            state.acp_manager.close_session(&task_id);
            let runs = task.get("runs").and_then(Value::as_array);
            let next_start = runs
                .and_then(|arr| {
                    arr.iter()
                        .position(|r| r.get("conversationId").and_then(Value::as_str) == Some(cid.as_str()))
                })
                .unwrap_or_else(|| runs.map(|arr| arr.len()).unwrap_or(0));
            obj_mut(&mut task).insert("conversationId".into(), json!(cid));
            obj_mut(&mut task).insert("chatSessionStartIdx".into(), json!(next_start));
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "conversationId": cid, "task": task }))))
        }

        ("POST", "/agent-preview-prompt") => {
            let mut prompt_task = task.clone();
            if js::truthy(body.get("mode")) {
                obj_mut(&mut prompt_task).insert("mode".into(), body["mode"].clone());
            }
            if js::truthy(body.get("resetConversation")) {
                obj_mut(&mut prompt_task).insert("conversationId".into(), Value::Null);
            }
            let followup = js::or_str(body.get("followupPrompt"), "");
            let screen_ids = body.get("screenIds");
            let prompt = crate::prompts::build_agent_prompt(&tasks_dir, &prompt_task, &followup, screen_ids)?;
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "prompt": prompt,
                "taskDir": path_str(&task_dir(&tasks_dir, &task_id)?),
                "repoPath": repo_path,
            }))))
        }

        ("GET", "/tlnv-digest") => {
            let digest_path = crate::prompts::compile_tlnv_digest(&tasks_dir, &task)?;
            let content = std::fs::read(&digest_path)
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default();
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "digestPath": path_str(&digest_path),
                "content": content,
            }))))
        }

        ("POST", "/audit-tlnv") => {
            let prompt = crate::prompts::build_tlnv_audit_prompt(&tasks_dir, &task)?;
            let opts = merge(
                &body,
                &json!({
                    "mode": "plan",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let result = agy::start_agy_run(&state, &mut task, RunOptions::from_value(&opts))?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("POST", "/stop") => {
            let was_active = agy::stop_run(&state, &task_id);
            if !was_active && task.get("status").and_then(Value::as_str) == Some("running") {
                obj_mut(&mut task).insert("status".into(), json!("error"));
                if let Some(Value::Array(runs)) = obj_mut(&mut task).get_mut("runs") {
                    for r in runs.iter_mut() {
                        if r.get("status").and_then(Value::as_str) == Some("running") {
                            obj_mut(r).insert("status".into(), json!("CANCELLED"));
                            obj_mut(r).insert("finishedAt".into(), json!(util::now_iso()));
                        }
                    }
                }
                write_task(&tasks_dir, &mut task)?;
                state.broadcast("task-updated", task.clone());
                state.broadcast(
                    "agy-done",
                    json!({ "taskId": task_id, "runId": Value::Null, "code": Value::Null, "signal": "CANCELLED", "status": "CANCELLED" }),
                );
            }
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "wasActive": was_active }))))
        }

        ("GET", "/vdi-files") => {
            drop(guard);
            state.watch_repo(&task_id, &repo_path);
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("vdi-history.json");
            let data = blocking(move || {
                Ok(json!({
                    "ok": true,
                    "files": list_vdi_files(&repo_path),
                    "preflight": crate::git::get_git_preflight_info(&repo_path),
                    "history": read_history_json(&hist_path),
                }))
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("GET", "/vdi-git-graph") => {
            drop(guard);
            state.watch_repo(&task_id, &repo_path);
            let base_ref = query.get("baseRef").cloned().unwrap_or_default();
            let limit: usize = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(40)
                .clamp(10, 150);
            let tdir = task_dir(&tasks_dir, &task_id)?;
            let data = blocking(move || {
                let (last_packed_sha, last_packed_at) = read_branch_vdi_checkpoint(&tdir, &repo_path);
                Ok(crate::git::get_git_graph_info_with_meta(
                    &repo_path,
                    &base_ref,
                    limit,
                    &last_packed_sha,
                    &last_packed_at,
                ))
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("GET", "/vdi-content") => {
            let q = query.get("fileName").map(|s| json!(s));
            let file_name = vdi_file_name(q.as_ref(), "vdi-apply.ps1")?;
            let full = Path::new(&repo_path).join(&file_name);
            if !full.exists() {
                return Ok(Some(ApiResponse::not_found(&format!("Khong tim thay {file_name}"))));
            }
            let content = String::from_utf8_lossy(&std::fs::read(&full)?).to_string();
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "fileName": file_name,
                "absPath": path_str(&full),
                "sizeBytes": content.len(),
                "content": content,
            }))))
        }

        ("POST", "/vdi-copy") => {
            let file_name = vdi_file_name(body.get("fileName"), "")?;
            let full = Path::new(&repo_path).join(&file_name);
            if !full.exists() {
                bail!("Khong tim thay {file_name}");
            }
            let content = std::fs::read(&full)?;
            pbcopy(&content)?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "fileName": file_name, "bytes": content.len() }))))
        }

        ("DELETE", "/vdi-file") => {
            let file_name = vdi_file_name(body.get("fileName"), "")?;
            let full = Path::new(&repo_path).join(&file_name);
            if full.exists() {
                std::fs::remove_file(&full)?;
            }
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "files": list_vdi_files(&repo_path) }))))
        }

        ("POST", "/vdi-pack") | ("POST", "/vdi-run") => {
            drop(guard);
            state.watch_repo(&task_id, &repo_path);
            let extra = if js::truthy(body.get("extraExcludes")) {
                js::or_str(body.get("extraExcludes"), "")
            } else {
                js::or_str(body.get("extraNote"), "")
            };
            let selected_commits: Vec<String> = body
                .get("selectedCommits")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let include_working_tree = js::truthy(body.get("includeWorkingTree"));
            let opts = crate::vdi::VdiOptions {
                scope: js::or_str(body.get("scope"), "branch"),
                base_ref: js::or_str(body.get("baseRef"), ""),
                custom_range: js::or_str(body.get("customRange"), ""),
                selected_commits,
                include_working_tree,
                include_png: js::truthy(body.get("includePng")),
                exclude_docs: body.get("excludeDocs") != Some(&Value::Bool(false)),
                extra_excludes: extra,
                state_path: Some(task_dir(&tasks_dir, &task_id)?.join("vdi-state.json")),
            };
            let tdir = task_dir(&tasks_dir, &task_id)?;
            let hist_path = tdir.join("vdi-history.json");
            let hist_cfg = json!({
                "scope": opts.scope,
                "baseRef": opts.base_ref,
                "customRange": opts.custom_range,
                "selectedCommits": opts.selected_commits,
                "includeWorkingTree": opts.include_working_tree,
                "includePng": opts.include_png,
                "excludeDocs": opts.exclude_docs,
                "extraExcludes": opts.extra_excludes,
            });
            let data = blocking(move || {
                let result = crate::vdi::pack_vdi_scripts(Path::new(&repo_path), &opts)?;
                let mut out = result.as_object().cloned().unwrap_or_default();
                let vdi_files = list_vdi_files(&repo_path);
                let preflight = crate::git::get_git_preflight_info(&repo_path);
                let now = util::now_iso();
                let branch = js::tpl(preflight.get("currentBranch"));
                let scope_label = out
                    .get("scope")
                    .and_then(|s| s.get("label"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let checkpoint_sha = crate::git::resolve_newest_selected_commit(
                    &repo_path,
                    &opts.selected_commits,
                    opts.include_working_tree,
                );
                write_branch_vdi_checkpoint(&tdir, &branch, &checkpoint_sha, &now, &scope_label);
                let outputs_summary: Vec<Value> = out
                    .get("outputs")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .map(|o| {
                                json!({
                                    "fileName": js::tpl(o.get("fileName")),
                                    "sizeBytes": o.get("sizeBytes").and_then(Value::as_u64).unwrap_or(0),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let entry = json!({
                    "id": format!("vdi-{now}"),
                    "timestamp": now,
                    "branch": branch,
                    "scopeLabel": scope_label,
                    "totalFiles": out.get("counts").and_then(|c| c.get("total")).and_then(Value::as_u64).unwrap_or(0),
                    "outputs": outputs_summary,
                    "options": hist_cfg,
                });
                let history = append_history_json(&hist_path, entry, 8);
                out.insert("vdiFiles".into(), Value::Array(vdi_files));
                out.insert("preflight".into(), preflight);
                out.insert("history".into(), Value::Array(history));
                Ok(Value::Object(out))
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/inspect-assets") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let raw_icon_dir = js::trim_str(body.get("iconDir"));
            let raw_image_dir = js::trim_str(body.get("imageDir"));
            let add_prefix = body.get("addPrefix").and_then(Value::as_bool).unwrap_or(true);
            let mut svg_opts: crate::svg_export::SvgExportOptions = body
                .get("options")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            if let Some(cc) = body.get("currentColor").and_then(Value::as_bool) {
                svg_opts.current_color = cc;
            }
            let td = tasks_dir.clone();
            let rp = repo_path.clone();
            let task_snap = task.clone();
            let data = blocking(move || {
                let repo_root_opt = if !rp.is_empty() && Path::new(&rp).is_dir() {
                    Some(util::resolve_abs(&rp))
                } else {
                    None
                };
                let detected = repo_root_opt
                    .as_deref()
                    .map(detect_repo_asset_dirs)
                    .unwrap_or_else(|| json!({ "iconDir": "src/assets/icon", "imageDir": "src/assets/images" }));
                let default_icon = detected["iconDir"].as_str().unwrap_or("src/assets/icon");
                let default_image = detected["imageDir"].as_str().unwrap_or("src/assets/images");
                let icon_rel = if raw_icon_dir.is_empty() { default_icon.to_string() } else { raw_icon_dir };
                let image_rel = if raw_image_dir.is_empty() { default_image.to_string() } else { raw_image_dir };
                let mut res = crate::asset_export::inspect_task_assets(
                    &td,
                    &task_snap,
                    repo_root_opt.as_deref(),
                    &icon_rel,
                    &image_rel,
                    &req_screen_id,
                    add_prefix,
                    &svg_opts,
                )?;
                obj_mut(&mut res).insert("detectedDirs".into(), detected);
                Ok(res)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/export-screen-assets") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Thu muc Repo dich khong ton tai. Hay chon Repo truoc khi xuat Assets.");
            }
            let req_screen_id = js::trim_str(body.get("screenId"));
            let raw_icon_dir = js::trim_str(body.get("iconDir"));
            let raw_image_dir = js::trim_str(body.get("imageDir"));
            let add_prefix = body.get("addPrefix").and_then(Value::as_bool).unwrap_or(true);
            let reuse_repo_assets = body.get("reuseRepoAssets").and_then(Value::as_bool).unwrap_or(true);
            let mut svg_opts: crate::svg_export::SvgExportOptions = body
                .get("options")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            if let Some(cc) = body.get("currentColor").and_then(Value::as_bool) {
                svg_opts.current_color = cc;
            }
            let skip_hashes: std::collections::HashSet<String> = body
                .get("skipHashes")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let rename_map: std::collections::HashMap<String, String> = body
                .get("renameMap")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default();

            let td = tasks_dir.clone();
            let rp = repo_path.clone();
            let task_snap = task.clone();
            let (mut updated_task, payload) = blocking(move || {
                let repo_root = util::resolve_abs(&rp);
                let detected = detect_repo_asset_dirs(&repo_root);
                let default_icon = detected["iconDir"].as_str().unwrap_or("src/assets/icon");
                let default_image = detected["imageDir"].as_str().unwrap_or("src/assets/images");
                let icon_rel = sanitize_rel_dir(
                    if raw_icon_dir.is_empty() { default_icon } else { &raw_icon_dir },
                    "iconDir",
                )?;
                let image_rel = sanitize_rel_dir(
                    if raw_image_dir.is_empty() { default_image } else { &raw_image_dir },
                    "imageDir",
                )?;
                let params = crate::asset_export::ExportTaskAssetsParams {
                    screen_id: req_screen_id,
                    icon_dir: icon_rel,
                    image_dir: image_rel,
                    add_prefix,
                    reuse_repo_assets,
                    svg_opts,
                    skip_hashes,
                    rename_map,
                };
                let (next_task, mut summary) =
                    crate::asset_export::export_task_assets_deduped(&td, task_snap, &repo_root, &params)?;
                obj_mut(&mut summary).insert("detectedDirs".into(), detected);
                Ok((next_task, summary))
            })
            .await?;

            write_task(&tasks_dir, &mut updated_task)?;
            state.broadcast("task-updated", updated_task.clone());
            let mut out = payload.as_object().cloned().unwrap_or_default();
            out.insert("task".into(), updated_task);
            Ok(Some(ApiResponse::ok(Value::Object(out))))
        }

        ("POST", "/repo-svgs") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Thư mục Repo đích không tồn tại. Hãy chọn Repo trong Cài đặt trước khi quét SVG.");
            }
            let rp = repo_path.clone();
            let svg_opts = crate::svg_export::SvgExportOptions::default();
            let data = blocking(move || {
                let repo_root = util::resolve_abs(&rp);
                let detected = detect_repo_asset_dirs(&repo_root);
                let d_icon = detected["iconDir"].as_str().unwrap_or("src/assets/icon").to_string();
                let d_img = detected["imageDir"].as_str().unwrap_or("src/assets/images").to_string();
                let mut res = crate::asset_export::list_repo_svgs(
                    &repo_root,
                    &[&d_icon, &d_img, "src/assets/icon", "src/assets/icons", "src/assets/images"],
                    &svg_opts,
                )?;
                obj_mut(&mut res).insert("detectedDirs".into(), detected);
                Ok(res)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/repo-svg-rename") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Thư mục Repo đích không tồn tại.");
            }
            let rel_path = js::trim_str(body.get("relPath"));
            let new_file_name = js::trim_str(body.get("newFileName"));
            let rp = repo_path.clone();
            let data = blocking(move || {
                let repo_root = util::resolve_abs(&rp);
                crate::asset_export::rename_repo_svg(&repo_root, &rel_path, &new_file_name)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/repo-svg-delete") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Thư mục Repo đích không tồn tại.");
            }
            let rel_path = js::trim_str(body.get("relPath"));
            let rp = repo_path.clone();
            let data = blocking(move || {
                let repo_root = util::resolve_abs(&rp);
                crate::asset_export::delete_repo_svg(&repo_root, &rel_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/auto-cluster") => {
            drop(guard);
            let td = tasks_dir.clone();
            let task_snap = task.clone();
            let data = blocking(move || crate::cluster::auto_cluster_screens(&td, &task_snap)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/apply-cluster") => {
            let assignments = body
                .get("assignments")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                let valid_ids: std::collections::HashSet<String> = screens
                    .iter()
                    .map(|s| js::tpl(s.get("id")))
                    .filter(|s| !s.is_empty())
                    .collect();
                for a in &assignments {
                    let sid = js::trim_str(a.get("screenId"));
                    let pid = {
                        let p = js::trim_str(a.get("parentScreenId"));
                        if !p.is_empty() { p } else { js::trim_str(a.get("stateOfScreenId")) }
                    };
                    let lbl = js::trim_str(a.get("stateLabel"));
                    let role = js::trim_str(a.get("frameRole"));
                    if let Some(scr) = screens.iter_mut().find(|s| js::tpl(s.get("id")) == sid) {
                        let safe_pid = if !pid.is_empty() && pid != sid && valid_ids.contains(&pid) {
                            pid
                        } else {
                            String::new()
                        };
                        let m = obj_mut(scr);
                        m.insert("parentScreenId".into(), json!(safe_pid));
                        m.insert("stateOfScreenId".into(), json!(safe_pid));
                        if !role.is_empty() {
                            m.insert("frameRole".into(), json!(role));
                        }
                        if !lbl.is_empty() || safe_pid.is_empty() {
                            m.insert("stateLabel".into(), json!(lbl));
                        }
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("POST", "/organize-frames") => {
            let updates = body
                .get("updates")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                let valid_ids: std::collections::HashSet<String> = screens
                    .iter()
                    .map(|s| js::tpl(s.get("id")))
                    .filter(|s| !s.is_empty())
                    .collect();
                for u in &updates {
                    let sid = {
                        let a = js::trim_str(u.get("id"));
                        if !a.is_empty() { a } else { js::trim_str(u.get("screenId")) }
                    };
                    let Some(scr) = screens.iter_mut().find(|s| js::tpl(s.get("id")) == sid) else {
                        continue;
                    };
                    let m = obj_mut(scr);
                    let role = js::trim_str(u.get("frameRole"));
                    if !role.is_empty() {
                        m.insert("frameRole".into(), json!(role));
                    }
                    let eff_role = js::trim_str(m.get("frameRole"));
                    if u.get("parentScreenId").is_some() || u.get("stateOfScreenId").is_some() {
                        let raw_p = {
                            let p = js::trim_str(u.get("parentScreenId"));
                            if !p.is_empty() { p } else { js::trim_str(u.get("stateOfScreenId")) }
                        };
                        let safe_p = if eff_role == "screen"
                            || eff_role == "shared-component"
                            || eff_role == "reference"
                            || raw_p == sid
                            || !valid_ids.contains(&raw_p)
                        {
                            String::new()
                        } else {
                            raw_p
                        };
                        m.insert("parentScreenId".into(), json!(safe_p));
                        m.insert("stateOfScreenId".into(), json!(safe_p));
                    } else if eff_role == "screen" || eff_role == "shared-component" || eff_role == "reference" {
                        m.insert("parentScreenId".into(), json!(""));
                        m.insert("stateOfScreenId".into(), json!(""));
                    }
                    for k in [
                        "name",
                        "screenName",
                        "componentName",
                        "displayCondition",
                        "stateLabel",
                        "routeHint",
                        "captureSelector",
                        "sharedInScreenIds",
                        "notes",
                        "included",
                        "progressStatus",
                    ] {
                        if let Some(v) = u.get(k) {
                            m.insert(k.into(), v.clone());
                        }
                    }
                    if eff_role == "reference" && u.get("included").is_none() {
                        m.insert("included".into(), json!(false));
                    } else if eff_role != "reference" && u.get("included").is_none() && !role.is_empty() {
                        m.insert("included".into(), json!(true));
                    }
                }
                // Cycle protection pass across the entire updated screens array
                let snapshot: Vec<(String, String)> = screens
                    .iter()
                    .map(|s| (js::tpl(s.get("id")), js::trim_str(s.get("parentScreenId"))))
                    .collect();
                let parent_lookup: std::collections::HashMap<String, String> = snapshot.into_iter().collect();
                for scr in screens.iter_mut() {
                    let sid = js::tpl(scr.get("id"));
                    let mut cur = js::trim_str(scr.get("parentScreenId"));
                    let mut seen = std::collections::HashSet::new();
                    seen.insert(sid.clone());
                    let mut bad = false;
                    while !cur.is_empty() {
                        if !seen.insert(cur.clone()) {
                            bad = true;
                            break;
                        }
                        cur = parent_lookup.get(&cur).cloned().unwrap_or_default();
                    }
                    if bad {
                        obj_mut(scr).insert("parentScreenId".into(), json!(""));
                        obj_mut(scr).insert("stateOfScreenId".into(), json!(""));
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("POST", "/apply-wave") => {
            let ids: std::collections::HashSet<String> = body
                .get("screenIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let wave_label = js::trim_str(body.get("waveLabel"));
            let include_all = body.get("includeAll").and_then(Value::as_bool).unwrap_or(false);
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                for scr in screens.iter_mut() {
                    let sid = js::tpl(scr.get("id"));
                    let inc = include_all || ids.contains(&sid);
                    obj_mut(scr).insert("included".into(), json!(inc));
                }
            }
            obj_mut(&mut task).insert("activeWaveLabel".into(), json!(wave_label));
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("POST", "/shared-tokens") => {
            drop(guard);
            let td = tasks_dir.clone();
            let task_snap = task.clone();
            let (_, summary) =
                blocking(move || crate::cluster::compile_shared_tokens_md(&td, &task_snap)).await?;
            Ok(Some(ApiResponse::ok(summary)))
        }

        ("GET", "/bizflow") => {
            drop(guard);
            let td = tasks_dir.clone();
            let t = task.clone();
            let data = blocking(move || crate::bizflow::load_response(&td, &t)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/bizflow/summarize") => {
            let rp = util::resolve_abs(&repo_path);
            if repo_path.is_empty() || !rp.is_dir() {
                bail!("Thư mục Repo đích chưa được chọn hoặc không tồn tại. Hãy chọn Repo trước khi tóm tắt TLNV.");
            }
            let has_tlnv = task
                .get("tlnvFiles")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            if !has_tlnv {
                bail!("Feature chưa có file TLNV (.docx / .md / .txt). Hãy bấm + Thêm TLNV trước.");
            }
            let t_snap = task.clone();
            let prompt = blocking(move || crate::bizflow::build_summarize_prompt(&t_snap)).await?;
            let run_body = merge(
                &body,
                &json!({
                    "mode": "plan",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let mut opts = RunOptions::from_value(&run_body);
            let td = tasks_dir.clone();
            opts.on_close = Some(Box::new(move |t: &mut Value, run: &mut Value, st: &AppState, _rid: &str| {
                let run_status = js::or_str(run.get("status"), "FAILED");
                let resp_txt = js::or_str(run.get("responseText"), "");
                crate::bizflow::apply_summarize_result(&td, t, &run_status, &resp_txt)?;
                let _ = write_task(&td, t);
                st.broadcast("task-updated", t.clone());
                Ok(())
            }));
            let result = agy::start_agy_run(&state, &mut task, opts)?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("POST", "/bizflow/map-code") => {
            let rp = util::resolve_abs(&repo_path);
            if repo_path.is_empty() || !rp.is_dir() {
                bail!("Thư mục Repo đích chưa được chọn hoặc không tồn tại. Hãy chọn Repo trước khi ghép Code & API.");
            }
            let req_scope = body
                .get("scopeDir")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let td = tasks_dir.clone();
            let t_snap = task.clone();
            let rp_for_prompt = rp.clone();
            let (prompt, resolved_scope) = blocking(move || {
                crate::bizflow::build_map_code_prompt(&td, &t_snap, &rp_for_prompt, req_scope.as_deref())
            })
            .await?;
            let run_body = merge(
                &body,
                &json!({
                    "mode": "plan",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let mut opts = RunOptions::from_value(&run_body);
            let hook_td = tasks_dir.clone();
            let hook_rp = rp;
            opts.on_close = Some(Box::new(move |t: &mut Value, run: &mut Value, st: &AppState, _rid: &str| {
                let run_status = js::or_str(run.get("status"), "FAILED");
                let resp_txt = js::or_str(run.get("responseText"), "");
                crate::bizflow::apply_map_code_result(
                    &hook_td,
                    t,
                    &hook_rp,
                    &resolved_scope,
                    &run_status,
                    &resp_txt,
                )?;
                let _ = write_task(&hook_td, t);
                st.broadcast("task-updated", t.clone());
                Ok(())
            }));
            let result = agy::start_agy_run(&state, &mut task, opts)?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("POST", "/scan-repo") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Thu muc Repo dich khong ton tai. Hay chon Repo truoc khi quet ngu canh.");
            }
            let td = tasks_dir.clone();
            let rp = repo_path.clone();
            let task_snap = task.clone();
            let data = blocking(move || {
                let repo_root = util::resolve_abs(&rp);
                crate::repo_scan::scan_repo_context(&td, &task_snap, &repo_root)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("GET", "/tlnv-sections") => {
            drop(guard);
            let td = tasks_dir.clone();
            let task_snap = task.clone();
            let data = blocking(move || crate::repo_scan::extract_tlnv_sections(&td, &task_snap)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/capture-live-screen") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let url = js::trim_str(body.get("url"));
            crate::live_parity::validate_http_url(&url)?;
            let selector = js::trim_str(body.get("selector"));
            let tab_id = js::trim_str(body.get("tabId"));
            let screen_idx = task
                .get("screens")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    if req_screen_id.is_empty() {
                        Some(0)
                    } else {
                        arr.iter()
                            .position(|s| s.get("id").and_then(Value::as_str) == Some(req_screen_id.as_str()))
                    }
                })
                .ok_or_else(|| anyhow!("Man hinh Figma khong ton tai"))?;

            let scr_ref = &task["screens"][screen_idx];
            let sid = js::tpl(scr_ref.get("id"));
            let meta_w = scr_ref
                .pointer("/meta/width")
                .and_then(Value::as_f64)
                .map(|v| v.round() as u32)
                .unwrap_or(1440);
            let meta_h = scr_ref
                .pointer("/meta/height")
                .and_then(Value::as_f64)
                .map(|v| v.round() as u32)
                .unwrap_or(900);
            let width = body
                .get("width")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(meta_w)
                .clamp(320, 1920);
            let height = body
                .get("height")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .unwrap_or(meta_h)
                .clamp(320, 1600);
            let wait_ms = body
                .get("waitMs")
                .and_then(Value::as_u64)
                .unwrap_or(1800)
                .clamp(400, 8000);

            let s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?;
            let out_png = s_dir.join("live-preview.png");
            let out_dom = s_dir.join("live-dom-audit.json");
            let job = json!({
                "mode": "url",
                "url": url,
                "width": width,
                "height": height,
                "waitMs": wait_ms,
                "selector": selector,
                "tabId": tab_id,
                "outPng": path_str(&out_png),
                "outDomJson": path_str(&out_dom),
            });
            let check_url = url.clone();
            let check_repo = repo_path.clone();
            let _ = blocking(move || crate::live_parity::ensure_local_dev_server(&check_url, &check_repo)).await?;
            let cap_res = blocking(move || crate::live_parity::run_cdp_job(job, 35)).await?;
            let final_w = cap_res.get("width").and_then(Value::as_u64).unwrap_or(width as u64);
            let final_h = cap_res.get("height").and_then(Value::as_u64).unwrap_or(height as u64);
            let audit_dir = s_dir.clone();
            let mut audit_report = blocking(move || crate::live_parity::audit_live_dom_vs_figma(&audit_dir))
                .await
                .unwrap_or_else(|_| json!({ "ok": true, "available": false, "okCount": 0, "issueCount": 0, "checks": [] }));
            if audit_report.get("available").and_then(Value::as_bool) == Some(false) && !repo_path.is_empty() {
                let br_repo = repo_path.clone();
                if let Ok(br_info) = blocking(move || Ok(crate::git::get_git_branches_info(&br_repo))).await {
                    let cur_br = js::trim_str(br_info.get("currentBranch"));
                    if !cur_br.is_empty() {
                        let base_err = js::trim_str(audit_report.get("error"));
                        if let Some(obj) = audit_report.as_object_mut() {
                            obj.insert(
                                "error".into(),
                                json!(format!(
                                    "{base_err} (Repo hiện đang ở nhánh `{cur_br}` — kiểm tra xem bạn có đang mở nhầm nhánh không.)"
                                )),
                            );
                        }
                    }
                }
            }

            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                if let Some(scr) = screens.get_mut(screen_idx) {
                    let s_obj = obj_mut(scr);
                    s_obj.insert("hasLivePreview".into(), json!(true));
                    s_obj.insert("livePreviewUrl".into(), json!(url));
                    s_obj.insert("livePreviewAt".into(), json!(util::now_iso()));
                    s_obj.insert("livePreviewWidth".into(), json!(final_w));
                    s_obj.insert("livePreviewHeight".into(), json!(final_h));
                    if audit_report.get("available").and_then(Value::as_bool) == Some(true) {
                        s_obj.insert("liveAuditOkCount".into(), audit_report["okCount"].clone());
                        s_obj.insert("liveAuditIssueCount".into(), audit_report["issueCount"].clone());
                        if let Some(sc) = audit_report.get("specScorePct").and_then(Value::as_f64) {
                            s_obj.insert("liveSpecScorePct".into(), json!(sc));
                        }
                    }
                    if !selector.is_empty() {
                        s_obj.insert("captureSelector".into(), json!(selector));
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "task": task,
                "livePreviewPath": path_str(&out_png),
                "width": final_w,
                "height": final_h,
                "usedPersistentChrome": cap_res.get("usedPersistentChrome").and_then(Value::as_bool).unwrap_or(false),
                "chromeSource": cap_res.get("chromeSource").and_then(Value::as_str).unwrap_or(""),
                "cropped": cap_res.get("cropped").and_then(Value::as_bool).unwrap_or(false),
                "auditReport": audit_report,
            }))))
        }

        ("POST", "/capture-live-active") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let auto_match = body.get("autoMatch").and_then(Value::as_bool).unwrap_or(false);
            let selector = js::trim_str(body.get("selector"));
            let tab_id = js::trim_str(body.get("tabId"));
            let resize_vp = body.get("resizeViewport").and_then(Value::as_bool).unwrap_or(false);
            let fallback_idx = task
                .get("screens")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    if req_screen_id.is_empty() {
                        Some(0)
                    } else {
                        arr.iter()
                            .position(|s| s.get("id").and_then(Value::as_str) == Some(req_screen_id.as_str()))
                            .or(Some(0))
                    }
                })
                .ok_or_else(|| anyhow!("Man hinh Figma khong ton tai"))?;

            let fallback_sid = js::tpl(task["screens"][fallback_idx].get("id"));
            let width = body
                .get("width")
                .and_then(Value::as_u64)
                .unwrap_or(1440)
                .clamp(320, 1920);
            let height = body
                .get("height")
                .and_then(Value::as_u64)
                .unwrap_or(900)
                .clamp(320, 1600);

            let t_dir = task_dir(&tasks_dir, &task_id)?;
            let tmp_png = t_dir.join(".tmp-live-preview.png");
            let tmp_dom = t_dir.join(".tmp-live-dom.json");
            let initial_s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &fallback_sid)?;
            let capture_png = if auto_match { tmp_png.clone() } else { initial_s_dir.join("live-preview.png") };
            let capture_dom = if auto_match { tmp_dom.clone() } else { initial_s_dir.join("live-dom-audit.json") };

            let job = json!({
                "mode": "active-tab",
                "tabId": tab_id,
                "selector": selector,
                "resizeViewport": resize_vp,
                "width": width,
                "height": height,
                "outPng": path_str(&capture_png),
                "outDomJson": path_str(&capture_dom),
            });
            let cap_res = blocking(move || crate::live_parity::run_cdp_job(job, 35)).await?;
            let cap_url = js::trim_str(cap_res.get("capturedUrl"));
            let final_w = cap_res.get("width").and_then(Value::as_u64).unwrap_or(width);
            let final_h = cap_res.get("height").and_then(Value::as_u64).unwrap_or(height);

            // Auto-match open Chrome tab/modal against all Figma frames if requested
            let mut matched_sid = fallback_sid.clone();
            let mut matched_idx = fallback_idx;
            let mut matched_name = js::or_str(task["screens"][fallback_idx].get("name"), "Screen");
            if auto_match {
                let dom_val: Value = std::fs::read_to_string(&tmp_dom)
                    .ok()
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or_else(|| json!({}));
                let td_c = tasks_dir.clone();
                let task_snap = task.clone();
                let cap_url_c = cap_url.clone();
                let fb_c = fallback_sid.clone();
                if let Some((best_id, best_name, _)) = blocking(move || {
                    Ok(crate::live_parity::pick_best_matching_screen(
                        &td_c,
                        &task_snap,
                        &cap_url_c,
                        &dom_val,
                        &fb_c,
                    ))
                })
                .await?
                {
                    if let Some(pos) = task
                        .get("screens")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.iter().position(|s| js::tpl(s.get("id")) == best_id))
                    {
                        matched_sid = best_id;
                        matched_idx = pos;
                        matched_name = best_name;
                    }
                }
                let final_s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &matched_sid)?;
                std::fs::create_dir_all(&final_s_dir)?;
                if tmp_png.is_file() {
                    let _ = std::fs::rename(&tmp_png, final_s_dir.join("live-preview.png"));
                }
                if tmp_dom.is_file() {
                    let _ = std::fs::rename(&tmp_dom, final_s_dir.join("live-dom-audit.json"));
                }
            }

            let audit_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &matched_sid)?;
            let audit_report = blocking(move || crate::live_parity::audit_live_dom_vs_figma(&audit_dir))
                .await
                .unwrap_or_else(|_| json!({ "ok": true, "available": false, "okCount": 0, "issueCount": 0, "checks": [] }));

            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                if let Some(scr) = screens.get_mut(matched_idx) {
                    let s_obj = obj_mut(scr);
                    s_obj.insert("hasLivePreview".into(), json!(true));
                    if !cap_url.is_empty() && (cap_url.starts_with("http://") || cap_url.starts_with("https://")) {
                        s_obj.insert("livePreviewUrl".into(), json!(cap_url));
                    }
                    s_obj.insert("livePreviewAt".into(), json!(util::now_iso()));
                    s_obj.insert("livePreviewWidth".into(), json!(final_w));
                    s_obj.insert("livePreviewHeight".into(), json!(final_h));
                    if audit_report.get("available").and_then(Value::as_bool) == Some(true) {
                        s_obj.insert("liveAuditOkCount".into(), audit_report["okCount"].clone());
                        s_obj.insert("liveAuditIssueCount".into(), audit_report["issueCount"].clone());
                        if let Some(sc) = audit_report.get("specScorePct").and_then(Value::as_f64) {
                            s_obj.insert("liveSpecScorePct".into(), json!(sc));
                        }
                    }
                    if !selector.is_empty() {
                        s_obj.insert("captureSelector".into(), json!(selector));
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "task": task,
                "matchedScreenId": matched_sid,
                "matchedScreenName": matched_name,
                "autoMatched": auto_match,
                "capturedUrl": cap_url,
                "width": final_w,
                "height": final_h,
                "chromeSource": cap_res.get("chromeSource").and_then(Value::as_str).unwrap_or(""),
                "cropped": cap_res.get("cropped").and_then(Value::as_bool).unwrap_or(false),
                "auditReport": audit_report,
            }))))
        }

        ("POST", "/capture-live-batch") => {
            let base_origin = {
                let raw = js::trim_str(body.get("baseOrigin"));
                if raw.is_empty() {
                    "http://localhost:4200".to_string()
                } else {
                    raw.trim_end_matches('/').to_string()
                }
            };
            crate::live_parity::validate_http_url(&base_origin)?;
            let tab_id = js::trim_str(body.get("tabId"));
            let primary_only = body.get("primaryOnly").and_then(Value::as_bool).unwrap_or(false);
            let wait_ms = body
                .get("waitMs")
                .and_then(Value::as_u64)
                .unwrap_or(1800)
                .clamp(400, 8000);
            let req_ids: std::collections::HashSet<String> = body
                .get("screenIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();

            let mut items: Vec<Value> = Vec::new();
            if let Some(screens) = task.get("screens").and_then(Value::as_array) {
                for scr in screens {
                    let sid = js::tpl(scr.get("id"));
                    let role = js::trim_str(scr.get("frameRole"));
                    if role == "reference" {
                        continue;
                    }
                    if !req_ids.is_empty() && !req_ids.contains(&sid) {
                        continue;
                    }
                    if primary_only && req_ids.is_empty() {
                        let parent_id = {
                            let p = js::trim_str(scr.get("parentScreenId"));
                            if !p.is_empty() { p } else { js::trim_str(scr.get("stateOfScreenId")) }
                        };
                        let is_root_screen = (role.is_empty() || role == "screen") && parent_id.is_empty();
                        if !is_root_screen {
                            continue;
                        }
                    }
                    let route_hint = js::trim_str(scr.get("routeHint"));
                    let prev_url_raw = js::trim_str(scr.get("livePreviewUrl"));
                    let prev_url = if prev_url_raw.starts_with("http://") || prev_url_raw.starts_with("https://") {
                        prev_url_raw
                    } else {
                        String::new()
                    };
                    let target_url = if route_hint.starts_with("http://") || route_hint.starts_with("https://") {
                        route_hint.clone()
                    } else if !route_hint.is_empty() {
                        if route_hint.starts_with('/') {
                            format!("{base_origin}{route_hint}")
                        } else {
                            format!("{base_origin}/{route_hint}")
                        }
                    } else if !prev_url.is_empty() {
                        prev_url.clone()
                    } else if !req_ids.is_empty() {
                        format!("{base_origin}/")
                    } else {
                        continue;
                    };

                    let width = scr
                        .pointer("/meta/width")
                        .and_then(Value::as_f64)
                        .map(|v| (v.round() as u32).clamp(320, 1920))
                        .unwrap_or(1440);
                    let height = scr
                        .pointer("/meta/height")
                        .and_then(Value::as_f64)
                        .map(|v| (v.round() as u32).clamp(320, 1600))
                        .unwrap_or(900);
                    let selector = js::trim_str(scr.get("captureSelector"));
                    let s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?;
                    let out_png = s_dir.join("live-preview.png");
                    let out_dom = s_dir.join("live-dom-audit.json");
                    items.push(json!({
                        "screenId": sid,
                        "url": target_url,
                        "width": width,
                        "height": height,
                        "selector": selector,
                        "waitMs": wait_ms,
                        "outPng": path_str(&out_png),
                        "outDomJson": path_str(&out_dom),
                    }));
                }
            }

            if items.is_empty() {
                bail!("Chưa có màn hình chính nào có Route để soi cả cụm. Hãy bấm 'Soi màn đang mở' hoặc thêm Route cho màn hình.");
            }

            let timeout_secs = (items.len() as u64 * 15).clamp(35, 180);
            let job = json!({
                "mode": "batch",
                "tabId": tab_id,
                "items": items,
            });
            let check_origin = base_origin.clone();
            let check_repo = repo_path.clone();
            let _ = blocking(move || crate::live_parity::ensure_local_dev_server(&check_origin, &check_repo)).await?;
            let cap_res = blocking(move || crate::live_parity::run_cdp_job(job, timeout_secs)).await?;
            let results = cap_res
                .get("results")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            let mut ok_count = 0usize;
            let mut captured_ids: Vec<String> = Vec::new();
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                for r in &results {
                    if r.get("ok").and_then(Value::as_bool) != Some(true) {
                        continue;
                    }
                    ok_count += 1;
                    let sid = js::trim_str(r.get("screenId"));
                    captured_ids.push(sid.clone());
                    if let Some(scr) = screens.iter_mut().find(|s| js::tpl(s.get("id")) == sid) {
                        let m = obj_mut(scr);
                        m.insert("hasLivePreview".into(), json!(true));
                        let u = js::trim_str(r.get("capturedUrl"));
                        if !u.is_empty() && (u.starts_with("http://") || u.starts_with("https://")) {
                            m.insert("livePreviewUrl".into(), json!(u));
                        }
                        m.insert("livePreviewAt".into(), json!(util::now_iso()));
                        if let Some(w) = r.get("width") {
                            m.insert("livePreviewWidth".into(), w.clone());
                        }
                        if let Some(h) = r.get("height") {
                            m.insert("livePreviewHeight".into(), h.clone());
                        }
                        if let Ok(s_dir) = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid) {
                            if let Ok(audit) = crate::live_parity::audit_live_dom_vs_figma(&s_dir) {
                                if audit.get("available").and_then(Value::as_bool) == Some(true) {
                                    m.insert("liveAuditOkCount".into(), audit["okCount"].clone());
                                    m.insert("liveAuditIssueCount".into(), audit["issueCount"].clone());
                                    if let Some(sc) = audit.get("specScorePct").and_then(Value::as_f64) {
                                        m.insert("liveSpecScorePct".into(), json!(sc));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());

            let td_c = tasks_dir.clone();
            let task_snap = task.clone();
            let cluster_audit = blocking(move || {
                crate::live_parity::aggregate_cluster_live_audit(&td_c, &task_snap, &captured_ids)
            })
            .await
            .unwrap_or_else(|_| json!({ "ok": true, "available": false, "isCluster": true, "checks": [] }));

            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "task": task,
                "capturedCount": ok_count,
                "totalRequested": results.len(),
                "usedPersistentChrome": cap_res.get("usedPersistentChrome").and_then(Value::as_bool).unwrap_or(false),
                "clusterAudit": cluster_audit,
                "results": results,
            }))))
        }

        ("POST", "/upload-live-preview") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let data_b64 = js::or_str(body.get("imageBase64"), "");
            let width = body.get("width").and_then(Value::as_u64).unwrap_or(0);
            let height = body.get("height").and_then(Value::as_u64).unwrap_or(0);
            let screen_idx = task
                .get("screens")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .position(|s| s.get("id").and_then(Value::as_str) == Some(req_screen_id.as_str()))
                })
                .ok_or_else(|| anyhow!("Man hinh Figma khong ton tai"))?;
            let sid = js::tpl(task["screens"][screen_idx].get("id"));
            let out_png = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?.join("live-preview.png");
            let out_c = out_png.clone();
            let bytes_len = blocking(move || crate::live_parity::save_base64_image(&data_b64, &out_c)).await?;

            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                if let Some(scr) = screens.get_mut(screen_idx) {
                    let s_obj = obj_mut(scr);
                    s_obj.insert("hasLivePreview".into(), json!(true));
                    s_obj.insert("livePreviewAt".into(), json!(util::now_iso()));
                    if width > 0 {
                        s_obj.insert("livePreviewWidth".into(), json!(width));
                    }
                    if height > 0 {
                        s_obj.insert("livePreviewHeight".into(), json!(height));
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "task": task,
                "sizeBytes": bytes_len,
            }))))
        }

        ("POST", "/save-live-diff") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let match_pct = body.get("matchPct").and_then(Value::as_f64);
            let diff_b64 = js::or_str(body.get("diffBase64"), "");
            let screen_idx = task
                .get("screens")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .position(|s| s.get("id").and_then(Value::as_str) == Some(req_screen_id.as_str()))
                })
                .ok_or_else(|| anyhow!("Man hinh Figma khong ton tai"))?;
            let sid = js::tpl(task["screens"][screen_idx].get("id"));
            let mut has_diff_file = false;
            if !diff_b64.trim().is_empty() {
                let diff_png = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?.join("live-diff.png");
                let out_c = diff_png.clone();
                let _ = blocking(move || crate::live_parity::save_base64_image(&diff_b64, &out_c)).await?;
                has_diff_file = true;
            }
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                if let Some(scr) = screens.get_mut(screen_idx) {
                    let s_obj = obj_mut(scr);
                    if let Some(pct) = match_pct {
                        s_obj.insert("liveDiffPct".into(), json!((pct * 10.0).round() / 10.0));
                    }
                    if has_diff_file {
                        s_obj.insert("hasLiveDiff".into(), json!(true));
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("GET", "/live-audit") => {
            drop(guard);
            let sid = query.get("screenId").cloned().unwrap_or_default();
            if sid.is_empty() {
                bail!("Thiếu screenId để đọc báo cáo Soi Live.");
            }
            let s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?;
            let report = blocking(move || crate::live_parity::read_saved_live_audit(&s_dir)).await?;
            Ok(Some(ApiResponse::ok(report)))
        }

        ("GET", "/live-audit-cluster") => {
            drop(guard);
            let ids: Vec<String> = query
                .get("screenIds")
                .map(|raw| {
                    raw.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            let td_c = tasks_dir.clone();
            let task_snap = task.clone();
            let report = blocking(move || {
                crate::live_parity::aggregate_cluster_live_audit(&td_c, &task_snap, &ids)
            })
            .await?;
            Ok(Some(ApiResponse::ok(report)))
        }

        ("POST", "/visual-parity-prompt") => {
            let sid = js::trim_str(body.get("screenId"));
            let note = js::or_str(body.get("feedbackNote"), "");
            let prompt = crate::prompts::build_visual_parity_prompt(&tasks_dir, &task, &sid, &note)?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "prompt": prompt }))))
        }

        ("POST", "/visual-parity-batch-prompt") => {
            let screen_ids: Vec<String> = body
                .get("screenIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let mut notes_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            if let Some(obj) = body.get("notesById").and_then(Value::as_object) {
                for (k, v) in obj {
                    if let Some(s) = v.as_str() {
                        notes_map.insert(k.clone(), s.to_string());
                    }
                }
            }
            let scope_label = js::or_str(body.get("scopeLabel"), "");
            let prompt = crate::prompts::build_batch_visual_parity_prompt(
                &tasks_dir,
                &task,
                &screen_ids,
                &notes_map,
                &scope_label,
            )?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "prompt": prompt }))))
        }

        ("POST", "/run-visual-parity-fix") => {
            let screen_ids: Vec<String> = body
                .get("screenIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let prompt = if screen_ids.len() > 1 {
                let mut notes_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
                if let Some(obj) = body.get("notesById").and_then(Value::as_object) {
                    for (k, v) in obj {
                        if let Some(s) = v.as_str() {
                            notes_map.insert(k.clone(), s.to_string());
                        }
                    }
                }
                let scope_label = js::or_str(body.get("scopeLabel"), "");
                crate::prompts::build_batch_visual_parity_prompt(
                    &tasks_dir,
                    &task,
                    &screen_ids,
                    &notes_map,
                    &scope_label,
                )?
            } else {
                let sid = if let Some(first) = screen_ids.first() {
                    first.clone()
                } else {
                    js::trim_str(body.get("screenId"))
                };
                let mut note = js::or_str(body.get("feedbackNote"), "");
                if note.trim().is_empty() {
                    if let Some(n) = body
                        .get("notesById")
                        .and_then(Value::as_object)
                        .and_then(|m| m.get(&sid))
                        .and_then(Value::as_str)
                    {
                        note = n.to_string();
                    }
                }
                crate::prompts::build_visual_parity_prompt(&tasks_dir, &task, &sid, &note)?
            };
            let opts = merge(
                &body,
                &json!({
                    "mode": "accept-edits",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let result = agy::start_agy_run(&state, &mut task, RunOptions::from_value(&opts))?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("GET", "/tlgp-info") | ("GET", "/tlgp-files") => {
            drop(guard);
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("tlgp-history.json");
            let data = blocking(move || {
                let files = crate::tlgp::list_tlgp_files(&tasks_dir, &task_id, &repo_path, Some(&task))?;
                let auto_annotated = crate::tlgp::list_auto_annotated_groups(&tasks_dir, &task_id)?;
                Ok(json!({
                    "ok": true,
                    "status": crate::tlgp::get_tlgp_skill_status(),
                    "git": crate::git::get_git_branches_info(&repo_path),
                    "files": files,
                    "autoAnnotated": auto_annotated,
                    "history": read_history_json(&hist_path),
                }))
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("GET", "/tlgp-workspace") => {
            drop(guard);
            let screen_id = query.get("screenId").cloned().unwrap_or_default();
            let image_path = query.get("imagePath").cloned().unwrap_or_default();
            let data = blocking(move || {
                crate::tlgp_embedded::load_workspace_and_spec(&tasks_dir, &task, &screen_id, &image_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-images") => {
            let payload = body.clone();
            let data = blocking(move || {
                crate::tlgp_embedded::add_custom_images(&tasks_dir, &task, &payload)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PATCH", "/tlgp-images") => {
            let item_id = js::or_str(body.get("itemId"), "");
            let name = js::or_str(body.get("name"), "");
            let data = blocking(move || {
                crate::tlgp_embedded::rename_custom_image(&tasks_dir, &task, &item_id, &name)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("DELETE", "/tlgp-images") => {
            let item_id = js::or_str(body.get("itemId"), "");
            let data = blocking(move || {
                crate::tlgp_embedded::remove_custom_image(&tasks_dir, &task, &item_id)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-apply-style-all") => {
            let rs = body
                .get("renderStyle")
                .cloned()
                .ok_or_else(|| anyhow!("Thieu renderStyle"))?;
            let data = blocking(move || {
                crate::tlgp_embedded::apply_style_to_all_items(&tasks_dir, &task, &rs)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-scaffold-all") => {
            let opts = body.clone();
            let data = blocking(move || {
                let _ = crate::tlgp_embedded::export_all_annotated_items(&tasks_dir, &task, &opts)?;
                let screen_id = js::or_str(opts.get("screenId"), "");
                let image_path = js::or_str(opts.get("imagePath"), "");
                crate::tlgp_embedded::load_workspace_and_spec(&tasks_dir, &task, &screen_id, &image_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PUT", "/tlgp-workspace") => {
            let screen_id = js::or_str(body.get("screenId"), "");
            let image_path = js::or_str(body.get("imagePath"), "");
            let ws = body
                .get("workspace")
                .cloned()
                .ok_or_else(|| anyhow!("Thieu du lieu workspace"))?;
            let data = blocking(move || {
                crate::tlgp_embedded::save_workspace_only(&tasks_dir, &task, &screen_id, &image_path, &ws)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-suggest") => {
            let screen_id = js::or_str(body.get("screenId"), "");
            let image_path = js::or_str(body.get("imagePath"), "");
            let data = blocking(move || {
                crate::tlgp_embedded::suggest_boxes_from_figma_ir(&tasks_dir, &task, &screen_id, &image_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-scaffold") => {
            let opts = body.clone();
            let data = blocking(move || {
                crate::tlgp_embedded::export_and_scaffold_headless(&tasks_dir, &task, &opts)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PUT", "/tlgp-spec") => {
            let screen_id = js::or_str(body.get("screenId"), "");
            let image_path = js::or_str(body.get("imagePath"), "");
            let spec = body
                .get("spec")
                .cloned()
                .ok_or_else(|| anyhow!("Thieu du lieu spec"))?;
            let data = blocking(move || {
                crate::tlgp_embedded::save_spec_json(&tasks_dir, &task, &screen_id, &image_path, &spec)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-push-gdocs") => {
            drop(guard);
            let opts = body.clone();
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("tlgp-history.json");
            let data = blocking(move || {
                let mut res = crate::tlgp_gdocs::push_to_google_doc(&tasks_dir, &task, &opts)?;
                let entry = json!({
                    "id": format!("gdocs-{}", util::now_iso()),
                    "timestamp": util::now_iso(),
                    "kind": "gdocs",
                    "title": js::or_str(res.get("docTitle").or_else(|| res.get("resolvedModuleTitle")), "Google Docs"),
                    "moduleTitle": js::tpl(res.get("resolvedModuleTitle")),
                    "webUrl": js::tpl(res.get("webUrl")),
                    "backupWebUrl": js::tpl(res.get("backupWebUrl")),
                    "actionTaken": js::tpl(res.get("actionTaken")),
                    "uploadedImages": res.get("uploadedImages").and_then(Value::as_u64).unwrap_or(0),
                    "tableCount": res.get("tableCount").and_then(Value::as_u64).unwrap_or(0),
                    "screenCount": res.get("screenCount").and_then(Value::as_u64).unwrap_or(0),
                });
                let history = append_history_json(&hist_path, entry, 8);
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("history".into(), Value::Array(history));
                }
                Ok(res)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("GET", "/tlgp-branch-scopes") => {
            drop(guard);
            let base = query.get("base").cloned().unwrap_or_else(|| "master".into());
            let target = query.get("target").cloned().unwrap_or_default();
            let data = blocking(move || Ok(crate::tlgp::list_branch_feature_scopes(&repo_path, &base, &target))).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-git-delta") => {
            drop(guard);
            let base = js::or_str(body.get("diffBase").or_else(|| body.get("base")), "master");
            let target = js::or_str(body.get("targetBranch").or_else(|| body.get("target")), "");
            let scope = js::or_str(body.get("diffScope").or_else(|| body.get("scope")), "");
            let data = blocking(move || {
                crate::tlgp::run_git_delta_analysis(&tasks_dir, &task_id, &repo_path, &base, &target, &scope)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-compile-docx") => {
            drop(guard);
            let opts = body.clone();
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("tlgp-history.json");
            let data = blocking(move || {
                let mut res = crate::tlgp_embedded::compile_docx_direct(&tasks_dir, &task, &opts)?;
                let files = crate::tlgp::list_tlgp_files(&tasks_dir, &task_id, &repo_path, Some(&task))?;
                let out_path = js::tpl(res.get("outputPath"));
                let fname = Path::new(&out_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "TLGP.docx".into());
                let entry = json!({
                    "id": format!("docx-{}", util::now_iso()),
                    "timestamp": util::now_iso(),
                    "kind": "docx",
                    "title": fname,
                    "outputPath": out_path,
                    "screenCount": res.get("screenCount").and_then(Value::as_u64).unwrap_or(0),
                    "tableCount": res.pointer("/result/tables").and_then(Value::as_u64).unwrap_or(0),
                });
                let history = append_history_json(&hist_path, entry, 8);
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("files".into(), Value::Array(files));
                    obj.insert("history".into(), Value::Array(history));
                }
                Ok(res)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-annotator") => {
            drop(guard);
            let launched = crate::annotator::launch_annotator_fast(state.clone(), task, &body).await?;
            Ok(Some(ApiResponse::ok(ok_with(launched))))
        }

        ("POST", "/tlgp-run") | ("POST", "/tlgp-preview-prompt") => {
            let is_preview = sub == "/tlgp-preview-prompt";
            let s = |k: &str| js::or_str(body.get(k), "");
            let output_path = if js::truthy(body.get("outputPath")) { s("outputPath") } else { s("outputDir") };
            let scope = js::or_str(body.get("scope"), "all");
            let raw_capture = js::or_str(body.get("captureMode"), "auto").to_ascii_lowercase();
            let capture_mode = match raw_capture.as_str() {
                "live" | "figma" => raw_capture,
                _ => "auto".to_string(),
            };
            let live_app_url = s("liveAppUrl");
            let live_login_hint = s("liveLoginHint");
            let prefer_manual = body.get("preferManual") == Some(&Value::Bool(true));

            let next_cfg = json!({
                "tlgpMode": if js::or_str(body.get("tlgpMode"), "full") == "upgrade" { "upgrade" } else { "full" },
                "fastMode": body.get("fastMode").and_then(Value::as_bool).unwrap_or(true),
                "targetBranch": s("targetBranch"),
                "diffBase": js::or_str(body.get("diffBase"), "master"),
                "diffScope": s("diffScope"),
                "captureMode": capture_mode,
                "liveAppUrl": live_app_url,
                "liveLoginHint": live_login_hint,
                "screenId": s("screenId"),
                "imagePath": s("imagePath"),
                "branches": s("branches"),
                "sectionTitle": s("sectionTitle"),
                "moduleTitle": s("moduleTitle"),
                "prevDocRef": s("prevDocRef"),
                "targetDocUrl": s("targetDocUrl"),
                "targetTabId": s("targetTabId"),
                "gdocsInsertMode": js::or_str(body.get("gdocsInsertMode"), "upsert_module"),
                "gdocsCreateBackup": body.get("gdocsCreateBackup") == Some(&Value::Bool(true)),
                "numberHeadings": body.get("numberHeadings") == Some(&Value::Bool(true)),
                "sectionPrefix": js::or_str(body.get("sectionPrefix"), "1.4"),
                "outputPath": output_path,
                "extraNote": s("extraNote"),
            });
            obj_mut(&mut task).insert("tlgpConfig".into(), next_cfg.clone());
            write_task(&tasks_dir, &mut task)?;

            let action = match body.get("action").and_then(Value::as_str) {
                Some("plan") => "plan",
                Some("annotator") => "annotator",
                _ => "compile",
            };
            let mut extra_dirs: Vec<String> = vec![
                path_str(&crate::tlgp::skill_tlgp_dir()),
                path_str(&crate::tlgp::gdocs_plugin_dir()),
            ];
            let out = next_cfg["outputPath"].as_str().unwrap_or("").to_string();
            if !out.is_empty() {
                let out_parent = if RE_DOCX.is_match(&out) {
                    Path::new(&out).parent().map(path_str).unwrap_or_else(|| ".".into())
                } else {
                    out.clone()
                };
                if Path::new(&out_parent).exists() {
                    extra_dirs.push(out_parent);
                }
            }

            let mut embedded_ready = false;
            let mut embedded_export_dir = String::new();
            let mut embedded_specs: Vec<Value> = Vec::new();
            let mut auto_mode = false;
            // Use the gold-standard Live Chrome DOM + tlgp_auto_generate.py pipeline whenever:
            // - user explicitly chose `captureMode = "live"`, OR
            // - user triggered from Auto-First mode (`captureMode = "auto"` and not `preferManual`).
            // Manual/Figma Annotator boxes take priority only when `captureMode = "figma"` or `preferManual = true`.
            let want_autonomous_pipeline = action == "compile"
                && (capture_mode == "live" || (capture_mode == "auto" && !prefer_manual));

            if action != "annotator" {
                // Auto-First: refresh Git Delta automatically when in upgrade mode
                if next_cfg["tlgpMode"].as_str() == Some("upgrade") && !repo_path.is_empty() {
                    let td_delta = tasks_dir.clone();
                    let tid_delta = task_id.clone();
                    let rp_delta = repo_path.clone();
                    let db = next_cfg["diffBase"].as_str().unwrap_or("master").to_string();
                    let tb = next_cfg["targetBranch"].as_str().unwrap_or("").to_string();
                    let ds = next_cfg["diffScope"].as_str().unwrap_or("").to_string();
                    let _ = blocking(move || {
                        crate::tlgp::run_git_delta_analysis(&td_delta, &tid_delta, &rp_delta, &db, &tb, &ds)
                    })
                    .await;
                }

                if want_autonomous_pipeline {
                    auto_mode = true;
                } else {
                    // Figma/Manual workflow: populate boxes from Figma IR for unannotated Figma screens
                    {
                        let td_auto = tasks_dir.clone();
                        let t_auto = task.clone();
                        let _ = blocking(move || Ok(crate::tlgp_embedded::auto_suggest_missing_figma_boxes(&td_auto, &t_auto))).await;
                    }

                    let scaffold_input = merge(&body, &next_cfg);
                    let td = tasks_dir.clone();
                    let tcopy = task.clone();
                    if scope == "single" {
                        if let Ok(scaf) = blocking(move || {
                            crate::tlgp_embedded::export_and_scaffold_headless(&td, &tcopy, &scaffold_input)
                        })
                        .await
                        {
                            let root_count = scaf
                                .pointer("/workspace/rootComponents")
                                .and_then(Value::as_array)
                                .map(|a| a.len())
                                .unwrap_or(0);
                            if root_count > 0 {
                                embedded_ready = true;
                                embedded_export_dir = scaf["exportDir"].as_str().unwrap_or("").to_string();
                                if !embedded_export_dir.is_empty() {
                                    extra_dirs.push(embedded_export_dir.clone());
                                }
                            }
                        }
                    } else if let Ok(all_exp) = blocking(move || {
                        crate::tlgp_embedded::export_all_annotated_items(&td, &tcopy, &scaffold_input)
                    })
                    .await
                    {
                        if !all_exp.is_empty() {
                            embedded_ready = true;
                            embedded_export_dir = path_str(&all_exp[0].1);
                            for (nm, edir, spath) in all_exp {
                                let ed_s = path_str(&edir);
                                extra_dirs.push(ed_s.clone());
                                embedded_specs.push(json!({
                                    "name": nm,
                                    "exportDir": ed_s,
                                    "specPath": path_str(&spath),
                                }));
                            }
                        }
                    }

                    // Fallback to Autonomous Mode when no pre-drawn/Figma boxes exist
                    if action == "compile" && !embedded_ready {
                        auto_mode = true;
                    }
                }
            }

            let mut uniq: Vec<String> = Vec::new();
            for d in extra_dirs {
                if !uniq.contains(&d) {
                    uniq.push(d);
                }
            }
            let prompt_opts = merge(
                &merge(&body, &next_cfg),
                &json!({
                    "action": action,
                    "embeddedReady": embedded_ready,
                    "autoMode": auto_mode,
                    "embeddedExportDir": embedded_export_dir,
                    "embeddedSpecs": embedded_specs,
                    "bridgePort": state.bridge_port,
                }),
            );
            let prompt = crate::tlgp::build_tlgp_prompt(&tasks_dir, &task, &prompt_opts)?;
            if is_preview {
                let tlgp_dir = task_dir(&tasks_dir, &task_id)?.join("tlgp");
                return Ok(Some(ApiResponse::ok(json!({
                    "ok": true,
                    "prompt": prompt,
                    "autoMode": auto_mode,
                    "embeddedReady": embedded_ready,
                    "scriptsDir": path_str(&tlgp_dir),
                    "outDir": if !embedded_export_dir.is_empty() { embedded_export_dir } else { path_str(&tlgp_dir) },
                }))));
            }
            let reset = action == "plan" || action == "annotator" || js::truthy(body.get("resetConversation"));
            let fast_mode = next_cfg.get("fastMode").and_then(Value::as_bool).unwrap_or(true);
            let task_effort = js::or_str(task.get("effort"), "high");
            let req_effort = js::or_str(body.get("effort"), &task_effort);
            let effective_effort = if fast_mode && action != "annotator" && (req_effort.is_empty() || req_effort == "high") {
                "medium".to_string()
            } else {
                req_effort
            };
            let run_opts = merge(
                &merge(&body, &next_cfg),
                &json!({
                    "mode": if action == "plan" { "plan" } else { "accept-edits" },
                    "effort": effective_effort,
                    "resetConversation": reset,
                    "persistConversation": false,
                    "extraAddDirs": uniq,
                    "customPrompt": prompt,
                }),
            );
            let result = agy::start_agy_run(&state, &mut task, RunOptions::from_value(&run_opts))?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("GET", "/bugfix") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay. Hay chon Repo trong Cai dat.");
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let scope_q = query.get("scope").cloned();
            let force = query.get("refresh").map(|v| v == "1" || v == "true").unwrap_or(false);
            let td = tasks_dir.clone();
            let t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let (_, graph, resp) = blocking(move || {
                crate::bugfix::build_full_state_response(&td, &t_clone, &rp, scope_q.as_deref(), force, cached)
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph);
            }
            Ok(Some(ApiResponse::ok(resp)))
        }

        ("POST", "/bugfix/graph/rebuild") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let scope_req = js::trim_str(body.get("scopeDir"));
            let td = tasks_dir.clone();
            let t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let tid = task_id.clone();
            let (ws, graph, resp) = blocking(move || {
                let (mut ws, graph, _) = crate::bugfix::build_full_state_response(
                    &td,
                    &t_clone,
                    &rp,
                    if scope_req.is_empty() { None } else { Some(scope_req.as_str()) },
                    true,
                    None,
                )?;
                crate::bugfix::relocalize_workspace_bugs(&mut ws, &graph, &t_clone);
                crate::bugfix::save_workspace(&td, &tid, &ws)?;
                let scope_dir = graph.scope_dir.clone();
                crate::bugfix::build_full_state_response(&td, &t_clone, &rp, Some(&scope_dir), false, Some(graph))
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph);
            }
            let _wguard = task_mu.lock().await;
            if let Some(mut fresh_task) = read_task(&tasks_dir, &task_id)? {
                crate::bugfix::sync_task_bugfix_summary(&mut fresh_task, &ws);
                let _ = write_task(&tasks_dir, &mut fresh_task);
                state.broadcast("task-updated", fresh_task);
            }
            Ok(Some(ApiResponse::ok(resp)))
        }

        ("POST", "/bugfix/graph/search") => {
            drop(guard);
            let query = js::trim_str(body.get("query"));
            let limit = body.get("limit").and_then(Value::as_u64).unwrap_or(24) as usize;
            if query.is_empty() || repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                return Ok(Some(ApiResponse::ok(json!({
                    "ok": true,
                    "query": query,
                    "total": 0,
                    "hits": []
                }))));
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let graph = if let Some(g) = cached {
                g
            } else {
                let td = tasks_dir.clone();
                let t_clone = task.clone();
                let rp = PathBuf::from(&repo_path);
                let (_, built, _) = blocking(move || {
                    crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, None)
                })
                .await?;
                if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                    gmap.insert(task_id.clone(), built.clone());
                }
                built
            };
            let res = blocking(move || Ok(crate::bugfix_graph::search_code_graph(&graph, &query, limit))).await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/graph/inspect") => {
            drop(guard);
            let node_id = js::trim_str(body.get("nodeId"));
            if node_id.is_empty() || repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                return Ok(Some(ApiResponse::ok(json!({
                    "ok": true,
                    "nodeId": node_id,
                    "label": node_id,
                    "selector": "",
                    "tsFile": "",
                    "htmlFile": "",
                    "scssFile": "",
                    "texts": [],
                    "actions": []
                }))));
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let graph = if let Some(g) = cached {
                g
            } else {
                let td = tasks_dir.clone();
                let t_clone = task.clone();
                let rp = PathBuf::from(&repo_path);
                let (_, built, _) = blocking(move || {
                    crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, None)
                })
                .await?;
                if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                    gmap.insert(task_id.clone(), built.clone());
                }
                built
            };
            let rp = PathBuf::from(&repo_path);
            let res = blocking(move || crate::component_inspector::inspect_component(&rp, &graph, &node_id)).await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/graph/enrich") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let (_, graph, _) = blocking(move || {
                crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, cached)
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph.clone());
            }
            let prompt = crate::bugfix::build_vault_enrich_prompt(&tasks_dir, &task, &graph)?;
            let mut opts = RunOptions::from_value(&merge(
                &body,
                &json!({
                    "mode": "plan",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            ));
            let hook_td = tasks_dir.clone();
            let hook_tid = task_id.clone();
            opts.on_close = Some(Box::new(move |_t, run, st, _rid| {
                let resp_txt = js::or_str(run.get("responseText"), "");
                let _ = crate::bugfix::apply_vault_enrich_result(&hook_td, &hook_tid, &resp_txt);
                if let Ok(mut gmap) = st.bugfix_graphs.lock() {
                    gmap.remove(&hook_tid);
                }
                Ok(())
            }));
            let res = agy::start_agy_run(&state, &mut task, opts)?;
            Ok(Some(ApiResponse::ok(ok_with(res))))
        }

        ("GET", "/bugfix/vault-note") => {
            let rel = query.get("rel").map(|s| s.trim().to_string()).unwrap_or_else(|| "_INDEX.md".into());
            let vdir = crate::bugfix::vault_dir(&tasks_dir, &task_id)?;
            let target = util::resolve_abs(&path_str(&vdir.join(&rel)));
            if !target.starts_with(&vdir) || !target.is_file() {
                return Ok(Some(ApiResponse::ok(json!({ "ok": true, "rel": rel, "content": "" }))));
            }
            let content = std::fs::read_to_string(&target).unwrap_or_default();
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "rel": rel, "content": content }))))
        }

        ("POST", "/bugfix/parse") => {
            let raw = js::or_str(body.get("rawText"), "");
            let drafts = crate::bugfix::parse_bug_input(&raw);
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "drafts": drafts }))))
        }

        ("POST", "/bugfix/bugs") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let body_clone = body.clone();
            let tid = task_id.clone();

            let (ws, graph, resp, added_ids) = blocking(move || {
                let (mut ws, graph, _) = crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, cached)?;
                let mut drafts: Vec<crate::bugfix::ParsedBugDraft> = if let Some(arr) = body_clone.get("drafts").and_then(Value::as_array) {
                    arr.iter()
                        .filter_map(|v| serde_json::from_value::<crate::bugfix::ParsedBugDraft>(v.clone()).ok())
                        .collect()
                } else {
                    let raw = js::or_str(body_clone.get("rawText"), "");
                    crate::bugfix::parse_bug_input(&raw)
                };
                if drafts.is_empty() {
                    let ht = js::trim_str(body_clone.get("ht"));
                    let mm = js::trim_str(body_clone.get("mm"));
                    if !ht.is_empty() || !mm.is_empty() {
                        let extra = js::trim_str(body_clone.get("extraContext"));
                        let title = js::trim_str(body_clone.get("title"));
                        let cat = crate::bugfix::classify_bug_category(&ht, &mm, &extra);
                        drafts.push(crate::bugfix::ParsedBugDraft {
                            title: if title.is_empty() { js::slice_utf16(if mm.is_empty() { &ht } else { &mm }, 72) } else { title },
                            ht,
                            mm,
                            category: cat,
                            extra_context: extra,
                        });
                    }
                }
                if drafts.is_empty() {
                    bail!("Khong phat hien bug nao trong noi dung da dan.");
                }

                let now = util::now_iso();
                let mut added_ids = Vec::new();
                for d in drafts {
                    let bid = format!("BUG-{:02}", ws.next_seq);
                    ws.next_seq += 1;
                    let loc = crate::bugfix_graph::localize_bug_on_graph(&graph, &d.ht, &d.mm, &d.extra_context, "");
                    ws.bugs.push(crate::bugfix::BugItem {
                        id: bid.clone(),
                        title: if d.title.trim().is_empty() { bid.clone() } else { d.title.trim().to_string() },
                        ht: d.ht,
                        mm: d.mm,
                        category: if d.category.trim().is_empty() { "logic-state".into() } else { d.category },
                        status: "open".into(),
                        extra_context: d.extra_context,
                        linked_screen_id: None,
                        attachments: Vec::new(),
                        candidates: loc.candidates,
                        matched_node_ids: loc.matched_node_ids,
                        blast_radius_node_ids: loc.blast_radius_node_ids,
                        matched_i18n_keys: loc.matched_i18n_keys,
                        attempts: Vec::new(),
                        changed_files: Vec::new(),
                        root_cause: None,
                        self_test_hint: None,
                        latest_fail_note: None,
                        fail_attachments: Vec::new(),
                        commit_hash: None,
                        commit_message: None,
                        created_at: now.clone(),
                        updated_at: now.clone(),
                        network_snippet: String::new(),
                        trace: None,
                        fix_brief: None,
                    });
                    added_ids.push(bid);
                }
                crate::bugfix::save_workspace(&td, &tid, &ws)?;
                let scope_dir = graph.scope_dir.clone();
                let (ws2, graph2, resp) =
                    crate::bugfix::build_full_state_response(&td, &t_clone, &rp, Some(&scope_dir), false, Some(graph))?;
                Ok((ws2, graph2, resp, added_ids))
            })
            .await?;

            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph);
            }
            crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(merge(&resp, &json!({ "addedIds": added_ids })))))
        }

        ("POST", "/bugfix/preview-prompt") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let bug_ids: Vec<String> = body
                .get("bugIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let strategy = js::or_str(body.get("strategy"), "smart-waves");
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let (prompt, pkt_path, img_count, graph) = blocking(move || {
                let (ws, graph, _) = crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, cached)?;
                let (prompt, pkt_path, imgs) =
                    crate::bugfix::build_bugfix_packet(&td, &t_clone, &rp, &ws, &graph, &bug_ids, &strategy)?;
                Ok((prompt, pkt_path, imgs.len(), graph))
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph);
            }
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "prompt": prompt,
                "packetPath": path_str(&pkt_path),
                "imageCount": img_count,
            }))))
        }

        ("POST", "/bugfix/run") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let bug_ids: Vec<String> = body
                .get("bugIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if bug_ids.is_empty() {
                bail!("Chua chon bug nao de chay Fix.");
            }
            let strategy = js::or_str(body.get("strategy"), "smart-waves");
            let mode = js::or_str(
                body.get("mode"),
                if strategy == "plan-only" { "plan" } else { "accept-edits" },
            );
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let bids_clone = bug_ids.clone();
            let strat_clone = strategy.clone();
            let (mut ws, graph, prompt, images, pre_dirty) = blocking(move || {
                let (ws, graph, _) = crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, cached)?;
                let (prompt, _pkt_path, imgs) =
                    crate::bugfix::build_bugfix_packet(&td, &t_clone, &rp, &ws, &graph, &bids_clone, &strat_clone)?;
                let pre_dirty = crate::bugfix::list_git_dirty_files(&rp);
                Ok((ws, graph, prompt, imgs, pre_dirty))
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph);
            }

            let now = util::now_iso();
            let run_placeholder = format!("pending-{}", js::base36(js::now_ms()));
            for b in &mut ws.bugs {
                if bug_ids.contains(&b.id) {
                    let next_no = (b.attempts.len() as u32) + 1;
                    b.status = "fixing".into();
                    b.updated_at = now.clone();
                    b.attempts.push(crate::bugfix::BugAttempt {
                        attempt_no: next_no,
                        run_id: run_placeholder.clone(),
                        started_at: now.clone(),
                        finished_at: None,
                        outcome: "running".into(),
                        root_cause: String::new(),
                        summary: String::new(),
                        self_test_hint: String::new(),
                        changed_files: Vec::new(),
                        fail_note: b.latest_fail_note.clone().unwrap_or_default(),
                        fail_attachments: b.fail_attachments.clone(),
                    });
                }
            }
            ws.strategy = strategy;
            crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
            crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);

            let mut run_opts = RunOptions::from_value(&merge(
                &body,
                &json!({
                    "mode": mode,
                    "resetConversation": js::truthy(body.get("resetConversation")),
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            ));
            run_opts.images = images;

            let hook_td = tasks_dir.clone();
            let hook_rp = PathBuf::from(&repo_path);
            let hook_bids = bug_ids.clone();
            let hook_tid = task_id.clone();
            let hook_pre_dirty = pre_dirty;
            let hook_placeholder = run_placeholder.clone();
            run_opts.on_close = Some(Box::new(move |t_ref, run, st, rid| {
                // Rebind placeholder attempt runId to real runId before recording outcomes
                if let Ok(mut w) = crate::bugfix::load_workspace(&hook_td, &hook_tid) {
                    for b in &mut w.bugs {
                        if let Some(a) = b.attempts.last_mut().filter(|x| x.run_id == hook_placeholder) {
                            a.run_id = rid.to_string();
                        }
                    }
                    w.last_run_id = Some(rid.to_string());
                    let _ = crate::bugfix::save_workspace(&hook_td, &hook_tid, &w);
                }
                let run_status = js::or_str(run.get("status"), "FAILED");
                let resp_txt = js::or_str(run.get("responseText"), "");
                let _ = crate::bugfix::apply_bugfix_run_results(
                    &hook_td,
                    t_ref,
                    &hook_rp,
                    rid,
                    &run_status,
                    &resp_txt,
                    &hook_bids,
                    &hook_pre_dirty,
                );
                let dirty_now = crate::bugfix::list_git_dirty_files(&hook_rp);
                if let Ok(mut gmap) = st.bugfix_graphs.lock() {
                    let has_new_source_file = gmap
                        .get(&hook_tid)
                        .map(|g| {
                            dirty_now.iter().any(|rel| {
                                let low = rel.to_ascii_lowercase();
                                (low.ends_with(".ts") || low.ends_with(".html") || low.ends_with(".scss"))
                                    && !g.all_scoped_files.iter().any(|sf| sf == rel)
                            })
                        })
                        .unwrap_or(false);
                    if has_new_source_file {
                        gmap.remove(&hook_tid);
                    }
                }
                Ok(())
            }));

            let res = agy::start_agy_run(&state, &mut task, run_opts)?;
            Ok(Some(ApiResponse::ok(ok_with(res))))
        }

        ("POST", "/bugfix/commit-preview") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let bug_ids: Vec<String> = body
                .get("bugIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
            let rp = PathBuf::from(&repo_path);
            let preview = blocking(move || crate::bugfix::preview_commit_done_bugs(&rp, &ws, &bug_ids)).await?;
            Ok(Some(ApiResponse::ok(preview)))
        }

        ("POST", "/bugfix/commit") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let bug_ids: Vec<String> = body
                .get("bugIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let files: Vec<String> = body
                .get("files")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let msg = js::or_str(body.get("message"), "");
            let td = tasks_dir.clone();
            let mut t_clone = task.clone();
            let rp = PathBuf::from(&repo_path);
            let (res, updated_task) = blocking(move || {
                let res = crate::bugfix::execute_commit_done_bugs(&td, &mut t_clone, &rp, &bug_ids, &files, &msg)?;
                Ok((res, t_clone))
            })
            .await?;
            task = updated_task;
            write_task(&tasks_dir, &mut task)?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.remove(&task_id);
            }
            state.broadcast("task-updated", task.clone());
            state.broadcast(
                "git-updated",
                json!({ "repoPath": repo_path, "fingerprint": js::or_str(res.get("commitHash"), ""), "ts": util::now_iso() }),
            );
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/verify") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chua chon thu muc Repo dich cho Feature nay.");
            }
            let kind = js::or_str(body.get("kind"), "build");
            let custom_cmd = js::or_str(body.get("command"), "");
            let rp = PathBuf::from(&repo_path);
            let res = blocking(move || crate::bugfix::run_bugfix_verify(&rp, &kind, &custom_cmd)).await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/invariants") => {
            let rule = js::trim_str(body.get("rule"));
            if rule.is_empty() {
                bail!("Noi dung rang buoc khong duoc de trong.");
            }
            let bug_id = js::or_str(body.get("bugId"), "MANUAL");
            let files: Vec<String> = body
                .get("files")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
            ws.invariants.push(crate::bugfix::BugInvariant {
                id: format!("inv-{}", js::base36(js::now_ms())),
                bug_id,
                rule,
                files,
                created_at: util::now_iso(),
            });
            crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.remove(&task_id);
            }
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))))
        }

        ("POST", "/open-path") => {
            drop(guard);
            let raw_abs = js::trim_str(body.get("absPath"));
            if raw_abs.is_empty() {
                bail!("Duong dan khong duoc de trong");
            }
            let abs = util::resolve_abs(&raw_abs);
            let mut allowed: Vec<PathBuf> = vec![
                task_dir(&tasks_dir, &task_id)?,
                crate::tlgp::skill_tlgp_dir(),
                crate::tlgp::gdocs_plugin_dir(),
            ];
            if !repo_path.trim().is_empty() {
                allowed.push(util::resolve_abs(&repo_path));
            }
            let cfg_out = task
                .pointer("/tlgpConfig/outputPath")
                .map(|v| js::or_str(Some(v), ""))
                .unwrap_or_default()
                .trim()
                .to_string();
            if !cfg_out.is_empty() {
                let r = util::resolve_abs(&cfg_out);
                let parent = r.parent().map(Path::to_path_buf).unwrap_or_else(|| r.clone());
                allowed.push(r);
                allowed.push(parent);
            }
            let canon_abs = std::fs::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
            let is_allowed = allowed.iter().any(|r| {
                let cr = std::fs::canonicalize(r).unwrap_or_else(|_| r.clone());
                canon_abs == cr || canon_abs.starts_with(&cr)
            });
            if !is_allowed || !abs.exists() {
                bail!("Duong dan khong hop le hoac khong ton tai");
            }
            let reveal = js::truthy(body.get("reveal"));
            blocking(move || open_in_file_manager(&abs, reveal)).await?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true }))))
        }

        _ => {
            if let Some(gap_id) = sub.strip_prefix("/bizflow/gaps/") {
                if method == "PUT" && !gap_id.is_empty() && !gap_id.contains('/') {
                    let resolved = js::truthy(body.get("resolved"));
                    let resolution_note = js::or_str(body.get("resolutionNote"), "");
                    let Some(handbook) = crate::bizflow::update_gap_resolution(
                        &tasks_dir,
                        &task_id,
                        gap_id,
                        resolved,
                        &resolution_note,
                    )?
                    else {
                        return Ok(Some(ApiResponse::not_found(
                            "Không tìm thấy điểm cần làm rõ hoặc sổ tay nghiệp vụ.",
                        )));
                    };
                    obj_mut(&mut task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
                    write_task(&tasks_dir, &mut task)?;
                    state.broadcast("task-updated", task.clone());
                    return Ok(Some(ApiResponse::ok(json!({
                        "ok": true,
                        "handbook": handbook,
                    }))));
                }
            }

            if let Some(inv_id) = sub.strip_prefix("/bugfix/invariants/") {
                if method == "DELETE" && !inv_id.contains('/') {
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    ws.invariants.retain(|i| i.id != inv_id);
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }
            }

            if let Some(rest) = sub.strip_prefix("/bugfix/bugs/") {
                let (bug_id, tail) = match rest.split_once('/') {
                    Some((id, t)) => (id.to_string(), format!("/{t}")),
                    None => (rest.to_string(), String::new()),
                };

                if method == "POST" && tail == "/diff" {
                    drop(guard);
                    if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                        return Ok(Some(ApiResponse::ok(json!({
                            "ok": true,
                            "totalAdditions": 0,
                            "totalDeletions": 0,
                            "dirtyCount": 0,
                            "files": [],
                        }))));
                    }
                    let ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    let Some(bug) = ws.bugs.into_iter().find(|b| b.id == bug_id) else {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    };
                    let files = bug.changed_files;
                    let rp = PathBuf::from(&repo_path);
                    let res = blocking(move || crate::bugfix_triage::build_bug_diff(&rp, &files)).await?;
                    return Ok(Some(ApiResponse::ok(res)));
                }

                if method == "POST" && tail == "/revert" {
                    if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                        bail!("Chua chon thu muc Repo dich cho Feature nay.");
                    }
                    let mode = js::trim_str(body.get("mode"));
                    let rp = PathBuf::from(&repo_path);
                    let res = crate::bugfix_triage::revert_single_bug(&tasks_dir, &mut task, &rp, &bug_id, &mode)?;
                    if res.get("needsConfirm").and_then(Value::as_bool) != Some(true) {
                        write_task(&tasks_dir, &mut task)?;
                        if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                            gmap.remove(&task_id);
                        }
                        state.broadcast("task-updated", task.clone());
                    }
                    return Ok(Some(ApiResponse::ok(res)));
                }

                if method == "DELETE" && tail.is_empty() {
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    ws.bugs.retain(|b| b.id != bug_id);
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    let safe_bug = bug_id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_', "_");
                    let _ = std::fs::remove_dir_all(crate::bugfix::bugfix_dir(&tasks_dir, &task_id)?.join("bugs").join(safe_bug));
                    crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);
                    write_task(&tasks_dir, &mut task)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    state.broadcast("task-updated", task.clone());
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }

                if method == "PATCH" && tail.is_empty() {
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) else {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    };
                    let mut text_changed = false;
                    if let Some(v) = body.get("title").and_then(Value::as_str) {
                        bug.title = v.trim().to_string();
                    }
                    if let Some(v) = body.get("ht").and_then(Value::as_str) {
                        if bug.ht != v {
                            bug.ht = v.to_string();
                            text_changed = true;
                        }
                    }
                    if let Some(v) = body.get("mm").and_then(Value::as_str) {
                        if bug.mm != v {
                            bug.mm = v.to_string();
                            text_changed = true;
                        }
                    }
                    if let Some(v) = body.get("category").and_then(Value::as_str) {
                        bug.category = v.trim().to_string();
                    }
                    if let Some(v) = body.get("extraContext").and_then(Value::as_str) {
                        if bug.extra_context != v {
                            bug.extra_context = v.to_string();
                            text_changed = true;
                        }
                    }
                    if let Some(v) = body.get("linkedScreenId") {
                        bug.linked_screen_id = v
                            .as_str()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        text_changed = true;
                    }
                    if let Some(v) = body.get("latestFailNote").and_then(Value::as_str) {
                        bug.latest_fail_note = if v.trim().is_empty() { None } else { Some(v.to_string()) };
                    }
                    if let Some(v) = body.get("networkSnippet").and_then(Value::as_str) {
                        bug.network_snippet = v.to_string();
                    }
                    let mut cleared_trace = false;
                    if body.get("clearTrace").and_then(Value::as_bool) == Some(true) {
                        bug.trace = None;
                        cleared_trace = true;
                    }
                    if let Some(cands_val) = body.get("candidates") {
                        if let Ok(parsed) = serde_json::from_value::<Vec<crate::bugfix_graph::BugCandidateFile>>(cands_val.clone()) {
                            bug.candidates = parsed;
                        }
                    }
                    if let Some(pin_path) = body.get("pinFile").and_then(Value::as_str) {
                        let clean = pin_path.trim().replace('\\', "/");
                        if !clean.is_empty() {
                            if let Some(existing) = bug.candidates.iter_mut().find(|c| c.rel_path == clean) {
                                existing.pinned = true;
                                existing.excluded = false;
                            } else {
                                bug.candidates.insert(
                                    0,
                                    crate::bugfix_graph::BugCandidateFile {
                                        rel_path: clean,
                                        node_id: None,
                                        score: 100,
                                        reasons: vec!["Ghim thủ công".into()],
                                        matched_lines: Vec::new(),
                                        matched_symbols: Vec::new(),
                                        pinned: true,
                                        excluded: false,
                                    },
                                );
                            }
                        }
                    }
                    if let Some(excl_path) = body.get("excludeFile").and_then(Value::as_str) {
                        let clean = excl_path.trim().replace('\\', "/");
                        for c in &mut bug.candidates {
                            if c.rel_path == clean {
                                c.excluded = true;
                                c.pinned = false;
                            }
                        }
                    }
                    bug.updated_at = util::now_iso();

                    if text_changed {
                        if let Some(cached) = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned()) {
                            crate::bugfix::relocalize_workspace_bugs(&mut ws, &cached, &task);
                        }
                    }
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    if cleared_trace {
                        crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);
                        write_task(&tasks_dir, &mut task)?;
                        state.broadcast("task-updated", task.clone());
                    }
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }

                if method == "POST" && tail == "/status" {
                    let next_status = js::trim_str(body.get("status"));
                    if !matches!(next_status.as_str(), "open" | "ready_to_test" | "done" | "failed" | "be_issue") {
                        bail!("Trang thai bug khong hop le: {next_status}");
                    }
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) else {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    };
                    let now = util::now_iso();
                    bug.status = next_status.clone();
                    bug.updated_at = now.clone();

                    if next_status == "failed" {
                        let fail_note = js::or_str(body.get("failNote"), "");
                        if !fail_note.trim().is_empty() {
                            bug.latest_fail_note = Some(fail_note.trim().to_string());
                        }
                        if let Some(imgs) = body.get("images").and_then(Value::as_array) {
                            for img in imgs {
                                let mime = js::or_str(img.get("mimeType"), "image/png");
                                let b64 = js::or_str(img.get("base64"), "");
                                let lbl = js::or_str(img.get("label"), "Fail screenshot");
                                if !b64.trim().is_empty() {
                                    if let Ok(att) = crate::bugfix::save_bug_attachment(&tasks_dir, &task_id, &bug.id, &mime, &b64, &lbl) {
                                        bug.fail_attachments.push(att);
                                    }
                                }
                            }
                        }
                        if let Some(last_att) = bug.attempts.last_mut() {
                            last_att.outcome = "failed".into();
                            if let Some(ref fn_txt) = bug.latest_fail_note {
                                last_att.fail_note = fn_txt.clone();
                            }
                            last_att.fail_attachments = bug.fail_attachments.clone();
                        }
                    } else if next_status == "done" {
                        if let Some(last_att) = bug.attempts.last_mut() {
                            last_att.outcome = "done".into();
                        }
                        let inv_rule = js::trim_str(body.get("invariantRule"));
                        let rule_to_save = if !inv_rule.is_empty() {
                            inv_rule
                        } else if !bug.mm.trim().is_empty() {
                            format!("{}: {}", bug.title, js::slice_utf16(bug.mm.trim(), 140))
                        } else {
                            String::new()
                        };
                        let bid_copy = bug.id.clone();
                        let files_copy = bug.changed_files.clone();
                        if !rule_to_save.is_empty() && !ws.invariants.iter().any(|i| i.bug_id == bid_copy) {
                            ws.invariants.push(crate::bugfix::BugInvariant {
                                id: format!("inv-{}", js::base36(js::now_ms())),
                                bug_id: bid_copy,
                                rule: rule_to_save,
                                files: files_copy,
                                created_at: now,
                            });
                        }
                    }

                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);
                    write_task(&tasks_dir, &mut task)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    state.broadcast("task-updated", task.clone());
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }

                if method == "POST" && tail == "/trace" {
                    if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                        bail!("Chua chon thu muc Repo dich cho Feature nay.");
                    }
                    let ws_check = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    if !ws_check.bugs.iter().any(|b| b.id == bug_id) {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    }

                    let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
                    let td = tasks_dir.clone();
                    let t_clone = task.clone();
                    let rp = PathBuf::from(&repo_path);
                    let bid_clone = bug_id.clone();
                    let (mut ws, graph, prompt, images) = blocking(move || {
                        let (ws, graph, _) = crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, cached)?;
                        let (prompt, imgs) = crate::bugfix::build_bug_trace_packet(&td, &t_clone, &rp, &ws, &graph, &bid_clone)?;
                        Ok((ws, graph, prompt, imgs))
                    })
                    .await?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.insert(task_id.clone(), graph);
                    }

                    let prev_status = {
                        let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) else {
                            return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                        };
                        let prev = if bug.status == "tracing" || bug.status.trim().is_empty() {
                            "open".to_string()
                        } else {
                            bug.status.clone()
                        };
                        bug.status = "tracing".into();
                        bug.updated_at = util::now_iso();
                        prev
                    };
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);
                    write_task(&tasks_dir, &mut task)?;
                    state.broadcast("task-updated", task.clone());

                    let mut run_opts = RunOptions::from_value(&merge(
                        &body,
                        &json!({
                            "mode": "plan",
                            "resetConversation": true,
                            "persistConversation": false,
                            "customPrompt": prompt,
                        }),
                    ));
                    run_opts.images = images;

                    let hook_td = tasks_dir.clone();
                    let hook_bid = bug_id.clone();
                    let hook_prev = prev_status.clone();
                    run_opts.on_close = Some(Box::new(move |t_ref, run, st, _rid| {
                        let run_status = js::or_str(run.get("status"), "FAILED");
                        let resp_txt = js::or_str(run.get("responseText"), "");
                        crate::bugfix::apply_bug_trace_result(
                            &hook_td,
                            t_ref,
                            &hook_bid,
                            &run_status,
                            &resp_txt,
                            &hook_prev,
                        )?;
                        let _ = write_task(&hook_td, t_ref);
                        st.broadcast("task-updated", t_ref.clone());
                        Ok(())
                    }));

                    let res = match agy::start_agy_run(&state, &mut task, run_opts) {
                        Ok(r) => r,
                        Err(err) => {
                            let _ = crate::bugfix::apply_bug_trace_result(
                                &tasks_dir,
                                &mut task,
                                &bug_id,
                                "ERROR",
                                "",
                                &prev_status,
                            );
                            let _ = write_task(&tasks_dir, &mut task);
                            state.broadcast("task-updated", task.clone());
                            return Err(err);
                        }
                    };
                    let ws_now = crate::bugfix::load_workspace(&tasks_dir, &task_id).unwrap_or(ws);
                    return Ok(Some(ApiResponse::ok(ok_with(merge(&res, &json!({ "workspace": ws_now }))))));
                }

                if method == "POST" && tail == "/attachments" {
                    let target = js::or_str(body.get("target"), "original");
                    let mime = js::or_str(body.get("mimeType"), "image/png");
                    let b64 = js::or_str(body.get("base64"), "");
                    let lbl = js::or_str(body.get("label"), "");
                    if b64.trim().is_empty() {
                        bail!("Thieu du lieu anh base64.");
                    }
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) else {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    };
                    let att = crate::bugfix::save_bug_attachment(&tasks_dir, &task_id, &bug.id, &mime, &b64, &lbl)?;
                    if target == "fail" {
                        bug.fail_attachments.push(att.clone());
                    } else {
                        bug.attachments.push(att.clone());
                    }
                    bug.updated_at = util::now_iso();
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "attachment": att, "workspace": ws }))));
                }

                if method == "DELETE" && tail == "/attachments" {
                    let target = js::or_str(body.get("target"), "original");
                    let fname = js::trim_str(body.get("fileName"));
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) else {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    };
                    let mut removed_rel = None;
                    let list = if target == "fail" { &mut bug.fail_attachments } else { &mut bug.attachments };
                    list.retain(|a| {
                        if a.file_name == fname {
                            removed_rel = Some(a.rel_path.clone());
                            false
                        } else {
                            true
                        }
                    });
                    if let Some(rel) = removed_rel {
                        let _ = std::fs::remove_file(task_dir(&tasks_dir, &task_id)?.join(rel));
                    }
                    bug.updated_at = util::now_iso();
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }
            }

            Ok(None)
        }
    }
}

const KOUNTER_GITHUB_REPO: &str = "wxlf1e/kounter";

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let main_part = cleaned.split(['-', '+']).next().unwrap_or(cleaned);
    let mut parts = main_part.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver_tuple(latest), parse_semver_tuple(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

async fn check_app_update() -> Value {
    let current = env!("CARGO_PKG_VERSION");
    let url = format!("https://api.github.com/repos/{KOUNTER_GITHUB_REPO}/releases/latest");
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent(format!("Kounter/{current}"))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return json!({
                "ok": true,
                "currentVersion": current,
                "latestVersion": "",
                "hasUpdate": false,
                "error": err.to_string(),
            });
        }
    };

    let res = match client.get(&url).send().await {
        Ok(r) => r,
        Err(err) => {
            return json!({
                "ok": true,
                "currentVersion": current,
                "latestVersion": "",
                "hasUpdate": false,
                "error": err.to_string(),
            });
        }
    };

    if !res.status().is_success() {
        return json!({
            "ok": true,
            "currentVersion": current,
            "latestVersion": "",
            "hasUpdate": false,
            "error": format!("HTTP {}", res.status().as_u16()),
        });
    }

    let raw = match res.text().await {
        Ok(t) => t,
        Err(err) => {
            return json!({
                "ok": true,
                "currentVersion": current,
                "latestVersion": "",
                "hasUpdate": false,
                "error": err.to_string(),
            });
        }
    };

    let payload: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(err) => {
            return json!({
                "ok": true,
                "currentVersion": current,
                "latestVersion": "",
                "hasUpdate": false,
                "error": err.to_string(),
            });
        }
    };

    let tag = js::trim_str(payload.get("tag_name"));
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    let has_update = !latest.is_empty() && is_newer_version(&latest, current);
    let release_url = js::trim_str(payload.get("html_url"));
    let release_notes = js::trim_str(payload.get("body"));

    json!({
        "ok": true,
        "currentVersion": current,
        "latestVersion": latest,
        "hasUpdate": has_update,
        "releaseUrl": if release_url.is_empty() {
            format!("https://github.com/{KOUNTER_GITHUB_REPO}/releases/latest")
        } else {
            release_url
        },
        "releaseNotes": release_notes,
    })
}

fn trigger_app_self_update() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "sleep 1 && curl -fsSL https://raw.githubusercontent.com/{KOUNTER_GITHUB_REPO}/main/scripts/install.sh | bash"
        );
        std::process::Command::new("sh")
            .args(["-c", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "Start-Sleep -Seconds 1; irm https://raw.githubusercontent.com/{KOUNTER_GITHUB_REPO}/main/scripts/install.ps1 | iex"
        );
        let mut cmd = std::process::Command::new("powershell");
        util::no_window(&mut cmd);
        cmd.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        bail!("Tu dong cap nhat chua ho tro tren he dieu hanh nay. Hay tai truc tiep tu GitHub Releases.");
    }
}

/// Open a file or directory in the OS file manager (Finder / Explorer / xdg-open).
fn open_in_file_manager(target: &Path, reveal: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if reveal {
            cmd.arg("-R");
        }
        let out = cmd.arg(target).output()?;
        if !out.status.success() {
            bail!(
                "Command failed: open {}\n{}",
                target.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        let out = if reveal {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", target.display()))
                .output()?
        } else if target.is_dir() {
            std::process::Command::new("explorer").arg(target).output()?
        } else {
            std::process::Command::new("cmd")
                .args(["/C", "start", ""])
                .arg(target)
                .output()?
        };
        if !out.status.success() && !reveal {
            // Note: `explorer.exe` sometimes exits with code 1 even when it opens successfully.
            let stderr = String::from_utf8_lossy(&out.stderr);
            if !stderr.trim().is_empty() {
                bail!("Khong mo duoc Explorer: {stderr}");
            }
        }
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let open_target = if reveal && target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        let out = std::process::Command::new("xdg-open").arg(open_target).output()?;
        if !out.status.success() {
            bail!(
                "Command failed: xdg-open {}\n{}",
                open_target.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        return Ok(());
    }
}

/// Copy UTF-8 bytes to the system clipboard (macOS `pbcopy`, Windows PowerShell `Set-Clipboard`, Linux `wl-copy`/`xclip`).
fn pbcopy(content: &[u8]) -> Result<()> {
    use std::io::Write;

    #[cfg(target_os = "macos")]
    {
        let mut child = std::process::Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(content)?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("Command failed: pbcopy\n{}", String::from_utf8_lossy(&out.stderr));
        }
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("powershell");
        util::no_window(&mut cmd);
        let mut child = cmd
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; Set-Clipboard -Value ([Console]::In.ReadToEnd())",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(content)?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("Command failed: Set-Clipboard\n{}", String::from_utf8_lossy(&out.stderr));
        }
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let (bin, args): (&str, &[&str]) = if util::resolve_bin_in_path("wl-copy").is_some() {
            ("wl-copy", &[])
        } else {
            ("xclip", &["-selection", "clipboard"])
        };
        let mut child = std::process::Command::new(bin)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(content)?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("Command failed: {bin}\n{}", String::from_utf8_lossy(&out.stderr));
        }
        return Ok(());
    }
}

fn read_history_json(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

fn append_history_json(path: &Path, entry: Value, max_items: usize) -> Vec<Value> {
    let mut list = read_history_json(path);
    list.insert(0, entry);
    list.truncate(max_items);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(path, text);
    }
    list
}

fn sanitize_rel_dir(raw: &str, field_name: &str) -> Result<String> {
    let clean = raw
        .trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .trim_end_matches('/')
        .to_string();
    let rel_path = Path::new(&clean);
    if clean.is_empty()
        || rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_)))
    {
        bail!("{field_name} khong hop le (phai la duong dan tuong doi trong repo)");
    }
    Ok(clean)
}

fn list_immediate_subdirs(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| e.file_name().to_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty() && !s.starts_with('.'))
        .collect();
    out.sort();
    out
}

fn detect_repo_asset_dirs(repo_root: &Path) -> Value {
    let icon_candidates = [
        "src/assets/icon",
        "src/assets/icons",
        "public/icons",
        "public/icon",
        "assets/icons",
        "assets/icon",
    ];
    let image_candidates = [
        "src/assets/images",
        "src/assets/image",
        "public/images",
        "public/img",
        "assets/images",
        "assets/image",
    ];
    let icon_dir = icon_candidates
        .iter()
        .copied()
        .find(|p| repo_root.join(p).is_dir())
        .unwrap_or("src/assets/icon");
    let image_dir = image_candidates
        .iter()
        .copied()
        .find(|p| repo_root.join(p).is_dir())
        .unwrap_or("src/assets/images");

    let icon_subdirs = list_immediate_subdirs(&repo_root.join(icon_dir));
    let image_subdirs = list_immediate_subdirs(&repo_root.join(image_dir));

    json!({
        "iconDir": icon_dir,
        "imageDir": image_dir,
        "iconSubdirs": icon_subdirs,
        "imageSubdirs": image_subdirs,
    })
}

fn probe_cmd_version(bin: &Path, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new(bin);
    util::no_window(&mut cmd);
    cmd.args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

fn run_environment_health_check(
    settings: &crate::state::AppSettings,
    eff_repo: &Path,
    bridge_online: bool,
    bridge_port: u16,
    bridge_error: &str,
) -> Value {
    let mut checks: Vec<Value> = Vec::new();

    // 1. Default Repo
    let home = dirs::home_dir();
    let repo_ok = !eff_repo.as_os_str().is_empty()
        && eff_repo.is_dir()
        && home.as_deref() != Some(eff_repo);
    let repo_has_git = repo_ok && eff_repo.join(".git").exists();
    checks.push(json!({
        "id": "repo",
        "label": "Thư mục Repo mặc định",
        "status": if repo_has_git { "ok" } else if repo_ok { "warn" } else { "missing" },
        "detail": if repo_ok { path_str(eff_repo) } else { "Chưa chọn thư mục dự án".into() },
        "hint": if repo_has_git {
            "Sẵn sàng cho Figma SVG Export, Đóng gói VDI và TLGP"
        } else if repo_ok {
            "Thư mục tồn tại nhưng không có .git"
        } else {
            "Bấm 'Chọn Repo…' bên trên để trỏ vào thư mục mã nguồn dự án"
        },
    }));

    // 2. Figma Bridge
    checks.push(json!({
        "id": "bridge",
        "label": format!("Figma Plugin Bridge (:{bridge_port})"),
        "status": if bridge_online { "ok" } else { "missing" },
        "detail": if bridge_online { format!("http://127.0.0.1:{bridge_port}") } else { bridge_error.to_string() },
        "hint": if bridge_online {
            "Figma Desktop plugin có thể kết nối trực tiếp"
        } else {
            "Đóng bản Kounter khác đang chạy hoặc đổi biến PORT"
        },
    }));

    // 3. Git
    let git_bin = util::resolve_bin_in_path("git");
    checks.push(json!({
        "id": "git",
        "label": "Git CLI",
        "status": if git_bin.is_some() { "ok" } else { "missing" },
        "detail": git_bin.as_ref().map(|p| format!("{} ({})", probe_cmd_version(p, &["--version"]), path_str(p))).unwrap_or_else(|| "Không tìm thấy git".into()),
        "hint": if git_bin.is_some() { "Dùng cho Đóng gói VDI và nhánh TLGP" } else { "Cài đặt Xcode Command Line Tools: xcode-select --install" },
    }));

    // 4. Node.js
    let node_bin = util::resolve_bin_in_path("node");
    checks.push(json!({
        "id": "node",
        "label": "Node.js",
        "status": if node_bin.is_some() { "ok" } else { "warn" },
        "detail": node_bin.as_ref().map(|p| format!("{} ({})", probe_cmd_version(p, &["-v"]), path_str(p))).unwrap_or_else(|| "Không tìm thấy node".into()),
        "hint": if node_bin.is_some() { "Sẵn sàng cho VDI self-test và chụp ảnh live" } else { "Cần Node.js (>=18) nếu dùng tính năng đóng gói VDI" },
    }));

    // 5. AI Coding Agent CLI (Multi-Agent: agy / claude / codex / gemini / custom)
    let detected_agents = util::discover_all_agents(&settings.agy_bin);
    let active_agent = util::resolve_active_agent(&settings.agent_provider, &settings.agy_bin);
    let detected_names = detected_agents
        .iter()
        .map(|a| a.provider)
        .collect::<Vec<_>>()
        .join(", ");
    checks.push(json!({
        "id": "agy",
        "label": "AI Agent CLI (agy / claude / codex / gemini)",
        "status": if active_agent.is_some() { "ok" } else { "warn" },
        "detail": match &active_agent {
            Some((prov, p)) => {
                if detected_agents.len() > 1 {
                    format!("Đang dùng `{prov}` ({}) · Phát hiện: {detected_names}", path_str(p))
                } else {
                    format!("Đang dùng `{prov}` ({})", path_str(p))
                }
            }
            None => "Chưa phát hiện Agent CLI nào (agy / claude / codex / gemini)".into(),
        },
        "hint": if active_agent.is_some() {
            "Sẵn sàng kết nối trực tiếp với Antigravity / AI Agent CLI cho Figma → Code & TLGP"
        } else {
            "Cài agy / claude / codex / gemini hoặc dùng nút 'Copy Context cho Antigravity' để gửi sang Antigravity Chat"
        },
    }));

    // 5b. Google Chrome / Chromium (for headless Live DOM Capture in TLGP)
    let chrome_bin = util::discover_chrome_bin();
    checks.push(json!({
        "id": "chrome",
        "label": "Chrome / Chromium (Live DOM Capture TLGP)",
        "status": if chrome_bin.is_some() { "ok" } else { "warn" },
        "detail": chrome_bin.as_ref().map(|p| path_str(p)).unwrap_or_else(|| "Không tìm thấy Chrome/Chromium".into()),
        "hint": if chrome_bin.is_some() {
            "Sẵn sàng chụp màn hình thật & đo tọa độ DOM tự động cho TLGP"
        } else {
            "Tùy chọn — cài Google Chrome để bật chụp Live App tự động (không có vẫn dùng được ảnh Figma / upload)"
        },
    }));

    // 6. Python + python-docx + Pillow (for TLGP standalone engine)
    let docx_py = crate::tlgp::resolve_docx_python();
    let any_py = if !docx_py.is_empty() {
        Some(PathBuf::from(&docx_py))
    } else {
        util::resolve_bin_in_path("python3")
    };
    checks.push(json!({
        "id": "python",
        "label": "Python TLGP (python-docx + Pillow)",
        "status": if !docx_py.is_empty() { "ok" } else if any_py.is_some() { "warn" } else { "missing" },
        "detail": if !docx_py.is_empty() {
            docx_py.clone()
        } else if let Some(ref p) = any_py {
            format!("{} (thiếu python-docx hoặc Pillow)", path_str(p))
        } else {
            "Không tìm thấy python3".into()
        },
        "hint": if !docx_py.is_empty() {
            "Xuất ảnh đánh số & file Word .docx hoạt động độc lập, không cần ~/tlgp-tools"
        } else {
            "Chạy: python3 -m pip install python-docx Pillow (chỉ cần khi xuất Word .docx TLGP)"
        },
    }));

    // 7. Google Docs CLI
    let gdocs = crate::tlgp_gdocs::get_gdocs_status();
    let gdocs_auth = gdocs.get("gdocsAuthenticated").and_then(Value::as_bool).unwrap_or(false);
    let gdocs_ready = gdocs.get("gdocsCliReady").and_then(Value::as_bool).unwrap_or(false);
    checks.push(json!({
        "id": "gdocs",
        "label": "Google Docs CLI (gdocs)",
        "status": if gdocs_auth { "ok" } else { "warn" },
        "detail": if gdocs_auth {
            let acc = gdocs.get("gdocsAccount").and_then(Value::as_str).unwrap_or("");
            if acc.is_empty() { "Đã đăng nhập".into() } else { format!("Đã đăng nhập ({acc})") }
        } else if gdocs_ready {
            "Đã cài nhưng chưa đăng nhập".into()
        } else {
            "Chưa cài (tùy chọn)".into()
        },
        "hint": if gdocs_auth {
            "Có thể đẩy TLGP trực tiếp lên Google Docs"
        } else {
            "Tùy chọn — chỉ cần nếu muốn đẩy TLGP thẳng lên Google Docs"
        },
    }));

    let ready_count = checks.iter().filter(|c| c["status"] == "ok").count();
    let missing_count = checks.iter().filter(|c| c["status"] == "missing").count();
    json!({
        "ok": true,
        "readyCount": ready_count,
        "totalCount": checks.len(),
        "missingCount": missing_count,
        "checks": checks,
    })
}
