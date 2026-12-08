//! Kounter — Rust / Tauri v2 backend.
//!
//! Architecture:
//! - `router::handle` is the single API router (same routes as the legacy Node `handleApiRoute`).
//!   It is exposed to the UI through the `api_request` Tauri command and to the Figma plugin
//!   through the axum HTTP bridge on port 4789 (`bridge.rs`).
//! - Realtime events (`figma-received`, `task-updated`, `task-deleted`, `agy-event`, `agy-done`)
//!   are published on `AppState::events` and forwarded to the webview as `studio-event`.
//! - Task files (reference.png, assets, ...) are served via the `studio-file://` URI scheme.

pub mod acp;
pub mod agy;
pub mod agy_ext;
pub mod annotator;
pub mod asset_export;
pub mod bizflow;
pub mod bridge;
pub mod bugfix;
pub mod bugfix_graph;
pub mod bugfix_triage;
pub mod checkpoint;
pub mod cluster;
pub mod component_inspector;
pub mod figma;
pub mod git;
pub mod live_parity;
pub mod prompts;
pub mod repo_index;
pub mod repo_scan;
pub mod router;
pub mod routes;
pub mod stack_profile;
pub mod state;
pub mod svg_export;
pub mod tasks;
pub mod tlgp;
pub mod tlgp_embedded;
pub mod tlgp_gdocs;
pub mod util;
pub mod vdi;
pub mod workbench;

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};
use tauri::http::{Response, StatusCode};
use tauri::{Emitter, Manager};

use crate::state::AppState;

/// Generic API bridge used by the Svelte UI: mirrors `fetch(url, {method, body})`.
#[tauri::command]
async fn api_request(
    state: tauri::State<'_, Arc<AppState>>,
    method: String,
    url: String,
    body: Option<Value>,
) -> Result<Value, String> {
    let (path, query) = split_url(&url);
    let resp = router::handle(
        state.inner().clone(),
        &method.to_uppercase(),
        &path,
        &query,
        body.unwrap_or_else(|| json!({})),
    )
    .await;
    Ok(json!({ "status": resp.status, "data": resp.data }))
}

/// Returns basic runtime info for the UI (default repo, tasks dir, bridge status, settings).
#[tauri::command]
fn app_info(state: tauri::State<'_, Arc<AppState>>) -> Value {
    let eff_repo = state.effective_default_repo();
    json!({
        "tasksDir": state.tasks_dir.to_string_lossy(),
        "settingsPath": state.settings_path.to_string_lossy(),
        "defaultRepoPath": eff_repo.to_string_lossy(),
        "figmaPluginManifestPath": util::ensure_figma_plugin_extracted()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        "bridgePort": state.bridge_port,
        "bridgeOnline": state.bridge_online.load(std::sync::atomic::Ordering::Relaxed),
        "bridgeError": state.bridge_error_string(),
        "version": env!("CARGO_PKG_VERSION"),
    })
}

pub fn split_url(url: &str) -> (String, HashMap<String, String>) {
    let mut query = HashMap::new();
    let (raw_path, raw_query) = match url.split_once('?') {
        Some((p, q)) => (p, q),
        None => (url, ""),
    };
    for pair in raw_query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let k = urlencoding::decode(&k.replace('+', " ")).map(|c| c.into_owned()).unwrap_or_default();
        let v = urlencoding::decode(&v.replace('+', " ")).map(|c| c.into_owned()).unwrap_or_default();
        query.insert(k, v);
    }
    let path = urlencoding::decode(raw_path)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| raw_path.to_string());
    (path, query)
}

fn extend_path_env() {
    let joined = util::augmented_path_env();
    if !joined.is_empty() {
        std::env::set_var("PATH", joined);
    }
}

/// On startup, recover any task, run, or bugfix entry left stuck in a running state from a previous crash/quit,
/// and remove stale checkpoint temporary index files.
fn recover_orphaned_running_tasks(tasks_dir: &std::path::Path) {
    if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("kounter-ckpt-") && name.ends_with(".idx") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let Ok(list) = tasks::list_tasks(tasks_dir) else {
        return;
    };
    let now = util::now_iso();
    for mut task in list {
        let tid = tasks::task_id_of(&task);
        let mut task_dirty = false;

        if task.get("status").and_then(Value::as_str) == Some("running") {
            tasks::obj_mut(&mut task).insert("status".into(), json!("error"));
            task_dirty = true;
        }
        if let Some(Value::Array(runs)) = tasks::obj_mut(&mut task).get_mut("runs") {
            for r in runs.iter_mut() {
                if r.get("status").and_then(Value::as_str) == Some("running") {
                    tasks::obj_mut(r).insert("status".into(), json!("INTERRUPTED"));
                    tasks::obj_mut(r).insert("finishedAt".into(), json!(now.clone()));
                    tasks::obj_mut(r).insert(
                        "error".into(),
                        json!("Phiên trước bị gián đoạn khi đóng ứng dụng."),
                    );
                    task_dirty = true;
                }
            }
        }

        if let Ok(mut ws) = bugfix::load_workspace(tasks_dir, &tid) {
            let mut ws_dirty = false;
            for b in &mut ws.bugs {
                if b.status == "fixing" || b.status == "tracing" {
                    let has_fail = b
                        .latest_fail_note
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty());
                    b.status = if has_fail { "failed".into() } else { "open".into() };
                    b.updated_at = now.clone();
                    ws_dirty = true;
                }
                for att in &mut b.attempts {
                    if att.outcome == "running" {
                        att.outcome = "interrupted".into();
                        if att.finished_at.is_none() {
                            att.finished_at = Some(now.clone());
                        }
                        ws_dirty = true;
                    }
                }
            }
            if ws_dirty {
                let _ = bugfix::save_workspace(tasks_dir, &tid, &ws);
                bugfix::sync_task_bugfix_summary(&mut task, &ws);
                task_dirty = true;
            }
        }

        if task_dirty {
            let _ = tasks::write_task(tasks_dir, &mut task);
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    extend_path_env();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("studio-file", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let raw = request.uri().path().trim_start_matches('/').to_string();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<Arc<AppState>>();
                // URL shape: studio-file://localhost/<taskId>/<rel...>
                let decoded = urlencoding::decode(&raw).map(|c| c.into_owned()).unwrap_or(raw);
                let mut parts = decoded.splitn(2, '/');
                let task_id = parts.next().unwrap_or_default().to_string();
                let rel = parts.next().unwrap_or_default().to_string();
                let resp = match tasks::resolve_task_file_path(&state, &task_id, &rel) {
                    Some(full) => match tokio::fs::read(&full).await {
                        Ok(bytes) => {
                            let mime = mime_guess::from_path(&full).first_or_octet_stream();
                            Response::builder()
                                .status(StatusCode::OK)
                                .header("Content-Type", mime.essence_str())
                                .header("Cache-Control", "public, max-age=31536000, immutable")
                                .header("Access-Control-Allow-Origin", "*")
                                .body(bytes)
                                .unwrap()
                        }
                        Err(_) => not_found(),
                    },
                    None => not_found(),
                };
                responder.respond(resp);
            });
        })
        .setup(|app| {
            let tasks_dir = std::env::var("STUDIO_TASKS_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| {
                    dirs::data_dir()
                        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default())
                        .join("figma-agy-studio")
                        .join("tasks")
                });
            recover_orphaned_running_tasks(&tasks_dir);
            let _ = util::ensure_figma_plugin_extracted();
            let default_repo = std::env::var("STUDIO_DEFAULT_REPO")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| util::guess_default_repo());
            let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4789);

            let state = Arc::new(AppState::new(tasks_dir, default_repo.clone(), port));
            app.manage(state.clone());
            // Pre-warm Arke-style repo file index asynchronously so the first search is <1ms.
            let prewarm_repo = state.effective_default_repo();
            if prewarm_repo.is_dir() {
                state.repo_index.prewarm(prewarm_repo);
            }

            // Forward control-plane studio events to the webview.
            let handle = app.handle().clone();
            let mut rx = state.events.subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok((event, data)) => {
                            let _ = handle.emit("studio-event", json!({ "event": event, "data": data }));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            });

            // Forward high-throughput PTY terminal chunks on a separate task so they never starve control events.
            let term_handle = app.handle().clone();
            let mut term_rx = state.terminal_events.subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    match term_rx.recv().await {
                        Ok((event, data)) => {
                            let _ = term_handle.emit("studio-event", json!({ "event": event, "data": data }));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            });

            // Figma plugin HTTP bridge (localhost:4789).
            let bridge_state = state.clone();
            tauri::async_runtime::spawn(async move {
                bridge::start(bridge_state).await;
            });

            // Realtime Git watcher: detects IDE commits, checkouts, pushes, and working-tree
            // changes with sub-second latency (~30µs fs stat per tick) and broadcasts `git-updated` / `branch-switched`.
            let git_state = state.clone();
            tauri::async_runtime::spawn(async move {
                let mut last_meta_fp: HashMap<String, String> = HashMap::new();
                let mut last_full_fp: HashMap<String, String> = HashMap::new();
                let mut tick: u64 = 0;
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    tick = tick.wrapping_add(1);
                    let check_wt = tick % 3 == 0;
                    let repos = git_state.watched_repo_paths();
                    for repo in repos {
                        let repo_clone = repo.clone();
                        let Ok((meta_fp, full_fp)) = tokio::task::spawn_blocking(move || {
                            git::compute_repo_git_fingerprints(&repo_clone, check_wt)
                        })
                        .await
                        else {
                            continue;
                        };
                        if meta_fp.is_empty() {
                            continue;
                        }
                        // First segment of `meta_fp` is raw `.git/HEAD` content (e.g. `ref: refs/heads/feat/x`).
                        let cur_head_line = meta_fp.split('|').next().unwrap_or("").to_string();
                        let cur_branch = cur_head_line
                            .strip_prefix("ref: refs/heads/")
                            .map(str::to_string)
                            .unwrap_or_else(|| cur_head_line.chars().take(8).collect());
                        let branch_changed_from = git_state.check_and_update_head_ref(&repo, &cur_branch);

                        let mut meta_changed = false;
                        match last_meta_fp.get(&repo) {
                            Some(prev) if prev != &meta_fp => meta_changed = true,
                            None => {
                                last_meta_fp.insert(repo.clone(), meta_fp.clone());
                            }
                            _ => {}
                        }
                        let mut wt_changed = false;
                        if check_wt && !full_fp.is_empty() {
                            match last_full_fp.get(&repo) {
                                Some(prev) if prev != &full_fp => wt_changed = true,
                                None => {
                                    last_full_fp.insert(repo.clone(), full_fp.clone());
                                }
                                _ => {}
                            }
                        }

                        if meta_changed || wt_changed || branch_changed_from.is_some() {
                            last_meta_fp.insert(repo.clone(), meta_fp.clone());
                            if !full_fp.is_empty() {
                                last_full_fp.insert(repo.clone(), full_fp.clone());
                            } else if meta_changed {
                                // Prevent redundant second `git-updated` on the next `check_wt` tick.
                                last_full_fp.remove(&repo);
                            }
                            git_state.repo_index.invalidate(std::path::Path::new(&repo));
                            if let Some(from_branch) = branch_changed_from {
                                git_state.close_acp_sessions_for_repo(&repo);
                                let repo_for_sha = repo.clone();
                                let head_sha = tokio::task::spawn_blocking(move || {
                                    git::exec_capture("git", &["rev-parse", "--short", "HEAD"], std::path::Path::new(&repo_for_sha))
                                        .map(|s| s.trim().to_string())
                                        .unwrap_or_default()
                                })
                                .await
                                .unwrap_or_default();
                                git_state.broadcast(
                                    "branch-switched",
                                    json!({
                                        "repoPath": repo,
                                        "fromBranch": from_branch,
                                        "toBranch": cur_branch,
                                        "headSha": head_sha,
                                        "ts": util::now_iso(),
                                    }),
                                );
                            }
                            git_state.broadcast(
                                "git-updated",
                                json!({
                                    "repoPath": repo,
                                    "fingerprint": if !full_fp.is_empty() { full_fp } else { meta_fp },
                                    "ts": util::now_iso(),
                                }),
                            );
                        }
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(state) = window.app_handle().try_state::<Arc<AppState>>() {
                    state.shutdown();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![api_request, app_info])
        .build(tauri::generate_context!())
        .expect("error while building Kounter");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                state.shutdown();
            }
        }
    });
}

fn not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(b"Not found".to_vec())
        .unwrap()
}

