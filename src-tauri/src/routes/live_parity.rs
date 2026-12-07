//! Live CSS Audit & CDP capture routes (`/api/tasks/:id/live-audit*`, `/capture-live-*`, `/visual-parity-*`).

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use crate::agy::{self, RunOptions};
use crate::router::{blocking, merge, ok_with, ApiResponse};
use crate::routes::TaskRouteCtx;
use crate::tasks::{obj_mut, read_task, task_dir, write_task};
use crate::util::{self, js, path_str};

pub(crate) async fn handle_fast(
    method: &str,
    sub: &str,
    query: &HashMap<String, String>,
    tasks_dir: &Path,
    task_id: &str,
) -> Result<Option<ApiResponse>> {
    match (method, sub) {
        ("GET", "/live-audit") => {
            let sid = query.get("screenId").cloned().unwrap_or_default();
            if sid.is_empty() {
                bail!("Thiếu screenId để đọc báo cáo Soi Live.");
            }
            let s_dir = crate::tasks::screen_dir(tasks_dir, task_id, &sid)?;
            let report = blocking(move || crate::live_parity::read_saved_live_audit(&s_dir)).await?;
            Ok(Some(ApiResponse::ok(report)))
        }
        ("GET", "/live-audit-cluster") => {
            let Some(task_snap) = read_task(tasks_dir, task_id)? else {
                return Ok(Some(ApiResponse::not_found("Feature khong ton tai")));
            };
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
            let td_c = tasks_dir.to_path_buf();
            let report = blocking(move || {
                crate::live_parity::aggregate_cluster_live_audit(&td_c, &task_snap, &ids)
            })
            .await?;
            Ok(Some(ApiResponse::ok(report)))
        }
        _ => Ok(None),
    }
}

pub(crate) async fn handle_locked(ctx: &mut TaskRouteCtx<'_>) -> Result<Option<ApiResponse>> {
    let state = ctx.state;
    let body = ctx.body;
    let tasks_dir = ctx.tasks_dir.clone();
    let task_id = ctx.task_id.to_string();
    let repo_path = ctx.repo_path.to_string();

    match (ctx.method, ctx.sub) {
        ("POST", "/capture-live-screen") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let url = js::trim_str(body.get("url"));
            crate::live_parity::validate_http_url(&url)?;
            let selector = js::trim_str(body.get("selector"));
            let tab_id = js::trim_str(body.get("tabId"));
            let headless_only = body.get("headlessOnly").and_then(Value::as_bool).unwrap_or(false);
            let init_storage = body.get("initStorage").filter(|v| v.is_object()).cloned();
            let screen_idx = ctx
                .task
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

            let scr_ref = &ctx.task["screens"][screen_idx];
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
            let mut job = json!({
                "mode": "url",
                "url": url,
                "width": width,
                "height": height,
                "waitMs": wait_ms,
                "selector": selector,
                "tabId": tab_id,
                "headlessOnly": headless_only,
                "outPng": path_str(&out_png),
                "outDomJson": path_str(&out_dom),
            });
            if let (Some(map), Some(st)) = (job.as_object_mut(), init_storage) {
                map.insert("initStorage".into(), st);
            }
            let check_url = url.clone();
            let check_repo = repo_path.clone();
            ctx.release_lock();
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

            let _post_guard = ctx.task_mu.lock().await;
            let mut task = read_task(&tasks_dir, &task_id)?
                .ok_or_else(|| anyhow!("Feature khong ton tai"))?;
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                if let Some(scr) = screens.iter_mut().find(|s| js::tpl(s.get("id")) == sid) {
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
            let fallback_idx = ctx
                .task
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

            let fallback_sid = js::tpl(ctx.task["screens"][fallback_idx].get("id"));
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
            let tmp_uid = uuid::Uuid::new_v4().simple().to_string();
            let tmp_png = t_dir.join(format!(".tmp-{tmp_uid}-live-preview.png"));
            let tmp_dom = t_dir.join(format!(".tmp-{tmp_uid}-live-dom.json"));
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
            let fallback_name = js::or_str(ctx.task["screens"][fallback_idx].get("name"), "Screen");
            ctx.release_lock();
            let cap_res = blocking(move || crate::live_parity::run_cdp_job(job, 35)).await?;
            let cap_url = js::trim_str(cap_res.get("capturedUrl"));
            let final_w = cap_res.get("width").and_then(Value::as_u64).unwrap_or(width);
            let final_h = cap_res.get("height").and_then(Value::as_u64).unwrap_or(height);

            let mut matched_sid = fallback_sid.clone();
            let mut matched_name = fallback_name;
            if auto_match {
                let dom_val: Value = std::fs::read_to_string(&tmp_dom)
                    .ok()
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or_else(|| json!({}));
                let td_c = tasks_dir.clone();
                let task_snap = read_task(&tasks_dir, &task_id)?
                    .ok_or_else(|| anyhow!("Feature khong ton tai"))?;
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
                    matched_sid = best_id;
                    matched_name = best_name;
                }
                let final_s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &matched_sid)?;
                std::fs::create_dir_all(&final_s_dir)?;
                if tmp_png.is_file() {
                    let _ = std::fs::rename(&tmp_png, final_s_dir.join("live-preview.png"));
                }
                if tmp_dom.is_file() {
                    let _ = std::fs::rename(&tmp_dom, final_s_dir.join("live-dom-audit.json"));
                }
                let _ = std::fs::remove_file(&tmp_png);
                let _ = std::fs::remove_file(&tmp_dom);
            }

            let audit_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &matched_sid)?;
            let audit_report = blocking(move || crate::live_parity::audit_live_dom_vs_figma(&audit_dir))
                .await
                .unwrap_or_else(|_| json!({ "ok": true, "available": false, "okCount": 0, "issueCount": 0, "checks": [] }));

            let _post_guard = ctx.task_mu.lock().await;
            let mut task = read_task(&tasks_dir, &task_id)?
                .ok_or_else(|| anyhow!("Feature khong ton tai"))?;
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                if let Some(scr) = screens.iter_mut().find(|s| js::tpl(s.get("id")) == matched_sid) {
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
            let include_all_cases = body.get("includeAllCases").and_then(Value::as_bool).unwrap_or(false);
            let headless_only = body.get("headlessOnly").and_then(Value::as_bool).unwrap_or(false);
            let init_storage = body.get("initStorage").filter(|v| v.is_object()).cloned();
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

            let mut route_by_id: HashMap<String, String> = HashMap::new();
            let mut route_by_group: HashMap<String, String> = HashMap::new();
            if let Some(screens) = ctx.task.get("screens").and_then(Value::as_array) {
                for scr in screens {
                    let sid = js::tpl(scr.get("id"));
                    let r = js::trim_str(scr.get("routeHint"));
                    let prev_raw = js::trim_str(scr.get("livePreviewUrl"));
                    let cand = if !r.is_empty() {
                        r
                    } else if prev_raw.starts_with("http://") || prev_raw.starts_with("https://") {
                        prev_raw
                    } else {
                        String::new()
                    };
                    if cand.is_empty() {
                        continue;
                    }
                    if !sid.is_empty() {
                        route_by_id.insert(sid, cand.clone());
                    }
                    let sn_key = js::trim_str(scr.get("screenName")).to_lowercase();
                    if !sn_key.is_empty() {
                        route_by_group.entry(sn_key).or_insert(cand);
                    }
                }
            }

            let mut items: Vec<Value> = Vec::new();
            let mut skipped_results: Vec<Value> = Vec::new();
            let mut plan_meta_by_id: HashMap<String, (crate::live_parity::LiveCasePlan, String, String, String)> =
                HashMap::new();

            if let Some(screens) = ctx.task.get("screens").and_then(Value::as_array) {
                for scr in screens {
                    let sid = js::tpl(scr.get("id"));
                    let role = js::trim_str(scr.get("frameRole"));
                    if role == "reference" {
                        continue;
                    }
                    if !req_ids.is_empty() && !req_ids.contains(&sid) {
                        continue;
                    }
                    let parent_id = {
                        let p = js::trim_str(scr.get("parentScreenId"));
                        if !p.is_empty() { p } else { js::trim_str(scr.get("stateOfScreenId")) }
                    };
                    if primary_only && !include_all_cases && req_ids.is_empty() {
                        let is_root_screen = (role.is_empty() || role == "screen") && parent_id.is_empty();
                        if !is_root_screen {
                            continue;
                        }
                    }

                    let eff_role = if role.is_empty() {
                        if parent_id.is_empty() { "screen".to_string() } else { "state".to_string() }
                    } else {
                        role.clone()
                    };
                    let sn = js::trim_str(scr.get("screenName"));
                    let display_title = if !sn.is_empty() { sn.clone() } else { js::tpl(scr.get("name")) };
                    let state_lbl = js::trim_str(scr.get("stateLabel"));

                    let mut route_hint = js::trim_str(scr.get("routeHint"));
                    let prev_url_raw = js::trim_str(scr.get("livePreviewUrl"));
                    let prev_url = if prev_url_raw.starts_with("http://") || prev_url_raw.starts_with("https://") {
                        prev_url_raw
                    } else {
                        String::new()
                    };
                    if route_hint.is_empty() && prev_url.is_empty() && include_all_cases {
                        if !parent_id.is_empty() {
                            if let Some(pr) = route_by_id.get(&parent_id) {
                                route_hint = pr.clone();
                            }
                        }
                        if route_hint.is_empty() && !sn.is_empty() {
                            if let Some(gr) = route_by_group.get(&sn.to_lowercase()) {
                                route_hint = gr.clone();
                            }
                        }
                    }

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
                        if include_all_cases {
                            skipped_results.push(json!({
                                "screenId": sid,
                                "screenName": display_title,
                                "stateLabel": state_lbl,
                                "frameRole": eff_role,
                                "ok": false,
                                "status": "skipped_no_route",
                                "planLabel": "Thiếu Route",
                                "error": "Chưa gắn Route URL",
                            }));
                        }
                        continue;
                    };

                    let plan = crate::live_parity::infer_live_case_plan(scr);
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
                        "apiMode": plan.api_mode,
                        "triggerText": plan.trigger_text,
                        "outPng": path_str(&out_png),
                        "outDomJson": path_str(&out_dom),
                    }));
                    plan_meta_by_id.insert(sid, (plan, display_title, state_lbl, eff_role));
                }
            }

            if items.is_empty() {
                bail!("Chưa có màn hình nào có Route để soi cả cụm. Hãy bấm 'Soi màn đang mở' hoặc thêm Route cho màn hình.");
            }

            let timeout_secs = (items.len() as u64 * 15).clamp(35, 300);
            let mut job = json!({
                "mode": "batch",
                "tabId": tab_id,
                "headlessOnly": headless_only,
                "items": items,
            });
            if let (Some(map), Some(st)) = (job.as_object_mut(), init_storage) {
                map.insert("initStorage".into(), st);
            }
            let check_origin = base_origin.clone();
            let check_repo = repo_path.clone();
            ctx.release_lock();
            let _ = blocking(move || crate::live_parity::ensure_local_dev_server(&check_origin, &check_repo)).await?;
            let cap_res = blocking(move || crate::live_parity::run_cdp_job(job, timeout_secs)).await?;
            let raw_results = cap_res
                .get("results")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            let mut ok_count = 0usize;
            let mut captured_ids: Vec<String> = Vec::new();
            let mut audit_summary_by_id: HashMap<String, (Option<f64>, Option<u64>)> = HashMap::new();
            let _post_guard = ctx.task_mu.lock().await;
            let mut task = read_task(&tasks_dir, &task_id)?
                .ok_or_else(|| anyhow!("Feature khong ton tai"))?;
            if let Some(Value::Array(screens)) = obj_mut(&mut task).get_mut("screens") {
                for r in &raw_results {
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
                                    let sc = audit.get("specScorePct").and_then(Value::as_f64);
                                    let ic = audit
                                        .get("cssIssueCount")
                                        .or_else(|| audit.get("issueCount"))
                                        .and_then(Value::as_u64);
                                    if let Some(sc_v) = sc {
                                        m.insert("liveSpecScorePct".into(), json!(sc_v));
                                    }
                                    audit_summary_by_id.insert(sid.clone(), (sc, ic));
                                }
                            }
                        }
                    }
                }
            }
            write_task(&tasks_dir, &mut task)?;
            state.broadcast("task-updated", task.clone());

            let mut results: Vec<Value> = raw_results
                .into_iter()
                .map(|mut item| {
                    let sid = js::trim_str(item.get("screenId"));
                    if let Some((plan, sname, slbl, role_s)) = plan_meta_by_id.get(&sid) {
                        if let Some(obj) = item.as_object_mut() {
                            obj.insert("screenName".into(), json!(sname));
                            obj.insert("stateLabel".into(), json!(slbl));
                            obj.insert("frameRole".into(), json!(role_s));
                            obj.insert("planLabel".into(), json!(plan.label));
                        }
                    }
                    if let Some((sc, ic)) = audit_summary_by_id.get(&sid) {
                        if let Some(obj) = item.as_object_mut() {
                            if let Some(sv) = sc {
                                obj.insert("specScorePct".into(), json!(sv));
                            }
                            if let Some(iv) = ic {
                                obj.insert("issueCount".into(), json!(iv));
                            }
                        }
                    }
                    item
                })
                .collect();
            let total_requested = results.len() + skipped_results.len();
            results.extend(skipped_results);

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
                "totalRequested": total_requested,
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
            let screen_idx = ctx
                .task
                .get("screens")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .position(|s| s.get("id").and_then(Value::as_str) == Some(req_screen_id.as_str()))
                })
                .ok_or_else(|| anyhow!("Man hinh Figma khong ton tai"))?;
            let sid = js::tpl(ctx.task["screens"][screen_idx].get("id"));
            let s_dir = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?;
            let out_png = s_dir.join("live-preview.png");
            let out_c = out_png.clone();
            let bytes_len = blocking(move || crate::live_parity::save_base64_image(&data_b64, &out_c)).await?;
            let _ = std::fs::remove_file(s_dir.join("live-dom-audit.json"));
            let _ = std::fs::remove_file(s_dir.join("live-audit-report.json"));

            if let Some(Value::Array(screens)) = obj_mut(ctx.task).get_mut("screens") {
                if let Some(scr) = screens.get_mut(screen_idx) {
                    let s_obj = obj_mut(scr);
                    s_obj.insert("hasLivePreview".into(), json!(true));
                    s_obj.insert("livePreviewAt".into(), json!(util::now_iso()));
                    s_obj.remove("liveSpecScorePct");
                    s_obj.remove("liveAuditOkCount");
                    s_obj.remove("liveAuditIssueCount");
                    if width > 0 {
                        s_obj.insert("livePreviewWidth".into(), json!(width));
                    }
                    if height > 0 {
                        s_obj.insert("livePreviewHeight".into(), json!(height));
                    }
                }
            }
            write_task(&tasks_dir, ctx.task)?;
            state.broadcast("task-updated", ctx.task.clone());
            Ok(Some(ApiResponse::ok(json!({
                "ok": true,
                "task": ctx.task.clone(),
                "sizeBytes": bytes_len,
            }))))
        }

        ("POST", "/save-live-diff") => {
            let req_screen_id = js::trim_str(body.get("screenId"));
            let match_pct = body.get("matchPct").and_then(Value::as_f64);
            let diff_b64 = js::or_str(body.get("diffBase64"), "");
            let screen_idx = ctx
                .task
                .get("screens")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .position(|s| s.get("id").and_then(Value::as_str) == Some(req_screen_id.as_str()))
                })
                .ok_or_else(|| anyhow!("Man hinh Figma khong ton tai"))?;
            let sid = js::tpl(ctx.task["screens"][screen_idx].get("id"));
            let mut has_diff_file = false;
            if !diff_b64.trim().is_empty() {
                let diff_png = crate::tasks::screen_dir(&tasks_dir, &task_id, &sid)?.join("live-diff.png");
                let out_c = diff_png.clone();
                let _ = blocking(move || crate::live_parity::save_base64_image(&diff_b64, &out_c)).await?;
                has_diff_file = true;
            }
            if let Some(Value::Array(screens)) = obj_mut(ctx.task).get_mut("screens") {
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
            write_task(&tasks_dir, ctx.task)?;
            state.broadcast("task-updated", ctx.task.clone());
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "task": ctx.task.clone() }))))
        }

        ("POST", "/visual-parity-prompt") => {
            let sid = js::trim_str(body.get("screenId"));
            let note = js::or_str(body.get("feedbackNote"), "");
            let prompt = crate::prompts::build_visual_parity_prompt(&tasks_dir, ctx.task, &sid, &note)?;
            Ok(Some(ApiResponse::ok(json!({ "ok": true, "prompt": prompt }))))
        }

        ("POST", "/visual-parity-batch-prompt") => {
            let screen_ids: Vec<String> = body
                .get("screenIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let mut notes_map: HashMap<String, String> = HashMap::new();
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
                ctx.task,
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
                let mut notes_map: HashMap<String, String> = HashMap::new();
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
                    ctx.task,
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
                crate::prompts::build_visual_parity_prompt(&tasks_dir, ctx.task, &sid, &note)?
            };
            let opts = merge(
                body,
                &json!({
                    "mode": "accept-edits",
                    "resetConversation": true,
                    "persistConversation": false,
                    "customPrompt": prompt,
                }),
            );
            let result = agy::start_agy_run(state, ctx.task, RunOptions::from_value(&opts))?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        _ => Ok(None),
    }
}
