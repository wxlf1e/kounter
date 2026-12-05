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

async fn route(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: Value,
) -> Result<Option<ApiResponse>> {
    let tasks_dir = state.tasks_dir.clone();
    let default_repo = state.effective_default_repo();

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

    if method == "PATCH" && path == "/api/settings" {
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
        write_task(&tasks_dir, &mut task)?;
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
            agy::stop_run(&state, id);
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
    let guard = state.task_lock.lock().await;
    let Some(mut task) = read_task(&tasks_dir, &task_id)? else {
        return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
    };
    let repo_path = js::or_str(task.get("repoPath"), "");

    match (method, sub.as_str()) {
        ("PATCH", "") => {
            for key in [
                "title",
                "repoPath",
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
            state.broadcast("task-updated", task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": task }))))
        }

        ("DELETE", "") => {
            agy::stop_run(&state, &task_id);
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
            let state_path = task_dir(&tasks_dir, &task_id)?.join("vdi-state.json");
            let last_packed_sha = std::fs::read_to_string(&state_path)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.get("headSha").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            let data = blocking(move || {
                Ok(crate::git::get_git_graph_info(
                    &repo_path,
                    &base_ref,
                    limit,
                    &last_packed_sha,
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
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("vdi-history.json");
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
                    "id": format!("vdi-{}", util::now_iso()),
                    "timestamp": util::now_iso(),
                    "branch": js::tpl(preflight.get("currentBranch")),
                    "scopeLabel": out.get("scope").and_then(|s| s.get("label")).and_then(Value::as_str).unwrap_or(""),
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

        ("POST", "/auto-cluster") => {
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
            let td = tasks_dir.clone();
            let task_snap = task.clone();
            let (_, summary) =
                blocking(move || crate::cluster::compile_shared_tokens_md(&td, &task_snap)).await?;
            Ok(Some(ApiResponse::ok(summary)))
        }

        ("GET", "/bizflow") => {
            let td = tasks_dir.clone();
            let t = task.clone();
            let data = blocking(move || crate::bizflow::load_response(&td, &t)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/bizflow-parse") => {
            let keep_mapping = body.get("keepMapping") != Some(&Value::Bool(false));
            let td = tasks_dir.clone();
            let t = task.clone();
            let flow = blocking(move || {
                let prev = crate::bizflow::load(&td, &crate::tasks::task_id_of(&t)).ok().flatten();
                crate::bizflow::reparse(&t, prev.as_ref(), keep_mapping)
            })
            .await?;
            crate::bizflow::save(&tasks_dir, &task_id, &flow)?;
            obj_mut(&mut task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            let data = crate::bizflow::load_response(&tasks_dir, &task)?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PUT", "/bizflow") => {
            let mut flow = body.get("flow").cloned().unwrap_or(Value::Null);
            if !flow.is_object() {
                bail!("Thieu du lieu `flow`");
            }
            crate::bizflow::normalize(&mut flow);
            crate::bizflow::save(&tasks_dir, &task_id, &flow)?;
            obj_mut(&mut task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());
            let data = crate::bizflow::load_response(&tasks_dir, &task)?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/bizflow-map") | ("POST", "/bizflow-preview-prompt") => {
            let is_preview = sub == "/bizflow-preview-prompt";
            let mut flow = match crate::bizflow::load(&tasks_dir, &task_id)? {
                Some(f) => f,
                None => crate::bizflow::reparse(&task, None, false)?,
            };
            crate::bizflow::stamp_repo(&mut flow, &task);
            crate::bizflow::save(&tasks_dir, &task_id, &flow)?;
            let extra = js::or_str(body.get("extraNote"), "");
            let prompt = crate::bizflow::build_map_prompt(&tasks_dir, &task, &extra)?;
            if is_preview {
                return Ok(Some(ApiResponse::ok(json!({ "ok": true, "prompt": prompt }))));
            }
            crate::bizflow::backup(&tasks_dir, &task_id)?;
            let run_body = merge(
                &body,
                &json!({
                    "mode": "accept-edits",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let mut opts = RunOptions::from_value(&run_body);
            let td = tasks_dir.clone();
            opts.on_close = Some(Box::new(move |t: &mut Value, _run: &mut Value, _st: &AppState, _rid: &str| {
                crate::bizflow::finalize_after_map(&td, t)
            }));
            let result = agy::start_agy_run(&state, &mut task, opts)?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("POST", "/bizflow-export") => {
            let md = js::or_str(body.get("markdown"), "");
            let html = js::or_str(body.get("html"), "");
            let svg = js::or_str(body.get("svg"), "");
            let (fname, content) = if !html.trim().is_empty() {
                (js::or_str(body.get("fileName"), "bizflow.html"), html)
            } else if !svg.trim().is_empty() {
                (js::or_str(body.get("fileName"), "bizflow.svg"), svg)
            } else if !md.trim().is_empty() {
                (js::or_str(body.get("fileName"), "bizflow.md"), md)
            } else {
                bail!("Noi dung export rong");
            };
            let p = crate::bizflow::write_export_file(&tasks_dir, &task_id, &fname, &content)?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "path": path_str(&p) }))))
        }

        ("POST", "/bizflow-snippet") => {
            let reference = js::or_str(body.get("ref"), "");
            let root = util::resolve_abs(&repo_path);
            let feature_root = js::or_str(body.get("featureRoot"), "");
            let data = blocking(move || crate::bizflow::read_code_snippet(&root, &feature_root, &reference)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/bizflow-open") => {
            let reference = js::or_str(body.get("ref"), "");
            let root = util::resolve_abs(&repo_path);
            let feature_root = js::or_str(body.get("featureRoot"), "");
            let editor = blocking(move || crate::bizflow::open_code_ref(&root, &feature_root, &reference)).await?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "editor": editor }))))
        }

        ("POST", "/scan-repo") => {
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
            let sid = query.get("screenId").cloned().unwrap_or_default();
            if sid.is_empty() {
                bail!("Thiếu screenId để đọc báo cáo Soi Live.");
            }
            let s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?;
            let report = blocking(move || crate::live_parity::read_saved_live_audit(&s_dir)).await?;
            Ok(Some(ApiResponse::ok(report)))
        }

        ("GET", "/live-audit-cluster") => {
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

        ("POST", "/open-path") => {
            let abs = util::resolve_abs(&js::or_str(body.get("absPath"), ""));
            let mut allowed: Vec<PathBuf> = vec![
                task_dir(&tasks_dir, &task_id)?,
                util::resolve_abs(&repo_path),
                crate::tlgp::skill_tlgp_dir(),
                crate::tlgp::gdocs_plugin_dir(),
            ];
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
            let is_allowed = allowed.iter().any(|r| abs == *r || abs.starts_with(r));
            if !is_allowed || !abs.exists() {
                bail!("Duong dan khong hop le hoac khong ton tai");
            }
            open_in_file_manager(&abs, js::truthy(body.get("reveal")))?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true }))))
        }

        _ => Ok(None),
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
