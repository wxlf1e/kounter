//! TLGP generator, annotator, docx compile & Google Docs push routes (`/api/tasks/:id/tlgp-*`).

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::agy::{self, RunOptions};
use crate::router::{append_history_json, blocking, merge, ok_with, read_history_json, ApiResponse};
use crate::routes::TaskRouteCtx;
use crate::tasks::{obj_mut, task_dir, write_task};
use crate::util::{self, js, path_str};

static RE_DOCX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\.docx$").unwrap());

pub(crate) async fn handle_locked(ctx: &mut TaskRouteCtx<'_>) -> Result<Option<ApiResponse>> {
    let state = ctx.state;
    let body = ctx.body;
    let query = ctx.query;
    let tasks_dir = ctx.tasks_dir.clone();
    let task_id = ctx.task_id.to_string();
    let repo_path = ctx.repo_path.to_string();

    match (ctx.method, ctx.sub) {
        ("GET", "/tlgp-info") | ("GET", "/tlgp-files") => {
            ctx.release_lock();
            let t = ctx.task.clone();
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("tlgp-history.json");
            let data = blocking(move || {
                let files = crate::tlgp::list_tlgp_files(&tasks_dir, &task_id, &repo_path, Some(&t))?;
                let auto_annotated = crate::tlgp::list_auto_annotated_groups(&tasks_dir, &task_id)?;
                let verify_grid = crate::tlgp::find_latest_verify_grid(&tasks_dir, &task_id);
                Ok(json!({
                    "ok": true,
                    "status": crate::tlgp::get_tlgp_skill_status(),
                    "git": crate::git::get_git_branches_info(&repo_path),
                    "files": files,
                    "autoAnnotated": auto_annotated,
                    "verifyGridRelPath": verify_grid,
                    "history": read_history_json(&hist_path),
                }))
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("GET", "/tlgp-workspace") => {
            ctx.release_lock();
            let t = ctx.task.clone();
            let screen_id = query.get("screenId").cloned().unwrap_or_default();
            let image_path = query.get("imagePath").cloned().unwrap_or_default();
            let data = blocking(move || {
                crate::tlgp_embedded::load_workspace_and_spec(&tasks_dir, &t, &screen_id, &image_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-images") => {
            let t = ctx.task.clone();
            let payload = body.clone();
            let data = blocking(move || {
                crate::tlgp_embedded::add_custom_images(&tasks_dir, &t, &payload)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PATCH", "/tlgp-images") => {
            let t = ctx.task.clone();
            let item_id = js::or_str(body.get("itemId"), "");
            let name = js::or_str(body.get("name"), "");
            let data = blocking(move || {
                crate::tlgp_embedded::rename_custom_image(&tasks_dir, &t, &item_id, &name)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("DELETE", "/tlgp-images") => {
            let t = ctx.task.clone();
            let item_id = js::or_str(body.get("itemId"), "");
            let data = blocking(move || {
                crate::tlgp_embedded::remove_custom_image(&tasks_dir, &t, &item_id)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-apply-style-all") => {
            let t = ctx.task.clone();
            let rs = body
                .get("renderStyle")
                .cloned()
                .ok_or_else(|| anyhow!("Thiếu renderStyle"))?;
            let data = blocking(move || {
                crate::tlgp_embedded::apply_style_to_all_items(&tasks_dir, &t, &rs)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-scaffold-all") => {
            let t = ctx.task.clone();
            let opts = body.clone();
            let data = blocking(move || {
                let _ = crate::tlgp_embedded::export_all_annotated_items(&tasks_dir, &t, &opts)?;
                let screen_id = js::or_str(opts.get("screenId"), "");
                let image_path = js::or_str(opts.get("imagePath"), "");
                crate::tlgp_embedded::load_workspace_and_spec(&tasks_dir, &t, &screen_id, &image_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PUT", "/tlgp-workspace") => {
            let t = ctx.task.clone();
            let screen_id = js::or_str(body.get("screenId"), "");
            let image_path = js::or_str(body.get("imagePath"), "");
            let ws = body
                .get("workspace")
                .cloned()
                .ok_or_else(|| anyhow!("Thiếu dữ liệu workspace"))?;
            let data = blocking(move || {
                crate::tlgp_embedded::save_workspace_only(&tasks_dir, &t, &screen_id, &image_path, &ws)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-suggest") => {
            let t = ctx.task.clone();
            let screen_id = js::or_str(body.get("screenId"), "");
            let image_path = js::or_str(body.get("imagePath"), "");
            let data = blocking(move || {
                crate::tlgp_embedded::suggest_boxes_from_figma_ir(&tasks_dir, &t, &screen_id, &image_path)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-scaffold") => {
            let t = ctx.task.clone();
            let opts = body.clone();
            let data = blocking(move || {
                crate::tlgp_embedded::export_and_scaffold_headless(&tasks_dir, &t, &opts)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("PUT", "/tlgp-spec") => {
            let t = ctx.task.clone();
            let screen_id = js::or_str(body.get("screenId"), "");
            let image_path = js::or_str(body.get("imagePath"), "");
            let spec = body
                .get("spec")
                .cloned()
                .ok_or_else(|| anyhow!("Thiếu dữ liệu spec"))?;
            let data = blocking(move || {
                crate::tlgp_embedded::save_spec_json(&tasks_dir, &t, &screen_id, &image_path, &spec)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-push-gdocs") => {
            ctx.release_lock();
            let t = ctx.task.clone();
            let tlgp_mu = state.tlgp_lock_for(&task_id);
            let _tlgp_guard = tlgp_mu.lock().await;
            let opts = body.clone();
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("tlgp-history.json");
            let data = blocking(move || {
                let mut res = crate::tlgp_gdocs::push_to_google_doc(&tasks_dir, &t, &opts)?;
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
            ctx.release_lock();
            let base = query.get("base").cloned().unwrap_or_else(|| "master".into());
            let target = query.get("target").cloned().unwrap_or_default();
            let data = blocking(move || Ok(crate::tlgp::list_branch_feature_scopes(&repo_path, &base, &target))).await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-git-delta") => {
            ctx.release_lock();
            let base = js::or_str(body.get("diffBase").or_else(|| body.get("base")), "master");
            let target = js::or_str(body.get("targetBranch").or_else(|| body.get("target")), "");
            let scope = js::or_str(body.get("diffScope").or_else(|| body.get("scope")), "");
            let data = blocking(move || {
                crate::tlgp::run_git_delta_analysis(&tasks_dir, &task_id, &repo_path, &base, &target, &scope)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-auto-generate") => {
            ctx.release_lock();
            let t = ctx.task.clone();
            let tlgp_mu = state.tlgp_lock_for(&task_id);
            let _tlgp_guard = tlgp_mu.lock().await;
            let tlgp_root = task_dir(&tasks_dir, &task_id)?.join("tlgp");
            let blueprint = js::trim_str(body.get("blueprintPath").or_else(|| body.get("blueprint")));
            if blueprint.is_empty() {
                bail!("Thiếu đường dẫn blueprintPath.");
            }
            let out_dir = {
                let raw = js::trim_str(body.get("outDir"));
                if raw.is_empty() { path_str(&tlgp_root) } else { raw }
            };
            let capture_plan = js::trim_str(body.get("capturePlan"));
            let rects_file = js::trim_str(body.get("rectsFile"));
            let git_delta_repo = js::trim_str(body.get("gitDeltaRepo"));
            let git_delta_base = js::or_str(body.get("gitDeltaBase"), "master");
            let git_delta_target = js::or_str(body.get("gitDeltaTarget"), "HEAD");
            let git_delta_scope = js::trim_str(body.get("gitDeltaScope"));
            let gdocs_id = js::trim_str(body.get("gdocsId"));
            let gdocs_mode = js::or_str(body.get("gdocsMode"), "upsert_module");
            let gdocs_tab = js::trim_str(body.get("gdocsTab"));
            let create_backup = body.get("createBackup") == Some(&Value::Bool(true));
            let number_headings = body.get("numberHeadings") == Some(&Value::Bool(true));
            // Mode the user picked ("Nâng cấp" / "Tạo mới") always beats the AI-written blueprint.
            let doc_mode = {
                let from_body = js::trim_str(body.get("docMode").or_else(|| body.get("tlgpMode")));
                if from_body.is_empty() {
                    js::trim_str(t.get("tlgpConfig").and_then(|c| c.get("tlgpMode")))
                } else {
                    from_body
                }
            };
            let data = blocking(move || {
                let _ = crate::tlgp::materialize_tlgp_toolkit(&tlgp_root);
                let opts = tlgp_engine::auto_gen::AutoGenOptions {
                    blueprint: PathBuf::from(&blueprint),
                    out_dir: PathBuf::from(&out_dir),
                    capture_plan: if capture_plan.is_empty() { None } else { Some(PathBuf::from(capture_plan)) },
                    capture_script: Some(tlgp_root.join("tlgp_live_capture.mjs")),
                    rects_file: if rects_file.is_empty() { None } else { Some(PathBuf::from(rects_file)) },
                    git_delta_repo: if git_delta_repo.is_empty() { None } else { Some(PathBuf::from(git_delta_repo)) },
                    git_delta_base,
                    git_delta_target,
                    git_delta_scope,
                    gdocs_id,
                    gdocs_mode,
                    gdocs_tab,
                    create_backup,
                    number_headings,
                    doc_mode,
                };
                let mut res = tlgp_engine::auto_gen::run_auto_generate(&opts)?;
                if let Some(gdocs_push) = res.get_mut("gdocsPush") {
                    crate::tlgp_gdocs::apply_auto_toc_refresh(gdocs_push);
                }
                let files = crate::tlgp::list_tlgp_files(&tasks_dir, &task_id, &repo_path, Some(&t))?;
                let auto_annotated = crate::tlgp::list_auto_annotated_groups(&tasks_dir, &task_id)?;
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("files".into(), Value::Array(files));
                    obj.insert("autoAnnotated".into(), Value::Array(auto_annotated));
                }
                Ok(res)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/tlgp-compile-docx") => {
            ctx.release_lock();
            let t = ctx.task.clone();
            let tlgp_mu = state.tlgp_lock_for(&task_id);
            let _tlgp_guard = tlgp_mu.lock().await;
            let opts = body.clone();
            let hist_path = task_dir(&tasks_dir, &task_id)?.join("tlgp-history.json");
            let data = blocking(move || {
                let mut res = crate::tlgp_embedded::compile_docx_direct(&tasks_dir, &t, &opts)?;
                let files = crate::tlgp::list_tlgp_files(&tasks_dir, &task_id, &repo_path, Some(&t))?;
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
            ctx.release_lock();
            let t = ctx.task.clone();
            let launched = crate::annotator::launch_annotator_fast(state.clone(), t, body).await?;
            Ok(Some(ApiResponse::ok(ok_with(launched))))
        }

        ("POST", "/tlgp-run") | ("POST", "/tlgp-preview-prompt") => {
            let is_preview = ctx.sub == "/tlgp-preview-prompt";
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
            obj_mut(ctx.task).insert("tlgpConfig".into(), next_cfg.clone());
            write_task(&tasks_dir, ctx.task)?;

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
            let want_autonomous_pipeline = action == "compile"
                && (capture_mode == "live" || (capture_mode == "auto" && !prefer_manual));

            if action != "annotator" {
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
                    {
                        let td_auto = tasks_dir.clone();
                        let t_auto = ctx.task.clone();
                        let _ = blocking(move || Ok(crate::tlgp_embedded::auto_suggest_missing_figma_boxes(&td_auto, &t_auto))).await;
                    }

                    let scaffold_input = merge(body, &next_cfg);
                    let td = tasks_dir.clone();
                    let tcopy = ctx.task.clone();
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
                &merge(body, &next_cfg),
                &json!({
                    "action": action,
                    "embeddedReady": embedded_ready,
                    "autoMode": auto_mode,
                    "embeddedExportDir": embedded_export_dir,
                    "embeddedSpecs": embedded_specs,
                    "bridgePort": state.bridge_port,
                }),
            );
            let prompt = crate::tlgp::build_tlgp_prompt(&tasks_dir, ctx.task, &prompt_opts)?;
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
            let task_effort = js::or_str(ctx.task.get("effort"), "high");
            let req_effort = js::or_str(body.get("effort"), &task_effort);
            let effective_effort = if fast_mode && action != "annotator" && (req_effort.is_empty() || req_effort == "high") {
                "medium".to_string()
            } else {
                req_effort
            };
            let run_opts = merge(
                &merge(body, &next_cfg),
                &json!({
                    "mode": if action == "plan" { "plan" } else { "accept-edits" },
                    "effort": effective_effort,
                    "resetConversation": reset,
                    "persistConversation": false,
                    "extraAddDirs": uniq,
                    "customPrompt": prompt,
                }),
            );
            let result = agy::start_agy_run(state, ctx.task, RunOptions::from_value(&run_opts))?;
            Ok(Some(ApiResponse::ok(ok_with(result))))
        }

        _ => Ok(None),
    }
}
