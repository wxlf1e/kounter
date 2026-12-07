//! BizFlow Handbook & visual-map routes (`/api/tasks/:id/bizflow*`).

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::agy::{self, RunOptions};
use crate::router::{blocking, merge, ok_with, ApiResponse};
use crate::routes::TaskRouteCtx;
use crate::tasks::{obj_mut, write_task};
use crate::util::{self, js};

pub(crate) async fn handle_locked(ctx: &mut TaskRouteCtx<'_>) -> Result<Option<ApiResponse>> {
    let state = ctx.state;
    let body = ctx.body;
    let tasks_dir = ctx.tasks_dir.clone();
    let task_id = ctx.task_id.to_string();
    let repo_path = ctx.repo_path.to_string();

    match (ctx.method, ctx.sub) {
        ("GET", "/bizflow") => {
            ctx.release_lock();
            let td = tasks_dir.clone();
            let t = ctx.task.clone();
            let data = blocking(move || crate::bizflow::load_response(&td, &t)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/bizflow/summarize") => {
            let rp = util::resolve_abs(&repo_path);
            if repo_path.is_empty() || !rp.is_dir() {
                bail!("Thư mục Repo đích chưa được chọn hoặc không tồn tại. Hãy chọn Repo trước khi tổng hợp nghiệp vụ.");
            }
            let has_tlnv = ctx
                .task
                .get("tlnvFiles")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let has_api = ctx
                .task
                .get("apiFiles")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            if !has_tlnv && !has_api {
                bail!("Feature chưa có file TLNV hoặc tài liệu API (.md / .pdf / .docx / .txt). Hãy gắn tài liệu trước khi tổng hợp.");
            }
            let include_figma = body
                .get("includeFigma")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let td_prompt = tasks_dir.clone();
            let t_snap = ctx.task.clone();
            let prompt = blocking(move || crate::bizflow::build_summarize_prompt(&td_prompt, &t_snap, include_figma)).await?;
            let run_body = merge(
                body,
                &json!({
                    "mode": "plan",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let mut opts = RunOptions::from_value(&run_body);
            let td = tasks_dir.clone();
            opts.on_close = Some(Box::new(move |t: &mut Value, run: &mut Value, st, _rid: &str| {
                let run_status = js::or_str(run.get("status"), "FAILED");
                let resp_txt = js::or_str(run.get("responseText"), "");
                crate::bizflow::apply_summarize_result(&td, t, include_figma, &run_status, &resp_txt)?;
                let _ = write_task(&td, t);
                st.broadcast("task-updated", t.clone());
                Ok(())
            }));
            let result = agy::start_agy_run(state, ctx.task, opts)?;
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
            let t_snap = ctx.task.clone();
            let rp_for_prompt = rp.clone();
            let (prompt, resolved_scope) = blocking(move || {
                crate::bizflow::build_map_code_prompt(&td, &t_snap, &rp_for_prompt, req_scope.as_deref())
            })
            .await?;
            let run_body = merge(
                body,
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
            opts.on_close = Some(Box::new(move |t: &mut Value, run: &mut Value, st, _rid: &str| {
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
            let result = agy::start_agy_run(state, ctx.task, opts)?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        ("GET", "/bizflow/visual-map") => {
            ctx.release_lock();
            let td = tasks_dir.clone();
            let t = ctx.task.clone();
            let data = blocking(move || crate::bizflow::load_visual_map_response(&td, &t)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/bizflow/export-tlgp") => {
            ctx.release_lock();
            let td = tasks_dir.clone();
            let t = ctx.task.clone();
            let data = blocking(move || crate::bizflow::export_handbook_to_tlgp_draft(&td, &t)).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PUT", "/bizflow/pins") => {
            let pin = crate::bizflow::HandbookPinOverride {
                pin_key: js::or_str(body.get("pinKey"), ""),
                figma_screen_id: js::or_str(body.get("figmaScreenId"), ""),
                x: body.get("x").and_then(Value::as_f64).unwrap_or(0.0),
                y: body.get("y").and_then(Value::as_f64).unwrap_or(0.0),
                w: body.get("w").and_then(Value::as_f64).unwrap_or(0.08),
                h: body.get("h").and_then(Value::as_f64).unwrap_or(0.04),
            };
            let remove = js::truthy(body.get("remove"));
            let td = tasks_dir.clone();
            let tid = task_id.clone();
            let pins = blocking(move || crate::bizflow::upsert_pin(&td, &tid, pin, remove)).await?;
            ctx.release_lock();
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "pins": pins }))))
        }

        _ => {
            if let Some(gap_id) = ctx.sub.strip_prefix("/bizflow/gaps/") {
                if ctx.method == "PUT" && !gap_id.is_empty() && !gap_id.contains('/') {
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
                    obj_mut(ctx.task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
                    write_task(&tasks_dir, ctx.task)?;
                    state.broadcast("task-updated", ctx.task.clone());
                    return Ok(Some(ApiResponse::ok(json!({
                        "ok": true,
                        "handbook": handbook,
                    }))));
                }
            }
            Ok(None)
        }
    }
}
