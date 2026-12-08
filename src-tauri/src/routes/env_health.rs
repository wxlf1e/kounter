//! Environment preflight diagnostics (`GET /api/env-check`).

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use crate::util::{self, path_str};

pub(crate) fn probe_cmd_version(bin: &Path, args: &[&str]) -> String {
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

fn probe_localhost_tcp(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok()
}

pub(crate) fn run_environment_health_check(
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
        "label": format!("Figma Plugin & MCP Bridge (:{bridge_port})"),
        "status": if bridge_online { "ok" } else { "missing" },
        "detail": if bridge_online { format!("http://127.0.0.1:{bridge_port}") } else { bridge_error.to_string() },
        "hint": if bridge_online {
            "Figma Desktop plugin và Antigravity MCP đều có thể kết nối trực tiếp"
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
        "hint": if git_bin.is_some() { "Dùng cho Đóng gói VDI, Checkpoint và nhánh TLGP" } else { "Cài đặt Xcode Command Line Tools: xcode-select --install" },
        "fixCommand": if git_bin.is_some() { Value::Null } else { json!("xcode-select --install") },
    }));

    // 4. Node.js
    let node_bin = util::resolve_bin_in_path("node");
    checks.push(json!({
        "id": "node",
        "label": "Node.js",
        "status": if node_bin.is_some() { "ok" } else { "warn" },
        "detail": node_bin.as_ref().map(|p| format!("{} ({})", probe_cmd_version(p, &["-v"]), path_str(p))).unwrap_or_else(|| "Không tìm thấy node".into()),
        "hint": if node_bin.is_some() { "Sẵn sàng cho VDI self-test, MCP server và chụp ảnh live" } else { "Cần Node.js (>=18) cho VDI packager và kounter_studio MCP" },
        "fixCommand": if node_bin.is_some() { Value::Null } else { json!("brew install node") },
    }));

    // 5. Stack-aware Compiler / Type-Check probe (Angular ngc, tsc, svelte-check, dart, cargo)
    let stack = crate::stack_profile::detect_stack_profile(eff_repo);
    let ngc_bin_name = if cfg!(windows) { "ngc.cmd" } else { "ngc" };
    let tsc_bin_name = if cfg!(windows) { "tsc.cmd" } else { "tsc" };
    let svelte_bin_name = if cfg!(windows) { "svelte-check.cmd" } else { "svelte-check" };
    let ngc_path = eff_repo.join("node_modules/.bin").join(ngc_bin_name);
    let tsc_path = eff_repo.join("node_modules/.bin").join(tsc_bin_name);
    let svelte_path = eff_repo.join("node_modules/.bin").join(svelte_bin_name);
    let has_pkg_json = repo_ok && eff_repo.join("package.json").is_file();
    let (ngc_status, ngc_detail, ngc_hint, ngc_fix) = if !repo_ok {
        ("warn", "Chưa có repo để kiểm tra".to_string(), "Chọn repo mặc định để tự nhận diện stack và bộ kiểm tra kiểu (ngc / tsc / dart / cargo)", None)
    } else if stack.id == "flutter" {
        if let Some(dart) = util::resolve_bin_in_path("dart").or_else(|| util::resolve_bin_in_path("flutter")) {
            ("ok", format!("{} ({})", stack.label, path_str(&dart)), "Sẵn sàng chạy `dart analyze` kiểm tra kiểu Flutter/Dart", None)
        } else {
            ("missing", "Không tìm thấy dart / flutter CLI".to_string(), "Cài Flutter SDK và thêm vào PATH", None)
        }
    } else if stack.id == "rust" {
        if let Some(cargo) = util::resolve_bin_in_path("cargo") {
            ("ok", format!("{} ({})", stack.label, path_str(&cargo)), "Sẵn sàng chạy `cargo check` kiểm tra biên dịch Rust", None)
        } else {
            ("missing", "Không tìm thấy cargo CLI".to_string(), "Cài Rust toolchain (rustup)", None)
        }
    } else if stack.id == "svelte" && svelte_path.is_file() {
        ("ok", format!("Svelte · {}", path_str(&svelte_path)), "Sẵn sàng chạy `svelte-check` kiểm tra Svelte & TypeScript", None)
    } else if ngc_path.is_file() {
        ("ok", format!("{} · {}", stack.label, path_str(&ngc_path)), "Sẵn sàng chạy Fast Type-Check & Auto-Heal sau khi sửa bug", None)
    } else if tsc_path.is_file() {
        ("ok", format!("{} · {}", stack.label, path_str(&tsc_path)), "Sẵn sàng chạy TypeScript Type-Check & Auto-Heal", None)
    } else if !has_pkg_json {
        ("ok", format!("Stack: {}", stack.label), "Dự án không dùng TypeScript/Node compiler", None)
    } else if stack.id == "node" {
        ("ok", "Node.js (không dùng TypeScript)".to_string(), "Dự án JavaScript thuần — bỏ qua bước tsc", None)
    } else {
        ("missing", format!("Thiếu compiler cho {} (node_modules/.bin)", stack.label), "Cài dependencies trong repo để bật tự kiểm tra kiểu sau khi sửa bug", Some("npm ci"))
    };
    checks.push(json!({
        "id": "ngc",
        "label": stack.typecheck_label,
        "status": ngc_status,
        "detail": ngc_detail,
        "hint": ngc_hint,
        "fixCommand": ngc_fix,
    }));

    // 6. AI Coding Agent CLI (Multi-Agent: agy / claude / codex / gemini / custom)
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
            "Sẵn sàng kết nối với Antigravity / AI Agent CLI"
        } else {
            "Cài agy hoặc dùng plugin MCP kounter_studio trực tiếp trong Antigravity IDE"
        },
    }));

    // 7. Google Chrome / Chromium + CDP port 9222 probe
    let chrome_bin = util::discover_chrome_bin();
    let cdp_up = chrome_bin.is_some() && probe_localhost_tcp(9222);
    checks.push(json!({
        "id": "chrome",
        "label": "Chrome / Chromium & CDP (:9222)",
        "status": if chrome_bin.is_some() { "ok" } else { "warn" },
        "detail": match (&chrome_bin, cdp_up) {
            (Some(p), true) => format!("CDP (:9222) đang lắng nghe · {}", path_str(p)),
            (Some(p), false) => format!("{} (CDP :9222 chưa bật)", path_str(p)),
            (None, _) => "Không tìm thấy Chrome/Chromium".into(),
        },
        "hint": if cdp_up {
            "Sẵn sàng soi Live CSS Audit & chụp Live App không cần khởi động lại"
        } else if chrome_bin.is_some() {
            "Chrome đã sẵn sàng; Live Audit / TLGP sẽ tự mở trình duyệt CDP khi cần"
        } else {
            "Tùy chọn — cài Google Chrome để bật Soi Live CSS Audit & chụp Live App"
        },
    }));

    // 8. TLGP Engine (100% Native Rust — zero Python/Pillow/python-docx required!)
    checks.push(json!({
        "id": "python",
        "label": "TLGP Engine (Native Rust)",
        "status": "ok",
        "detail": "Built-in tlgp-engine (0 Python — PNG, .docx, Google Docs, Git Delta)",
        "hint": "Tạo ảnh khung đỏ, biên dịch .docx, phân tích Git Delta và đẩy Google Docs chạy native 100% bằng Rust",
        "fixCommand": Value::Null,
    }));

    // 9. Google Docs CLI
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

    // 10. Antigravity MCP Plugin (`kounter_studio`) sync check
    let installed_dir = dirs::home_dir()
        .map(|h| h.join(".gemini/config/plugins/kounter"))
        .unwrap_or_default();
    let installed_manifest = installed_dir.join("plugin.json");
    let installed_server = installed_dir.join("server/kounter-mcp.mjs");
    let src_dir = if repo_ok {
        let candidate = eff_repo.join("figma-agy-studio-rs/mcp-plugin");
        if candidate.is_dir() {
            Some(candidate)
        } else {
            None
        }
    } else {
        None
    };
    let sync_cmd = src_dir
        .as_ref()
        .and_then(|_| eff_repo.join("figma-agy-studio-rs/scripts/sync-mcp-plugin.sh").is_file().then(|| {
            format!(
                "bash \"{}\"",
                path_str(&eff_repo.join("figma-agy-studio-rs/scripts/sync-mcp-plugin.sh"))
            )
        }))
        .unwrap_or_else(|| "bash figma-agy-studio-rs/scripts/sync-mcp-plugin.sh".to_string());

    let (mcp_status, mcp_detail, mcp_hint, mcp_fix) = if !installed_manifest.is_file() || !installed_server.is_file() {
        (
            "warn",
            format!("Chưa đồng bộ ({})", path_str(&installed_dir)),
            "Đồng bộ plugin kounter_studio để chat trực tiếp từ Antigravity IDE mà không spawn nested agent",
            Some(sync_cmd),
        )
    } else if let Some(ref sd) = src_dir {
        let src_server = sd.join("server/kounter-mcp.mjs");
        let inst_len = std::fs::metadata(&installed_server).map(|m| m.len()).unwrap_or(0);
        let src_len = std::fs::metadata(&src_server).map(|m| m.len()).unwrap_or(0);
        if src_len > 0 && inst_len != src_len {
            (
                "warn",
                format!("Lệch phiên bản ({inst_len}B đã cài vs {src_len}B mã nguồn)"),
                "Bản plugin Antigravity đã cài cũ hơn repo — cần chạy lại script đồng bộ",
                Some(sync_cmd),
            )
        } else {
            (
                "ok",
                format!("Đã đồng bộ ({})", path_str(&installed_server)),
                "Antigravity IDE kết nối thẳng Kounter qua 15 MCP tools",
                None,
            )
        }
    } else {
        (
            "ok",
            format!("Đã cài ({})", path_str(&installed_server)),
            "Antigravity IDE kết nối thẳng Kounter qua 15 MCP tools",
            None,
        )
    };
    checks.push(json!({
        "id": "mcp_plugin",
        "label": "Antigravity MCP Plugin (kounter_studio)",
        "status": mcp_status,
        "detail": mcp_detail,
        "hint": mcp_hint,
        "fixCommand": mcp_fix,
    }));

    let ready_count = checks.iter().filter(|c| c["status"] == "ok").count();
    let missing_count = checks.iter().filter(|c| c["status"] == "missing").count();
    json!({
        "ok": true,
        "readyCount": ready_count,
        "totalCount": checks.len(),
        "missingCount": missing_count,
        "stackProfile": stack,
        "checks": checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppSettings;

    #[test]
    fn env_health_reports_ten_checks_with_valid_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let settings = AppSettings::default();
        let report = run_environment_health_check(&settings, tmp.path(), true, 4789, "");
        assert_eq!(report["ok"], true);
        let checks = report["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 10);
        let ids: Vec<&str> = checks.iter().filter_map(|c| c["id"].as_str()).collect();
        for expected in [
            "repo",
            "bridge",
            "git",
            "node",
            "ngc",
            "agy",
            "chrome",
            "python",
            "gdocs",
            "mcp_plugin",
        ] {
            assert!(ids.contains(&expected), "missing check id: {expected}");
        }
        assert_eq!(report["totalCount"].as_u64().unwrap() as usize, checks.len());
    }
}
