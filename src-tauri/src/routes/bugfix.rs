//! Bugfix Graph, Triage, Record-Fix, Type-Check & Warm Session routes (`/api/tasks/:id/bugfix*`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::agy::{self, RunOptions};
use crate::router::{blocking, merge, ok_with, ApiResponse};
use crate::routes::checkpoints::{find_run_pre_tree, upsert_ide_run_post};
use crate::routes::TaskRouteCtx;
use crate::state::AppState;
use crate::tasks::{obj_mut, read_task, task_dir, write_task};
use crate::util::{self, js, path_str};

fn configure_bugfix_warm_session(
    ws: &crate::bugfix::BugfixWorkspace,
    body: &Value,
    run_opts: &mut RunOptions,
) -> (bool, bool) {
    let warm_requested = body
        .get("warmSession")
        .map(|v| js::truthy(Some(v)))
        .unwrap_or(true);
    let force_reset = js::truthy(body.get("resetConversation"));
    let over_turn_cap = ws.warm_session_turns >= crate::bugfix::MAX_WARM_SESSION_TURNS;
    let has_saved = ws
        .warm_conversation_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());

    if warm_requested {
        let should_reset = force_reset || over_turn_cap || !has_saved;
        run_opts.keep_session_warm = true;
        run_opts.reset_conversation = should_reset;
        run_opts.override_conversation_id = if should_reset {
            None
        } else {
            ws.warm_conversation_id.clone()
        };
        (true, should_reset)
    } else {
        run_opts.keep_session_warm = false;
        run_opts.reset_conversation = true;
        run_opts.override_conversation_id = None;
        (false, true)
    }
}

fn maybe_record_bugfix_warm_turn(
    tasks_dir: &Path,
    task_id: &str,
    run: &Value,
    run_status: &str,
    warm_enabled: bool,
    warm_reset: bool,
) {
    if !warm_enabled || run_status != "SUCCESS" {
        return;
    }
    let cid = js::or_str(run.get("conversationId"), "");
    if !cid.trim().is_empty() {
        let _ = crate::bugfix::record_warm_session_turn(tasks_dir, task_id, &cid, warm_reset);
    }
}

fn format_typecheck_summary_line(tc: &crate::bugfix::BugTypeCheckResult, prefix: &str) -> String {
    let secs = (tc.duration_ms as f64) / 1000.0;
    if tc.ok {
        if tc.total_errors > 0 {
            format!(
                "\n\n{prefix} PASS trên các file đã sửa ({secs:.1}s, còn {} lỗi legacy ngoài phạm vi).",
                tc.total_errors
            )
        } else {
            format!("\n\n{prefix} PASS 0 lỗi ({secs:.1}s).")
        }
    } else {
        let preview = tc
            .relevant_errors
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "\n\n{prefix} FAIL {} lỗi liên quan ({secs:.1}s):\n{preview}",
            tc.relevant_errors.len()
        )
    }
}

#[allow(clippy::too_many_arguments)]
async fn spawn_bugfix_auto_heal(
    state: Arc<AppState>,
    task_id: String,
    repo_root: PathBuf,
    bug_ids: Vec<String>,
    tc: crate::bugfix::BugTypeCheckResult,
    changed_files: Vec<String>,
    model: Option<Value>,
    auto_approve: Option<Value>,
) {
    tokio::time::sleep(std::time::Duration::from_millis(180)).await;

    let task_mu = state.task_lock_for(&task_id);
    let _guard = task_mu.lock().await;
    if state
        .active_runs
        .lock()
        .map(|m| m.contains_key(&task_id))
        .unwrap_or(false)
    {
        return;
    }

    let Ok(Some(mut task)) = read_task(&state.tasks_dir, &task_id) else {
        return;
    };
    let Ok(mut ws) = crate::bugfix::load_workspace(&state.tasks_dir, &task_id) else {
        return;
    };
    let pre_dirty = crate::bugfix::list_git_dirty_files(&repo_root);
    let prompt = crate::bugfix::build_bugfix_auto_heal_packet(&repo_root, &bug_ids, &tc, &changed_files);
    let now = util::now_iso();
    let run_placeholder = format!("heal-{}", js::base36(js::now_ms()));
    let prev_statuses: HashMap<String, String> = ws
        .bugs
        .iter()
        .filter(|b| bug_ids.contains(&b.id))
        .map(|b| (b.id.clone(), b.status.clone()))
        .collect();

    for b in &mut ws.bugs {
        if bug_ids.contains(&b.id) {
            let next_no = (b.attempts.len() as u32) + 1;
            b.status = "fixing".into();
            b.type_check = None;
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
                fail_note: "[Auto-Heal] Vá lỗi TypeScript/Angular".into(),
                fail_attachments: Vec::new(),
            });
        }
    }
    if crate::bugfix::save_workspace(&state.tasks_dir, &task_id, &ws).is_err() {
        return;
    }
    crate::bugfix::sync_task_bugfix_summary(&mut task, &ws);

    let has_saved = ws
        .warm_conversation_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let warm_reset = !has_saved;
    let effort = if tc.relevant_errors.len() > 3 { "medium" } else { "low" };

    let mut heal_opts = RunOptions {
        mode: Some(json!("accept-edits")),
        model,
        effort: Some(json!(effort)),
        auto_approve,
        reset_conversation: warm_reset,
        persist_conversation: false,
        override_conversation_id: ws.warm_conversation_id.clone(),
        keep_session_warm: true,
        custom_prompt: Some(prompt),
        ..Default::default()
    };

    let hook_state = state.clone();
    let hook_td = state.tasks_dir.clone();
    let hook_tid = task_id.clone();
    let hook_rp = repo_root.clone();
    let hook_bids = bug_ids.clone();
    let hook_pre_dirty = pre_dirty;
    let hook_placeholder = run_placeholder.clone();
    heal_opts.on_close = Some(Box::new(move |t_ref, run, _st, rid| {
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
        maybe_record_bugfix_warm_turn(&hook_td, &hook_tid, run, &run_status, true, warm_reset);
        let _ = crate::bugfix::apply_bugfix_run_results(
            &hook_td,
            t_ref,
            &hook_rp,
            rid,
            &run_status,
            &resp_txt,
            &hook_bids,
            &hook_pre_dirty,
            "accept-edits",
        );
        if run_status == "SUCCESS" {
            let mut batch_changed: Vec<String> = Vec::new();
            if let Ok(w_now) = crate::bugfix::load_workspace(&hook_td, &hook_tid) {
                for b in &w_now.bugs {
                    if hook_bids.contains(&b.id) {
                        for f in &b.changed_files {
                            if !batch_changed.iter().any(|x| x == f) {
                                batch_changed.push(f.clone());
                            }
                        }
                    }
                }
            }
            let tc_state = hook_state.clone();
            let tc_td = hook_td.clone();
            let tc_tid = hook_tid.clone();
            let tc_rp = hook_rp.clone();
            let tc_bids = hook_bids.clone();
            let tc_rid = rid.to_string();
            tokio::spawn(async move {
                let rp_bg = tc_rp.clone();
                let tc2_opt = tokio::task::spawn_blocking(move || {
                    crate::bugfix::run_fast_typecheck(&rp_bg, &batch_changed)
                })
                .await
                .ok()
                .flatten();
                let Some(mut tc2) = tc2_opt else {
                    return;
                };
                tc2.auto_healed = tc2.ok;
                let task_mu = tc_state.task_lock_for(&tc_tid);
                let lock_g = task_mu.lock().await;
                let _ = crate::bugfix::apply_typecheck_to_bugs(&tc_td, &tc_tid, &tc_bids, &tc2);
                let line = format_typecheck_summary_line(&tc2, "[Kounter Auto-Heal Type-Check]");
                if let Ok(Some(mut cur_task)) = read_task(&tc_td, &tc_tid) {
                    if let Some(Value::Array(runs)) = obj_mut(&mut cur_task).get_mut("runs") {
                        if let Some(r_obj) = runs
                            .iter_mut()
                            .find(|r| r.get("runId").and_then(Value::as_str) == Some(tc_rid.as_str()))
                        {
                            let prev = js::or_str(r_obj.get("responseText"), "");
                            obj_mut(r_obj).insert("responseText".into(), json!(format!("{prev}{line}")));
                        }
                    }
                    if let Ok(ws_now) = crate::bugfix::load_workspace(&tc_td, &tc_tid) {
                        crate::bugfix::sync_task_bugfix_summary(&mut cur_task, &ws_now);
                    }
                    let _ = write_task(&tc_td, &mut cur_task);
                    drop(lock_g);
                    tc_state.broadcast("task-updated", cur_task);
                } else {
                    drop(lock_g);
                }
            });
        }
        Ok(())
    }));

    if agy::start_agy_run(&state, &mut task, heal_opts).is_err() {
        if let Ok(mut w_rb) = crate::bugfix::load_workspace(&state.tasks_dir, &task_id) {
            for b in &mut w_rb.bugs {
                if let Some(prev_st) = prev_statuses.get(&b.id) {
                    b.status = prev_st.clone();
                    if b.attempts.last().is_some_and(|a| a.run_id == run_placeholder) {
                        b.attempts.pop();
                    }
                }
            }
            let _ = crate::bugfix::save_workspace(&state.tasks_dir, &task_id, &w_rb);
            crate::bugfix::sync_task_bugfix_summary(&mut task, &w_rb);
            let _ = write_task(&state.tasks_dir, &mut task);
            state.broadcast("task-updated", task.clone());
        }
    }
}

pub(crate) async fn handle_locked(ctx: &mut TaskRouteCtx<'_>) -> Result<Option<ApiResponse>> {
    let state = ctx.state;
    let body = ctx.body;
    let query = ctx.query;
    let tasks_dir = ctx.tasks_dir.clone();
    let task_id = ctx.task_id.to_string();
    let repo_path = ctx.repo_path.to_string();

    match (ctx.method, ctx.sub) {
        ("GET", "/bugfix") => {
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let scope_q = query.get("scope").cloned();
            let force = query.get("refresh").map(|v| v == "1" || v == "true").unwrap_or(false);
            let td = tasks_dir.clone();
            let t_clone = ctx.task.clone();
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
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let scope_req = js::trim_str(body.get("scopeDir"));
            let td = tasks_dir.clone();
            let t_clone = ctx.task.clone();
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
                crate::bugfix::relocalize_workspace_bugs(&rp, &mut ws, &graph, &t_clone);
                crate::bugfix::save_workspace(&td, &tid, &ws)?;
                let scope_dir = graph.scope_dir.clone();
                crate::bugfix::build_full_state_response(&td, &t_clone, &rp, Some(&scope_dir), false, Some(graph))
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph);
            }
            let _wguard = ctx.task_mu.lock().await;
            if let Some(mut fresh_task) = read_task(&tasks_dir, &task_id)? {
                crate::bugfix::sync_task_bugfix_summary(&mut fresh_task, &ws);
                let _ = write_task(&tasks_dir, &mut fresh_task);
                state.broadcast("task-updated", fresh_task);
            }
            Ok(Some(ApiResponse::ok(resp)))
        }

        ("POST", "/bugfix/graph/search") => {
            ctx.release_lock();
            let q = js::trim_str(body.get("query"));
            let limit = body.get("limit").and_then(Value::as_u64).unwrap_or(24) as usize;
            if q.is_empty() || repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                return Ok(Some(ApiResponse::ok(json!({
                    "ok": true,
                    "query": q,
                    "total": 0,
                    "hits": []
                }))));
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let graph = if let Some(g) = cached {
                g
            } else {
                let td = tasks_dir.clone();
                let t_clone = ctx.task.clone();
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
            let res = blocking(move || Ok(crate::bugfix_graph::search_code_graph(&graph, &q, limit))).await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/graph/inspect") => {
            ctx.release_lock();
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
                let t_clone = ctx.task.clone();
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
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = ctx.task.clone();
            let rp = PathBuf::from(&repo_path);
            let (_, graph, _) = blocking(move || {
                crate::bugfix::build_full_state_response(&td, &t_clone, &rp, None, false, cached)
            })
            .await?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.insert(task_id.clone(), graph.clone());
            }
            let prompt = crate::bugfix::build_vault_enrich_prompt(&tasks_dir, ctx.task, &graph)?;
            let mut opts = RunOptions::from_value(&merge(
                body,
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
            let res = agy::start_agy_run(state, ctx.task, opts)?;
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
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = ctx.task.clone();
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
                    bail!("Không phát hiện bug nào trong nội dung đã dán.");
                }

                let now = util::now_iso();
                let mut added_ids = Vec::new();
                for d in drafts {
                    let bid = format!("BUG-{:02}", ws.next_seq);
                    ws.next_seq += 1;
                    let loc = crate::bugfix_graph::localize_bug_with_shared_fallback(&rp, &graph, &d.ht, &d.mm, &d.extra_context, "");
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
                        type_check: None,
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
            crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);
            write_task(&tasks_dir, ctx.task)?;
            state.broadcast("task-updated", ctx.task.clone());
            Ok(Some(ApiResponse::ok(merge(&resp, &json!({ "addedIds": added_ids })))))
        }

        ("POST", "/bugfix/preview-prompt") => {
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let bug_ids: Vec<String> = body
                .get("bugIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let strategy = js::or_str(body.get("strategy"), "smart-waves");
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = ctx.task.clone();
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
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let bug_ids: Vec<String> = body
                .get("bugIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if bug_ids.is_empty() {
                bail!("Chưa chọn bug nào để chạy Fix.");
            }
            let strategy = js::or_str(body.get("strategy"), "smart-waves");
            let mode = js::or_str(
                body.get("mode"),
                if strategy == "plan-only" { "plan" } else { "accept-edits" },
            );
            let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
            let td = tasks_dir.clone();
            let t_clone = ctx.task.clone();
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
            let prev_statuses: HashMap<String, String> = ws
                .bugs
                .iter()
                .filter(|b| bug_ids.contains(&b.id))
                .map(|b| (b.id.clone(), b.status.clone()))
                .collect();
            for b in &mut ws.bugs {
                if bug_ids.contains(&b.id) {
                    let next_no = (b.attempts.len() as u32) + 1;
                    b.status = "fixing".into();
                    b.type_check = None;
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
            crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);

            let mut run_opts = RunOptions::from_value(&merge(
                body,
                &json!({
                    "mode": mode,
                    "resetConversation": false,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            ));
            let (warm_enabled, warm_reset) = configure_bugfix_warm_session(&ws, body, &mut run_opts);
            run_opts.images = images;

            let auto_heal = body.get("autoHeal").map(|v| js::truthy(Some(v))).unwrap_or(true);
            let hook_state = state.clone();
            let hook_model = body.get("model").cloned();
            let hook_auto_approve = body.get("autoApprove").cloned();
            let hook_td = tasks_dir.clone();
            let hook_rp = PathBuf::from(&repo_path);
            let hook_bids = bug_ids.clone();
            let hook_tid = task_id.clone();
            let hook_mode = mode.clone();
            let hook_pre_dirty = pre_dirty;
            let hook_placeholder = run_placeholder.clone();
            run_opts.on_close = Some(Box::new(move |t_ref, run, st, rid| {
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
                maybe_record_bugfix_warm_turn(&hook_td, &hook_tid, run, &run_status, warm_enabled, warm_reset);
                let _ = crate::bugfix::apply_bugfix_run_results(
                    &hook_td,
                    t_ref,
                    &hook_rp,
                    rid,
                    &run_status,
                    &resp_txt,
                    &hook_bids,
                    &hook_pre_dirty,
                    &hook_mode,
                );
                if hook_mode != "plan" && run_status == "SUCCESS" {
                    let mut batch_changed: Vec<String> = Vec::new();
                    if let Ok(w_now) = crate::bugfix::load_workspace(&hook_td, &hook_tid) {
                        for b in &w_now.bugs {
                            if hook_bids.contains(&b.id) {
                                for f in &b.changed_files {
                                    if !batch_changed.iter().any(|x| x == f) {
                                        batch_changed.push(f.clone());
                                    }
                                }
                            }
                        }
                    }
                    let tc_state = hook_state.clone();
                    let tc_td = hook_td.clone();
                    let tc_tid = hook_tid.clone();
                    let tc_rp = hook_rp.clone();
                    let tc_bids = hook_bids.clone();
                    let tc_rid = rid.to_string();
                    let tc_model = hook_model.clone();
                    let tc_aa = hook_auto_approve.clone();
                    tokio::spawn(async move {
                        let rp_bg = tc_rp.clone();
                        let files_bg = batch_changed.clone();
                        let tc_opt = tokio::task::spawn_blocking(move || {
                            crate::bugfix::run_fast_typecheck(&rp_bg, &files_bg)
                        })
                        .await
                        .ok()
                        .flatten();
                        let Some(tc) = tc_opt else {
                            return;
                        };
                        let task_mu = tc_state.task_lock_for(&tc_tid);
                        let lock_g = task_mu.lock().await;
                        let _ = crate::bugfix::apply_typecheck_to_bugs(&tc_td, &tc_tid, &tc_bids, &tc);
                        let mut tc_line = format_typecheck_summary_line(&tc, "[Kounter Type-Check]");
                        let need_heal = auto_heal && !tc.ok && !tc.relevant_errors.is_empty();
                        if need_heal {
                            tc_line.push_str("\n[Kounter Auto-Heal] Phát hiện lỗi biên dịch — đang tự động vá 1 nhịp trong cùng phiên ấm...");
                        }
                        if let Ok(Some(mut cur_task)) = read_task(&tc_td, &tc_tid) {
                            if let Some(Value::Array(runs)) = obj_mut(&mut cur_task).get_mut("runs") {
                                if let Some(r_obj) = runs
                                    .iter_mut()
                                    .find(|r| r.get("runId").and_then(Value::as_str) == Some(tc_rid.as_str()))
                                {
                                    let prev = js::or_str(r_obj.get("responseText"), "");
                                    obj_mut(r_obj).insert("responseText".into(), json!(format!("{prev}{tc_line}")));
                                }
                            }
                            if let Ok(ws_now) = crate::bugfix::load_workspace(&tc_td, &tc_tid) {
                                crate::bugfix::sync_task_bugfix_summary(&mut cur_task, &ws_now);
                            }
                            let _ = write_task(&tc_td, &mut cur_task);
                            drop(lock_g);
                            tc_state.broadcast("task-updated", cur_task);
                        } else {
                            drop(lock_g);
                        }
                        if need_heal {
                            spawn_bugfix_auto_heal(
                                tc_state,
                                tc_tid,
                                tc_rp,
                                tc_bids,
                                tc,
                                batch_changed,
                                tc_model,
                                tc_aa,
                            )
                            .await;
                        }
                    });
                }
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

            let res = match agy::start_agy_run(state, ctx.task, run_opts) {
                Ok(r) => r,
                Err(err) => {
                    if let Ok(mut w_rb) = crate::bugfix::load_workspace(&tasks_dir, &task_id) {
                        for b in &mut w_rb.bugs {
                            if let Some(prev_st) = prev_statuses.get(&b.id) {
                                b.status = prev_st.clone();
                                if b.attempts.last().is_some_and(|a| a.run_id == run_placeholder) {
                                    b.attempts.pop();
                                }
                            }
                        }
                        let _ = crate::bugfix::save_workspace(&tasks_dir, &task_id, &w_rb);
                        crate::bugfix::sync_task_bugfix_summary(ctx.task, &w_rb);
                        let _ = write_task(&tasks_dir, ctx.task);
                        state.broadcast("task-updated", ctx.task.clone());
                    }
                    return Err(err);
                }
            };
            Ok(Some(ApiResponse::ok(ok_with(res))))
        }

        ("POST", "/bugfix/commit-preview") => {
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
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
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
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
            let mut t_clone = ctx.task.clone();
            let rp = PathBuf::from(&repo_path);
            let (res, updated_task) = blocking(move || {
                let res = crate::bugfix::execute_commit_done_bugs(&td, &mut t_clone, &rp, &bug_ids, &files, &msg)?;
                Ok((res, t_clone))
            })
            .await?;
            *ctx.task = updated_task;
            write_task(&tasks_dir, ctx.task)?;
            if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                gmap.remove(&task_id);
            }
            state.broadcast("task-updated", ctx.task.clone());
            state.broadcast(
                "git-updated",
                json!({ "repoPath": repo_path, "fingerprint": js::or_str(res.get("commitHash"), ""), "ts": util::now_iso() }),
            );
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/verify") => {
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let kind = js::or_str(body.get("kind"), "build");
            let custom_cmd = js::or_str(body.get("command"), "");
            let rp = PathBuf::from(&repo_path);
            let res = blocking(move || crate::bugfix::run_bugfix_verify(&rp, &kind, &custom_cmd)).await?;
            Ok(Some(ApiResponse::ok(res)))
        }

        ("POST", "/bugfix/typecheck") => {
            ctx.release_lock();
            if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
            }
            let requested: Vec<String> = body
                .get("changedFiles")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().replace('\\', "/"))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let rp = PathBuf::from(&repo_path);
            let (checked_files, tc_opt) = blocking(move || {
                let files = if requested.is_empty() {
                    crate::bugfix::list_git_dirty_files(&rp)
                } else {
                    requested
                };
                let tc = crate::bugfix::run_fast_typecheck(&rp, &files);
                Ok((files, tc))
            })
            .await?;
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "checkedFiles": checked_files,
                "typeCheck": tc_opt,
            }))))
        }

        ("POST", "/bugfix/invariants") => {
            let rule = js::trim_str(body.get("rule"));
            if rule.is_empty() {
                bail!("Nội dung ràng buộc không được để trống.");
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

        ("POST", "/bugfix/session/reset") => {
            ctx.release_lock();
            let td = tasks_dir.clone();
            let tid = task_id.clone();
            let ws = blocking(move || crate::bugfix::reset_warm_session(&td, &tid)).await?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))))
        }

        _ => {
            if let Some(inv_id) = ctx.sub.strip_prefix("/bugfix/invariants/") {
                if ctx.method == "DELETE" && !inv_id.contains('/') {
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    ws.invariants.retain(|i| i.id != inv_id);
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }
            }

            if let Some(rest) = ctx.sub.strip_prefix("/bugfix/bugs/") {
                let (bug_id, tail) = match rest.split_once('/') {
                    Some((id, t)) => (id.to_string(), format!("/{t}")),
                    None => (rest.to_string(), String::new()),
                };

                if ctx.method == "POST" && tail == "/record-fix" {
                    if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                        bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
                    }
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    if !ws.bugs.iter().any(|b| b.id == bug_id) {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    }
                    let next_status = {
                        let raw = js::trim_str(body.get("status"));
                        if raw.is_empty() { "ready_to_test".to_string() } else { raw }
                    };
                    if !matches!(next_status.as_str(), "ready_to_test" | "done" | "failed" | "open") {
                        bail!("Trạng thái bug không hợp lệ: {next_status}");
                    }
                    let run_id = {
                        let raw = js::trim_str(body.get("runId"));
                        if raw.is_empty() {
                            format!("ide-bug-{}", js::base36(js::now_ms()))
                        } else {
                            raw
                        }
                    };
                    let mut pre_tree = js::trim_str(body.get("preTree"));
                    if pre_tree.is_empty() {
                        pre_tree = find_run_pre_tree(ctx.task, &run_id);
                    }
                    let supplied_files: Vec<String> = body
                        .get("changedFiles")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.trim().replace('\\', "/"))
                                .filter(|s| !s.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    let run_typecheck = body.get("runTypeCheck").and_then(Value::as_bool) != Some(false);

                    let rp = PathBuf::from(&repo_path);
                    let tid_c = task_id.clone();
                    let rid_c = run_id.clone();
                    let pre_c = pre_tree.clone();
                    let (post_ckpt, changed_files, tc_opt) = blocking(move || {
                        let post_ckpt = if !pre_c.is_empty() {
                            crate::checkpoint::capture_post_prompt_checkpoint(&rp, &tid_c, &rid_c, &pre_c)?
                        } else {
                            Value::Null
                        };
                        let mut merged: Vec<String> = post_ckpt
                            .get("changedFiles")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                            .unwrap_or_default();
                        for f in supplied_files {
                            if !merged.iter().any(|x| x == &f) {
                                merged.push(f);
                            }
                        }
                        if merged.is_empty() {
                            merged = crate::bugfix::list_git_dirty_files(&rp);
                        }
                        merged.sort();
                        merged.dedup();
                        let tc = if run_typecheck {
                            crate::bugfix::run_fast_typecheck(&rp, &merged)
                        } else {
                            None
                        };
                        Ok((post_ckpt, merged, tc))
                    })
                    .await?;

                    let root_cause = js::trim_str(body.get("rootCause"));
                    let mut what_changed: Vec<String> = body
                        .get("whatChanged")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    if what_changed.is_empty() {
                        let summary_str = js::trim_str(body.get("summary"));
                        if !summary_str.is_empty() {
                            what_changed.push(summary_str);
                        }
                    }
                    let local_test_steps: Vec<String> = body
                        .get("localTestSteps")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    let tester_reply = js::trim_str(body.get("testerReply"));
                    let now = util::now_iso();
                    let run_summary = if !what_changed.is_empty() {
                        what_changed.join("; ")
                    } else {
                        root_cause.clone()
                    };

                    if !post_ckpt.is_null() {
                        let _ = upsert_ide_run_post(ctx.task, &run_id, &pre_tree, &post_ckpt, &run_summary, &now);
                    }

                    let mut updated_bug_val = Value::Null;
                    if let Some(bug) = ws.bugs.iter_mut().find(|b| b.id == bug_id) {
                        bug.status = next_status.clone();
                        bug.changed_files = changed_files.clone();
                        if !root_cause.is_empty() {
                            bug.root_cause = Some(root_cause.clone());
                        }
                        if !local_test_steps.is_empty() {
                            bug.self_test_hint = Some(local_test_steps.join("\n"));
                        }
                        if !what_changed.is_empty() || !local_test_steps.is_empty() || !tester_reply.is_empty() {
                            bug.fix_brief = Some(crate::bugfix::BugFixBrief {
                                what_changed: what_changed.clone(),
                                local_test_steps: local_test_steps.clone(),
                                tester_reply: tester_reply.clone(),
                                updated_at: now.clone(),
                            });
                        }
                        if tc_opt.is_some() {
                            bug.type_check = tc_opt.clone();
                        }
                        bug.updated_at = now.clone();
                        bug.attempts.push(crate::bugfix::BugAttempt {
                            attempt_no: (bug.attempts.len() + 1) as u32,
                            run_id: run_id.clone(),
                            started_at: now.clone(),
                            finished_at: Some(now.clone()),
                            outcome: next_status.clone(),
                            root_cause: root_cause.clone(),
                            summary: run_summary.clone(),
                            self_test_hint: local_test_steps.join("\n"),
                            changed_files: changed_files.clone(),
                            fail_note: String::new(),
                            fail_attachments: Vec::new(),
                        });
                        updated_bug_val = serde_json::to_value(&*bug).unwrap_or(Value::Null);
                    }

                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);
                    write_task(&tasks_dir, ctx.task)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    state.repo_index.invalidate(Path::new(&repo_path));
                    let ts = util::now_iso();
                    state.broadcast("task-updated", ctx.task.clone());
                    state.broadcast("git-updated", json!({ "repoPath": repo_path, "fingerprint": ts, "ts": ts }));
                    return Ok(Some(ApiResponse::ok(json!({
                        "ok": true,
                        "runId": run_id,
                        "bug": updated_bug_val,
                        "typeCheck": tc_opt,
                        "changedFiles": changed_files,
                        "checkpoint": post_ckpt,
                        "workspace": ws,
                    }))));
                }

                if ctx.method == "POST" && tail == "/diff" {
                    ctx.release_lock();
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

                if ctx.method == "POST" && tail == "/revert" {
                    if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                        bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
                    }
                    let mode = js::trim_str(body.get("mode"));
                    let rp = PathBuf::from(&repo_path);
                    let res = crate::bugfix_triage::revert_single_bug(&tasks_dir, ctx.task, &rp, &bug_id, &mode)?;
                    if res.get("needsConfirm").and_then(Value::as_bool) != Some(true) {
                        write_task(&tasks_dir, ctx.task)?;
                        if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                            gmap.remove(&task_id);
                        }
                        state.broadcast("task-updated", ctx.task.clone());
                    }
                    return Ok(Some(ApiResponse::ok(res)));
                }

                if ctx.method == "DELETE" && tail.is_empty() {
                    let mut ws = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    ws.bugs.retain(|b| b.id != bug_id);
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    let safe_bug = bug_id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_', "_");
                    let _ = std::fs::remove_dir_all(crate::bugfix::bugfix_dir(&tasks_dir, &task_id)?.join("bugs").join(safe_bug));
                    crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);
                    write_task(&tasks_dir, ctx.task)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    state.broadcast("task-updated", ctx.task.clone());
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }

                if ctx.method == "PATCH" && tail.is_empty() {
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
                            crate::bugfix::relocalize_workspace_bugs(Path::new(&repo_path), &mut ws, &cached, ctx.task);
                        }
                    }
                    crate::bugfix::save_workspace(&tasks_dir, &task_id, &ws)?;
                    if cleared_trace {
                        crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);
                        write_task(&tasks_dir, ctx.task)?;
                        state.broadcast("task-updated", ctx.task.clone());
                    }
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }

                if ctx.method == "POST" && tail == "/status" {
                    let next_status = js::trim_str(body.get("status"));
                    if !matches!(next_status.as_str(), "open" | "ready_to_test" | "done" | "failed" | "be_issue") {
                        bail!("Trạng thái bug không hợp lệ: {next_status}");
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
                    crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);
                    write_task(&tasks_dir, ctx.task)?;
                    if let Ok(mut gmap) = state.bugfix_graphs.lock() {
                        gmap.remove(&task_id);
                    }
                    state.broadcast("task-updated", ctx.task.clone());
                    return Ok(Some(ApiResponse::ok(json!({ "ok": true, "workspace": ws }))));
                }

                if ctx.method == "POST" && tail == "/trace" {
                    if repo_path.is_empty() || !Path::new(&repo_path).is_dir() {
                        bail!("Chưa chọn thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
                    }
                    let ws_check = crate::bugfix::load_workspace(&tasks_dir, &task_id)?;
                    if !ws_check.bugs.iter().any(|b| b.id == bug_id) {
                        return Ok(Some(ApiResponse::not_found("Khong tim thay bug")));
                    }

                    let cached = state.bugfix_graphs.lock().ok().and_then(|g| g.get(&task_id).cloned());
                    let td = tasks_dir.clone();
                    let t_clone = ctx.task.clone();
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
                    crate::bugfix::sync_task_bugfix_summary(ctx.task, &ws);
                    write_task(&tasks_dir, ctx.task)?;
                    state.broadcast("task-updated", ctx.task.clone());

                    let mut run_opts = RunOptions::from_value(&merge(
                        body,
                        &json!({
                            "mode": "plan",
                            "resetConversation": false,
                            "persistConversation": false,
                            "customPrompt": prompt,
                        }),
                    ));
                    let (warm_enabled, warm_reset) = configure_bugfix_warm_session(&ws, body, &mut run_opts);
                    run_opts.images = images;

                    let hook_td = tasks_dir.clone();
                    let hook_tid = task_id.clone();
                    let hook_bid = bug_id.clone();
                    let hook_prev = prev_status.clone();
                    run_opts.on_close = Some(Box::new(move |t_ref, run, st, _rid| {
                        let run_status = js::or_str(run.get("status"), "FAILED");
                        let resp_txt = js::or_str(run.get("responseText"), "");
                        maybe_record_bugfix_warm_turn(
                            &hook_td,
                            &hook_tid,
                            run,
                            &run_status,
                            warm_enabled,
                            warm_reset,
                        );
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

                    let res = match agy::start_agy_run(state, ctx.task, run_opts) {
                        Ok(r) => r,
                        Err(err) => {
                            let _ = crate::bugfix::apply_bug_trace_result(
                                &tasks_dir,
                                ctx.task,
                                &bug_id,
                                "ERROR",
                                "",
                                &prev_status,
                            );
                            let _ = write_task(&tasks_dir, ctx.task);
                            state.broadcast("task-updated", ctx.task.clone());
                            return Err(err);
                        }
                    };
                    let ws_now = crate::bugfix::load_workspace(&tasks_dir, &task_id).unwrap_or(ws);
                    return Ok(Some(ApiResponse::ok(ok_with(merge(&res, &json!({ "workspace": ws_now }))))));
                }

                if ctx.method == "POST" && tail == "/attachments" {
                    let target = js::or_str(body.get("target"), "original");
                    let mime = js::or_str(body.get("mimeType"), "image/png");
                    let b64 = js::or_str(body.get("base64"), "");
                    let lbl = js::or_str(body.get("label"), "");
                    if b64.trim().is_empty() {
                        bail!("Thiếu dữ liệu ảnh base64.");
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

                if ctx.method == "DELETE" && tail == "/attachments" {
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
