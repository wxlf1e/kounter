//! Non-destructive Git checkpoint routes (`/api/tasks/:id/checkpoints*`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::router::{blocking, merge, ApiResponse};
use crate::routes::TaskRouteCtx;
use crate::state::AppState;
use crate::tasks::{obj_mut, read_task, write_task};
use crate::util;

pub(crate) fn trim_task_runs(task: &mut Value, max_keep: usize) {
    let mut runs: Vec<Value> = task
        .get("runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if runs.len() > max_keep {
        let drained = runs.len() - max_keep;
        runs.drain(..drained);
        if let Some(cur_idx) = task.get("chatSessionStartIdx").and_then(Value::as_u64) {
            obj_mut(task).insert(
                "chatSessionStartIdx".into(),
                json!((cur_idx as usize).saturating_sub(drained)),
            );
        }
    }
    obj_mut(task).insert("runs".into(), Value::Array(runs));
}

pub(crate) fn find_run_pre_tree(task: &Value, run_id: &str) -> String {
    if run_id.trim().is_empty() {
        return String::new();
    }
    task.get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| {
            runs.iter()
                .find(|r| r.get("runId").and_then(Value::as_str) == Some(run_id))
                .and_then(|r| r.get("checkpoint"))
                .and_then(|c| c.get("preTree"))
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub(crate) fn upsert_ide_run_post(
    task: &mut Value,
    run_id: &str,
    pre_tree: &str,
    post_ckpt: &Value,
    summary: &str,
    now: &str,
) -> Value {
    let mut runs: Vec<Value> = task
        .get("runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let idx = runs
        .iter()
        .position(|r| r.get("runId").and_then(Value::as_str) == Some(run_id));
    let merged_ckpt = if let Some(i) = idx {
        let existing_ckpt = runs[i].get("checkpoint").cloned().unwrap_or_else(|| json!({}));
        let m = merge(&existing_ckpt, post_ckpt);
        let r_obj = obj_mut(&mut runs[i]);
        r_obj.insert("status".into(), json!("SUCCESS"));
        r_obj.insert("finishedAt".into(), json!(now));
        r_obj.insert("checkpoint".into(), m.clone());
        if !summary.trim().is_empty() {
            r_obj.insert("responseText".into(), json!(summary));
        }
        m
    } else {
        let m = merge(&json!({ "preTree": pre_tree }), post_ckpt);
        let mut entry = json!({
            "runId": run_id,
            "source": "antigravity-ide",
            "mode": "ide",
            "status": "SUCCESS",
            "startedAt": now,
            "finishedAt": now,
            "checkpoint": m.clone(),
        });
        if !summary.trim().is_empty() {
            obj_mut(&mut entry).insert("responseText".into(), json!(summary));
        }
        runs.push(entry);
        m
    };
    obj_mut(task).insert("runs".into(), Value::Array(runs));
    trim_task_runs(task, 50);
    merged_ckpt
}

fn has_undo_backup_ref(repo_path: &str, task_id: &str) -> bool {
    let clean_tid: String = task_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let clean_tid = if clean_tid.is_empty() { "default" } else { clean_tid.as_str() };
    let rp = Path::new(repo_path);
    if repo_path.is_empty() || !rp.is_dir() {
        return false;
    }
    let backup_ref = format!("refs/kounter/checkpoints/{clean_tid}/last-pre-revert/pre^{{tree}}");
    let mut cmd = std::process::Command::new("git");
    util::no_window(&mut cmd);
    cmd.current_dir(rp)
        .args(["rev-parse", "--verify", "--quiet", &backup_ref])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub(crate) async fn handle_fast(
    _state: &Arc<AppState>,
    method: &str,
    sub: &str,
    query: &HashMap<String, String>,
    tasks_dir: &Path,
    task_id: &str,
) -> Result<Option<ApiResponse>> {
    if method != "GET" || sub != "/checkpoints" {
        return Ok(None);
    }
    let Some(task_snap) = read_task(tasks_dir, task_id)? else {
        return Ok(Some(ApiResponse::not_found("Feature không tồn tại")));
    };
    let limit: usize = query
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 50);
    let repo_path = crate::util::js::or_str(task_snap.get("repoPath"), "");
    let can_undo = tasks_dir.join(task_id).join(".last-revert-chat.json").is_file()
        || has_undo_backup_ref(&repo_path, task_id);

    let runs = task_snap
        .get("runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let checkpoints: Vec<Value> = runs
        .iter()
        .rev()
        .filter(|r| {
            r.get("checkpoint")
                .and_then(|c| c.get("preTree").or_else(|| c.get("postTree")))
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
        })
        .take(limit)
        .map(|r| {
            json!({
                "runId": r.get("runId").cloned().unwrap_or(Value::Null),
                "source": r.get("source").cloned().unwrap_or(Value::Null),
                "mode": r.get("mode").cloned().unwrap_or(Value::Null),
                "status": r.get("status").cloned().unwrap_or(Value::Null),
                "startedAt": r.get("startedAt").cloned().unwrap_or(Value::Null),
                "finishedAt": r.get("finishedAt").cloned().unwrap_or(Value::Null),
                "label": r.get("prompt").cloned().unwrap_or(Value::Null),
                "checkpoint": r.get("checkpoint").cloned().unwrap_or_else(|| json!({})),
            })
        })
        .collect();

    Ok(Some(ApiResponse::ok(json!({
        "ok": true,
        "taskId": task_id,
        "count": checkpoints.len(),
        "canUndoRevert": can_undo,
        "checkpoints": checkpoints,
    }))))
}

pub(crate) async fn handle_locked(ctx: &mut TaskRouteCtx<'_>) -> Result<Option<ApiResponse>> {
    let state = ctx.state;
    let body = ctx.body;
    let tasks_dir = ctx.tasks_dir.clone();
    let task_id = ctx.task_id.to_string();
    let repo_path = ctx.repo_path.to_string();

    match (ctx.method, ctx.sub) {
        ("POST", "/checkpoints/capture") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo hợp lệ. Hãy chọn Repo trong Cài đặt.");
            }
            let run_id = {
                let raw = util::js::trim_str(body.get("runId"));
                if raw.is_empty() {
                    format!("ide-{}", util::js::base36(util::js::now_ms()))
                } else {
                    raw
                }
            };
            let label = {
                let raw = util::js::trim_str(body.get("label"));
                if raw.is_empty() { "Antigravity IDE".to_string() } else { raw }
            };
            let mode = {
                let raw = util::js::trim_str(body.get("mode"));
                if raw.is_empty() { "ide".to_string() } else { raw }
            };
            let rp = PathBuf::from(&repo_path);
            let tid_c = task_id.clone();
            let rid_c = run_id.clone();
            let ckpt = blocking(move || crate::checkpoint::capture_pre_prompt_checkpoint(&rp, &tid_c, &rid_c)).await?;
            let now = util::now_iso();
            let mut runs: Vec<Value> = ctx
                .task
                .get("runs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            runs.retain(|r| r.get("runId").and_then(Value::as_str) != Some(run_id.as_str()));
            runs.push(json!({
                "runId": run_id,
                "source": "antigravity-ide",
                "mode": mode,
                "status": "RUNNING",
                "startedAt": now,
                "prompt": label,
                "checkpoint": ckpt,
            }));
            obj_mut(ctx.task).insert("runs".into(), Value::Array(runs));
            trim_task_runs(ctx.task, 50);
            write_task(&tasks_dir, ctx.task)?;
            state.broadcast("task-updated", ctx.task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "runId": run_id, "checkpoint": ckpt }))))
        }

        ("POST", "/checkpoints/finalize") => {
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo hợp lệ. Hãy chọn Repo trong Cài đặt.");
            }
            let run_id = {
                let raw = util::js::trim_str(body.get("runId"));
                if raw.is_empty() {
                    format!("ide-{}", util::js::base36(util::js::now_ms()))
                } else {
                    raw
                }
            };
            let summary = util::js::or_str(body.get("summary"), "");
            let mut pre_tree = util::js::trim_str(body.get("preTree"));
            if pre_tree.is_empty() {
                pre_tree = find_run_pre_tree(ctx.task, &run_id);
            }
            if pre_tree.is_empty() {
                bail!("Thiếu preTree hoặc runId checkpoint hợp lệ.");
            }
            let rp = PathBuf::from(&repo_path);
            let tid_c = task_id.clone();
            let rid_c = run_id.clone();
            let pre_c = pre_tree.clone();
            let post_ckpt =
                blocking(move || crate::checkpoint::capture_post_prompt_checkpoint(&rp, &tid_c, &rid_c, &pre_c))
                    .await?;
            let now = util::now_iso();
            let merged_ckpt = upsert_ide_run_post(ctx.task, &run_id, &pre_tree, &post_ckpt, &summary, &now);
            write_task(&tasks_dir, ctx.task)?;
            state.repo_index.invalidate(Path::new(&repo_path));
            let ts = util::now_iso();
            state.broadcast("task-updated", ctx.task.clone());
            state.broadcast("git-updated", json!({ "repoPath": repo_path, "fingerprint": ts, "ts": ts }));
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "runId": run_id, "checkpoint": merged_ckpt }))))
        }

        ("POST", "/checkpoints/preview") => {
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo hợp lệ. Hãy chọn Repo trong Cài đặt.");
            }
            let target_tree = util::js::trim_str(body.get("targetTree"));
            let ckpt_branch = util::js::trim_str(body.get("checkpointBranch"));
            let rp = PathBuf::from(&repo_path);
            let res = blocking(move || {
                crate::checkpoint::preview_revert_to_tree(&rp, &target_tree, &ckpt_branch)
            })
            .await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/checkpoints/revert") => {
            if state.active_runs.lock().map(|r| r.contains_key(&task_id)).unwrap_or(false)
                || state.has_active_run_on_repo(&repo_path).is_some()
            {
                return Ok(Some(ApiResponse::status(
                    409,
                    json!({ "ok": false, "error": "Antigravity đang chạy trên repo này. Hãy dừng Agent trước khi Revert code." }),
                )));
            }
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo hợp lệ. Hãy chọn Repo trong Cài đặt.");
            }
            let target_tree = util::js::trim_str(body.get("targetTree"));
            let run_id = util::js::trim_str(body.get("runId"));
            let rewind_chat = util::js::truthy(body.get("rewindChat"));
            let rp = PathBuf::from(&repo_path);
            let tid_c = task_id.clone();
            let res = blocking(move || {
                crate::checkpoint::revert_workspace_to_tree(&rp, &tid_c, &target_tree, true)
            })
            .await?;

            state.repo_index.invalidate(Path::new(&repo_path));
            let ts = util::now_iso();
            state.broadcast("git-updated", json!({ "repoPath": repo_path, "fingerprint": ts, "ts": ts }));

            let chat_backup_path = tasks_dir.join(&task_id).join(".last-revert-chat.json");
            if rewind_chat && !run_id.is_empty() {
                state.acp_manager.close_session(&task_id);
                let mut runs: Vec<Value> = ctx
                    .task
                    .get("runs")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if let Some(pos) = runs
                    .iter()
                    .position(|r| r.get("runId").and_then(Value::as_str) == Some(run_id.as_str()))
                {
                    let backup_payload = json!({
                        "runs": runs,
                        "conversationId": ctx.task.get("conversationId").cloned().unwrap_or(Value::Null),
                        "chatSessionStartIdx": ctx.task.get("chatSessionStartIdx").cloned().unwrap_or(Value::Null),
                    });
                    if let Ok(bytes) = serde_json::to_vec(&backup_payload) {
                        let _ = util::atomic_write_bytes(&chat_backup_path, &bytes);
                    }
                    runs.truncate(pos);
                    let cur_start = ctx.task.get("chatSessionStartIdx").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if cur_start > runs.len() {
                        obj_mut(ctx.task).insert("chatSessionStartIdx".into(), json!(runs.len()));
                    }
                    obj_mut(ctx.task).insert("runs".into(), Value::Array(runs));
                    obj_mut(ctx.task).insert("conversationId".into(), Value::Null);
                    write_task(&tasks_dir, ctx.task)?;
                    state.broadcast("task-updated", ctx.task.clone());
                }
            } else if chat_backup_path.exists() {
                let _ = std::fs::remove_file(&chat_backup_path);
            }
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/checkpoints/undo") => {
            ctx.release_lock();
            if state.active_runs.lock().map(|r| r.contains_key(&task_id)).unwrap_or(false)
                || state.has_active_run_on_repo(&repo_path).is_some()
            {
                return Ok(Some(ApiResponse::status(
                    409,
                    json!({ "ok": false, "error": "Antigravity đang chạy trên repo này. Hãy dừng Agent trước khi hoàn tác Revert." }),
                )));
            }
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo hợp lệ. Hãy chọn Repo trong Cài đặt.");
            }
            let rp = PathBuf::from(&repo_path);
            let tid_c = task_id.clone();
            let res = blocking(move || crate::checkpoint::undo_last_revert(&rp, &tid_c)).await?;
            let chat_backup_path = tasks_dir.join(&task_id).join(".last-revert-chat.json");
            if chat_backup_path.is_file() {
                if let Ok(raw) = std::fs::read_to_string(&chat_backup_path) {
                    if let Ok(backup) = serde_json::from_str::<Value>(&raw) {
                        let _undo_guard = ctx.task_mu.lock().await;
                        if let Some(mut cur_task) = read_task(&tasks_dir, &task_id)? {
                            if let Some(runs_v) = backup.get("runs").filter(|v| v.is_array()) {
                                obj_mut(&mut cur_task).insert("runs".into(), runs_v.clone());
                            }
                            if let Some(cid) = backup.get("conversationId") {
                                obj_mut(&mut cur_task).insert("conversationId".into(), cid.clone());
                            }
                            if let Some(sidx) = backup.get("chatSessionStartIdx") {
                                if sidx.is_null() {
                                    obj_mut(&mut cur_task).remove("chatSessionStartIdx");
                                } else {
                                    obj_mut(&mut cur_task).insert("chatSessionStartIdx".into(), sidx.clone());
                                }
                            }
                            write_task(&tasks_dir, &mut cur_task)?;
                            state.broadcast("task-updated", cur_task);
                        }
                    }
                }
                let _ = std::fs::remove_file(&chat_backup_path);
            }
            state.repo_index.invalidate(Path::new(&repo_path));
            let ts = util::now_iso();
            state.broadcast("git-updated", json!({ "repoPath": repo_path, "fingerprint": ts, "ts": ts }));
            Ok(Some(ApiResponse::ok(res)))
        }

        _ => Ok(None),
    }
}
