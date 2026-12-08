//! Direct Google Docs integration via the `gdocs` CLI + native Rust `tlgp-engine` publisher.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::state::AppState;
use crate::tasks::{task_dir, task_id_of};
use crate::tlgp::{extract_google_doc_id, gdocs_plugin_dir, home};
use crate::util::{js, path_str};

const TLGP_GDOCS_PUSH_PY: &str = include_str!("scripts/tlgp_gdocs_push.py");

static RE_TAB_PARAM: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[?&#]tab=(t\.[A-Za-z0-9._-]+)").unwrap());
static RE_AUTH_URL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"https://accounts\.google\.com/\S+").unwrap());
static RE_DOC_WEB_URL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"https://docs\.google\.com/\S+").unwrap());

/// Extract `(doc_id, tab_id)` from a Google Docs URL or raw document ID.
pub fn extract_google_doc_target(raw: &str) -> (String, String) {
    let doc_id = extract_google_doc_id(raw);
    let tab_id = RE_TAB_PARAM
        .captures(raw.trim())
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default();
    (doc_id, tab_id)
}

/// Sanitize a `tabId` field: if a user pasted a full Google Docs URL instead of `t.0`,
/// extract `?tab=<id>` from it (or return empty if it's a bare URL with no tab parameter).
pub fn normalize_google_doc_tab_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(cap) = RE_TAB_PARAM.captures(trimmed).and_then(|c| c.get(1)) {
        return cap.as_str().to_string();
    }
    if trimmed.contains("://") || trimmed.contains("docs.google.com") || trimmed.contains('/') {
        return String::new();
    }
    trimmed.split('#').next().unwrap_or("").trim().to_string()
}

/// Find the `gdocs` executable from `GDOCS_BIN`, PATH (including Antigravity shims),
/// `~/.gemini/antigravity/bin`, or plugin script.
pub fn resolve_gdocs_bin() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(env_bin) = std::env::var("GDOCS_BIN") {
        let trimmed = env_bin.trim();
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed));
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            candidates.push(dir.join("gdocs"));
        }
    }
    candidates.push(home().join(".gemini").join("antigravity").join("bin").join("gdocs"));
    candidates.push(
        gdocs_plugin_dir()
            .join("skills")
            .join("gdocs")
            .join("scripts")
            .join("gdocs"),
    );
    candidates.into_iter().find(|p| is_executable_file(p))
}

#[cfg(unix)]
fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(p: &Path) -> bool {
    p.is_file()
}

/// Check whether a runnable `gdocs` binary is available (either the downloaded plugin cache
/// OR a direct non-wrapper executable installed via Homebrew / PATH / `GDOCS_BIN`).
pub fn gdocs_cached_binary_ready() -> bool {
    let bin_dir = home()
        .join(".gemini")
        .join("antigravity")
        .join("plugin_data")
        .join("gdocs")
        .join("bin");
    if let Ok(entries) = std::fs::read_dir(&bin_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("gdocs-")
                && is_executable_file(&path)
                && std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false)
            {
                return true;
            }
        }
    }
    if let Ok(env_bin) = std::env::var("GDOCS_BIN") {
        let p = PathBuf::from(env_bin.trim());
        if is_executable_file(&p) {
            return true;
        }
    }
    // Accept a standalone `gdocs` executable found on PATH that isn't the uncached plugin shell wrapper.
    if let Some(bin) = resolve_gdocs_bin() {
        let plugin_wrapper = gdocs_plugin_dir()
            .join("skills")
            .join("gdocs")
            .join("scripts")
            .join("gdocs");
        let agy_shim = home().join(".gemini").join("antigravity").join("bin").join("gdocs");
        if bin != plugin_wrapper && bin != agy_shim {
            return true;
        }
    }
    false
}

/// Translate common `gdocs` CLI errors into clear Vietnamese guidance.
pub fn translate_gdocs_error(raw: &str) -> String {
    let low = raw.to_lowercase();
    if low.contains("must not be an office file") || low.contains("office file") {
        return "File đích trên Google Drive đang là định dạng Word (.docx / Office), Google Docs API không cho ghi trực tiếp. Hãy mở file trên Drive -> Tệp -> Lưu dưới dạng Google Tài liệu rồi dùng link mới.".into();
    }
    if low.contains("no credentials found")
        || low.contains("needs authentication")
        || low.contains("unauthenticated")
        || low.contains("invalid_grant")
        || low.contains("http 401")
        || low.contains("auth login")
    {
        return "Chưa đăng nhập Google Docs (`gdocs`). Hãy bấm 'Đăng nhập Google Docs' trong giao diện hoặc kết nối plugin `gdocs` trong Antigravity Plugins Manager rồi thử lại.".into();
    }
    if low.contains("permission_denied")
        || low.contains("http 403")
        || low.contains("does not have permission")
        || low.contains("forbidden")
    {
        return "Tài khoản `gdocs` hiện tại không có quyền Chỉnh sửa (Editor) trên tài liệu đích.".into();
    }
    if low.contains("http 404")
        || low.contains("requested entity was not found")
        || low.contains("file not found")
        || low.contains("document not found")
    {
        return "Không tìm thấy tài liệu Google Docs (kiểm tra lại link/DOC_ID hoặc quyền truy cập).".into();
    }
    raw.trim().to_string()
}

/// Inspect live `gdocs` CLI availability and authentication status without triggering network login.
pub fn get_gdocs_status() -> Value {
    let gdocs_bin = resolve_gdocs_bin();
    let cli_ready = gdocs_cached_binary_ready();
    let token_from_env = std::env::var("GCLI_ACCESS_TOKEN")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    if token_from_env {
        return json!({
            "gdocsBin": gdocs_bin.as_ref().map(|p| path_str(p)).unwrap_or_default(),
            "gdocsCliReady": cli_ready || gdocs_bin.is_some(),
            "gdocsAuthenticated": true,
            "gdocsAccount": "",
            "gdocsTokenFile": "",
            "gdocsAuthSource": "env",
            "gdocsAuthError": "",
        });
    }

    if !cli_ready {
        return json!({
            "gdocsBin": gdocs_bin.as_ref().map(|p| path_str(p)).unwrap_or_default(),
            "gdocsCliReady": false,
            "gdocsAuthenticated": false,
            "gdocsAccount": "",
            "gdocsTokenFile": "",
            "gdocsAuthSource": "none",
            "gdocsAuthError": if gdocs_bin.is_some() {
                "Binary `gdocs` chưa tải xong cache (hãy bấm Đăng nhập / Kiểm tra lại)."
            } else {
                "Chưa cài đặt `gdocs` CLI."
            },
        });
    }

    let Some(bin) = gdocs_bin else {
        return json!({
            "gdocsBin": "",
            "gdocsCliReady": false,
            "gdocsAuthenticated": false,
            "gdocsAccount": "",
            "gdocsTokenFile": "",
            "gdocsAuthSource": "none",
            "gdocsAuthError": "Không tìm thấy lệnh `gdocs`.",
        });
    };

    match Command::new(&bin).args(["auth", "status", "--json"]).output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if let Ok(parsed) = serde_json::from_str::<Value>(&stdout) {
                let auth = parsed
                    .get("authenticated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let account = js::or_str(
                    parsed.get("email").or_else(|| parsed.get("account")),
                    "",
                );
                let token_file = js::or_str(parsed.get("token_file"), "");
                json!({
                    "gdocsBin": path_str(&bin),
                    "gdocsCliReady": true,
                    "gdocsAuthenticated": auth,
                    "gdocsAccount": account,
                    "gdocsTokenFile": token_file,
                    "gdocsAuthSource": if auth { "oauth" } else { "none" },
                    "gdocsAuthError": "",
                })
            } else {
                json!({
                    "gdocsBin": path_str(&bin),
                    "gdocsCliReady": true,
                    "gdocsAuthenticated": false,
                    "gdocsAccount": "",
                    "gdocsTokenFile": "",
                    "gdocsAuthSource": "none",
                    "gdocsAuthError": if stderr.is_empty() { stdout } else { stderr },
                })
            }
        }
        Err(e) => json!({
            "gdocsBin": path_str(&bin),
            "gdocsCliReady": false,
            "gdocsAuthenticated": false,
            "gdocsAccount": "",
            "gdocsTokenFile": "",
            "gdocsAuthSource": "none",
            "gdocsAuthError": format!("Lỗi kiểm tra gdocs auth: {e}"),
        }),
    }
}

fn parse_json_from_cli(stdout: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) {
        return Some(v);
    }
    let lines: Vec<&str> = stdout.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let s = line.trim_start();
        if s.starts_with('{') || s.starts_with('[') {
            if let Ok(v) = serde_json::from_str::<Value>(&lines[idx..].join("\n")) {
                return Some(v);
            }
        }
    }
    None
}

fn run_gdocs_json(bin: &Path, args: &[&str]) -> Result<Value> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| anyhow!("Không chạy được `gdocs`: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() {
        let msg = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            format!("{}\n{}", stderr.trim(), stdout.trim())
        };
        bail!("{}", translate_gdocs_error(&msg));
    }
    Ok(parse_json_from_cli(&stdout).unwrap_or_else(|| json!({ "raw": stdout.trim() })))
}

/// Inspect a target Google Doc (metadata, tabs, and TOC headings) before writing.
pub fn inspect_google_doc(doc_url_or_id: &str, explicit_tab_id: &str) -> Result<Value> {
    let (doc_id, url_tab_id) = extract_google_doc_target(doc_url_or_id);
    if doc_id.is_empty() {
        bail!("Link hoặc ID Google Docs chưa hợp lệ.");
    }
    let explicit_tab = normalize_google_doc_tab_id(explicit_tab_id);
    let tab_id = if !explicit_tab.is_empty() {
        explicit_tab
    } else {
        url_tab_id
    };

    let bin = resolve_gdocs_bin()
        .ok_or_else(|| anyhow!("Không tìm thấy lệnh `gdocs` CLI (~/.gemini/antigravity/bin/gdocs)."))?;

    let info = run_gdocs_json(&bin, &["readonly", "info", &doc_id, "--json"])?;
    let tabs_raw = run_gdocs_json(&bin, &["readonly", "list-tabs", &doc_id, "--json"])
        .unwrap_or_else(|_| json!([]));

    let mut toc_args = vec!["readonly", "toc", &doc_id];
    if !tab_id.is_empty() {
        toc_args.push("--tab");
        toc_args.push(&tab_id);
    }
    toc_args.push("--json");
    let toc = run_gdocs_json(&bin, &toc_args).unwrap_or_else(|_| json!([]));

    let mut url_args = vec!["readonly", "get-url", &doc_id];
    if !tab_id.is_empty() {
        url_args.push("--tab");
        url_args.push(&tab_id);
    }
    let web_url = Command::new(&bin)
        .args(&url_args)
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).to_string();
            RE_DOC_WEB_URL.find(&s).map(|m| m.as_str().to_string())
        })
        .unwrap_or_else(|| {
            if tab_id.is_empty() {
                format!("https://docs.google.com/document/d/{doc_id}/edit")
            } else {
                format!("https://docs.google.com/document/d/{doc_id}/edit?tab={tab_id}")
            }
        });

    let tabs = normalize_tabs_array(&tabs_raw);
    let toc_items = normalize_toc_array(&toc);
    let comments_raw = run_gdocs_json(&bin, &["readonly", "list-comments", &doc_id, "--json"])
        .unwrap_or_else(|_| json!([]));
    let open_comments_count = count_open_comments(&comments_raw);
    let mut dump_args = vec!["readonly", "dump-body", &doc_id];
    if !tab_id.is_empty() {
        dump_args.push("--tab");
        dump_args.push(&tab_id);
    }
    dump_args.push("--json");
    let body_raw = run_gdocs_json(&bin, &dump_args).unwrap_or(Value::Null);
    let active_lock_holder = if body_raw.is_null() {
        detect_active_lock_holder(&info)
    } else {
        detect_active_lock_holder(&body_raw)
    };

    let doc_title = js::or_str(info.get("title"), "");
    let title_low = doc_title.trim().to_ascii_lowercase();
    let is_office_file = title_low.ends_with(".docx")
        || title_low.ends_with(".doc")
        || title_low.ends_with(".odt")
        || title_low.ends_with(".rtf");
    let office_warning = if is_office_file {
        "File đích đang ở định dạng Word (.docx / Office) trên Drive — Google Docs API chỉ cho đọc, chưa cho ghi trực tiếp. Hãy mở file → Tệp (File) → Lưu dưới dạng Google Tài liệu (Save as Google Docs) rồi dán link tài liệu mới."
    } else {
        ""
    };

    let mut detected_anchor = String::new();
    let mut detected_stop = String::new();
    let mut existing_modules: Vec<String> = Vec::new();
    let mut anchor_level: u64 = 2;
    let mut in_anchor_zone = false;
    for item in &toc_items {
        let txt = item.get("text").and_then(Value::as_str).unwrap_or("").trim();
        let lvl = item.get("level").and_then(Value::as_u64).unwrap_or(0);
        let low = txt.to_lowercase();
        if detected_anchor.is_empty()
            && (low.contains("chi tiết các chức năng yêu cầu")
                || low.starts_with("1.4 ")
                || low == "1.4")
        {
            detected_anchor = txt.to_string();
            anchor_level = if lvl > 0 { lvl } else { 2 };
            in_anchor_zone = true;
            continue;
        }
        if in_anchor_zone {
            if lvl > 0 && lvl <= anchor_level {
                in_anchor_zone = false;
                continue;
            }
            if detected_stop.is_empty()
                && (low.contains("chi tiết các nghiệp vụ ảnh hưởng")
                    || low.contains("các nghiệp vụ ảnh hưởng"))
            {
                detected_stop = txt.to_string();
                in_anchor_zone = false;
                continue;
            }
            if lvl == anchor_level + 1 && !txt.is_empty() {
                existing_modules.push(txt.to_string());
            }
        }
    }

    Ok(json!({
        "ok": true,
        "docId": doc_id,
        "tabId": tab_id,
        "title": doc_title,
        "webUrl": web_url,
        "isOfficeFile": is_office_file,
        "officeWarning": office_warning,
        "detectedAnchor": detected_anchor,
        "detectedStopHeading": detected_stop,
        "existingModules": existing_modules,
        "openCommentsCount": open_comments_count,
        "activeLockHolder": active_lock_holder,
        "tabs": tabs,
        "toc": toc_items,
    }))
}

fn count_open_comments(raw: &Value) -> usize {
    let arr = raw
        .as_array()
        .or_else(|| raw.get("comments").and_then(Value::as_array));
    let Some(items) = arr else {
        return 0;
    };
    items
        .iter()
        .filter(|cm| {
            let resolved = cm.get("resolved").and_then(Value::as_bool).unwrap_or(false);
            let deleted = cm.get("deleted").and_then(Value::as_bool).unwrap_or(false);
            let status = cm
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            !resolved && !deleted && status != "resolved" && status != "deleted"
        })
        .count()
}

fn detect_active_lock_holder(doc_payload: &Value) -> String {
    static RE_LOCK: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"\[\[TLGP_LOCK:([A-Z0-9]+):(\d+):([^\]]+)\]\]").unwrap());
    let Some(content) = doc_payload
        .as_array()
        .or_else(|| doc_payload.get("content").and_then(Value::as_array))
        .or_else(|| doc_payload.pointer("/body/content").and_then(Value::as_array))
    else {
        return String::new();
    };
    let now_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    for el in content {
        let Some(elements) = el.pointer("/paragraph/elements").and_then(Value::as_array) else {
            continue;
        };
        let mut txt = String::new();
        for pe in elements {
            if let Some(c) = pe.pointer("/textRun/content").and_then(Value::as_str) {
                txt.push_str(c);
            }
        }
        if let Some(caps) = RE_LOCK.captures(&txt) {
            let expires: u64 = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            if expires > now_epoch {
                return caps.get(3).map(|m| m.as_str().to_string()).unwrap_or_default();
            }
        }
    }
    String::new()
}

fn normalize_tabs_array(raw: &Value) -> Vec<Value> {
    let arr = raw
        .as_array()
        .or_else(|| raw.get("tabs").and_then(Value::as_array));
    let Some(items) = arr else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|it| {
            let id = it
                .get("tabId")
                .or_else(|| it.get("id"))
                .or_else(|| it.pointer("/tabProperties/tabId"))
                .and_then(Value::as_str)?
                .to_string();
            let title = it
                .get("title")
                .or_else(|| it.pointer("/tabProperties/title"))
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_string();
            Some(json!({ "tabId": id, "title": title }))
        })
        .collect()
}

fn normalize_toc_array(raw: &Value) -> Vec<Value> {
    let arr = raw
        .as_array()
        .or_else(|| raw.get("headings").and_then(Value::as_array))
        .or_else(|| raw.get("toc").and_then(Value::as_array));
    let Some(items) = arr else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|it| {
            let text = it
                .get("text")
                .or_else(|| it.get("title"))
                .and_then(Value::as_str)?
                .trim()
                .to_string();
            let level = it.get("level").and_then(Value::as_u64).unwrap_or(0);
            Some(json!({ "text": text, "level": level }))
        })
        .collect()
}

/// Write/refresh `tlgp_gdocs_push.py` inside the task's `tlgp/` directory so both direct UI push
/// and `agy` agent runs share the exact same tested script.
pub fn materialize_push_script(target_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(target_dir)?;
    let script_path = target_dir.join("tlgp_gdocs_push.py");
    let up_to_date = std::fs::read_to_string(&script_path)
        .map(|cur| cur == TLGP_GDOCS_PUSH_PY)
        .unwrap_or(false);
    if !up_to_date {
        std::fs::write(&script_path, TLGP_GDOCS_PUSH_PY)?;
    }
    Ok(script_path)
}

/// Compile/prepare `spec.json` + annotated images and push them directly to the target Google Doc.
pub fn push_to_google_doc(tasks_dir: &Path, task: &Value, options: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let tdir = task_dir(tasks_dir, &task_id)?;
    let raw_target = js::or_str(options.get("targetDocUrl"), "");
    let (doc_id, url_tab_id) = extract_google_doc_target(&raw_target);
    if doc_id.is_empty() {
        bail!("Hãy nhập Link hoặc Document ID Google Docs đích hợp lệ trước khi đẩy tài liệu.");
    }
    let explicit_tab = normalize_google_doc_tab_id(&js::trim_str(options.get("tabId")));
    let tab_id = if explicit_tab.is_empty() {
        url_tab_id
    } else {
        explicit_tab
    };

    let mode = match js::trim_str(options.get("insertMode")).as_str() {
        "replace_section" => "replace_section",
        "append_section" => "append_section",
        "append" => "append",
        _ => "upsert_module",
    };
    let section_prefix = {
        let s = js::trim_str(options.get("sectionPrefix"));
        if s.is_empty() {
            "1.4".to_string()
        } else {
            s
        }
    };
    let section_title = js::trim_str(options.get("sectionTitle"));
    let module_title = {
        let explicit = js::trim_str(options.get("moduleTitle"));
        if explicit.is_empty() {
            js::trim_str(task.get("title"))
        } else {
            explicit
        }
    };
    // Always default to Google Docs native auto-numbering unless explicitly forced.
    let number_headings = options.get("numberHeadings") == Some(&Value::Bool(true));
    let create_backup = options.get("createBackup") == Some(&Value::Bool(true))
        || options.get("gdocsCreateBackup") == Some(&Value::Bool(true));
    let allow_overwrite_comments = options.get("allowOverwriteComments") == Some(&Value::Bool(true));

    let bin = resolve_gdocs_bin()
        .ok_or_else(|| anyhow!("Không tìm thấy lệnh `gdocs` CLI (~/.gemini/antigravity/bin/gdocs)."))?;

    let prepared = crate::tlgp_embedded::prepare_specs_for_export(tasks_dir, task, options)?;
    let spec_paths: Vec<String> = prepared["specPaths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if spec_paths.is_empty() {
        bail!("Không có spec.json nào để đẩy lên Google Docs.");
    }

    let script_path = materialize_push_script(&tdir.join("tlgp")).ok();
    let stop_heading = js::trim_str(options.get("stopHeading"));

    let push_opts = tlgp_engine::gdocs_push::PushOptions {
        doc_id: doc_id.clone(),
        tab: tab_id,
        mode: mode.to_string(),
        section_prefix,
        section_title,
        module_title,
        stop_heading,
        number_headings,
        specs: spec_paths.iter().map(PathBuf::from).collect(),
        gdocs_bin: path_str(&bin),
        dry_run: false,
        mock_body_file: None,
        create_backup,
        allow_overwrite_comments,
        no_lock: false,
        lock_timeout: tlgp_engine::gdocs_push::safety::LOCK_WAIT_TIMEOUT_SECONDS,
    };

    let mut result = tlgp_engine::gdocs_push::push_to_google_doc(&push_opts)
        .map_err(|e| anyhow!("{}", translate_gdocs_error(&e.to_string())))?;
    apply_auto_toc_refresh(&mut result);
    if let Some(obj) = result.as_object_mut() {
        obj.insert("spec".into(), prepared["spec"].clone());
        obj.insert("items".into(), prepared["items"].clone());
        obj.insert("screenCount".into(), prepared["screenCount"].clone());
        obj.insert("engine".into(), json!("rust"));
        if let Some(sp) = script_path {
            obj.insert("scriptPath".into(), json!(path_str(&sp)));
        }
    }
    Ok(result)
}

/// Best-effort automatic Table of Contents refresh via the user's already-signed-in Chrome CDP.
/// Never fails the push: if Chrome CDP isn't connected or not signed into Google, keeps
/// `tocNeedsRefresh = true` with a clear fallback reason.
pub fn apply_auto_toc_refresh(push_result: &mut Value) {
    let needs = push_result
        .get("tocNeedsRefresh")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !needs {
        return;
    }
    let doc_id = js::trim_str(push_result.get("docId"));
    if doc_id.is_empty() {
        return;
    }
    let tab_id = js::trim_str(push_result.get("tabId"));
    let edit_url = if tab_id.is_empty() {
        format!("https://docs.google.com/document/d/{doc_id}/edit")
    } else {
        format!("https://docs.google.com/document/d/{doc_id}/edit?tab={tab_id}")
    };
    let search_text = js::trim_str(push_result.get("tocSearchText"));
    let job = json!({
        "mode": "refresh-gdocs-toc",
        "url": edit_url,
        "tocSearchText": search_text,
    });
    match crate::live_parity::run_cdp_job(job, 28) {
        Ok(res) if res.get("refreshed").and_then(Value::as_bool) == Some(true) => {
            if let Some(obj) = push_result.as_object_mut() {
                obj.insert("tocRefreshed".into(), json!(true));
                obj.insert("tocNeedsRefresh".into(), json!(false));
                obj.insert("tocNotice".into(), json!(""));
                if let Some(src) = res.get("chromeSource") {
                    obj.insert("tocRefreshChromeSource".into(), src.clone());
                }
            }
        }
        Ok(res) => {
            let reason = js::or_str(res.get("reason"), "unavailable");
            if let Some(obj) = push_result.as_object_mut() {
                obj.insert("tocRefreshed".into(), json!(false));
                obj.insert("tocAutoRefreshReason".into(), json!(reason));
            }
        }
        Err(err) => {
            if let Some(obj) = push_result.as_object_mut() {
                obj.insert("tocRefreshed".into(), json!(false));
                obj.insert("tocAutoRefreshReason".into(), json!(err.to_string()));
            }
        }
    }
}

/// CLI entrypoint for `figma-agy-studio tlgp-auto-generate ...` that also auto-refreshes
/// the Google Docs TOC via Chrome CDP right after a push finishes.
pub fn run_auto_generate_cli(args: &[String]) -> i32 {
    match tlgp_engine::auto_gen::parse_cli_args(args)
        .and_then(|opts| tlgp_engine::auto_gen::run_auto_generate(&opts))
    {
        Ok(mut res) => {
            if let Some(gdocs_push) = res.get_mut("gdocsPush") {
                apply_auto_toc_refresh(gdocs_push);
            }
            println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            0
        }
        Err(err) => {
            eprintln!("{}", json!({ "ok": false, "error": err.to_string() }));
            1
        }
    }
}

fn open_url_in_system_browser(url: &str) -> bool {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("/usr/bin/open")
            .arg(trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }
}

/// Start `gdocs auth login` in the background (opening Google OAuth in the user's browser)
/// and broadcast `"gdocs-auth"` events when login completes or fails.
pub async fn start_gdocs_auth_login(state: Arc<AppState>) -> Result<Value> {
    let status = get_gdocs_status();
    if status["gdocsAuthenticated"] == json!(true) {
        return Ok(json!({
            "ok": true,
            "alreadyAuthenticated": true,
            "status": status,
        }));
    }

    let bin = resolve_gdocs_bin()
        .ok_or_else(|| anyhow!("Không tìm thấy lệnh `gdocs` CLI (~/.gemini/antigravity/bin/gdocs)."))?;

    let mut cmd = tokio::process::Command::new(&bin);
    cmd.args(["auth", "login", "--timeout", "3m"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow!("Không mở được phiên đăng nhập `gdocs auth login`: {e}"))?;

    state.broadcast(
        "gdocs-auth",
        json!({ "phase": "pending", "message": "Đang khởi tạo link đăng nhập Google Docs (`gdocs`)..." }),
    );

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (url_tx, url_rx) = tokio::sync::oneshot::channel::<(String, bool)>();
    let url_tx = Arc::new(tokio::sync::Mutex::new(Some(url_tx)));
    let browser_opened = Arc::new(AtomicBool::new(false));

    let handle_line = |line: &str,
                       st: &Arc<AppState>,
                       opened: &Arc<AtomicBool>,
                       tx: &Arc<tokio::sync::Mutex<Option<tokio::sync::oneshot::Sender<(String, bool)>>>>| {
        if let Some(m) = RE_AUTH_URL.find(line) {
            let url = m.as_str().to_string();
            let did_open = if opened
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                open_url_in_system_browser(&url)
            } else {
                true
            };
            st.broadcast(
                "gdocs-auth",
                json!({ "phase": "url", "authUrl": url, "browserOpened": did_open }),
            );
            let tx_clone = tx.clone();
            let url_clone = url.clone();
            tokio::spawn(async move {
                if let Some(sender) = tx_clone.lock().await.take() {
                    let _ = sender.send((url_clone, did_open));
                }
            });
        }
    };

    if let Some(out) = stdout {
        let st = state.clone();
        let opened = browser_opened.clone();
        let tx = url_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                handle_line(&line, &st, &opened, &tx);
            }
        });
    }
    if let Some(err) = stderr {
        let st = state.clone();
        let opened = browser_opened.clone();
        let tx = url_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                handle_line(&line, &st, &opened, &tx);
            }
        });
    }

    let state_wait = state.clone();
    tokio::spawn(async move {
        let exit = child.wait().await;
        let updated = get_gdocs_status();
        let ok = exit.as_ref().map(|s| s.success()).unwrap_or(false)
            && updated["gdocsAuthenticated"] == json!(true);
        state_wait.broadcast(
            "gdocs-auth",
            json!({
                "phase": if ok { "authenticated" } else { "error" },
                "status": updated,
            }),
        );
    });

    // Wait briefly (normally ~150-300ms) for `gdocs auth login` to emit its OAuth URL
    // so we open the browser immediately and also return `authUrl` as a clickable fallback.
    let (auth_url, did_open) = match tokio::time::timeout(Duration::from_secs(4), url_rx).await {
        Ok(Ok((u, opened))) => (u, opened),
        _ => (String::new(), false),
    };

    Ok(json!({
        "ok": true,
        "alreadyAuthenticated": false,
        "started": true,
        "authUrl": auth_url,
        "browserOpened": did_open,
        "message": if did_open {
            "Đã mở trình duyệt đăng nhập Google Docs. Hãy chọn tài khoản và xác nhận trên trình duyệt."
        } else {
            "Đã tạo link đăng nhập Google Docs. Nếu trình duyệt chưa tự mở, hãy bấm nút 'Mở trang đăng nhập Google' bên dưới."
        },
    }))
}

/// Remove stored `gdocs` OAuth credentials so the user can sign in with a different Google account.
pub fn logout_gdocs_auth() -> Result<Value> {
    if let Some(bin) = resolve_gdocs_bin() {
        let out = Command::new(&bin)
            .args(["auth", "logout"])
            .output()
            .map_err(|e| anyhow!("Không chạy được `gdocs auth logout`: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let msg = if err.is_empty() { stdout } else { err };
            if !msg.to_lowercase().contains("not logged in") && !msg.is_empty() {
                bail!("{msg}");
            }
        }
    }
    Ok(json!({
        "ok": true,
        "status": get_gdocs_status(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tlgp::resolve_docx_python;

    #[test]
    fn extracts_doc_and_tab_ids() {
        let (doc, tab) = extract_google_doc_target(
            "https://docs.google.com/document/d/1AbC_def-GHIjklMNOpqrSTUvwxYZ/edit?tab=t.iqg1w3dc9q0#heading=h.x",
        );
        assert_eq!(doc, "1AbC_def-GHIjklMNOpqrSTUvwxYZ");
        assert_eq!(tab, "t.iqg1w3dc9q0");

        let (doc2, tab2) = extract_google_doc_target("  1AbC_def-GHIjklMNOpqrSTUvwxYZ ");
        assert_eq!(doc2, "1AbC_def-GHIjklMNOpqrSTUvwxYZ");
        assert_eq!(tab2, "");
    }

    #[test]
    fn translates_common_gdocs_errors() {
        assert!(translate_gdocs_error("Error 400: The document must not be an Office file")
            .contains("Lưu dưới dạng Google Tài liệu"));
        assert!(translate_gdocs_error("no credentials found: run 'gdocs auth login'")
            .contains("Chưa đăng nhập Google Docs"));
        assert!(translate_gdocs_error("Error 403: PERMISSION_DENIED")
            .contains("quyền Chỉnh sửa (Editor)"));
    }

    #[test]
    fn materializes_python_script_idempotently() {
        let tmp = tempfile::tempdir().unwrap();
        let p1 = materialize_push_script(tmp.path()).unwrap();
        assert!(p1.exists());
        let p2 = materialize_push_script(tmp.path()).unwrap();
        assert_eq!(p1, p2);
        let content = std::fs::read_to_string(&p1).unwrap();
        assert!(content.contains("def push_to_google_doc"));
    }

    #[test]
    fn plans_boundary_aware_insertion_before_affected_business_section() {
        let py = {
            let p = resolve_docx_python();
            if p.is_empty() {
                "python3".to_string()
            } else {
                p
            }
        };
        let tmp = tempfile::tempdir().unwrap();
        let script = materialize_push_script(tmp.path()).unwrap();

        let py_test = r#"
import importlib.util, sys, unicodedata

spec = importlib.util.spec_from_file_location("tlgp_gdocs_push", sys.argv[1])
mod = importlib.util.module_from_spec(spec)
sys.modules["tlgp_gdocs_push"] = mod
spec.loader.exec_module(mod)

def mk_p(s, e, text, style="NORMAL_TEXT", lid=None, nest=None):
    p = {
        "paragraphStyle": {"namedStyleType": style},
        "elements": [{"startIndex": s, "endIndex": e, "textRun": {"content": text}}],
    }
    if lid:
        b = {"listId": lid}
        if nest is not None:
            b["nestingLevel"] = nest
        p["bullet"] = b
    return {"startIndex": s, "endIndex": e, "paragraph": p}

# Mirror real Viettel TLGP doc: 1.4 -> 1.4.1 Phân hệ Gói cước -> 1.4.2 Chi tiết các nghiệp vụ ảnh hưởng -> 1.5
body = [
    mk_p(100, 120, "YÊU CẦU THAY ĐỔI\n", "HEADING_1", "kix.list.3", 0),
    mk_p(120, 140, "Nguồn gốc thay đổi\n", "HEADING_2", "kix.list.3", 1),
    mk_p(140, 160, "Đánh giá\n", "HEADING_2", "kix.list.3", 1),
    mk_p(160, 180, "Nội dung thay đổi\n", "HEADING_2", "kix.list.3", 1),
    mk_p(2639, 2671, "Chi tiết các chức năng yêu cầu\n", "HEADING_2", "kix.list.3", 1),
    mk_p(2671, 2688, "Phân hệ Gói cước\n", "HEADING_3", "kix.list.3", 2),
    mk_p(2688, 32169, "Nội dung gói cước\n", "NORMAL_TEXT"),
    mk_p(32169, 32170, "\n", "NORMAL_TEXT"),
    # Use NFD decomposed Vietnamese to verify Unicode normalization robustness too!
    mk_p(32170, 32203, unicodedata.normalize("NFD", "Chi tiết các nghiệp vụ ảnh hưởng\n"), "HEADING_3", "kix.list.3", 2),
    mk_p(32203, 32334, "Không có chức năng bị ảnh hưởng\n", "NORMAL_TEXT"),
    mk_p(32334, 32367, "1.5 Mô tả tiến trình và các APIs\n", "HEADING_2"),
    mk_p(32367, 32400, "Cuối tài liệu\n", "NORMAL_TEXT"),
]

# 1. upsert_module (first time): must insert at 32170 right before Chi tiết các nghiệp vụ ảnh hưởng
p1 = mod.plan_insertion_zone(body, "upsert_module", "1.4", "", "Quản lý")
assert p1.insert_at == 32170, f"expected 32170, got {p1.insert_at}"
assert p1.delete_end == 32170, f"expected 32170, got {p1.delete_end}"
assert p1.resolved_module_title == "Phân hệ Quản lý", f"got {p1.resolved_module_title}"
assert p1.next_module_index == 2, f"got {p1.next_module_index}"
assert p1.skip_start_tag_bullet is True, "must bridge kix.list.3 via START marker"
assert p1.bullet_base_nest == 2, f"expected bullet_base_nest=2, got {p1.bullet_base_nest}"
assert p1.action_taken == "insert_before_stop", f"got {p1.action_taken}"
assert "nghiệp vụ ảnh hưởng" in unicodedata.normalize("NFC", p1.stop_heading_text).lower()

# Verify leading tab calculation accounts for bridge nestingLevel=2: H3->0, H4->1, H5->2
b = mod.DocBlockBuilder(tab_id="", start_tag="[[S]]", end_tag="[[E]]")
b.add_line("[[S]]")
b.add_heading(3, "Phân hệ Quản lý")
b.add_heading(4, "Component A")
b.add_heading(5, "Thông tin chung")
b.add_line("[[E]]")
tabbed = mod._build_tabbed_heading_text(b, base_nest=p1.bullet_base_nest)
lines = tabbed.splitlines()
assert lines[1] == "Phân hệ Quản lý", f"H3 with base_nest=2 should have 0 tabs, got {lines[1]!r}"
assert lines[2] == "\tComponent A", f"H4 with base_nest=2 should have 1 tab, got {lines[2]!r}"
assert lines[3] == "\t\tThông tin chung", f"H5 with base_nest=2 should have 2 tabs, got {lines[3]!r}"
ops = [o["raw_request"] for o in mod.build_step_a_requests(b, p1, auto_number_bullets=True)]
op_names = [next(iter(r.keys())) for r in ops]
del_idx = op_names.index("deleteParagraphBullets")
cre_idx = op_names.index("createParagraphBullets")
assert del_idx < cre_idx, "must strip inherited bullets before createParagraphBullets"

# 2. append_section: also stops before Chi tiết các nghiệp vụ ảnh hưởng (32170, NOT 32334!)
p2 = mod.plan_insertion_zone(body, "append_section", "1.4", "", "Quản lý")
assert p2.insert_at == 32170 and p2.delete_end == 32170 and p2.bullet_base_nest == 2

# 3. replace_section: replaces [2671, 32170) and NEVER deletes Chi tiết các nghiệp vụ ảnh hưởng!
p3 = mod.plan_insertion_zone(body, "replace_section", "1.4", "", "Quản lý")
assert p3.insert_at == 2671 and p3.delete_end == 32170, f"got {p3.insert_at}..{p3.delete_end}"
assert p3.skip_start_tag_bullet is False and p3.bullet_base_nest == 1, f"got {p3.bullet_base_nest}"

# 4. upsert_module (idempotent re-push when Phân hệ Quản lý already exists): replaces ONLY Phân hệ Quản lý!
body2 = body[:8] + [
    mk_p(32170, 32190, "Phân hệ Quản lý\n", "HEADING_3", "kix.list.3", 2),
    mk_p(32190, 35000, "Nội dung quản lý cũ\n", "NORMAL_TEXT"),
    mk_p(35000, 35033, "Chi tiết các nghiệp vụ ảnh hưởng\n", "HEADING_3", "kix.list.3", 2),
    mk_p(35033, 35100, "Không có\n", "NORMAL_TEXT"),
    mk_p(35100, 35140, "1.5 Mô tả tiến trình và các APIs\n", "HEADING_2"),
]
p4 = mod.plan_insertion_zone(body2, "upsert_module", "1.4", "", "Quản lý")
assert p4.insert_at == 32170 and p4.delete_end == 35000, f"got {p4.insert_at}..{p4.delete_end}"
assert p4.action_taken == "replace_module", f"got {p4.action_taken}"
assert p4.resolved_module_title == "Phân hệ Quản lý"
assert p4.next_module_index == 2

# 5. Distributed lock parsing, tie-break ordering, TTL expiry & human-edit fingerprint stability
lock_body_1 = body2 + [
    mk_p(35140, 35185, "[[TLGP_LOCK:AAA1111111:9999999999:devA]]\n", "NORMAL_TEXT"),
    mk_p(35185, 35230, "[[TLGP_LOCK:BBB2222222:9999999999:devB]]\n", "NORMAL_TEXT"),
    mk_p(35230, 35275, "[[TLGP_LOCK:OLD3333333:1000:devOld]]\n", "NORMAL_TEXT"),
]
active_lks, expired_lks = mod.parse_doc_locks(lock_body_1, now_ts=5000000000)
assert [l["lock_id"] for l in active_lks] == ["AAA1111111", "BBB2222222"]
assert [l["lock_id"] for l in expired_lks] == ["OLD3333333"]
# Fingerprint ignores lock churn at doc end, but catches edits anywhere before lock!
assert mod.content_fingerprint_before_locks(body2) == mod.content_fingerprint_before_locks(lock_body_1)
edited_body2 = [mk_p(100, 125, "YÊU CẦU THAY ĐỔI v2\n", "HEADING_1", "kix.list.3", 0)] + body2[1:]
assert mod.content_fingerprint_before_locks(edited_body2) != mod.content_fingerprint_before_locks(lock_body_1)

# 6. Open-comment safety guard: blocks unresolved comment in replaced range, ignores resolved/outside
comments = [
    {"id": "c1", "resolved": False, "author": {"displayName": "Sếp"}, "quotedFileContent": {"value": "Nội dung quản lý cũ"}, "content": "Sửa lại đoạn này"},
    {"id": "c2", "resolved": True, "author": {"displayName": "BA"}, "quotedFileContent": {"value": "Nội dung quản lý cũ"}, "content": "Đã xong"},
    {"id": "c3", "resolved": False, "author": {"displayName": "QA"}, "quotedFileContent": {"value": "Nội dung gói cước"}, "content": "Ở phân hệ khác"},
]
del_txt = mod.extract_text_in_range(body2, p4.insert_at, p4.delete_end)
overlaps = mod.find_overlapping_open_comments(comments, del_txt)
assert len(overlaps) == 1 and overlaps[0]["id"] == "c1", f"got {overlaps}"

# 7. Table-scoped auto-fit: ONLY counts tables strictly between START/END markers!
tbl_el = {"startIndex": 1, "endIndex": 2, "table": {"tableRows": []}}
mixed = [
    tbl_el,  # table #1 (boss cover)
    tbl_el,  # table #2 (1.4.1 table)
    mk_p(10, 20, "[[S]]\n"),
    tbl_el,  # table #3 (ours!)
    tbl_el,  # table #4 (ours!)
    mk_p(20, 30, "[[E]]\n"),
    tbl_el,  # table #5 (boss 2.4 table)
]
assert mod.find_inserted_table_numbers(mixed, b) == [3, 4]
print("ALL_BOUNDARY_TESTS_OK")
"#;

        let out = Command::new(&py)
            .args(["-c", py_test, &path_str(&script)])
            .output()
            .expect("failed to execute python test for tlgp_gdocs_push.py");
        assert!(
            out.status.success(),
            "Python boundary test failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("ALL_BOUNDARY_TESTS_OK"));
    }

    #[test]
    fn counts_open_comments_and_detects_active_lock() {
        let comments = json!([
            {"id": "1", "resolved": false, "status": "open"},
            {"id": "2", "resolved": true, "status": "resolved"},
            {"id": "3", "deleted": true},
            {"id": "4"}
        ]);
        assert_eq!(count_open_comments(&comments), 2);

        let doc = json!({
            "body": {
                "content": [
                    {"paragraph": {"elements": [{"textRun": {"content": "[[TLGP_LOCK:ABC1234567:9999999999:colleague_a]]\n"}}]}}
                ]
            }
        });
        assert_eq!(detect_active_lock_holder(&doc), "colleague_a");
    }
}
