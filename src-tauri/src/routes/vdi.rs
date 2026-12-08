//! VDI packager & clipboard routes (`/api/tasks/:id/vdi-*`).

use std::path::Path;

use anyhow::{bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};

use crate::router::{append_history_json, blocking, read_history_json, ApiResponse};
use crate::routes::TaskRouteCtx;
use crate::tasks::task_dir;
use crate::util::{self, js, path_str};

static RE_VDI_FILE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^vdi-apply.*\.ps1$").unwrap());

fn vdi_file_name(v: Option<&Value>, fallback: &str) -> Result<String> {
    let raw = js::or_str(v, fallback);
    let name = Path::new(&raw)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if !RE_VDI_FILE.is_match(&name) {
        bail!("Tên file .ps1 không hợp lệ");
    }
    Ok(name)
}

pub(crate) fn list_vdi_files(repo: &str) -> Vec<Value> {
    if repo.is_empty() || !Path::new(repo).exists() {
        return Vec::new();
    }
    crate::vdi::list_vdi_files(Path::new(repo))
}

fn vdi_checkpoint_repo_key(repo_path: &str, branch: &str) -> String {
    let norm = path_str(&util::resolve_abs(repo_path));
    format!("{norm}::{}", branch.trim())
}

fn read_branch_vdi_checkpoint(tasks_dir: &Path, task_dir: &Path, repo_path: &str) -> (String, String, Vec<String>) {
    let branch = crate::git::current_branch_name(repo_path);
    if !branch.is_empty() && branch != "HEAD" {
        let shared_path = tasks_dir.join("_vdi_branch_checkpoints.json");
        let shared_key = vdi_checkpoint_repo_key(repo_path, &branch);
        if let Some(parsed) = std::fs::read_to_string(&shared_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            if let Some(entry) = parsed.get(&shared_key) {
                let raw_sha = entry.get("headSha").and_then(Value::as_str).unwrap_or_default().to_string();
                let sha = if !raw_sha.is_empty() && crate::git::is_ancestor_of_head(repo_path, &raw_sha) {
                    raw_sha
                } else {
                    String::new()
                };
                let packed_at = entry.get("packedAt").and_then(Value::as_str).unwrap_or_default().to_string();
                let packed_shas: Vec<String> = entry
                    .get("packedShas")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                if !sha.is_empty() || !packed_shas.is_empty() {
                    return (sha, packed_at, packed_shas);
                }
            }
        }
    }

    let branch_state_path = task_dir.join("vdi-branch-state.json");
    if branch_state_path.exists() {
        if branch.is_empty() || branch == "HEAD" {
            return (String::new(), String::new(), Vec::new());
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
            let packed_shas: Vec<String> = entry
                .get("packedShas")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            if !sha.is_empty() && crate::git::is_ancestor_of_head(repo_path, &sha) {
                return (sha, packed_at, packed_shas);
            }
            if !packed_shas.is_empty() {
                return (String::new(), packed_at, packed_shas);
            }
        }
        return (String::new(), String::new(), Vec::new());
    }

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
        return (sha, packed_at, Vec::new());
    }
    (String::new(), String::new(), Vec::new())
}

#[allow(clippy::too_many_arguments)]
fn write_branch_vdi_checkpoint(
    tasks_dir: &Path,
    task_dir: &Path,
    repo_path: &str,
    branch: &str,
    head_sha: &str,
    packed_at: &str,
    label: &str,
    packed_shas: &[String],
) {
    if branch.is_empty() || branch == "HEAD" || (head_sha.is_empty() && packed_shas.is_empty()) {
        return;
    }
    let entry = json!({
        "headSha": head_sha,
        "packedAt": packed_at,
        "label": label,
        "packedShas": packed_shas,
    });
    let shared_path = tasks_dir.join("_vdi_branch_checkpoints.json");
    let mut shared_map = std::fs::read_to_string(&shared_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
        .unwrap_or_default();
    shared_map.insert(vdi_checkpoint_repo_key(repo_path, branch), entry.clone());
    if let Ok(json_bytes) = serde_json::to_vec_pretty(&Value::Object(shared_map)) {
        let _ = util::atomic_write_bytes(&shared_path, &json_bytes);
    }

    let path = task_dir.join("vdi-branch-state.json");
    let mut map = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
        .unwrap_or_default();
    map.insert(branch.to_string(), entry);
    if let Ok(json_bytes) = serde_json::to_vec_pretty(&Value::Object(map)) {
        let _ = util::atomic_write_bytes(&path, &json_bytes);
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
            bail!("Không copy được vào clipboard (pbcopy lỗi). Hãy thử lại.\n{}", String::from_utf8_lossy(&out.stderr));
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
            bail!("Không copy được vào clipboard (Set-Clipboard lỗi). Hãy thử lại.\n{}", String::from_utf8_lossy(&out.stderr));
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
            bail!("Không copy được vào clipboard ({bin} lỗi). Trên Linux cần cài xclip hoặc wl-clipboard.\n{}", String::from_utf8_lossy(&out.stderr));
        }
        return Ok(());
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
        ("GET", "/vdi-files") => {
            ctx.release_lock();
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
            ctx.release_lock();
            state.watch_repo(&task_id, &repo_path);
            let base_ref = query.get("baseRef").cloned().unwrap_or_default();
            let limit: usize = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(40)
                .clamp(10, 150);
            let td_graph = tasks_dir.clone();
            let tdir = task_dir(&tasks_dir, &task_id)?;
            let data = blocking(move || {
                let (last_packed_sha, last_packed_at, packed_shas) =
                    read_branch_vdi_checkpoint(&td_graph, &tdir, &repo_path);
                Ok(crate::git::get_git_graph_info_with_checkpoint(
                    &repo_path,
                    &base_ref,
                    limit,
                    &last_packed_sha,
                    &last_packed_at,
                    &packed_shas,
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
                return Ok(Some(ApiResponse::not_found(&format!("Không tìm thấy {file_name}"))));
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
                bail!("Không tìm thấy {file_name}");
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

        ("POST", "/vdi-dry-run") => {
            ctx.release_lock();
            let target_ref = js::trim_str(body.get("targetRef"));
            let file_names: Vec<String> = body
                .get("fileNames")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let data = blocking(move || {
                crate::vdi::dry_run_apply_on_ref(Path::new(&repo_path), &target_ref, &file_names)
            })
            .await?;
            Ok(Some(ApiResponse::ok(data)))
        }

        ("POST", "/vdi-pack") | ("POST", "/vdi-run") => {
            ctx.release_lock();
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
            let td_pack = tasks_dir.clone();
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
                let (prev_sha, _, prev_packed_shas) =
                    read_branch_vdi_checkpoint(&td_pack, &tdir, &repo_path);
                let (checkpoint_sha, next_packed_shas) = crate::git::resolve_contiguous_checkpoint(
                    &repo_path,
                    &prev_sha,
                    &opts.base_ref,
                    &prev_packed_shas,
                    &opts.selected_commits,
                );
                write_branch_vdi_checkpoint(
                    &td_pack,
                    &tdir,
                    &repo_path,
                    &branch,
                    &checkpoint_sha,
                    &now,
                    &scope_label,
                    &next_packed_shas,
                );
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

        _ => Ok(None),
    }
}
