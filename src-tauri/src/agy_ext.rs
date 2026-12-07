//! Extended unmodified Antigravity CLI (`agy`) wrapper APIs:
//! - Saved conversations history (`agy conversations list / compact / clean`)
//! - Extensions management (`agy mcp list/enable/disable`, `agy plugins list/enable/disable`, `agy agents`)
//! - Auth login launcher (`agy acp --login` in OS terminal) & Remote Control (`agy remote-control status/start/stop`)
//! - Fast repo `@file` search and live `Files Changed` unified git diff for Antigravity Chat.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::state::AppState;
use crate::util;

static RE_ANSI: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\x07]*\x07").unwrap());
static RE_CONV_SUMMARY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"Saved conversations:\s*(\d+)\s*\(total\s*([^)]+)\)").unwrap());
static RE_CONV_ROW: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^([a-zA-Z0-9_-]{8,})\s+([0-9.]+\s*(?:B|KB|MB|GB|TB))\s+(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2})\s+(\S+)\s*(.*)$")
        .unwrap()
});
static RE_MCP_ROW: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(\S+)\s{2,}(\S+)\s{2,}(\S+)\s{2,}(.+)$").unwrap());
static RE_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"https?://[^\s]+").unwrap());

fn strip_ansi(raw: &str) -> String {
    RE_ANSI.replace_all(raw, "").to_string()
}

fn resolve_agy_bin(state: &AppState) -> Result<String> {
    let settings = state.current_settings();
    if let Some(p) = util::discover_agy_bin(&settings.agy_bin) {
        return Ok(util::path_str(&p));
    }
    bail!("Không tìm thấy Antigravity CLI (`agy`) trong PATH. Hãy cài đặt hoặc cấu hình đường dẫn `agy` trong Cài đặt.")
}

fn run_agy_cli(state: &AppState, args: &[&str]) -> Result<(bool, String, String)> {
    let bin = resolve_agy_bin(state)?;
    let mut cmd = Command::new(&bin);
    util::no_window(&mut cmd);
    let mut child = cmd
        .args(args)
        .env("PATH", util::augmented_path_env())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| anyhow!("Không chạy được `{bin} {}`: {e}", args.join(" ")))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || -> Vec<u8> {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe {
            let _ = std::io::Read::read_to_end(&mut r, &mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || -> Vec<u8> {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe {
            let _ = std::io::Read::read_to_end(&mut r, &mut buf);
        }
        buf
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    bail!("Lệnh `{bin} {}` quá thời gian (15s).", args.join(" "));
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Err(e) => bail!("Lỗi chờ `{bin} {}`: {e}", args.join(" ")),
        }
    };

    let raw_out = out_handle.join().unwrap_or_default();
    let raw_err = err_handle.join().unwrap_or_default();
    let stdout = strip_ansi(&String::from_utf8_lossy(&raw_out));
    let stderr = strip_ansi(&String::from_utf8_lossy(&raw_err));
    Ok((status.success(), stdout, stderr))
}

fn validate_safe_token(raw: &str, label: &str) -> Result<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 128 {
        bail!("{label} không hợp lệ.");
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/'))
    {
        bail!("{label} chứa ký tự không được phép.");
    }
    Ok(s.to_string())
}

// ============================================================================
// 1. Saved Conversations (`agy conversations list / compact / clean`)
// ============================================================================

pub fn parse_conversations_list_output(raw: &str) -> Value {
    let clean = strip_ansi(raw);
    let mut total_count: usize = 0;
    let mut total_size = String::new();
    let mut items: Vec<Value> = Vec::new();

    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("ID ") || trimmed.starts_with("ID\t") {
            continue;
        }
        if let Some(cap) = RE_CONV_SUMMARY.captures(trimmed) {
            total_count = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            total_size = cap.get(2).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
            continue;
        }
        if let Some(cap) = RE_CONV_ROW.captures(trimmed) {
            let id = cap.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            let size = cap.get(2).map(|m| m.as_str()).unwrap_or("").to_string();
            let modified = cap.get(3).map(|m| m.as_str()).unwrap_or("").to_string();
            let status = cap.get(4).map(|m| m.as_str()).unwrap_or("idle").to_string();
            let title = cap.get(5).map(|m| m.as_str().trim()).unwrap_or("").to_string();
            items.push(json!({
                "id": id,
                "size": size,
                "modified": modified,
                "status": status,
                "title": if title.is_empty() { id.clone() } else { title },
            }));
        }
    }

    if total_count == 0 && !items.is_empty() {
        total_count = items.len();
    }

    json!({
        "ok": true,
        "totalCount": total_count,
        "totalSize": total_size,
        "conversations": items,
    })
}

pub fn list_conversations(state: &AppState, limit: usize, sort: &str) -> Result<Value> {
    let limit_s = limit.min(200).to_string();
    let sort_val = if sort == "size" { "size" } else { "age" };
    let (ok, stdout, stderr) = run_agy_cli(
        state,
        &["conversations", "list", "--limit", &limit_s, "--sort", sort_val],
    )?;
    if !ok && stdout.trim().is_empty() {
        bail!("{}", if stderr.trim().is_empty() { "Không thể liệt kê danh sách phiên Antigravity." } else { stderr.trim() });
    }
    Ok(parse_conversations_list_output(&stdout))
}

pub fn compact_conversations(state: &AppState, ids: &[String]) -> Result<Value> {
    let mut args: Vec<String> = vec!["conversations".into(), "compact".into(), "--yes".into()];
    for id in ids {
        args.push(validate_safe_token(id, "Conversation ID")?);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (ok, stdout, stderr) = run_agy_cli(state, &refs)?;
    if !ok {
        bail!("{}", if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() });
    }
    Ok(json!({
        "ok": true,
        "output": stdout.trim(),
        "stderr": stderr.trim(),
    }))
}

pub fn clean_conversations(
    state: &AppState,
    ids: &[String],
    older_than: &str,
    keep_recent: Option<usize>,
) -> Result<Value> {
    let mut args: Vec<String> = vec!["conversations".into(), "clean".into(), "--yes".into()];
    if !older_than.trim().is_empty() {
        args.push("--older-than".into());
        args.push(validate_safe_token(older_than, "olderThan")?);
    }
    if let Some(kr) = keep_recent {
        args.push("--keep-recent".into());
        args.push(kr.to_string());
    }
    for id in ids {
        args.push(validate_safe_token(id, "Conversation ID")?);
    }
    if ids.is_empty() && older_than.trim().is_empty() && keep_recent.is_none() {
        bail!("Hãy chọn ít nhất 1 phiên hoặc nhập điều kiện thời gian để dọn dẹp.");
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (ok, stdout, stderr) = run_agy_cli(state, &refs)?;
    if !ok {
        bail!("{}", if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() });
    }
    Ok(json!({
        "ok": true,
        "output": stdout.trim(),
        "stderr": stderr.trim(),
    }))
}

// ============================================================================
// 2. Extensions Management (`agy mcp`, `agy plugins`, `agy agents`)
// ============================================================================

pub fn parse_mcp_list_output(raw: &str) -> Vec<Value> {
    let clean = strip_ansi(raw);
    let mut out = Vec::new();
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("NAME ")
            || trimmed.starts_with("NAME\t")
            || trimmed.starts_with("No MCP")
        {
            continue;
        }
        // Try tab-separated first (piped CLI), fallback to 2+ spaces
        let cols: Vec<&str> = if trimmed.contains('\t') {
            trimmed.split('\t').map(str::trim).filter(|s| !s.is_empty()).collect()
        } else if let Some(cap) = RE_MCP_ROW.captures(trimmed) {
            vec![
                cap.get(1).map(|m| m.as_str()).unwrap_or(""),
                cap.get(2).map(|m| m.as_str()).unwrap_or(""),
                cap.get(3).map(|m| m.as_str()).unwrap_or(""),
                cap.get(4).map(|m| m.as_str()).unwrap_or(""),
            ]
        } else {
            continue;
        };
        if cols.len() >= 3 {
            let name = cols[0];
            let transport = cols[1];
            let status = cols[2];
            let target = cols.get(3).copied().unwrap_or("");
            out.push(json!({
                "name": name,
                "type": transport,
                "status": status,
                "enabled": status.eq_ignore_ascii_case("enabled"),
                "target": target,
            }));
        }
    }
    out
}

pub fn parse_agents_list_output(raw: &str) -> Vec<String> {
    let clean = strip_ansi(raw);
    let mut out = Vec::new();
    for line in clean.lines() {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if trimmed.is_empty()
            || trimmed.to_ascii_lowercase().starts_with("available agents")
            || trimmed.to_ascii_lowercase().starts_with("no agents")
        {
            continue;
        }
        let token = trimmed.split_whitespace().next().unwrap_or("");
        if !token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
            out.push(token.to_string());
        }
    }
    out
}

pub fn list_extensions(state: &AppState) -> Result<Value> {
    let (_, mcp_out, _) = run_agy_cli(state, &["mcp", "list"]).unwrap_or((false, String::new(), String::new()));
    let (_, plug_out, _) = run_agy_cli(state, &["plugins", "list", "--json"]).unwrap_or((false, String::new(), String::new()));
    let (_, agents_out, _) = run_agy_cli(state, &["agents"]).unwrap_or((false, String::new(), String::new()));

    let mcp_servers = parse_mcp_list_output(&mcp_out);
    let plugins: Value = serde_json::from_str::<Value>(plug_out.trim())
        .ok()
        .filter(|v| v.is_array())
        .unwrap_or_else(|| json!([]));
    let agents = parse_agents_list_output(&agents_out);
    let active_agent = state.current_settings().agy_agent;

    Ok(json!({
        "ok": true,
        "mcpServers": mcp_servers,
        "plugins": plugins,
        "agents": agents,
        "selectedAgent": active_agent,
    }))
}

pub fn toggle_mcp(state: &AppState, name: &str, enable: bool) -> Result<Value> {
    let clean_name = validate_safe_token(name, "MCP server name")?;
    let action = if enable { "enable" } else { "disable" };
    let (ok, stdout, stderr) = run_agy_cli(state, &["mcp", action, &clean_name])?;
    if !ok {
        bail!("{}", if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() });
    }
    Ok(json!({ "ok": true, "name": clean_name, "enabled": enable, "output": stdout.trim() }))
}

pub fn toggle_plugin(state: &AppState, name: &str, enable: bool) -> Result<Value> {
    let clean_name = validate_safe_token(name, "Plugin name")?;
    let action = if enable { "enable" } else { "disable" };
    let (ok, stdout, stderr) = run_agy_cli(state, &["plugins", action, &clean_name])?;
    if !ok {
        bail!("{}", if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() });
    }
    state.acp_manager.invalidate_caps_cache();
    Ok(json!({ "ok": true, "name": clean_name, "enabled": enable, "output": stdout.trim() }))
}

// ============================================================================
// 3. Auth Login (`agy acp --login`) & Remote Control (`agy remote-control`)
// ============================================================================

pub fn parse_remote_control_status(raw: &str) -> Value {
    let clean = strip_ansi(raw);
    let low = clean.to_ascii_lowercase();
    let running = low.contains("running") && !low.contains("not running") && !low.contains("stopped");
    let mut instance_name = String::new();
    for line in clean.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Instance name:") {
            let v = rest.trim();
            if !v.to_ascii_lowercase().starts_with("not assigned") {
                instance_name = v.to_string();
            }
        }
    }
    let url = RE_URL.find(&clean).map(|m| m.as_str().to_string()).unwrap_or_default();
    json!({
        "ok": true,
        "running": running,
        "instanceName": instance_name,
        "url": url,
        "raw": clean.trim(),
    })
}

pub fn get_remote_control_status(state: &AppState) -> Result<Value> {
    let (_, stdout, stderr) = run_agy_cli(state, &["remote-control", "status"])?;
    let combined = format!("{stdout}\n{stderr}");
    Ok(parse_remote_control_status(&combined))
}

pub fn set_remote_control(state: &AppState, action: &str) -> Result<Value> {
    let sub = match action.trim() {
        "start" => "start",
        "stop" => "stop",
        _ => bail!("Hành động remote-control chỉ hỗ trợ `start` hoặc `stop`."),
    };
    let (ok, stdout, stderr) = run_agy_cli(state, &["remote-control", sub])?;
    if !ok {
        let err_msg = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        bail!("{}", if err_msg.is_empty() { "Lệnh remote-control thất bại." } else { err_msg });
    }
    let mut st = get_remote_control_status(state).unwrap_or_else(|_| json!({ "ok": true }));
    if let Some(obj) = st.as_object_mut() {
        obj.insert("actionOutput".into(), json!(stdout.trim()));
    }
    Ok(st)
}

pub fn launch_agy_login_terminal(state: &AppState) -> Result<Value> {
    let bin = resolve_agy_bin(state)?;
    #[cfg(target_os = "macos")]
    {
        let escaped = bin.replace('\'', "'\\''");
        let cmd_str = format!("'{escaped}' acp --login");
        let apple_script = format!(
            "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
            cmd_str.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let out = Command::new("osascript")
            .args(["-e", &apple_script])
            .output()?;
        if !out.status.success() {
            bail!(
                "Không thể mở Terminal để chạy `agy acp --login`: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        return Ok(json!({
            "ok": true,
            "launched": true,
            "message": "Đã mở Terminal chạy `agy acp --login`. Hãy hoàn tất đăng nhập Google trong cửa sổ Terminal rồi bấm Làm mới.",
        }));
    }
    #[cfg(target_os = "windows")]
    {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "cmd", "/K", &format!("\"{bin}\" acp --login")]);
        c.spawn()?;
        return Ok(json!({
            "ok": true,
            "launched": true,
            "message": "Đã mở cửa sổ Command Prompt chạy `agy acp --login`.",
        }));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        bail!("Hãy chạy `{bin} acp --login` trong Terminal trên máy Linux để đăng nhập Google.");
    }
}

// ============================================================================
// 4. Live `Files Changed` Diff for Chat (Repo file search lives in `repo_index.rs`)
// ============================================================================

fn run_git(repo_root: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("git");
    util::no_window(&mut cmd);
    let out = cmd
        .args(["-c", "core.quotepath=false", "--literal-pathspecs"])
        .args(args)
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn get_repo_changed_files_diff(
    repo_root: &Path,
    target_file: Option<&str>,
    include_diff: bool,
) -> Result<Value> {
    if !repo_root.is_dir() {
        return Ok(json!({ "ok": true, "files": [], "selectedFile": null, "diff": "" }));
    }

    let status_out = run_git(repo_root, &["status", "--porcelain=v1", "-uall"]).unwrap_or_default();
    let numstat_unstaged = run_git(repo_root, &["diff", "--numstat"]).unwrap_or_default();
    let numstat_staged = run_git(repo_root, &["diff", "--cached", "--numstat"]).unwrap_or_default();

    let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
    for src in [&numstat_unstaged, &numstat_staged] {
        for line in src.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 3 {
                let add = parts[0].trim().parse::<usize>().unwrap_or(0);
                let del = parts[1].trim().parse::<usize>().unwrap_or(0);
                let path = parts[2].trim().replace('\\', "/");
                let e = stats.entry(path).or_insert((0, 0));
                e.0 += add;
                e.1 += del;
            }
        }
    }

    let mut files: Vec<Value> = Vec::new();
    let mut file_statuses: HashMap<String, String> = HashMap::new();
    for line in status_out.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let mut p = line[3..].trim();
        if let Some((_, right)) = p.split_once(" -> ") {
            p = right.trim();
        }
        let rel = p.trim_matches('"').replace('\\', "/");
        if rel.is_empty() {
            continue;
        }
        let kind = if code == "??" {
            "untracked"
        } else if code.contains('D') {
            "deleted"
        } else if code.contains('A') {
            "added"
        } else if code.contains('R') {
            "renamed"
        } else {
            "modified"
        };
        let (mut add, del) = stats.get(&rel).copied().unwrap_or((0, 0));
        if kind == "untracked" && add == 0 {
            if let Ok(content) = std::fs::read_to_string(repo_root.join(&rel)) {
                add = content.lines().count();
            }
        }
        file_statuses.insert(rel.clone(), kind.into());
        files.push(json!({
            "relPath": rel,
            "status": kind,
            "additions": add,
            "deletions": del,
        }));
    }

    let selected = target_file
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.replace('\\', "/"))
        .or_else(|| files.first().and_then(|v| v.get("relPath").and_then(Value::as_str).map(String::from)));

    let mut diff_text = String::new();
    if include_diff {
    if let Some(ref sel) = selected {
        let is_untracked = file_statuses.get(sel).map(|s| s == "untracked").unwrap_or(false);
        if is_untracked {
            let full_path = repo_root.join(sel);
            if let Ok(raw) = std::fs::read_to_string(&full_path) {
                let mut lines: Vec<String> = vec![
                    format!("--- /dev/null"),
                    format!("+++ b/{sel}"),
                    format!("@@ -0,0 +1,{} @@", raw.lines().count()),
                ];
                for l in raw.lines().take(240) {
                    lines.push(format!("+{l}"));
                }
                if raw.lines().count() > 240 {
                    lines.push("... (rút gọn vì file dài >240 dòng)".into());
                }
                diff_text = lines.join("\n");
            }
        } else {
            // Try diff against HEAD first (covers both staged + unstaged cleanly)
            let d = run_git(repo_root, &["diff", "HEAD", "--", sel])
                .filter(|s| !s.trim().is_empty())
                .or_else(|| run_git(repo_root, &["diff", "--", sel]))
                .unwrap_or_default();
            diff_text = if d.len() > 24_000 {
                let mut end = 24_000;
                while end > 0 && !d.is_char_boundary(end) {
                    end -= 1;
                }
                format!("{}\n... (diff được rút gọn ở 24KB)", &d[..end])
            } else {
                d
            };
        }
    }
    }

    Ok(json!({
        "ok": true,
        "files": files,
        "selectedFile": selected,
        "diff": diff_text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_agy_conversations_mcp_agents_and_remote_control() {
        let conv_raw = r#"Saved conversations: 84 (total 147.5 MB)

ID                                    SIZE     MODIFIED          STATUS  TITLE
4b9bf604-ba50-4b5a-a2f6-f033d8a7700e  23.4 MB  2026-12-04 14:33  idle    <task mode="code" feature="Test">
ead4ab5d-5924-42fe-ad91-d258db1ce63d  10.0 MB  2026-12-04 14:11  running Fix payment flow
"#;
        let parsed = parse_conversations_list_output(conv_raw);
        assert_eq!(parsed["totalCount"], 84);
        assert_eq!(parsed["totalSize"], "147.5 MB");
        let list = parsed["conversations"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["id"], "4b9bf604-ba50-4b5a-a2f6-f033d8a7700e");
        assert_eq!(list[1]["status"], "running");

        let mcp_raw = "NAME        TYPE   STATUS   COMMAND/URL\ntlgp-tools  stdio  enabled  uv run --directory /Users/ait/tlgp-tools tlgp-mcp\n";
        let mcps = parse_mcp_list_output(mcp_raw);
        assert_eq!(mcps.len(), 1);
        assert_eq!(mcps[0]["name"], "tlgp-tools");
        assert_eq!(mcps[0]["enabled"], true);

        let agents = parse_agents_list_output("Available agents:\nfirestore-rules-author\n");
        assert_eq!(agents, vec!["firestore-rules-author"]);

        let rc_stopped = parse_remote_control_status("Daemon status: not running\nInstance name: not assigned yet");
        assert_eq!(rc_stopped["running"], false);

        let rc_running = parse_remote_control_status("Daemon status: running\nInstance name: macbook-pro\nURL: https://antigravity.google/rc/abc");
        assert_eq!(rc_running["running"], true);
        assert_eq!(rc_running["instanceName"], "macbook-pro");
        assert_eq!(rc_running["url"], "https://antigravity.google/rc/abc");
    }
}
