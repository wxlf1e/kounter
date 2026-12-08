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
    pub(crate) fn ok(data: Value) -> Self {
        ApiResponse { status: 200, data }
    }
    pub(crate) fn status(status: u16, data: Value) -> Self {
        ApiResponse { status, data }
    }
    pub(crate) fn not_found(msg: &str) -> Self {
        ApiResponse { status: 404, data: json!({ "ok": false, "error": msg }) }
    }
}

static RE_SCREEN_DIFF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/api/tasks/([^/]+)/screens/([^/]+)/state-diff$").unwrap());
static RE_SCREEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"^/api/tasks/([^/]+)/screens/([^/]+)$").unwrap());
static RE_TASK: Lazy<Regex> = Lazy::new(|| Regex::new(r"^/api/tasks/([^/]+)(/.*)?$").unwrap());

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
pub(crate) async fn blocking<T, F>(f: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|e| anyhow!("task failed: {e}"))?
}

/// `{ ok: true, ...extra }`.
pub(crate) fn ok_with(extra: Value) -> Value {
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
pub(crate) fn merge(a: &Value, b: &Value) -> Value {
    let mut m = a.as_object().cloned().unwrap_or_default();
    if let Value::Object(o) = b {
        for (k, v) in o {
            m.insert(k.clone(), v.clone());
        }
    }
    Value::Object(m)
}

/// Ordered IDE candidates to focus after copying an MCP handoff prompt.
fn ide_candidates(preferred: &str) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let pref = preferred.trim();
    if !pref.is_empty() {
        candidates.push(pref.to_string());
    }
    for name in [
        "Antigravity IDE",
        "Antigravity",
        "Cursor",
        "Claude",
        "Visual Studio Code",
    ] {
        if !candidates.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            candidates.push(name.to_string());
        }
    }
    candidates
}

#[cfg(target_os = "macos")]
fn is_macos_app_running(app_name: &str) -> bool {
    let pattern = format!("/{app_name}.app/");
    std::process::Command::new("/usr/bin/pgrep")
        .args(["-f", &pattern])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn is_macos_app_installed(app_name: &str) -> bool {
    let bundle = format!("/Applications/{app_name}.app");
    if Path::new(&bundle).is_dir() {
        return true;
    }
    dirs::home_dir()
        .map(|h| h.join("Applications").join(format!("{app_name}.app")).is_dir())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn activate_macos_app(app_name: &str) -> bool {
    std::process::Command::new("/usr/bin/open")
        .args(["-a", app_name])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

/// Bring the user's IDE app (Antigravity IDE / Antigravity / Cursor / Claude / VS Code) to the foreground
/// after copying an MCP handoff command to the clipboard. Prefers an already-running IDE first.
fn open_ide_window(preferred: &str) -> Value {
    #[cfg(target_os = "macos")]
    {
        let installed: Vec<String> = ide_candidates(preferred)
            .into_iter()
            .filter(|name| is_macos_app_installed(name))
            .collect();
        for app_name in installed.iter().filter(|name| is_macos_app_running(name)) {
            if activate_macos_app(app_name) {
                return json!({ "ok": true, "opened": true, "app": app_name });
            }
        }
        for app_name in &installed {
            if activate_macos_app(app_name) {
                return json!({ "ok": true, "opened": true, "app": app_name });
            }
        }
        return json!({ "ok": true, "opened": false, "app": "" });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = ide_candidates(preferred);
        json!({ "ok": true, "opened": false, "app": "" })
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

    if method == "POST" && path == "/api/open-ide" {
        let preferred = js::trim_str(body.get("ide"));
        let res = blocking(move || Ok(open_ide_window(&preferred))).await?;
        return Ok(Some(ApiResponse::ok(res)));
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
            bail!("Chưa chọn thư mục Repo hợp lệ để chuyển nhánh.");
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
            let to_b = res.get("toBranch").and_then(Value::as_str).unwrap_or("");
            if !to_b.is_empty() {
                state.set_last_head_ref(&rp, to_b);
            }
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
        if let Some(v) = body.get("defaultAutoApprove").and_then(Value::as_bool) {
            next.default_auto_approve = v;
        }
        if let Some(v) = body.get("defaultModel").and_then(Value::as_str) {
            next.default_model = v.trim().to_string();
        }
        if let Some(v) = body.get("defaultEffort").and_then(Value::as_str) {
            next.default_effort = v.trim().to_string();
        }
        state.acp_manager.invalidate_caps_cache();
        let saved = state.update_settings(next)?;
        let apply_all = body
            .get("applyAutoApproveToAllTasks")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut updated_tasks_count: usize = 0;
        if apply_all {
            let ids: Vec<String> = tasks::list_tasks(&tasks_dir)?
                .into_iter()
                .map(|t| tasks::task_id_of(&t))
                .collect();
            for tid in ids {
                let t_mu = state.task_lock_for(&tid);
                let _tg = t_mu.lock().await;
                if let Ok(Some(mut t)) = read_task(&tasks_dir, &tid) {
                    let cur = t.get("autoApprove").and_then(Value::as_bool);
                    if cur != Some(saved.default_auto_approve) {
                        obj_mut(&mut t).insert("autoApprove".into(), json!(saved.default_auto_approve));
                        write_task(&tasks_dir, &mut t)?;
                        state.acp_manager.set_auto_approve(&tid, saved.default_auto_approve);
                        state.broadcast("task-updated", t);
                        updated_tasks_count += 1;
                    }
                }
            }
        }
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
            "updatedTasksCount": updated_tasks_count,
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
        let busy = state.active_run_task_ids();
        state.acp_manager.shutdown_idle(&busy);
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/agy/plugins/toggle" {
        let name = js::trim_str(body.get("name"));
        let enable = body.get("enable").and_then(Value::as_bool).unwrap_or(true);
        let st = state.clone();
        let res = blocking(move || crate::agy_ext::toggle_plugin(&st, &name, enable)).await?;
        let busy = state.active_run_task_ids();
        state.acp_manager.shutdown_idle(&busy);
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
        let report = blocking(move || {
            Ok(crate::routes::env_health::run_environment_health_check(
                &cur_settings,
                &eff_repo,
                bridge_online,
                bridge_port,
                &bridge_error,
            ))
        })
        .await?;
        return Ok(Some(ApiResponse::ok(report)));
    }

    if method == "POST" && path == "/api/open-system-path" {
        let target = js::trim_str(body.get("target"));
        let (path_to_open, reveal) = match target.as_str() {
            "tasksDir" => (tasks_dir.clone(), false),
            "defaultRepo" => (default_repo.clone(), false),
            "figmaPlugin" => (util::ensure_figma_plugin_extracted()?, true),
            _ => bail!("Target không hợp lệ (chỉ hỗ trợ tasksDir | defaultRepo | figmaPlugin)"),
        };
        if path_to_open.as_os_str().is_empty() || !path_to_open.exists() {
            bail!("Thư mục hoặc tệp chưa tồn tại: {}", path_to_open.display());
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
        let force_kounter = body.get("forceKounterProfile").and_then(Value::as_bool).unwrap_or(false);
        let res = crate::live_parity::launch_live_chrome(initial_url, force_kounter).await?;
        return Ok(Some(ApiResponse::ok(res)));
    }

    if method == "POST" && path == "/api/figma-bundle" {
        let target = match query.get("taskId").filter(|s| !s.is_empty()) {
            Some(q) => q.clone(),
            None => js::or_str(body.get("taskId"), ""),
        };
        let _global_guard = if target.is_empty() {
            Some(state.task_lock.lock().await)
        } else {
            None
        };
        let target_mu = if !target.is_empty() {
            Some(state.task_lock_for(&target))
        } else {
            None
        };
        let _target_guard = match target_mu {
            Some(ref mu) => Some(mu.lock().await),
            None => None,
        };
        let init_settings = state.current_settings();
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
                let mut created = tasks::create_empty_task(&tasks_dir, &default_repo, title)?;
                apply_default_settings_to_task(&mut created, &init_settings);
                task = Some(created);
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
        let overwrite_existing = body.get("overwriteExisting").and_then(Value::as_bool).unwrap_or(false);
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
                bail!("Chưa chọn thư mục Repo hợp lệ. Hãy mở Kounter → Cài đặt để chọn thư mục dự án trước khi lưu asset.");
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
                            .map_err(|_| anyhow!("SVG \"{safe}\" không hợp lệ UTF-8"))?
                    } else {
                        bail!("Asset \"{safe}\" thiếu dữ liệu svg/base64");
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
                        .ok_or_else(|| anyhow!("Asset \"{safe}\" thiếu base64"))?;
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
                // Deduplicate case-insensitive collisions within the same batch or existing differing files
                let disk_conflicts = |cand_name: &str| -> bool {
                    if overwrite_existing {
                        return false;
                    }
                    let p = out_dir.join(cand_name);
                    if !p.is_file() {
                        return false;
                    }
                    std::fs::read(&p).map(|b| b != bytes).unwrap_or(true)
                };
                if used_paths_ci.contains(&(out_dir.clone(), final_name.to_ascii_lowercase())) || disk_conflicts(&final_name) {
                    let (stem, ext) = match final_name.rsplit_once('.') {
                        Some((s, e)) => (s.to_string(), format!(".{e}")),
                        None => (final_name.clone(), String::new()),
                    };
                    let mut n = 2;
                    loop {
                        let cand = format!("{stem}-{n}{ext}");
                        if !used_paths_ci.contains(&(out_dir.clone(), cand.to_ascii_lowercase())) && !disk_conflicts(&cand) {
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
        let init_settings = state.current_settings();
        let explicit_title = js::truthy(body.get("title"));
        let title = if explicit_title { body["title"].clone() } else { json!("New Feature") };
        let mut task = tasks::create_empty_task(&tasks_dir, &default_repo, title)?;
        apply_default_settings_to_task(&mut task, &init_settings);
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
        // Without an explicit title, name the Feature after its Git branch (meaningful for new users) and mark the
        // title as auto-generated so a later Figma push may still replace it with the Figma file name.
        if !explicit_title {
            let branch = js::trim_str(task.get("gitBranch"));
            let auto_title = if branch.is_empty() { "Feature mới".to_string() } else { branch };
            obj_mut(&mut task).insert("title".into(), json!(auto_title));
            obj_mut(&mut task).insert("titleAuto".into(), json!(true));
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
            let t_mu = state.task_lock_for(id);
            let _tg = t_mu.lock().await;
            if let Ok(Some(t)) = read_task(&tasks_dir, id) {
                let rp = js::or_str(t.get("repoPath"), "");
                if !rp.trim().is_empty() {
                    crate::checkpoint::cleanup_task_checkpoints(Path::new(&rp), id);
                }
            }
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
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
        let task_mu = state.task_lock_for(&task_id);
        let guard = task_mu.lock().await;
        let Some(mut task) = read_task(&tasks_dir, &task_id)? else {
            return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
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
                // Prefer promoting a state/screen child over a component so component doesn't become parent of states
                let child_indices: Vec<usize> = screens
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| {
                        s.get("parentScreenId").and_then(Value::as_str) == Some(screen_id.as_str())
                            || s.get("stateOfScreenId").and_then(Value::as_str) == Some(screen_id.as_str())
                    })
                    .map(|(i, _)| i)
                    .collect();
                if let Some(&promote_idx) = child_indices
                    .iter()
                    .find(|&&i| {
                        let r = js::trim_str(screens[i].get("frameRole"));
                        r == "state" || r == "screen" || r.is_empty()
                    })
                    .or_else(|| child_indices.first())
                {
                    let promoted_id = screens[promote_idx]
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    obj_mut(&mut screens[promote_idx]).insert("parentScreenId".into(), json!(""));
                    obj_mut(&mut screens[promote_idx]).insert("stateOfScreenId".into(), json!(""));
                    let p_role = js::trim_str(screens[promote_idx].get("frameRole"));
                    if p_role == "state" || p_role == "component" {
                        obj_mut(&mut screens[promote_idx]).insert("frameRole".into(), json!("screen"));
                    }
                    for &ci in &child_indices {
                        if ci != promote_idx {
                            obj_mut(&mut screens[ci]).insert("parentScreenId".into(), json!(promoted_id));
                            obj_mut(&mut screens[ci]).insert("stateOfScreenId".into(), json!(promoted_id));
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
            let enable_auto_approve = js::truthy(body.get("enableAutoApprove"));
            let delivered = state
                .acp_manager
                .respond_permission(&task_id, request_id, option_id, cancelled, enable_auto_approve)?;
            if enable_auto_approve && !cancelled {
                let task_mu = state.task_lock_for(&task_id);
                let _g = task_mu.lock().await;
                if let Ok(Some(mut t)) = read_task(&tasks_dir, &task_id) {
                    if t.get("autoApprove").and_then(Value::as_bool) != Some(true) {
                        obj_mut(&mut t).insert("autoApprove".into(), json!(true));
                        let _ = write_task(&tasks_dir, &mut t);
                    }
                    state.broadcast("task-updated", t);
                }
            }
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let rel = js::trim_str(body.get("path"));
            let content = body.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            let expected_mtime_ms = body.get("expectedMtimeMs").and_then(Value::as_u64);
            let force = js::truthy(body.get("force"));
            let rp = PathBuf::from(&repo_path);
            let rp_inv = rp.clone();
            let res = match blocking(move || {
                crate::workbench::write_repo_file_checked(&rp, &rel, &content, expected_mtime_ms, force)
            })
            .await
            {
                Ok(v) => v,
                Err(e) => {
                    let msg = e.to_string();
                    if msg.starts_with("CONFLICT:") {
                        return Ok(Some(ApiResponse::status(
                            409,
                            json!({ "ok": false, "conflict": true, "error": msg }),
                        )));
                    }
                    return Err(e);
                }
            };
            state.repo_index.invalidate_status(&rp_inv);
            state.broadcast(
                "git-updated",
                json!({ "repoPath": repo_path, "fingerprint": util::now_iso(), "ts": util::now_iso() }),
            );
            return Ok(Some(ApiResponse::ok(res)));
        }
        ("POST", "/revert-file") => {
            let Some(repo_path) = state.resolve_task_repo_fast(&task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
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
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
            };
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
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
        ("GET", "/live-audit") | ("GET", "/live-audit-cluster") => {
            if let Some(resp) = crate::routes::live_parity::handle_fast(method, sub.as_str(), query, &tasks_dir, &task_id).await? {
                return Ok(Some(resp));
            }
        }
        ("GET", "/checkpoints") => {
            if let Some(resp) = crate::routes::checkpoints::handle_fast(&state, method, sub.as_str(), query, &tasks_dir, &task_id).await? {
                return Ok(Some(resp));
            }
        }
        ("GET", "") => {
            let Some(task_snap) = read_task(&tasks_dir, &task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
            };
            let rp = js::or_str(task_snap.get("repoPath"), "");
            state.set_task_repo_cache(&task_id, Some(&rp));
            return Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task_snap }))));
        }
        _ => {}
    }

    let task_mu = state.task_lock_for(&task_id);
    let guard = task_mu.clone().lock_owned().await;
    let Some(mut task) = read_task(&tasks_dir, &task_id)? else {
        return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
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
                "screenGroupNotes",
                "activeWaveLabel",
            ] {
                if let Some(v) = body.get(key) {
                    obj_mut(&mut task).insert(key.into(), v.clone());
                }
            }
            if body.get("title").is_some() {
                // A user-chosen title must never be overwritten by a later Figma push.
                obj_mut(&mut task).shift_remove("titleAuto");
            }
            let has_tlnv = task.get("tlnvFiles").and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false);
            if body.get("tlnvScope").is_some() && has_tlnv {
                crate::prompts::compile_tlnv_digest(&tasks_dir, &task)?;
            }
            if let Some(ap) = body.get("autoApprove") {
                state.acp_manager.set_auto_approve(&task_id, js::truthy(Some(ap)));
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

        ("POST", "/acp-resume") => {
            let cid = js::trim_str(body.get("conversationId"));
            if cid.is_empty() {
                bail!("Thiếu conversationId để tiếp tục phiên chat.");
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
                bail!("Thư mục Repo đích không tồn tại. Hãy chọn Repo trước khi xuất Assets.");
            }
            let req_screen_id = js::trim_str(body.get("screenId"));
            let raw_icon_dir = js::trim_str(body.get("iconDir"));
            let raw_image_dir = js::trim_str(body.get("imageDir"));
            let add_prefix = body.get("addPrefix").and_then(Value::as_bool).unwrap_or(true);
            let reuse_repo_assets = body.get("reuseRepoAssets").and_then(Value::as_bool).unwrap_or(true);
            let overwrite_existing = body.get("overwriteExisting").and_then(Value::as_bool).unwrap_or(false);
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
                    overwrite_existing,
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

        ("POST", "/scan-repo") => {
            drop(guard);
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Thư mục Repo đích không tồn tại. Hãy chọn Repo trước khi quét ngữ cảnh.");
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

        ("POST", "/open-path") => {
            drop(guard);
            let raw_abs = js::trim_str(body.get("absPath"));
            if raw_abs.is_empty() {
                bail!("Đường dẫn không được để trống");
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
                bail!("Đường dẫn không hợp lệ hoặc không tồn tại");
            }
            let reveal = js::truthy(body.get("reveal"));
            blocking(move || open_in_file_manager(&abs, reveal)).await?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true }))))
        }

        _ => {
            let mut ctx = crate::routes::TaskRouteCtx {
                state: &state,
                method,
                sub: sub.as_str(),
                query,
                body: &body,
                tasks_dir: &tasks_dir,
                task_id: &task_id,
                task_mu: &task_mu,
                guard: Some(guard),
                task: &mut task,
                repo_path: &repo_path,
            };
            if let Some(resp) = crate::routes::checkpoints::handle_locked(&mut ctx).await? {
                return Ok(Some(resp));
            }
            if let Some(resp) = crate::routes::vdi::handle_locked(&mut ctx).await? {
                return Ok(Some(resp));
            }
            if let Some(resp) = crate::routes::bizflow::handle_locked(&mut ctx).await? {
                return Ok(Some(resp));
            }
            if let Some(resp) = crate::routes::live_parity::handle_locked(&mut ctx).await? {
                return Ok(Some(resp));
            }
            if let Some(resp) = crate::routes::tlgp::handle_locked(&mut ctx).await? {
                return Ok(Some(resp));
            }
            if let Some(resp) = crate::routes::bugfix::handle_locked(&mut ctx).await? {
                return Ok(Some(resp));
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
        bail!("Tự động cập nhật chưa hỗ trợ trên hệ điều hành này. Hãy tải trực tiếp từ GitHub Releases.");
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
                "Không mở được Finder cho {}\n{}",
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
                bail!("Không mở được Explorer: {stderr}");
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
                "Không mở được trình quản lý file (xdg-open) cho {}\n{}",
                open_target.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        return Ok(());
    }
}

pub(crate) fn read_history_json(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

pub(crate) fn append_history_json(path: &Path, entry: Value, max_items: usize) -> Vec<Value> {
    let mut list = read_history_json(path);
    list.insert(0, entry);
    list.truncate(max_items);
    if let Ok(text) = serde_json::to_string_pretty(&list) {
        let _ = util::atomic_write_bytes(path, text.as_bytes());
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
        bail!("{field_name} không hợp lệ (phải là đường dẫn tương đối trong repo)");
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

fn apply_default_settings_to_task(task: &mut Value, s: &crate::state::AppSettings) {
    let o = obj_mut(task);
    o.insert("autoApprove".into(), json!(s.default_auto_approve));
    let def_model = s.default_model.trim();
    if !def_model.is_empty() {
        o.insert("model".into(), json!(def_model));
    }
    let def_effort = s.default_effort.trim();
    if !def_effort.is_empty() {
        o.insert("effort".into(), json!(def_effort));
    }
}

#[cfg(test)]
mod tests {
    use super::ide_candidates;

    #[test]
    fn ide_candidates_defaults_and_deduplicates_preferred() {
        let def = ide_candidates("");
        assert_eq!(
            def,
            vec!["Antigravity IDE", "Antigravity", "Cursor", "Claude", "Visual Studio Code"]
        );

        let cursor_first = ide_candidates("  cursor ");
        assert_eq!(cursor_first[0], "cursor");
        assert_eq!(cursor_first.len(), 5);
        assert!(cursor_first.iter().filter(|c| c.eq_ignore_ascii_case("cursor")).count() == 1);

        let custom = ide_candidates("Zed");
        assert_eq!(custom[0], "Zed");
        assert_eq!(custom.len(), 6);
    }
}


