use std::collections::HashSet;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::util;

pub const LIVE_CHROME_PORT: u16 = 9229;

const LIVE_PARITY_CDP_MJS: &str = include_str!("scripts/live_parity_cdp.mjs");

static RE_HEX6: Lazy<Regex> = Lazy::new(|| Regex::new(r"#([0-9a-fA-F]{6})\b").unwrap());
static RE_HEX3: Lazy<Regex> = Lazy::new(|| Regex::new(r"#([0-9a-fA-F]{3})\b").unwrap());
static RE_RGB: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*,\s*([0-9.]+))?\s*\)").unwrap()
});
static RE_PX: Lazy<Regex> = Lazy::new(|| Regex::new(r"([0-9]+(?:\.[0-9]+)?)\s*px").unwrap());
static RE_MOCK_VALUE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:\d[\d.,/\-\s:%đvnd]*|\d{1,2}/\d{1,2}/\d{2,4}.*|[A-Z]{1,4}\d{2,}.*|\.{2,}|-|–|—)$").unwrap()
});

fn kounter_home_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kounter")
}

pub fn live_chrome_profile_dir() -> PathBuf {
    kounter_home_dir().join("live-chrome-profile")
}

pub fn main_chrome_port_file_path() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    #[cfg(target_os = "macos")]
    {
        return Some(home.join("Library/Application Support/Google/Chrome/DevToolsActivePort"));
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"));
        return Some(base.join("Google/Chrome/User Data/DevToolsActivePort"));
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        return Some(home.join(".config/google-chrome/DevToolsActivePort"));
    }
}

fn parse_devtools_active_port_content(raw: &str) -> Option<(u16, String)> {
    let mut lines = raw.lines().map(str::trim).filter(|l| !l.is_empty());
    let port: u16 = lines.next()?.parse().ok()?;
    let ws_path = lines.next()?.to_string();
    if port == 0 || !ws_path.starts_with('/') {
        return None;
    }
    Some((port, ws_path))
}

fn is_tcp_port_open(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(160)).is_ok()
}

fn detect_main_chrome_endpoint() -> Option<(u16, PathBuf)> {
    let path = main_chrome_port_file_path()?;
    let raw = std::fs::read_to_string(&path).ok()?;
    let (port, _) = parse_devtools_active_port_content(&raw)?;
    if is_tcp_port_open(port) {
        Some((port, path))
    } else {
        None
    }
}

fn detect_http_or_https(port: u16) -> Option<String> {
    use std::io::{Read, Write};
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(160)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(260)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let req = format!("HEAD / HTTP/1.0\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return Some(format!("http://localhost:{port}"));
    }
    let mut buf = [0u8; 32];
    match stream.read(&mut buf) {
        // Plain HTTP dev server replies with "HTTP/1.x ..."
        Ok(n) if n >= 5 && buf[..n].starts_with(b"HTTP/") => Some(format!("http://localhost:{port}")),
        // TLS/SSL dev server (e.g. `ng serve --ssl`) either drops plain HTTP (n == 0) or sends a TLS alert (0x15)
        Ok(0) => Some(format!("https://localhost:{port}")),
        Ok(n) if n > 0 && buf[0] == 0x15 => Some(format!("https://localhost:{port}")),
        _ => Some(format!("https://localhost:{port}")),
    }
}

pub fn detect_local_dev_server() -> Option<(u16, String)> {
    for port in [4200u16, 3000u16, 5173u16, 4201u16] {
        if let Some(url) = detect_http_or_https(port) {
            return Some((port, url));
        }
    }
    None
}

fn ensure_cdp_script() -> Result<PathBuf> {
    let dir = kounter_home_dir().join("scripts");
    std::fs::create_dir_all(&dir)?;
    let script_path = dir.join("live_parity_cdp.mjs");
    let needs_write = match std::fs::read_to_string(&script_path) {
        Ok(existing) => existing != LIVE_PARITY_CDP_MJS,
        Err(_) => true,
    };
    if needs_write {
        std::fs::write(&script_path, LIVE_PARITY_CDP_MJS)?;
    }
    Ok(script_path)
}

fn discover_node_bin() -> Result<PathBuf> {
    let path_env = util::augmented_path_env();
    for dir in path_env.split(':').filter(|s| !s.is_empty()) {
        let cand = PathBuf::from(dir).join("node");
        if cand.is_file() {
            return Ok(cand);
        }
    }
    bail!("Không tìm thấy `node` (Node.js >= 22) trên máy để chạy Chrome CDP Soi Live App.")
}

fn filter_page_tabs(raw: &Value) -> Vec<Value> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter(|t| {
            let is_page = t.get("type").and_then(Value::as_str) == Some("page");
            let url = t.get("url").and_then(Value::as_str).unwrap_or("");
            is_page
                && !url.starts_with("devtools://")
                && !url.starts_with("chrome-extension://")
        })
        .map(|t| {
            json!({
                "id": t.get("id").and_then(Value::as_str).unwrap_or(""),
                "title": t.get("title").and_then(Value::as_str).unwrap_or("Tab"),
                "url": t.get("url").and_then(Value::as_str).unwrap_or(""),
            })
        })
        .collect()
}

/// Probe Chrome connectivity:
/// 1. User's ALREADY SIGNED-IN Google Chrome via `DevToolsActivePort` (Chrome 144+ `chrome://inspect/#remote-debugging`)
/// 2. Kounter's dedicated persistent Chrome (:9229)
/// 3. Local Dev Server port (4200 / 3000 / 5173)
pub async fn get_live_chrome_status(probe_main_tabs: bool) -> Value {
    let profile = live_chrome_profile_dir();
    let main_info = tokio::task::spawn_blocking(detect_main_chrome_endpoint)
        .await
        .ok()
        .flatten();
    let dev_server = tokio::task::spawn_blocking(detect_local_dev_server)
        .await
        .ok()
        .flatten();
    let dev_running = dev_server.is_some();
    let dev_port = dev_server.as_ref().map(|(p, _)| *p);
    let dev_url = dev_server.as_ref().map(|(_, u)| u.clone()).unwrap_or_default();

    // 1. User's main signed-in Chrome (`DevToolsActivePort`)
    if let Some((main_port, port_file)) = main_info {
        let mut main_tabs: Vec<Value> = Vec::new();
        if probe_main_tabs {
            let pf_str = port_file.to_string_lossy().to_string();
            if let Ok(Ok(res)) = tokio::task::spawn_blocking(move || {
                run_cdp_job(
                    json!({ "mode": "list-tabs", "mainChromePortFile": pf_str }),
                    8,
                )
            })
            .await
            {
                if let Some(arr) = res.get("tabs").and_then(Value::as_array) {
                    main_tabs = arr.clone();
                }
            }
        }
        return json!({
            "running": true,
            "source": "main-chrome",
            "mainChromeAvailable": true,
            "mainChromePort": main_port,
            "port": main_port,
            "profileDir": profile.to_string_lossy(),
            "hasHeadlessProfile": profile.join("Default").is_dir(),
            "tabs": main_tabs,
            "devServerRunning": dev_running,
            "devServerPort": dev_port,
            "devServerUrl": dev_url,
        });
    }

    // 2. Kounter dedicated persistent Chrome (:9229)
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_millis(650))
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            return json!({
                "running": false,
                "source": "none",
                "mainChromeAvailable": false,
                "port": LIVE_CHROME_PORT,
                "profileDir": profile.to_string_lossy(),
                "hasHeadlessProfile": profile.join("Default").is_dir(),
                "tabs": [],
                "devServerRunning": dev_running,
                "devServerPort": dev_port,
                "devServerUrl": dev_url,
            });
        }
    };
    let url = format!("http://127.0.0.1:{LIVE_CHROME_PORT}/json/list");
    match client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let parsed = resp
                .text()
                .await
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .unwrap_or_else(|| json!([]));
            let tabs = filter_page_tabs(&parsed);
            json!({
                "running": true,
                "source": "kounter-chrome",
                "mainChromeAvailable": false,
                "port": LIVE_CHROME_PORT,
                "profileDir": profile.to_string_lossy(),
                "hasHeadlessProfile": profile.join("Default").is_dir(),
                "tabs": tabs,
                "devServerRunning": dev_running,
                "devServerPort": dev_port,
                "devServerUrl": dev_url,
            })
        }
        _ => json!({
            "running": false,
            "source": "none",
            "mainChromeAvailable": false,
            "port": LIVE_CHROME_PORT,
            "profileDir": profile.to_string_lossy(),
            "hasHeadlessProfile": profile.join("Default").is_dir(),
            "tabs": [],
            "devServerRunning": dev_running,
            "devServerPort": dev_port,
            "devServerUrl": dev_url,
        }),
    }
}

/// Launch a visible, dedicated Chrome window for Kounter with persistent profile & CDP :9229.
/// Fallback option when user prefers not to enable `chrome://inspect/#remote-debugging` on main Chrome,
/// or when setting up the persistent Headless login profile while Main Chrome is running.
pub async fn launch_live_chrome(initial_url: Option<&str>, force_kounter_profile: bool) -> Result<Value> {
    if force_kounter_profile {
        if let Ok(resp) = reqwest::Client::builder()
            .timeout(Duration::from_millis(650))
            .build()
            .map_err(anyhow::Error::from)
            .and_then(|_| Ok(()))
        {
            let _ = resp;
        }
        let client = reqwest::Client::builder().timeout(Duration::from_millis(650)).build()?;
        let url = format!("http://127.0.0.1:{LIVE_CHROME_PORT}/json/list");
        if let Ok(r) = client.get(&url).send().await {
            if r.status().is_success() {
                let parsed = r
                    .text()
                    .await
                    .ok()
                    .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                    .unwrap_or_else(|| json!([]));
                return Ok(json!({
                    "ok": true,
                    "alreadyRunning": true,
                    "running": true,
                    "source": "kounter-chrome",
                    "port": LIVE_CHROME_PORT,
                    "profileDir": live_chrome_profile_dir().to_string_lossy(),
                    "tabs": filter_page_tabs(&parsed),
                }));
            }
        }
    } else {
        let current = get_live_chrome_status(false).await;
        if current.get("running").and_then(Value::as_bool) == Some(true) {
            return Ok(json!({
                "ok": true,
                "alreadyRunning": true,
                "running": true,
                "source": current.get("source").cloned().unwrap_or_else(|| json!("kounter-chrome")),
                "port": current.get("port").cloned().unwrap_or_else(|| json!(LIVE_CHROME_PORT)),
                "profileDir": current.get("profileDir").cloned().unwrap_or(Value::Null),
                "tabs": current.get("tabs").cloned().unwrap_or_else(|| json!([])),
            }));
        }
    }

    let chrome_bin = util::discover_chrome_bin()
        .ok_or_else(|| anyhow!("Không tìm thấy Google Chrome / Chromium trên máy."))?;
    let profile_dir = live_chrome_profile_dir();
    std::fs::create_dir_all(&profile_dir)?;

    let target_url = initial_url
        .map(str::trim)
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .unwrap_or("http://localhost:4200/");

    Command::new(&chrome_bin)
        .args([
            &format!("--remote-debugging-port={LIVE_CHROME_PORT}"),
            &format!("--user-data-dir={}", profile_dir.to_string_lossy()),
            "--no-first-run",
            "--no-default-browser-check",
            "--window-size=1440,960",
            target_url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("Không khởi chạy được Chrome tại {}", chrome_bin.display()))?;

    for _ in 0..24 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let st = get_live_chrome_status(false).await;
        if st.get("running").and_then(Value::as_bool) == Some(true) {
            return Ok(json!({
                "ok": true,
                "alreadyRunning": false,
                "running": true,
                "source": st.get("source").cloned().unwrap_or_else(|| json!("kounter-chrome")),
                "port": st.get("port").cloned().unwrap_or_else(|| json!(LIVE_CHROME_PORT)),
                "profileDir": st.get("profileDir").cloned().unwrap_or(Value::Null),
                "tabs": st.get("tabs").cloned().unwrap_or_else(|| json!([])),
            }));
        }
    }

    Ok(json!({
        "ok": true,
        "alreadyRunning": false,
        "running": false,
        "source": "none",
        "port": LIVE_CHROME_PORT,
        "profileDir": profile_dir.to_string_lossy(),
        "tabs": [],
        "note": "Chrome đang khởi động — đợi 2 giây rồi bấm Kiểm tra lại."
    }))
}

/// Run `live_parity_cdp.mjs` with a JSON job spec and parse JSON output.
pub fn run_cdp_job(mut job: Value, timeout_secs: u64) -> Result<Value> {
    let script_path = ensure_cdp_script()?;
    let node_bin = discover_node_bin()?;
    let chrome_bin = util::discover_chrome_bin()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let main_port_file = main_chrome_port_file_path()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    if let Some(map) = job.as_object_mut() {
        map.entry("cdpPort").or_insert_with(|| json!(LIVE_CHROME_PORT));
        map.entry("chromeBin").or_insert_with(|| json!(chrome_bin));
        map.entry("mainChromePortFile")
            .or_insert_with(|| json!(main_port_file));
        let is_headless = map.get("headlessOnly").and_then(Value::as_bool) == Some(true);
        let is_ephemeral = map.get("ephemeralProfile").and_then(Value::as_bool) == Some(true);
        if is_headless && !is_ephemeral {
            map.entry("headlessProfileDir")
                .or_insert_with(|| json!(live_chrome_profile_dir().to_string_lossy()));
        }
    }

    let tmp_job = std::env::temp_dir().join(format!(
        "kounter-cdp-job-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&tmp_job, serde_json::to_vec(&job)?)?;

    let mut cmd = Command::new(&node_bin);
    util::no_window(&mut cmd);
    let mut child = cmd
        .arg(&script_path)
        .arg("--job")
        .arg(&tmp_job)
        .env("PATH", util::augmented_path_env())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Không chạy được Node CDP tại {}", node_bin.display()))?;

    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(15));
    loop {
        if let Some(status) = child.try_wait()? {
            let output = child.wait_with_output()?;
            let _ = std::fs::remove_file(&tmp_job);
            let stdout_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let stderr_str = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !status.success() {
                let msg = if !stderr_str.is_empty() {
                    stderr_str
                } else if !stdout_str.is_empty() {
                    stdout_str
                } else {
                    "Chụp Live App qua Chrome CDP thất bại.".to_string()
                };
                bail!("{msg}");
            }
            let parsed: Value = serde_json::from_str(&stdout_str).with_context(|| {
                format!("Kết quả từ live_parity_cdp.mjs không phải JSON hợp lệ: {stdout_str}")
            })?;
            return Ok(parsed);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&tmp_job);
            bail!("Quá thời gian chờ ({timeout_secs}s) khi chụp Live App — hãy kiểm tra Chrome hoặc dev server.");
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

/// Decode a data URL or raw base64 PNG/JPEG/WEBP payload and write atomically to `out_path`.
pub fn save_base64_image(data_b64: &str, out_path: &Path) -> Result<usize> {
    let trimmed = data_b64.trim();
    if trimmed.is_empty() {
        bail!("Dữ liệu ảnh trống.");
    }
    let payload = match trimmed.find(",") {
        Some(idx) if trimmed[..idx].starts_with("data:") => &trimmed[idx + 1..],
        _ => trimmed,
    };
    let clean: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean.as_bytes())
        .context("Dữ liệu ảnh base64 không hợp lệ.")?;
    if bytes.len() < 64 {
        bail!("Ảnh tải lên quá nhỏ hoặc bị hỏng.");
    }
    if bytes.len() > 25 * 1024 * 1024 {
        bail!("Ảnh vượt quá giới hạn 25 MB.");
    }
    crate::util::atomic_write_bytes(out_path, &bytes)?;
    Ok(bytes.len())
}

pub fn validate_http_url(url: &str) -> Result<()> {
    let u = url.trim();
    if !(u.starts_with("http://") || u.starts_with("https://")) || u.chars().any(|c| c.is_control()) {
        bail!("URL Live App phải bắt đầu bằng http:// hoặc https://");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Deterministic Figma `design-ir.json` <-> Live DOM `live-dom-audit.json`
// Full-Spectrum CSS Design Spec Parity Engine:
//   Typography (font-family, font-size, font-weight, line-height, color)
//   Spacing & Size (height, padding, gap)
//   Surface & Border (background/gradient, border width+color, border-radius)
//   Elevation (box-shadow)
//   Text Copy (exact match, typo/fuzzy, static missing)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rgba {
    r: u8,
    g: u8,
    b: u8,
    a: f64,
}

impl Rgba {
    fn rgb_distance(self, other: Self) -> f64 {
        let dr = self.r as f64 - other.r as f64;
        let dg = self.g as f64 - other.g as f64;
        let db = self.b as f64 - other.b as f64;
        (dr * dr + dg * dg + db * db).sqrt()
    }

    fn matches(self, other: Self, rgb_tol: f64) -> bool {
        self.rgb_distance(other) <= rgb_tol && (self.a - other.a).abs() <= 0.14
    }

    fn format_css(self) -> String {
        if self.a >= 0.98 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("rgba({}, {}, {}, {:.2})", self.r, self.g, self.b, self.a)
        }
    }
}

/// Strip `/* ... */` comments and recursively unwrap `var(--token, fallback)` into raw CSS values.
fn resolve_css_vars(raw: &str) -> String {
    let mut no_comments = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("/*") {
        no_comments.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("*/") {
            rest = &after[end + 2..];
        } else {
            rest = "";
            break;
        }
    }
    no_comments.push_str(rest);

    let mut cur = no_comments;
    for _ in 0..6 {
        let Some(pos) = cur.find("var(") else {
            break;
        };
        let bytes = cur.as_bytes();
        let mut depth = 0i32;
        let mut comma_pos: Option<usize> = None;
        let mut close_pos: Option<usize> = None;
        let mut idx = pos + 4;
        while idx < bytes.len() {
            match bytes[idx] {
                b'(' => depth += 1,
                b')' => {
                    if depth == 0 {
                        close_pos = Some(idx);
                        break;
                    }
                    depth -= 1;
                }
                b',' if depth == 0 && comma_pos.is_none() => {
                    comma_pos = Some(idx);
                }
                _ => {}
            }
            idx += 1;
        }
        let Some(end) = close_pos else { break };
        let replacement = match comma_pos {
            Some(c) => cur[c + 1..end].trim(),
            None => "",
        };
        let mut next = String::with_capacity(cur.len());
        next.push_str(&cur[..pos]);
        next.push_str(replacement);
        next.push_str(&cur[end + 1..]);
        cur = next;
    }
    cur.trim().to_string()
}

fn parse_css_rgba(raw: &str) -> Option<Rgba> {
    let resolved = resolve_css_vars(raw);
    let trimmed = resolved.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("transparent")
        || trimmed.eq_ignore_ascii_case("none")
    {
        return None;
    }
    if let Some(caps) = RE_RGB.captures(trimmed) {
        let r: u8 = caps.get(1)?.as_str().parse().ok()?;
        let g: u8 = caps.get(2)?.as_str().parse().ok()?;
        let b: u8 = caps.get(3)?.as_str().parse().ok()?;
        let a = caps
            .get(4)
            .and_then(|m| m.as_str().parse::<f64>().ok())
            .unwrap_or(1.0);
        if a <= 0.02 {
            return None;
        }
        return Some(Rgba { r, g, b, a });
    }
    if let Some(caps) = RE_HEX6.captures(trimmed) {
        let h = caps.get(1)?.as_str();
        let r = u8::from_str_radix(&h[0..2], 16).ok()?;
        let g = u8::from_str_radix(&h[2..4], 16).ok()?;
        let b = u8::from_str_radix(&h[4..6], 16).ok()?;
        return Some(Rgba { r, g, b, a: 1.0 });
    }
    if let Some(caps) = RE_HEX3.captures(trimmed) {
        let h = caps.get(1)?.as_str();
        let r = u8::from_str_radix(&h[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&h[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&h[2..3], 16).ok()? * 17;
        return Some(Rgba { r, g, b, a: 1.0 });
    }
    None
}

fn parse_css_px(raw: &str) -> Option<f64> {
    let resolved = resolve_css_vars(raw);
    RE_PX
        .captures(&resolved)?
        .get(1)?
        .as_str()
        .parse::<f64>()
        .ok()
}

fn parse_primary_font_family(raw: &str) -> Option<String> {
    let resolved = resolve_css_vars(raw);
    for part in resolved.split(',') {
        let cleaned = part
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "sans-serif" | "serif" | "monospace" | "system-ui" | "-apple-system" | "blinkmacsystemfont"
        ) {
            continue;
        }
        return Some(cleaned);
    }
    None
}

fn parse_font_weight(raw: &str) -> Option<i32> {
    let resolved = resolve_css_vars(raw);
    let s = resolved.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<i32>() {
        return Some(n);
    }
    match s.as_str() {
        "normal" | "regular" => Some(400),
        "medium" => Some(500),
        "semibold" | "semi-bold" => Some(600),
        "bold" => Some(700),
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct BorderSpec {
    width: f64,
    style: String,
    color: Option<Rgba>,
}

impl BorderSpec {
    fn format_css(&self) -> String {
        let w = format_px_num(self.width);
        let c = self
            .color
            .map(|c| c.format_css())
            .unwrap_or_else(|| "currentColor".into());
        format!("{w}px {} {c}", self.style)
    }
}

fn parse_border(raw: &str) -> Option<BorderSpec> {
    let resolved = resolve_css_vars(raw);
    let lower = resolved.to_ascii_lowercase();
    if lower.is_empty() || lower == "none" || lower.starts_with("0px") || lower == "0" {
        return None;
    }
    let width = parse_css_px(&resolved)?;
    if width <= 0.05 {
        return None;
    }
    let style = if lower.contains("dashed") {
        "dashed".to_string()
    } else if lower.contains("dotted") {
        "dotted".to_string()
    } else {
        "solid".to_string()
    };
    let color = parse_css_rgba(&resolved);
    Some(BorderSpec { width, style, color })
}

#[derive(Clone, Debug)]
struct ShadowLayer {
    inset: bool,
    x: f64,
    y: f64,
    blur: f64,
    spread: f64,
    color: Option<Rgba>,
}

#[derive(Clone, Debug)]
struct ShadowSpec {
    layers: Vec<ShadowLayer>,
}

impl ShadowSpec {
    fn format_short(&self) -> String {
        self.layers
            .iter()
            .take(2)
            .map(|l| {
                let inset = if l.inset { "inset " } else { "" };
                let c = l.color.map(|x| format!(" {}", x.format_css())).unwrap_or_default();
                format!(
                    "{inset}{}px {}px {}px{c}",
                    format_px_num(l.x),
                    format_px_num(l.y),
                    format_px_num(l.blur)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn split_top_level_commas(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = (depth - 1).max(0),
            b',' if depth == 0 => {
                parts.push(s[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    parts
}

fn parse_shadow(raw: &str) -> Option<ShadowSpec> {
    let resolved = resolve_css_vars(raw);
    let trimmed = resolved.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    let mut layers = Vec::new();
    for chunk in split_top_level_commas(trimmed) {
        if chunk.is_empty() || chunk.eq_ignore_ascii_case("none") {
            continue;
        }
        let color = parse_css_rgba(&chunk);
        // Remove rgb()/rgba() before scanning numeric length tokens so color channels aren't mistaken for lengths
        let stripped = RE_RGB.replace_all(&chunk, " ").to_string();
        let inset = stripped
            .split_whitespace()
            .any(|t| t.eq_ignore_ascii_case("inset"));
        let mut nums = Vec::new();
        for tok in stripped.split_whitespace() {
            if tok.starts_with('#') || tok.eq_ignore_ascii_case("inset") {
                continue;
            }
            let num_part = tok.strip_suffix("px").unwrap_or(tok);
            if let Ok(v) = num_part.parse::<f64>() {
                nums.push(v);
            }
        }
        if nums.len() >= 2 {
            layers.push(ShadowLayer {
                inset,
                x: nums[0],
                y: nums[1],
                blur: nums.get(2).copied().unwrap_or(0.0),
                spread: nums.get(3).copied().unwrap_or(0.0),
                color,
            });
        }
    }
    if layers.is_empty() {
        None
    } else {
        Some(ShadowSpec { layers })
    }
}

fn shadows_match(a: &ShadowSpec, b: &ShadowSpec) -> bool {
    if a.layers.len() != b.layers.len() {
        return false;
    }
    for la in &a.layers {
        let matched = b.layers.iter().any(|lb| {
            la.inset == lb.inset
                && (la.x - lb.x).abs() <= 2.0
                && (la.y - lb.y).abs() <= 2.5
                && (la.blur - lb.blur).abs() <= 4.0
                && (la.spread - lb.spread).abs() <= 2.0
                && match (la.color, lb.color) {
                    (Some(ca), Some(cb)) => ca.matches(cb, 24.0),
                    _ => true,
                }
        });
        if !matched {
            return false;
        }
    }
    true
}

fn format_px_num(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v.round())
    } else {
        format!("{:.1}", v)
    }
}

fn format_padding(p: [f64; 4]) -> String {
    let [t, r, b, l] = p;
    if (t - r).abs() < 0.2 && (r - b).abs() < 0.2 && (b - l).abs() < 0.2 {
        format!("{}px", format_px_num(t))
    } else if (t - b).abs() < 0.2 && (l - r).abs() < 0.2 {
        format!("{}px {}px", format_px_num(t), format_px_num(r))
    } else {
        format!(
            "{}px {}px {}px {}px",
            format_px_num(t),
            format_px_num(r),
            format_px_num(b),
            format_px_num(l)
        )
    }
}

fn parse_padding(
    css: Option<&serde_json::Map<String, Value>>,
    layout: Option<&serde_json::Map<String, Value>>,
) -> Option<[f64; 4]> {
    if let Some(ly) = layout {
        let t = ly.get("paddingTop").and_then(Value::as_f64).unwrap_or(0.0);
        let r = ly.get("paddingRight").and_then(Value::as_f64).unwrap_or(0.0);
        let b = ly.get("paddingBottom").and_then(Value::as_f64).unwrap_or(0.0);
        let l = ly.get("paddingLeft").and_then(Value::as_f64).unwrap_or(0.0);
        if t > 0.0 || r > 0.0 || b > 0.0 || l > 0.0 {
            return Some([t, r, b, l]);
        }
    }
    let raw = css?.get("padding").and_then(Value::as_str)?;
    let resolved = resolve_css_vars(raw);
    let mut nums = Vec::new();
    for tok in resolved.split_whitespace() {
        let num_part = tok.strip_suffix("px").unwrap_or(tok);
        if let Ok(v) = num_part.parse::<f64>() {
            nums.push(v);
        }
    }
    let arr = match nums.len() {
        1 => [nums[0], nums[0], nums[0], nums[0]],
        2 => [nums[0], nums[1], nums[0], nums[1]],
        3 => [nums[0], nums[1], nums[2], nums[1]],
        4 => [nums[0], nums[1], nums[2], nums[3]],
        _ => return None,
    };
    if arr.iter().any(|&x| x > 0.0) {
        Some(arr)
    } else {
        None
    }
}

fn parse_gap(
    css: Option<&serde_json::Map<String, Value>>,
    layout: Option<&serde_json::Map<String, Value>>,
    child_count: usize,
) -> Option<f64> {
    if child_count < 2 {
        return None;
    }
    if let Some(ly) = layout {
        let align = ly
            .get("primaryAxisAlignItems")
            .and_then(Value::as_str)
            .unwrap_or("");
        if align == "SPACE_BETWEEN" {
            return None;
        }
        let mode = ly.get("layoutMode").and_then(Value::as_str).unwrap_or("");
        if mode == "HORIZONTAL" || mode == "VERTICAL" {
            if let Some(sp) = ly.get("itemSpacing").and_then(Value::as_f64) {
                if sp > 0.0 {
                    return Some(sp);
                }
            }
        }
    }
    let raw = css?.get("gap").and_then(Value::as_str)?;
    parse_css_px(raw).filter(|&v| v > 0.0)
}

fn norm_text(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_lowercase()
}

fn levenshtein_sim(a: &str, b: &str) -> f64 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let m = ac.len();
    let n = bc.len();
    if m == 0 || n == 0 {
        return 0.0;
    }
    let max_len = m.max(n) as f64;
    if (m as isize - n as isize).unsigned_abs() as f64 > max_len * 0.35 {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = if ac[i - 1] == bc[j - 1] { 0 } else { 1 };
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    1.0 - (prev[n] as f64 / max_len)
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

fn make_norm_rect(x: f64, y: f64, w: f64, h: f64, root_w: f64, root_h: f64) -> Option<[f64; 4]> {
    if root_w <= 0.0 || root_h <= 0.0 || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let nx = (x / root_w).clamp(0.0, 1.0);
    let ny = (y / root_h).clamp(0.0, 1.0);
    let nw = (w / root_w).min(1.0 - nx);
    let nh = (h / root_h).min(1.0 - ny);
    if nw <= 0.0 || nh <= 0.0 {
        return None;
    }
    Some([round4(nx), round4(ny), round4(nw), round4(nh)])
}

fn norm_rect_to_json(r: Option<[f64; 4]>) -> Value {
    match r {
        Some([x, y, w, h]) => json!({ "x": x, "y": y, "w": w, "h": h }),
        None => Value::Null,
    }
}

#[derive(Clone, Debug)]
struct CssPropProof {
    prop: &'static str,
    figma: String,
    live: String,
    ok: bool,
    swatch_figma: Option<String>,
    swatch_live: Option<String>,
    css_fix: Option<String>,
}

impl CssPropProof {
    fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("prop".into(), json!(self.prop));
        obj.insert("figma".into(), json!(self.figma));
        obj.insert("live".into(), json!(self.live));
        obj.insert("ok".into(), json!(self.ok));
        if let Some(sf) = &self.swatch_figma {
            obj.insert("swatchFigma".into(), json!(sf));
        }
        if let Some(sl) = &self.swatch_live {
            obj.insert("swatchLive".into(), json!(sl));
        }
        if let Some(cf) = &self.css_fix {
            obj.insert("cssFix".into(), json!(cf));
        }
        Value::Object(obj)
    }
}

fn build_css_fix_block(selector: &str, props: &[CssPropProof]) -> String {
    let decls: Vec<&str> = props
        .iter()
        .filter(|p| !p.ok)
        .filter_map(|p| p.css_fix.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if decls.is_empty() {
        return String::new();
    }
    let clean_sel = selector.trim();
    if clean_sel.is_empty() {
        return decls.join("\n");
    }
    format!("{clean_sel} {{\n  {}\n}}", decls.join("\n  "))
}

#[derive(Clone, Debug)]
struct VisualBoxSpec {
    selector: String,
    width: f64,
    height: f64,
    norm_rect: Option<[f64; 4]>,
    bg_color: Option<Rgba>,
    has_gradient: bool,
    border: Option<BorderSpec>,
    border_radius: Option<f64>,
    box_shadow: Option<ShadowSpec>,
    padding: Option<[f64; 4]>,
    gap: Option<f64>,
    text_len: usize,
}

impl VisualBoxSpec {
    fn has_surface(&self) -> bool {
        self.bg_color.is_some()
            || self.has_gradient
            || self.border.is_some()
            || self.box_shadow.is_some()
            || self.border_radius.map(|r| r > 0.0).unwrap_or(false)
    }
}

fn is_figma_global_app_header(node: &Value, depth: usize) -> bool {
    if depth == 0 || depth > 3 {
        return false;
    }
    let Some(obj) = node.as_object() else { return false };
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let looks_like_header = name.contains("header")
        || name.contains("navbar")
        || name.contains("top bar")
        || name.contains("topbar")
        || name.contains("top-nav");
    if !looks_like_header {
        return false;
    }
    let Some(layout) = obj.get("layout").and_then(Value::as_object) else {
        return false;
    };
    let width = layout.get("width").and_then(Value::as_f64).unwrap_or(0.0);
    let height = layout.get("height").and_then(Value::as_f64).unwrap_or(0.0);
    let ry = layout.get("ry").and_then(Value::as_f64).unwrap_or(999.0);
    width >= 1000.0 && height > 24.0 && height <= 115.0 && ry <= 36.0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveCasePlan {
    pub api_mode: String,
    pub trigger_text: String,
    pub label: String,
}

fn contains_ci_token(haystack_lower: &str, token: &str) -> bool {
    let Some(pos) = haystack_lower.find(token) else {
        return false;
    };
    let before_ok = pos == 0
        || !haystack_lower[..pos]
            .chars()
            .next_back()
            .map(|c| c.is_alphanumeric())
            .unwrap_or(false);
    let end = pos + token.len();
    let after_ok = end == haystack_lower.len()
        || !haystack_lower[end..]
            .chars()
            .next()
            .map(|c| c.is_alphanumeric())
            .unwrap_or(false);
    before_ok && after_ok
}

fn extract_quoted_segment(raw: &str) -> Option<String> {
    for (open, close) in [('"', '"'), ('\'', '\''), ('“', '”'), ('«', '»')] {
        if let Some(start) = raw.find(open) {
            let rest = &raw[start + open.len_utf8()..];
            if let Some(end) = rest.find(close) {
                let inner = rest[..end].trim();
                if !inner.is_empty() && inner.chars().count() <= 40 {
                    return Some(inner.to_string());
                }
            }
        }
    }
    None
}

fn clean_trigger_phrase(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_start_matches(|c: char| c == ':' || c == '-' || c.is_whitespace())
        .to_string();
    let low = s.to_lowercase();
    for lead in ["vào nút ", "vào ", "nút ", "button ", "tab ", "mục "] {
        if low.starts_with(lead) {
            s = s[lead.len()..].trim().to_string();
            break;
        }
    }
    let low_after = s.to_lowercase();
    let mut cut = s.len();
    for stop in [
        " trên thanh",
        " ở góc",
        " ở cuối",
        " trong bảng",
        " để ",
        " khi ",
        ",",
        ".",
        ";",
        "(",
    ] {
        if let Some(idx) = low_after.find(stop) {
            cut = cut.min(idx);
        }
    }
    s[..cut].trim().trim_matches(|c: char| c == '"' || c == '\'').to_string()
}

fn extract_trigger_from_condition(cond: &str, component_name: &str) -> String {
    let trimmed = cond.trim();
    if !trimmed.is_empty() {
        if let Some(quoted) = extract_quoted_segment(trimmed) {
            return quoted;
        }
        let low = trimmed.to_lowercase();
        for verb in [
            "bấm nút",
            "nhấn nút",
            "click nút",
            "chọn nút",
            "bấm",
            "nhấn",
            "click",
            "chọn",
            "mở",
        ] {
            if let Some(pos) = low.find(verb) {
                let after = &low[pos + verb.len()..];
                let cleaned = clean_trigger_phrase(after);
                if !cleaned.is_empty() && cleaned.chars().count() <= 40 {
                    return cleaned;
                }
            }
        }
    }
    let comp = component_name.trim();
    if !comp.is_empty() && comp.chars().count() <= 32 {
        return comp.to_string();
    }
    String::new()
}

/// Infers how Kounter's silent background runner can reproduce a Figma frame on the live app:
/// - Default/Filled screen -> `"none"` (audit real data with spatial matching)
/// - Empty / Error / Loading state -> `"empty"` / `"error"` / `"loading"` via CDP Fetch intercept
/// - Modal / Drawer / Dropdown component -> auto-click trigger extracted from `displayCondition`
pub fn infer_live_case_plan(screen: &Value) -> LiveCasePlan {
    let role = util::js::trim_str(screen.get("frameRole"));
    let state_label = util::js::trim_str(screen.get("stateLabel"));
    let name = util::js::trim_str(screen.get("name"));
    let component_name = util::js::trim_str(screen.get("componentName"));
    let display_condition = util::js::trim_str(screen.get("displayCondition"));

    let is_comp = role == "component" || role == "shared-component" || !display_condition.is_empty();
    if is_comp {
        let trigger_text = extract_trigger_from_condition(&display_condition, &component_name);
        let label = if trigger_text.is_empty() {
            "Cần mở tay".to_string()
        } else {
            format!("Click: {trigger_text}")
        };
        return LiveCasePlan {
            api_mode: "none".to_string(),
            trigger_text,
            label,
        };
    }

    let combined = format!("{state_label} {name}").to_lowercase();
    let empty_hit = [
        "trống",
        "rỗng",
        "empty",
        "no data",
        "không có dữ liệu",
        "khong co du lieu",
        "chưa có",
        "chua co",
        "không tìm thấy",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
        || contains_ci_token(&combined, "trong")
        || contains_ci_token(&combined, "khong co");

    if empty_hit {
        return LiveCasePlan {
            api_mode: "empty".to_string(),
            trigger_text: String::new(),
            label: "Ép rỗng (Empty)".to_string(),
        };
    }

    let err_hit = ["lỗi", "error", "thất bại", "that bai", "500", "mất kết nối"]
        .iter()
        .any(|kw| combined.contains(kw))
        || contains_ci_token(&combined, "loi");
    if err_hit {
        return LiveCasePlan {
            api_mode: "error".to_string(),
            trigger_text: String::new(),
            label: "Ép lỗi (500)".to_string(),
        };
    }

    let load_hit = ["đang tải", "dang tai", "loading", "skeleton", "shimmer"]
        .iter()
        .any(|kw| combined.contains(kw));
    if load_hit {
        return LiveCasePlan {
            api_mode: "loading".to_string(),
            trigger_text: String::new(),
            label: "Ép Loading".to_string(),
        };
    }

    LiveCasePlan {
        api_mode: "none".to_string(),
        trigger_text: String::new(),
        label: "Data thật".to_string(),
    }
}

fn looks_like_dynamic_sample(cleaned: &str) -> bool {
    if RE_MOCK_VALUE.is_match(cleaned) {
        return true;
    }
    let low = cleaned.to_lowercase();
    if low.contains('@') || low.starts_with("http://") || low.starts_with("https://") {
        return true;
    }
    if matches!(
        low.as_str(),
        "lorem ipsum" | "sample" | "example" | "n/a" | "null" | "undefined"
    ) {
        return true;
    }
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if (2..=4).contains(&words.len()) {
        let first_low = words[0].to_lowercase();
        let vn_surname = matches!(
            first_low.as_str(),
            "nguyễn"
                | "nguyen"
                | "trần"
                | "tran"
                | "lê"
                | "phạm"
                | "pham"
                | "hoàng"
                | "hoang"
                | "huỳnh"
                | "huynh"
                | "phan"
                | "vũ"
                | "vẽ"
                | "võ"
                | "đặng"
                | "dang"
                | "bùi"
                | "bui"
                | "đỗ"
                | "hồ"
                | "ngô"
                | "dương"
                | "duong"
                | "lý"
        );
        if vn_surname && words.iter().all(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)) {
            return true;
        }
    }
    false
}

#[derive(Clone, Debug)]
struct FigmaTextSpec {
    text: String,
    norm: String,
    font_family: Option<String>,
    font_size: Option<f64>,
    font_weight: Option<i32>,
    line_height: Option<f64>,
    color: Option<Rgba>,
    control_box: Option<VisualBoxSpec>,
    surface_box: Option<VisualBoxSpec>,
    norm_rect: Option<[f64; 4]>,
    has_coords: bool,
    norm_x: f64,
    norm_y: f64,
    is_dynamic_hint: bool,
}

#[derive(Clone, Debug)]
struct LiveTextSpec {
    text: String,
    norm: String,
    selector: String,
    shared_component: Option<String>,
    font_family: Option<String>,
    font_size: Option<f64>,
    font_weight: Option<i32>,
    line_height: Option<f64>,
    color: Option<Rgba>,
    boxes: Vec<VisualBoxSpec>,
    norm_rect: Option<[f64; 4]>,
    has_coords: bool,
    norm_x: f64,
    norm_y: f64,
}

fn count_text_leaves(node: &Value, cap: usize) -> usize {
    let Some(obj) = node.as_object() else { return 0 };
    let mut total = if obj
        .get("text")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
    {
        1
    } else {
        0
    };
    if let Some(Value::Array(children)) = obj.get("children") {
        for ch in children {
            total += count_text_leaves(ch, cap);
            if total >= cap {
                return cap;
            }
        }
    }
    total
}

fn extract_figma_box(node: &Value, root_w: f64, root_h: f64) -> Option<(VisualBoxSpec, bool)> {
    let obj = node.as_object()?;
    let css = obj.get("css").and_then(Value::as_object);
    let layout = obj.get("layout").and_then(Value::as_object);
    let child_count = obj
        .get("children")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);

    let width = layout
        .and_then(|l| l.get("width"))
        .and_then(Value::as_f64)
        .or_else(|| css.and_then(|c| c.get("width")).and_then(Value::as_str).and_then(parse_css_px))
        .unwrap_or(0.0);
    let height = layout
        .and_then(|l| l.get("height"))
        .and_then(Value::as_f64)
        .or_else(|| css.and_then(|c| c.get("height")).and_then(Value::as_str).and_then(parse_css_px))
        .unwrap_or(0.0);
    let norm_rect = layout.and_then(|l| {
        let rx = l.get("rx").and_then(Value::as_f64)?;
        let ry = l.get("ry").and_then(Value::as_f64)?;
        make_norm_rect(rx, ry, width, height, root_w, root_h)
    });

    // Skip full-canvas page shells
    if width >= 1200.0 && height >= 750.0 {
        return None;
    }

    let raw_bg = css
        .and_then(|c| c.get("background-color").or_else(|| c.get("background")))
        .and_then(Value::as_str)
        .unwrap_or("");
    let has_gradient = raw_bg.to_ascii_lowercase().contains("gradient(");
    let bg_color = if has_gradient {
        None
    } else {
        parse_css_rgba(raw_bg).filter(|c| c.a >= 0.12)
    };
    let border = css
        .and_then(|c| c.get("border"))
        .and_then(Value::as_str)
        .and_then(parse_border);
    let border_radius = css
        .and_then(|c| c.get("border-radius"))
        .and_then(Value::as_str)
        .and_then(parse_css_px);
    let box_shadow = css
        .and_then(|c| c.get("box-shadow"))
        .and_then(Value::as_str)
        .and_then(parse_shadow);
    let padding = parse_padding(css, layout);
    let gap = parse_gap(css, layout, child_count);

    let has_surface = bg_color.is_some()
        || has_gradient
        || border.is_some()
        || box_shadow.is_some()
        || border_radius.map(|r| r > 0.0).unwrap_or(false);
    let has_spacing = padding.is_some() || gap.is_some();
    if !has_surface && !has_spacing {
        return None;
    }

    let leaf_cnt = count_text_leaves(node, 20);
    if leaf_cnt == 0 {
        return None;
    }
    let is_tight_control = leaf_cnt <= 2
        && (width == 0.0 || width <= 540.0)
        && (height == 0.0 || height <= 120.0);
    let is_card_surface = !is_tight_control
        && leaf_cnt <= 14
        && has_surface
        && (width == 0.0 || width <= 960.0)
        && (height == 0.0 || height <= 720.0);

    if !is_tight_control && !is_card_surface {
        return None;
    }

    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    Some((
        VisualBoxSpec {
            selector: name,
            width,
            height,
            norm_rect,
            bg_color,
            has_gradient,
            border,
            border_radius,
            box_shadow,
            padding,
            gap,
            text_len: 0,
        },
        is_tight_control,
    ))
}

fn collect_figma_text_specs(
    node: &Value,
    root_w: f64,
    root_h: f64,
    active_control: Option<&VisualBoxSpec>,
    active_surface: Option<(String, &VisualBoxSpec)>,
    depth: usize,
    seen_texts: &mut HashSet<String>,
    claimed_surfaces: &mut HashSet<String>,
    out: &mut Vec<FigmaTextSpec>,
) {
    if depth > 16 || out.len() >= 180 {
        return;
    }
    let Some(obj) = node.as_object() else { return };
    if is_figma_global_app_header(node, depth) {
        return;
    }
    let css = obj.get("css").and_then(Value::as_object);
    let node_id = obj
        .get("id")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| format!("d{depth}-{}", out.len()));

    let extracted = extract_figma_box(node, root_w, root_h);
    // Never let an unstyled inner text wrapper (e.g., 28px text box inside a 44px button)
    // overwrite a styled ancestor control box (bg/border/radius/shadow).
    let next_control = match (&extracted, active_control) {
        (Some((b, true)), Some(parent)) if parent.has_surface() && !b.has_surface() => Some(parent),
        (Some((b, true)), _) => Some(b),
        _ => active_control,
    };
    let next_surface = match &extracted {
        Some((b, false)) => Some((node_id.clone(), b)),
        _ => active_surface,
    };

    if let Some(raw_txt) = obj.get("text").and_then(Value::as_str) {
        let cleaned = raw_txt.split_whitespace().collect::<Vec<_>>().join(" ");
        let n = cleaned.to_lowercase();
        let is_dynamic_hint = looks_like_dynamic_sample(&cleaned);
        let layout = obj.get("layout").and_then(Value::as_object);
        let (has_coords, norm_x, norm_y, norm_rect) = match layout {
            Some(l) if root_w > 0.0 && root_h > 0.0 => {
                let rx = l.get("rx").and_then(Value::as_f64);
                let ry = l.get("ry").and_then(Value::as_f64);
                let w = l.get("width").and_then(Value::as_f64).unwrap_or(0.0);
                let h = l.get("height").and_then(Value::as_f64).unwrap_or(0.0);
                match (rx, ry) {
                    (Some(x), Some(y)) if w > 0.0 && h > 0.0 => (
                        true,
                        (x / root_w).clamp(0.0, 1.0),
                        (y / root_h).clamp(0.0, 1.0),
                        make_norm_rect(x, y, w, h, root_w, root_h),
                    ),
                    _ => (false, 0.0, 0.0, None),
                }
            }
            _ => (false, 0.0, 0.0, None),
        };
        let keep_node = !is_dynamic_hint || has_coords;
        let seen_key = if has_coords {
            let bx = (norm_x * 6.0).floor() as i32;
            let by = (norm_y * 8.0).floor() as i32;
            format!("{n}|{bx}|{by}")
        } else {
            format!("{n}|d{depth}|{}", out.len())
        };

        if cleaned.chars().count() >= 2
            && cleaned.chars().count() <= 72
            && keep_node
            && seen_texts.insert(seen_key)
        {
            let font_family = css
                .and_then(|c| c.get("font-family"))
                .and_then(Value::as_str)
                .and_then(parse_primary_font_family);
            let font_size = css
                .and_then(|c| c.get("font-size"))
                .and_then(Value::as_str)
                .and_then(parse_css_px);
            let font_weight = css
                .and_then(|c| c.get("font-weight"))
                .and_then(Value::as_str)
                .and_then(parse_font_weight);
            let line_height = css
                .and_then(|c| c.get("line-height"))
                .and_then(Value::as_str)
                .and_then(parse_css_px);
            let color = css
                .and_then(|c| c.get("color"))
                .and_then(Value::as_str)
                .and_then(parse_css_rgba);

            // Attach enclosing card/panel surface once (on its first non-mock label)
            let surface_box = if !is_dynamic_hint {
                if let Some((sid, sb)) = &next_surface {
                    if claimed_surfaces.insert(sid.clone()) {
                        Some((*sb).clone())
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            out.push(FigmaTextSpec {
                text: cleaned,
                norm: n,
                font_family,
                font_size,
                font_weight,
                line_height,
                color,
                control_box: next_control.cloned(),
                surface_box,
                norm_rect,
                has_coords,
                norm_x,
                norm_y,
                is_dynamic_hint,
            });
        }
    }

    if let Some(Value::Array(children)) = obj.get("children") {
        for ch in children {
            collect_figma_text_specs(
                ch,
                root_w,
                root_h,
                next_control,
                next_surface.as_ref().map(|(k, b)| (k.clone(), *b)),
                depth + 1,
                seen_texts,
                claimed_surfaces,
                out,
            );
        }
    }
}

fn parse_live_padding(v: Option<&Value>) -> Option<[f64; 4]> {
    let arr = v?.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let p = [
        arr[0].as_f64().unwrap_or(0.0),
        arr[1].as_f64().unwrap_or(0.0),
        arr[2].as_f64().unwrap_or(0.0),
        arr[3].as_f64().unwrap_or(0.0),
    ];
    if p.iter().any(|&x| x > 0.0) {
        Some(p)
    } else {
        None
    }
}

fn parse_live_gap(v: Option<&Value>) -> Option<f64> {
    let arr = v?.as_array()?;
    let g0 = arr.first().and_then(Value::as_f64).unwrap_or(0.0);
    let g1 = arr.get(1).and_then(Value::as_f64).unwrap_or(0.0);
    let m = g0.max(g1);
    if m > 0.0 { Some(m) } else { None }
}

fn parse_live_box(b: &Value, vw: f64, vh: f64) -> VisualBoxSpec {
    let bw = b.get("borderWidth").and_then(Value::as_f64).unwrap_or(0.0);
    let bstyle = b
        .get("borderStyle")
        .and_then(Value::as_str)
        .unwrap_or("solid")
        .to_string();
    let bcolor = b.get("borderColor").and_then(Value::as_str).and_then(parse_css_rgba);
    let border = if bw > 0.05 && bstyle != "none" {
        Some(BorderSpec {
            width: bw,
            style: bstyle,
            color: bcolor,
        })
    } else {
        None
    };
    let bg_img = b.get("backgroundImage").and_then(Value::as_str).unwrap_or("");
    let br_px = b
        .get("borderRadiusPx")
        .and_then(Value::as_f64)
        .or_else(|| b.get("borderRadius").and_then(Value::as_str).and_then(parse_css_px));
    let norm_rect = b.get("rect").and_then(Value::as_object).and_then(|r| {
        let rx = r.get("x").and_then(Value::as_f64)?;
        let ry = r.get("y").and_then(Value::as_f64)?;
        let rw = r.get("width").and_then(Value::as_f64).unwrap_or(0.0);
        let rh = r.get("height").and_then(Value::as_f64).unwrap_or(0.0);
        make_norm_rect(rx, ry, rw, rh, vw, vh)
    });

    VisualBoxSpec {
        selector: b.get("selector").and_then(Value::as_str).unwrap_or("").to_string(),
        width: b.get("width").and_then(Value::as_f64).unwrap_or(0.0),
        height: b.get("height").and_then(Value::as_f64).unwrap_or(0.0),
        norm_rect,
        bg_color: b.get("backgroundColor").and_then(Value::as_str).and_then(parse_css_rgba),
        has_gradient: bg_img.to_ascii_lowercase().contains("gradient("),
        border,
        border_radius: br_px,
        box_shadow: b.get("boxShadow").and_then(Value::as_str).and_then(parse_shadow),
        padding: parse_live_padding(b.get("padding")),
        gap: parse_live_gap(b.get("gap")),
        text_len: b.get("textLen").and_then(Value::as_u64).unwrap_or(0) as usize,
    }
}

fn load_live_dom_specs(dom_json: &Value) -> Vec<LiveTextSpec> {
    let Some(arr) = dom_json.get("elements").and_then(Value::as_array) else {
        return Vec::new();
    };
    let vw = dom_json
        .get("viewportWidth")
        .and_then(Value::as_f64)
        .filter(|v| *v > 0.0)
        .unwrap_or(1440.0);
    let vh = dom_json
        .get("viewportHeight")
        .and_then(Value::as_f64)
        .filter(|v| *v > 0.0)
        .unwrap_or(900.0);
    let mut out = Vec::with_capacity(arr.len());
    for el in arr {
        let txt = el
            .get("text")
            .and_then(Value::as_str)
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        if txt.is_empty() {
            continue;
        }

        let rect = el.get("rect").and_then(Value::as_object);
        let (has_coords, norm_x, norm_y, norm_rect) = match rect {
            Some(r) => {
                let x = r.get("x").and_then(Value::as_f64);
                let y = r.get("y").and_then(Value::as_f64);
                let w = r.get("width").and_then(Value::as_f64).unwrap_or(0.0);
                let h = r.get("height").and_then(Value::as_f64).unwrap_or(0.0);
                match (x, y) {
                    (Some(rx), Some(ry)) if w > 0.0 && h > 0.0 => (
                        true,
                        (rx / vw).clamp(0.0, 1.0),
                        (ry / vh).clamp(0.0, 1.0),
                        make_norm_rect(rx, ry, w, h, vw, vh),
                    ),
                    _ => (false, 0.0, 0.0, None),
                }
            }
            None => (false, 0.0, 0.0, None),
        };

        let mut boxes: Vec<VisualBoxSpec> = el
            .get("boxes")
            .and_then(Value::as_array)
            .map(|bs| bs.iter().map(|b| parse_live_box(b, vw, vh)).collect())
            .unwrap_or_default();

        // Backwards compatibility if a simpler live-dom-audit.json has flat fields only
        if boxes.is_empty() {
            let bw = el.get("borderWidth").and_then(Value::as_f64).unwrap_or(0.0);
            let bcolor = el.get("borderColor").and_then(Value::as_str).and_then(parse_css_rgba);
            let border = if bw > 0.05 || bcolor.is_some() {
                Some(BorderSpec {
                    width: if bw > 0.05 { bw } else { 1.0 },
                    style: "solid".into(),
                    color: bcolor,
                })
            } else {
                None
            };
            boxes.push(VisualBoxSpec {
                selector: el.get("selector").and_then(Value::as_str).unwrap_or("").to_string(),
                width: el.get("boxWidth").and_then(Value::as_f64).unwrap_or(0.0),
                height: el.get("boxHeight").and_then(Value::as_f64).unwrap_or(0.0),
                norm_rect,
                bg_color: el.get("backgroundColor").and_then(Value::as_str).and_then(parse_css_rgba),
                has_gradient: el
                    .get("backgroundImage")
                    .and_then(Value::as_str)
                    .map(|s| s.to_ascii_lowercase().contains("gradient("))
                    .unwrap_or(false),
                border,
                border_radius: el.get("borderRadius").and_then(Value::as_str).and_then(parse_css_px),
                box_shadow: el.get("boxShadow").and_then(Value::as_str).and_then(parse_shadow),
                padding: parse_live_padding(el.get("padding")),
                gap: parse_live_gap(el.get("gap")),
                text_len: txt.len(),
            });
        }

        let shared_component = el
            .get("sharedComponent")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        out.push(LiveTextSpec {
            norm: norm_text(&txt),
            text: txt,
            selector: el
                .get("selector")
                .and_then(Value::as_str)
                .or_else(|| el.get("tag").and_then(Value::as_str))
                .unwrap_or("")
                .to_string(),
            shared_component,
            font_family: el
                .get("fontFamily")
                .and_then(Value::as_str)
                .and_then(parse_primary_font_family),
            font_size: el.get("fontSize").and_then(Value::as_str).and_then(parse_css_px),
            font_weight: el.get("fontWeight").and_then(Value::as_str).and_then(parse_font_weight),
            line_height: el.get("lineHeight").and_then(Value::as_str).and_then(parse_css_px),
            color: el.get("color").and_then(Value::as_str).and_then(parse_css_rgba),
            boxes,
            norm_rect,
            has_coords,
            norm_x,
            norm_y,
        });
    }
    out
}

fn is_pill_radius(r: f64, box_h: f64) -> bool {
    r >= 99.0 || (box_h > 4.0 && r >= (box_h / 2.0) - 1.5)
}

fn pick_best_live_box<'a>(
    fg_box: &VisualBoxSpec,
    lv: &'a LiveTextSpec,
    is_tight: bool,
) -> Option<&'a VisualBoxSpec> {
    if lv.boxes.is_empty() {
        return None;
    }
    lv.boxes
        .iter()
        .max_by_key(|b| {
            let mut score = 0i32;
            if is_tight {
                if b.text_len <= lv.text.len() + 24 {
                    score += 30;
                } else {
                    score -= 40;
                }
            } else if b.text_len >= lv.text.len() + 8 {
                score += 20;
            }
            if fg_box.bg_color.is_some() && b.bg_color.is_some() {
                score += 25;
            }
            if fg_box.border.is_some() && b.border.is_some() {
                score += 25;
            }
            if fg_box.box_shadow.is_some() && b.box_shadow.is_some() {
                score += 30;
            }
            if fg_box.padding.is_some() && b.padding.is_some() {
                score += 18;
            }
            if fg_box.border_radius.map(|r| r > 0.0).unwrap_or(false)
                && b.border_radius.map(|r| r > 0.0).unwrap_or(false)
            {
                score += 15;
            }
            if fg_box.height > 8.0 && b.height > 8.0 {
                let dh = (fg_box.height - b.height).abs();
                if dh <= 4.0 {
                    score += 20;
                } else if dh <= 14.0 {
                    score += 10;
                }
            }
            if fg_box.width > 16.0 && b.width > 16.0 {
                let dw = (fg_box.width - b.width).abs();
                if dw <= 24.0 {
                    score += 12;
                }
            }
            score
        })
}

#[derive(Default)]
struct DimCounter {
    passed: usize,
    failed: usize,
}

impl DimCounter {
    fn record(&mut self, ok: bool) {
        if ok {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
    }
    fn to_json(&self) -> Value {
        json!({ "passed": self.passed, "failed": self.failed })
    }
}

#[allow(clippy::too_many_arguments)]
fn compare_box_specs(
    fg_box: &VisualBoxSpec,
    lv_box: &VisualBoxSpec,
    is_tight: bool,
    spacing_diffs: &mut Vec<String>,
    surface_diffs: &mut Vec<String>,
    shadow_diffs: &mut Vec<String>,
    spacing_props: &mut Vec<CssPropProof>,
    surface_props: &mut Vec<CssPropProof>,
    shadow_props: &mut Vec<CssPropProof>,
    dim_spacing: &mut DimCounter,
    dim_surface: &mut DimCounter,
    dim_shadow: &mut DimCounter,
) {
    // 1. Control Height (only on single-line interactive controls like buttons/inputs/tabs — NEVER force rigid height on wrapping table cells `td` or long multi-line text!)
    let sel_lower = lv_box.selector.to_ascii_lowercase();
    let is_wrapping_cell = sel_lower == "td"
        || sel_lower.starts_with("td.")
        || sel_lower == "tr"
        || sel_lower.starts_with("tr.")
        || (lv_box.text_len > 28 && lv_box.height > fg_box.height + 8.0);
    if is_tight && !is_wrapping_cell && (18.0..=96.0).contains(&fg_box.height) && lv_box.height > 8.0 {
        let ok = (fg_box.height - lv_box.height).abs() <= 2.5;
        dim_spacing.record(ok);
        let fg_val = format!("{}px", format_px_num(fg_box.height));
        let lv_val = format!("{}px", format_px_num(lv_box.height));
        spacing_props.push(CssPropProof {
            prop: "min-height",
            figma: fg_val.clone(),
            live: lv_val.clone(),
            ok,
            swatch_figma: None,
            swatch_live: None,
            css_fix: if ok { None } else { Some(format!("min-height: {fg_val};")) },
        });
        if !ok {
            spacing_diffs.push(format!("min-height: Figma {fg_val} ≠ Live {lv_val}"));
        }
    }

    // 2. Padding
    if let Some(fp) = fg_box.padding {
        let lp = lv_box.padding.unwrap_or([0.0, 0.0, 0.0, 0.0]);
        let max_diff = fp
            .iter()
            .zip(lp.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f64, f64::max);
        let ok = max_diff <= 2.5;
        dim_spacing.record(ok);
        let fg_val = format_padding(fp);
        let lv_val = format_padding(lp);
        spacing_props.push(CssPropProof {
            prop: "padding",
            figma: fg_val.clone(),
            live: lv_val.clone(),
            ok,
            swatch_figma: None,
            swatch_live: None,
            css_fix: if ok { None } else { Some(format!("padding: {fg_val};")) },
        });
        if !ok {
            spacing_diffs.push(format!("padding: Figma {fg_val} ≠ Live {lv_val}"));
        }
    }

    // 3. Gap (itemSpacing)
    if let Some(fg_gap) = fg_box.gap {
        if let Some(lv_gap) = lv_box.gap {
            let ok = (fg_gap - lv_gap).abs() <= 2.5;
            dim_spacing.record(ok);
            let fg_val = format!("{}px", format_px_num(fg_gap));
            let lv_val = format!("{}px", format_px_num(lv_gap));
            spacing_props.push(CssPropProof {
                prop: "gap",
                figma: fg_val.clone(),
                live: lv_val.clone(),
                ok,
                swatch_figma: None,
                swatch_live: None,
                css_fix: if ok { None } else { Some(format!("gap: {fg_val};")) },
            });
            if !ok {
                spacing_diffs.push(format!("gap: Figma {fg_val} ≠ Live {lv_val}"));
            }
        }
    }

    // 4. Background / Gradient
    if fg_box.has_gradient {
        let ok = lv_box.has_gradient;
        dim_surface.record(ok);
        surface_props.push(CssPropProof {
            prop: "background",
            figma: "gradient".into(),
            live: if ok { "gradient".into() } else { "none".into() },
            ok,
            swatch_figma: None,
            swatch_live: None,
            css_fix: if ok { None } else { Some("/* Kiểm tra linear-gradient theo Figma */".into()) },
        });
        if !ok {
            surface_diffs.push("background: Figma dùng gradient nhưng Live không có gradient".into());
        }
    } else if let Some(fg_bg) = fg_box.bg_color {
        if let Some(lv_bg) = lv_box.bg_color {
            let ok = fg_bg.matches(lv_bg, 14.0);
            dim_surface.record(ok);
            let fg_hex = fg_bg.format_css();
            let lv_hex = lv_bg.format_css();
            surface_props.push(CssPropProof {
                prop: "background",
                figma: fg_hex.clone(),
                live: lv_hex.clone(),
                ok,
                swatch_figma: Some(fg_hex.clone()),
                swatch_live: Some(lv_hex.clone()),
                css_fix: if ok { None } else { Some(format!("background-color: {fg_hex};")) },
            });
            if !ok {
                surface_diffs.push(format!("background: Figma {fg_hex} ≠ Live {lv_hex}"));
            }
        } else if is_tight && fg_bg.a >= 0.5 && !(fg_bg.r > 248 && fg_bg.g > 248 && fg_bg.b > 248) {
            dim_surface.record(false);
            let fg_hex = fg_bg.format_css();
            surface_props.push(CssPropProof {
                prop: "background",
                figma: fg_hex.clone(),
                live: "transparent".into(),
                ok: false,
                swatch_figma: Some(fg_hex.clone()),
                swatch_live: None,
                css_fix: Some(format!("background-color: {fg_hex};")),
            });
            surface_diffs.push(format!("background: Figma {fg_hex} ≠ Live transparent"));
        }
    }

    // 5. Border (width + color)
    if let Some(fg_bd) = &fg_box.border {
        let fg_str = fg_bd.format_css();
        let fg_sw = fg_bd.color.map(|c| c.format_css());
        match &lv_box.border {
            None => {
                dim_surface.record(false);
                surface_props.push(CssPropProof {
                    prop: "border",
                    figma: fg_str.clone(),
                    live: "none".into(),
                    ok: false,
                    swatch_figma: fg_sw,
                    swatch_live: None,
                    css_fix: Some(format!("border: {fg_str};")),
                });
                surface_diffs.push(format!("border: thiếu viền (Figma: {fg_str})"));
            }
            Some(lv_bd) => {
                let w_ok = (fg_bd.width - lv_bd.width).abs() <= 0.6;
                let c_ok = match (fg_bd.color, lv_bd.color) {
                    (Some(fc), Some(lc)) => fc.matches(lc, 16.0),
                    _ => true,
                };
                let ok = w_ok && c_ok;
                dim_surface.record(ok);
                let lv_str = lv_bd.format_css();
                surface_props.push(CssPropProof {
                    prop: "border",
                    figma: fg_str.clone(),
                    live: lv_str.clone(),
                    ok,
                    swatch_figma: fg_sw,
                    swatch_live: lv_bd.color.map(|c| c.format_css()),
                    css_fix: if ok { None } else { Some(format!("border: {fg_str};")) },
                });
                if !ok {
                    surface_diffs.push(format!("border: Figma {fg_str} ≠ Live {lv_str}"));
                }
            }
        }
    }

    // 6. Border Radius (with smart pill/full normalization)
    if let Some(fg_r) = fg_box.border_radius {
        if fg_r > 0.0 && (fg_box.bg_color.is_some() || fg_box.border.is_some() || fg_box.box_shadow.is_some()) {
            let lv_r = lv_box.border_radius.unwrap_or(0.0);
            let fg_pill = is_pill_radius(fg_r, fg_box.height);
            let lv_pill = is_pill_radius(lv_r, lv_box.height.max(fg_box.height));
            let ok = if fg_pill && lv_pill {
                true
            } else if fg_pill != lv_pill {
                false
            } else {
                (fg_r - lv_r).abs() <= 1.5
            };
            dim_surface.record(ok);
            let fg_lbl = if fg_pill {
                format!("{}px (pill)", format_px_num(fg_r))
            } else {
                format!("{}px", format_px_num(fg_r))
            };
            let lv_lbl = if lv_pill {
                format!("{}px (pill)", format_px_num(lv_r))
            } else {
                format!("{}px", format_px_num(lv_r))
            };
            let fix_val = if fg_pill {
                "9999px".to_string()
            } else {
                format!("{}px", format_px_num(fg_r))
            };
            surface_props.push(CssPropProof {
                prop: "border-radius",
                figma: fg_lbl.clone(),
                live: lv_lbl.clone(),
                ok,
                swatch_figma: None,
                swatch_live: None,
                css_fix: if ok { None } else { Some(format!("border-radius: {fix_val};")) },
            });
            if !ok {
                surface_diffs.push(format!("border-radius: Figma {fg_lbl} ≠ Live {lv_lbl}"));
            }
        }
    }

    // 7. Box-Shadow
    if let Some(fg_sh) = &fg_box.box_shadow {
        let fg_short = fg_sh.format_short();
        match &lv_box.box_shadow {
            None => {
                dim_shadow.record(false);
                shadow_props.push(CssPropProof {
                    prop: "box-shadow",
                    figma: fg_short.clone(),
                    live: "none".into(),
                    ok: false,
                    swatch_figma: None,
                    swatch_live: None,
                    css_fix: Some(format!("box-shadow: {fg_short};")),
                });
                shadow_diffs.push(format!("box-shadow: thiếu shadow (Figma: {fg_short})"));
            }
            Some(lv_sh) => {
                let ok = shadows_match(fg_sh, lv_sh);
                dim_shadow.record(ok);
                let lv_short = lv_sh.format_short();
                shadow_props.push(CssPropProof {
                    prop: "box-shadow",
                    figma: fg_short.clone(),
                    live: lv_short.clone(),
                    ok,
                    swatch_figma: None,
                    swatch_live: None,
                    css_fix: if ok { None } else { Some(format!("box-shadow: {fg_short};")) },
                });
                if !ok {
                    shadow_diffs.push(format!("box-shadow: Figma ({fg_short}) ≠ Live ({lv_short})"));
                }
            }
        }
    } else if is_tight {
        if let Some(lv_sh) = &lv_box.box_shadow {
            dim_shadow.record(false);
            let lv_short = lv_sh.format_short();
            shadow_props.push(CssPropProof {
                prop: "box-shadow",
                figma: "none".into(),
                live: lv_short.clone(),
                ok: false,
                swatch_figma: None,
                swatch_live: None,
                css_fix: Some("box-shadow: none;".into()),
            });
            shadow_diffs.push(format!("box-shadow: Figma không có shadow nhưng Live có ({lv_short})"));
        }
    }
}

#[derive(Default)]
struct AuditAccum {
    dim_typo: DimCounter,
    dim_spacing: DimCounter,
    dim_surface: DimCounter,
    dim_shadow: DimCounter,
    dim_text: DimCounter,
    typo_issues: Vec<Value>,
    spacing_issues: Vec<Value>,
    surface_issues: Vec<Value>,
    shadow_issues: Vec<Value>,
    text_issues: Vec<Value>,
    missing_issues: Vec<Value>,
    ok_checks: Vec<Value>,
}

fn props_to_json(props: &[CssPropProof]) -> Value {
    Value::Array(props.iter().map(CssPropProof::to_json).collect())
}

#[allow(clippy::too_many_arguments)]
fn build_issue_check_json(
    id: String,
    category: &str,
    label: &str,
    selector: &str,
    shared_component: Option<&str>,
    detail: String,
    figma_rect: Option<[f64; 4]>,
    live_rect: Option<[f64; 4]>,
    figma_text: &str,
    live_text: &str,
    match_kind: &str,
    props: &[CssPropProof],
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("id".into(), json!(id));
    obj.insert("status".into(), json!("mismatch"));
    obj.insert("category".into(), json!(category));
    obj.insert("label".into(), json!(label));
    obj.insert("selector".into(), json!(selector));
    if let Some(sc) = shared_component.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("sharedComponent".into(), json!(sc));
    }
    obj.insert("detail".into(), json!(detail));
    obj.insert("figmaRect".into(), norm_rect_to_json(figma_rect));
    obj.insert("liveRect".into(), norm_rect_to_json(live_rect));
    obj.insert("figmaText".into(), json!(figma_text));
    obj.insert("liveText".into(), json!(live_text));
    obj.insert("matchKind".into(), json!(match_kind));
    obj.insert("props".into(), props_to_json(props));
    let css_fix = build_css_fix_block(selector, props);
    if !css_fix.is_empty() {
        obj.insert("cssFixBlock".into(), json!(css_fix));
    }
    Value::Object(obj)
}

impl AuditAccum {
    fn record_css_pair(
        &mut self,
        idx: usize,
        fg: &FigmaTextSpec,
        lv: &LiveTextSpec,
        issue_label: &str,
        ok_label: &str,
        match_kind: &str,
    ) {
        let mut typo_diffs: Vec<String> = Vec::new();
        let mut typo_props: Vec<CssPropProof> = Vec::new();

        if let (Some(ff_f), Some(ff_l)) = (&fg.font_family, &lv.font_family) {
            let ok = ff_f.eq_ignore_ascii_case(ff_l);
            self.dim_typo.record(ok);
            typo_props.push(CssPropProof {
                prop: "font-family",
                figma: ff_f.clone(),
                live: ff_l.clone(),
                ok,
                swatch_figma: None,
                swatch_live: None,
                css_fix: if ok { None } else { Some(format!("font-family: '{ff_f}', sans-serif;")) },
            });
            if !ok {
                typo_diffs.push(format!("font-family: Figma \"{ff_f}\" ≠ Live \"{ff_l}\""));
            }
        }
        if let (Some(fs_f), Some(fs_l)) = (fg.font_size, lv.font_size) {
            let ok = (fs_f - fs_l).abs() <= 0.8;
            self.dim_typo.record(ok);
            let fg_s = format!("{}px", format_px_num(fs_f));
            let lv_s = format!("{}px", format_px_num(fs_l));
            typo_props.push(CssPropProof {
                prop: "font-size",
                figma: fg_s.clone(),
                live: lv_s.clone(),
                ok,
                swatch_figma: None,
                swatch_live: None,
                css_fix: if ok { None } else { Some(format!("font-size: {fg_s};")) },
            });
            if !ok {
                typo_diffs.push(format!("font-size: Figma {fg_s} ≠ Live {lv_s}"));
            }
        }
        if let (Some(fw_f), Some(fw_l)) = (fg.font_weight, lv.font_weight) {
            let ok = (fw_f - fw_l).abs() < 90;
            self.dim_typo.record(ok);
            typo_props.push(CssPropProof {
                prop: "font-weight",
                figma: fw_f.to_string(),
                live: fw_l.to_string(),
                ok,
                swatch_figma: None,
                swatch_live: None,
                css_fix: if ok { None } else { Some(format!("font-weight: {fw_f};")) },
            });
            if !ok {
                typo_diffs.push(format!("font-weight: Figma {fw_f} ≠ Live {fw_l}"));
            }
        }
        if let (Some(lh_f), Some(lh_l)) = (fg.line_height, lv.line_height) {
            let ok = (lh_f - lh_l).abs() <= 1.8;
            self.dim_typo.record(ok);
            let fg_s = format!("{}px", format_px_num(lh_f));
            let lv_s = format!("{}px", format_px_num(lh_l));
            typo_props.push(CssPropProof {
                prop: "line-height",
                figma: fg_s.clone(),
                live: lv_s.clone(),
                ok,
                swatch_figma: None,
                swatch_live: None,
                css_fix: if ok { None } else { Some(format!("line-height: {fg_s};")) },
            });
            if !ok {
                typo_diffs.push(format!("line-height: Figma {fg_s} ≠ Live {lv_s}"));
            }
        }
        if let (Some(c_f), Some(c_l)) = (fg.color, lv.color) {
            let ok = c_f.matches(c_l, 14.0);
            self.dim_typo.record(ok);
            let fg_hex = c_f.format_css();
            let lv_hex = c_l.format_css();
            typo_props.push(CssPropProof {
                prop: "color",
                figma: fg_hex.clone(),
                live: lv_hex.clone(),
                ok,
                swatch_figma: Some(fg_hex.clone()),
                swatch_live: Some(lv_hex.clone()),
                css_fix: if ok { None } else { Some(format!("color: {fg_hex};")) },
            });
            if !ok {
                typo_diffs.push(format!("color: Figma {fg_hex} ≠ Live {lv_hex}"));
            }
        }

        let mut ctrl_selector = lv.selector.clone();
        let mut ctrl_spacing_diffs: Vec<String> = Vec::new();
        let mut ctrl_surface_diffs: Vec<String> = Vec::new();
        let mut ctrl_shadow_diffs: Vec<String> = Vec::new();
        let mut ctrl_spacing_props: Vec<CssPropProof> = Vec::new();
        let mut ctrl_surface_props: Vec<CssPropProof> = Vec::new();
        let mut ctrl_shadow_props: Vec<CssPropProof> = Vec::new();
        let mut ctrl_figma_rect = fg.norm_rect;
        let mut ctrl_live_rect = lv.norm_rect;
        if let Some(fg_ctrl) = &fg.control_box {
            if fg_ctrl.norm_rect.is_some() {
                ctrl_figma_rect = fg_ctrl.norm_rect;
            }
            if let Some(lv_ctrl) = pick_best_live_box(fg_ctrl, lv, true) {
                if !lv_ctrl.selector.is_empty() {
                    ctrl_selector = lv_ctrl.selector.clone();
                }
                if lv_ctrl.norm_rect.is_some() {
                    ctrl_live_rect = lv_ctrl.norm_rect;
                }
                compare_box_specs(
                    fg_ctrl,
                    lv_ctrl,
                    true,
                    &mut ctrl_spacing_diffs,
                    &mut ctrl_surface_diffs,
                    &mut ctrl_shadow_diffs,
                    &mut ctrl_spacing_props,
                    &mut ctrl_surface_props,
                    &mut ctrl_shadow_props,
                    &mut self.dim_spacing,
                    &mut self.dim_surface,
                    &mut self.dim_shadow,
                );
            }
        }

        let mut surf_selector = lv.selector.clone();
        let mut surf_spacing_diffs: Vec<String> = Vec::new();
        let mut surf_surface_diffs: Vec<String> = Vec::new();
        let mut surf_shadow_diffs: Vec<String> = Vec::new();
        let mut surf_spacing_props: Vec<CssPropProof> = Vec::new();
        let mut surf_surface_props: Vec<CssPropProof> = Vec::new();
        let mut surf_shadow_props: Vec<CssPropProof> = Vec::new();
        let mut surf_figma_rect = fg.norm_rect;
        let mut surf_live_rect = lv.norm_rect;
        if let Some(fg_surf) = &fg.surface_box {
            if fg_surf.norm_rect.is_some() {
                surf_figma_rect = fg_surf.norm_rect;
            }
            if let Some(lv_surf) = pick_best_live_box(fg_surf, lv, false) {
                if !lv_surf.selector.is_empty() {
                    surf_selector = lv_surf.selector.clone();
                }
                if lv_surf.norm_rect.is_some() {
                    surf_live_rect = lv_surf.norm_rect;
                }
                compare_box_specs(
                    fg_surf,
                    lv_surf,
                    false,
                    &mut surf_spacing_diffs,
                    &mut surf_surface_diffs,
                    &mut surf_shadow_diffs,
                    &mut surf_spacing_props,
                    &mut surf_surface_props,
                    &mut surf_shadow_props,
                    &mut self.dim_spacing,
                    &mut self.dim_surface,
                    &mut self.dim_shadow,
                );
            }
        }

        let any_diff = !typo_diffs.is_empty()
            || !ctrl_spacing_diffs.is_empty()
            || !ctrl_surface_diffs.is_empty()
            || !ctrl_shadow_diffs.is_empty()
            || !surf_spacing_diffs.is_empty()
            || !surf_surface_diffs.is_empty()
            || !surf_shadow_diffs.is_empty();

        if !any_diff {
            let mut all_ok_props: Vec<CssPropProof> = Vec::new();
            all_ok_props.extend(typo_props);
            all_ok_props.extend(ctrl_spacing_props);
            all_ok_props.extend(ctrl_surface_props);
            all_ok_props.extend(ctrl_shadow_props);
            all_ok_props.extend(surf_spacing_props);
            all_ok_props.extend(surf_surface_props);
            all_ok_props.extend(surf_shadow_props);

            let mut meta_parts = Vec::new();
            if let Some(ff) = &lv.font_family {
                meta_parts.push(ff.clone());
            }
            if let Some(fs) = lv.font_size {
                let fw_s = lv.font_weight.map(|w| format!("/{w}")).unwrap_or_default();
                meta_parts.push(format!("{}px{fw_s}", format_px_num(fs)));
            }
            if let Some(c) = lv.color {
                meta_parts.push(c.format_css());
            }
            let detail = if meta_parts.is_empty() {
                "Khớp 100% Figma Spec".to_string()
            } else {
                format!("Khớp chuẩn ({})", meta_parts.join(" · "))
            };
            let mut ok_obj = json!({
                "id": format!("ok-{idx}"),
                "status": "ok",
                "category": "match",
                "label": ok_label,
                "selector": lv.selector,
                "detail": detail,
                "figmaRect": norm_rect_to_json(ctrl_figma_rect.or(fg.norm_rect)),
                "liveRect": norm_rect_to_json(ctrl_live_rect.or(lv.norm_rect)),
                "figmaText": fg.text,
                "liveText": lv.text,
                "matchKind": match_kind,
                "props": props_to_json(&all_ok_props),
            });
            if let Some(sc) = lv.shared_component.as_deref() {
                if let Some(map) = ok_obj.as_object_mut() {
                    map.insert("sharedComponent".into(), json!(sc));
                }
            }
            self.ok_checks.push(ok_obj);
            return;
        }

        if !typo_diffs.is_empty() {
            self.typo_issues.push(build_issue_check_json(
                format!("typ-{idx}"),
                "typography",
                issue_label,
                &lv.selector,
                lv.shared_component.as_deref(),
                typo_diffs.join(" · "),
                fg.norm_rect,
                lv.norm_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &typo_props,
            ));
        }
        if !ctrl_spacing_diffs.is_empty() {
            self.spacing_issues.push(build_issue_check_json(
                format!("spc-{idx}"),
                "spacing",
                issue_label,
                &ctrl_selector,
                lv.shared_component.as_deref(),
                ctrl_spacing_diffs.join(" · "),
                ctrl_figma_rect,
                ctrl_live_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &ctrl_spacing_props,
            ));
        }
        if !surf_spacing_diffs.is_empty() {
            self.spacing_issues.push(build_issue_check_json(
                format!("sspc-{idx}"),
                "spacing",
                issue_label,
                &surf_selector,
                lv.shared_component.as_deref(),
                surf_spacing_diffs.join(" · "),
                surf_figma_rect,
                surf_live_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &surf_spacing_props,
            ));
        }
        if !ctrl_surface_diffs.is_empty() {
            self.surface_issues.push(build_issue_check_json(
                format!("srf-{idx}"),
                "surface",
                issue_label,
                &ctrl_selector,
                lv.shared_component.as_deref(),
                ctrl_surface_diffs.join(" · "),
                ctrl_figma_rect,
                ctrl_live_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &ctrl_surface_props,
            ));
        }
        if !surf_surface_diffs.is_empty() {
            self.surface_issues.push(build_issue_check_json(
                format!("ssrf-{idx}"),
                "surface",
                issue_label,
                &surf_selector,
                lv.shared_component.as_deref(),
                surf_surface_diffs.join(" · "),
                surf_figma_rect,
                surf_live_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &surf_surface_props,
            ));
        }
        if !ctrl_shadow_diffs.is_empty() {
            self.shadow_issues.push(build_issue_check_json(
                format!("shd-{idx}"),
                "shadow",
                issue_label,
                &ctrl_selector,
                lv.shared_component.as_deref(),
                ctrl_shadow_diffs.join(" · "),
                ctrl_figma_rect,
                ctrl_live_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &ctrl_shadow_props,
            ));
        }
        if !surf_shadow_diffs.is_empty() {
            self.shadow_issues.push(build_issue_check_json(
                format!("sshd-{idx}"),
                "shadow",
                issue_label,
                &surf_selector,
                lv.shared_component.as_deref(),
                surf_shadow_diffs.join(" · "),
                surf_figma_rect,
                surf_live_rect,
                &fg.text,
                &lv.text,
                match_kind,
                &surf_shadow_props,
            ));
        }
    }
}

/// Compares Figma `design-ir.json` against captured Live DOM `live-dom-audit.json` across
/// Typography, Size/Spacing, Surface/Border/Radius, Box-Shadow, and Text Copy, writing
/// `<screen_dir>/live-audit-report.json` with a computed `specScorePct` and Self-Check checklist.
pub fn audit_live_dom_vs_figma(screen_dir: &Path) -> Result<Value> {
    audit_live_dom_vs_figma_with_mode(screen_dir, true)
}

pub fn audit_live_dom_vs_figma_with_mode(screen_dir: &Path, real_data_mode: bool) -> Result<Value> {
    let ir_path = screen_dir.join("design-ir.json");
    let dom_path = screen_dir.join("live-dom-audit.json");
    if !ir_path.is_file() || !dom_path.is_file() {
        return Ok(json!({
            "ok": true,
            "available": false,
            "okCount": 0,
            "issueCount": 0,
            "specScorePct": null,
            "checks": [],
        }));
    }

    let ir: Value = serde_json::from_str(&std::fs::read_to_string(&ir_path)?)?;
    let dom: Value = serde_json::from_str(&std::fs::read_to_string(&dom_path)?)?;

    let captured_url = dom.get("url").and_then(Value::as_str).unwrap_or("");
    let url_lower = captured_url.to_ascii_lowercase();
    if url_lower.starts_with("chrome-error://")
        || url_lower.starts_with("chrome://")
        || url_lower == "about:blank"
    {
        return Ok(json!({
            "ok": true,
            "available": false,
            "error": format!("Trang web chưa tải được (đang ở {captured_url}). Hãy kiểm tra dev server http/https hoặc mở đúng trang trên Chrome rồi soi lại."),
            "capturedUrl": captured_url,
            "okCount": 0,
            "issueCount": 0,
            "cssIssueCount": 0,
            "specScorePct": null,
            "checks": [],
        }));
    }

    let root_w = ir
        .pointer("/layout/width")
        .and_then(Value::as_f64)
        .filter(|v| *v > 0.0)
        .unwrap_or(1440.0);
    let root_h = ir
        .pointer("/layout/height")
        .and_then(Value::as_f64)
        .filter(|v| *v > 0.0)
        .unwrap_or(900.0);

    let mut figma_specs = Vec::new();
    let mut seen_texts = HashSet::new();
    let mut claimed_surfaces = HashSet::new();
    collect_figma_text_specs(
        &ir,
        root_w,
        root_h,
        None,
        None,
        0,
        &mut seen_texts,
        &mut claimed_surfaces,
        &mut figma_specs,
    );
    let live_specs = load_live_dom_specs(&dom);

    let mut acc = AuditAccum::default();
    let mut matched_live_indices: HashSet<usize> = HashSet::new();
    let mut unmatched_figma_indices: Vec<usize> = Vec::new();
    let mut spatial_matched_count: usize = 0;

    // Tier 1: Exact text match (headings, column headers, buttons, static labels)
    // Tier 1.5: Fuzzy near-match for non-dynamic static copy typos
    for (idx, fg) in figma_specs.iter().enumerate() {
        let exact = live_specs
            .iter()
            .enumerate()
            .filter(|(_, lv)| lv.norm == fg.norm)
            .min_by_key(|(_, lv)| {
                let mut penalty: i32 = 0;
                if let (Some(fs_f), Some(fs_l)) = (fg.font_size, lv.font_size) {
                    if (fs_f - fs_l).abs() > 0.8 {
                        penalty += 30;
                    }
                }
                if let (Some(fw_f), Some(fw_l)) = (fg.font_weight, lv.font_weight) {
                    if (fw_f - fw_l).abs() >= 90 {
                        penalty += 25;
                    }
                }
                if let (Some(c_f), Some(c_l)) = (fg.color, lv.color) {
                    if !c_f.matches(c_l, 14.0) {
                        penalty += 40;
                    }
                }
                if let (Some(ff_f), Some(ff_l)) = (&fg.font_family, &lv.font_family) {
                    if !ff_f.eq_ignore_ascii_case(ff_l) {
                        penalty += 20;
                    }
                }
                penalty
            });
        if let Some((lv_idx, lv)) = exact {
            matched_live_indices.insert(lv_idx);
            acc.dim_text.record(true);
            acc.record_css_pair(idx, fg, lv, &format!("\"{}\"", fg.text), &fg.text, "exact");
            continue;
        }

        if !fg.is_dynamic_hint && fg.norm.chars().count() >= 4 {
            let best_fuzzy = live_specs
                .iter()
                .enumerate()
                .filter(|(lv_idx, _)| !matched_live_indices.contains(lv_idx))
                .map(|(lv_idx, lv)| (lv_idx, lv, levenshtein_sim(&fg.norm, &lv.norm)))
                .filter(|(_, _, sim)| *sim >= 0.74)
                .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((lv_idx, lv, _)) = best_fuzzy {
                matched_live_indices.insert(lv_idx);
                acc.dim_text.record(false);
                let mut txt_obj = json!({
                    "id": format!("txt-{idx}"),
                    "status": "mismatch",
                    "category": "text",
                    "label": format!("Sai chữ: \"{}\"", fg.text),
                    "selector": lv.selector,
                    "detail": format!("Figma \"{}\" ≠ Live \"{}\"", fg.text, lv.text),
                    "figmaRect": norm_rect_to_json(fg.norm_rect),
                    "liveRect": norm_rect_to_json(lv.norm_rect),
                    "figmaText": fg.text,
                    "liveText": lv.text,
                    "matchKind": "fuzzy",
                    "props": [
                        {
                            "prop": "text",
                            "figma": fg.text,
                            "live": lv.text,
                            "ok": false,
                        }
                    ],
                });
                if let Some(sc) = lv.shared_component.as_deref() {
                    if let Some(map) = txt_obj.as_object_mut() {
                        map.insert("sharedComponent".into(), json!(sc));
                    }
                }
                acc.text_issues.push(txt_obj);
                continue;
            }
        }

        unmatched_figma_indices.push(idx);
    }

    // Tier 2: Spatial CSS fallback for dynamic real-data regions (different names/amounts/statuses)
    for idx in unmatched_figma_indices {
        let fg = &figma_specs[idx];
        if real_data_mode && fg.has_coords {
            let spatial_match = live_specs
                .iter()
                .enumerate()
                .filter(|(lv_idx, lv)| !matched_live_indices.contains(lv_idx) && lv.has_coords)
                .filter_map(|(lv_idx, lv)| {
                    let dx = (fg.norm_x - lv.norm_x).abs();
                    let dy = (fg.norm_y - lv.norm_y).abs();
                    if dx > 0.14 || dy > 0.16 {
                        return None;
                    }
                    let mut score = (dx * 1500.0 + dy * 1000.0).round() as i32;
                    if let (Some(fs_f), Some(fs_l)) = (fg.font_size, lv.font_size) {
                        if (fs_f - fs_l).abs() > 3.0 {
                            score += 60;
                        }
                    }
                    if let Some(fg_ctrl) = &fg.control_box {
                        if pick_best_live_box(fg_ctrl, lv, true).is_none() {
                            score += 80;
                        }
                    }
                    Some((lv_idx, lv, score))
                })
                .min_by_key(|(_, _, score)| *score);

            if let Some((lv_idx, lv, _)) = spatial_match {
                matched_live_indices.insert(lv_idx);
                spatial_matched_count += 1;
                let dyn_issue_label = format!("[Data động] \"{}\" ↔ \"{}\"", fg.text, lv.text);
                let dyn_ok_label = format!("[Data động] {}", lv.text);
                acc.record_css_pair(idx, fg, lv, &dyn_issue_label, &dyn_ok_label, "spatial");
                continue;
            }
        }

        // Tier 3: Static UI text missing on Live App (skip dynamic sample cells / digits)
        let has_digit = fg.text.chars().any(|c| c.is_ascii_digit());
        if !fg.is_dynamic_hint && fg.text.chars().count() >= 3 && !has_digit {
            acc.missing_issues.push(json!({
                "id": format!("mis-{idx}"),
                "status": "missing",
                "category": "missing",
                "label": format!("Chưa thấy: \"{}\"", fg.text),
                "selector": "",
                "detail": "Có trong Figma nhưng chưa thấy trên DOM Live (bỏ tick nếu khác data mẫu)",
                "figmaRect": norm_rect_to_json(fg.norm_rect),
                "liveRect": Value::Null,
                "figmaText": fg.text,
                "liveText": "",
                "matchKind": "missing",
            }));
        }
    }

    let total_css_passed =
        acc.dim_typo.passed + acc.dim_spacing.passed + acc.dim_surface.passed + acc.dim_shadow.passed;
    let total_css_failed =
        acc.dim_typo.failed + acc.dim_spacing.failed + acc.dim_surface.failed + acc.dim_shadow.failed;
    let total_css_checked = total_css_passed + total_css_failed;
    let spec_score_pct = if total_css_checked > 0 {
        Some(((total_css_passed as f64 / total_css_checked as f64) * 1000.0).round() / 10.0)
    } else {
        None
    };

    let dedup_by_selector = |items: Vec<Value>| -> Vec<Value> {
        struct DedupGroup {
            item: Value,
            count: usize,
            extra_figma_rects: Vec<Value>,
            extra_live_rects: Vec<Value>,
        }
        let mut order: Vec<String> = Vec::new();
        let mut grouped: std::collections::HashMap<String, DedupGroup> = std::collections::HashMap::new();
        for item in items {
            let sel = item.get("selector").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
            let det = item.get("detail").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
            let cat = item.get("category").and_then(Value::as_str).unwrap_or("").to_string();
            let key = if !sel.is_empty() {
                format!("{cat}|{sel}|{det}")
            } else {
                let lbl = item.get("label").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
                format!("{cat}|{lbl}|{det}")
            };
            if let Some(entry) = grouped.get_mut(&key) {
                entry.count += 1;
                if entry.extra_figma_rects.len() < 6 {
                    if let Some(r) = item.get("figmaRect").filter(|v| v.is_object()) {
                        entry.extra_figma_rects.push(r.clone());
                    }
                }
                if entry.extra_live_rects.len() < 6 {
                    if let Some(r) = item.get("liveRect").filter(|v| v.is_object()) {
                        entry.extra_live_rects.push(r.clone());
                    }
                }
            } else {
                order.push(key.clone());
                grouped.insert(
                    key,
                    DedupGroup {
                        item,
                        count: 1,
                        extra_figma_rects: Vec::new(),
                        extra_live_rects: Vec::new(),
                    },
                );
            }
        }
        order
            .into_iter()
            .filter_map(|k| {
                let mut g = grouped.remove(&k)?;
                if g.count > 1 {
                    if let Some(obj) = g.item.as_object_mut() {
                        let base_lbl = obj
                            .get("label")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        obj.insert("label".into(), json!(format!("{base_lbl} (+{} mục cùng class)", g.count - 1)));
                        obj.insert("occurrences".into(), json!(g.count));
                        if !g.extra_figma_rects.is_empty() {
                            obj.insert("extraFigmaRects".into(), Value::Array(g.extra_figma_rects));
                        }
                        if !g.extra_live_rects.is_empty() {
                            obj.insert("extraLiveRects".into(), Value::Array(g.extra_live_rects));
                        }
                    }
                }
                Some(g.item)
            })
            .collect()
    };

    let typo_issues = dedup_by_selector(acc.typo_issues);
    let spacing_issues = dedup_by_selector(acc.spacing_issues);
    let surface_issues = dedup_by_selector(acc.surface_issues);
    let shadow_issues = dedup_by_selector(acc.shadow_issues);

    let ok_count = acc.ok_checks.len();
    let css_issue_count =
        typo_issues.len() + spacing_issues.len() + surface_issues.len() + shadow_issues.len() + acc.text_issues.len();
    let issue_count = css_issue_count + acc.missing_issues.len();

    // Never report a false "0 CSS errors" when zero Figma elements matched the DOM (e.g. login redirect / wrong route / error page)
    if ok_count == 0 && total_css_checked == 0 && acc.text_issues.is_empty() {
        return Ok(json!({
            "ok": true,
            "available": false,
            "auditVersion": 5,
            "realDataMode": real_data_mode,
            "spatialMatchedCount": spatial_matched_count,
            "error": format!(
                "Không khớp phần tử nào giữa Figma và trang live ({}). Có thể đang ở trang đăng nhập, sai route, hoặc trang chưa load xong.",
                if captured_url.is_empty() { "không rõ URL" } else { captured_url }
            ),
            "capturedUrl": captured_url,
            "okCount": 0,
            "issueCount": 0,
            "cssIssueCount": 0,
            "specScorePct": null,
            "totalFigmaElements": figma_specs.len(),
            "totalLiveElements": live_specs.len(),
            "checks": [],
        }));
    }

    let mut checks: Vec<Value> = Vec::new();
    let mut kept_issue_count = 0usize;
    for chunk in [
        typo_issues.into_iter().take(32).collect::<Vec<_>>(),
        spacing_issues.into_iter().take(32).collect::<Vec<_>>(),
        surface_issues.into_iter().take(32).collect::<Vec<_>>(),
        shadow_issues.into_iter().take(16).collect::<Vec<_>>(),
        acc.text_issues.into_iter().take(16).collect::<Vec<_>>(),
        acc.missing_issues.into_iter().take(16).collect::<Vec<_>>(),
    ] {
        kept_issue_count += chunk.len();
        checks.extend(chunk);
    }
    let truncated_issue_count = issue_count.saturating_sub(kept_issue_count);
    checks.extend(acc.ok_checks.into_iter().take(60));

    let report = json!({
        "ok": true,
        "available": true,
        "auditVersion": 5,
        "realDataMode": real_data_mode,
        "spatialMatchedCount": spatial_matched_count,
        "okCount": ok_count,
        "issueCount": issue_count,
        "cssIssueCount": css_issue_count,
        "truncatedIssueCount": truncated_issue_count,
        "specScorePct": spec_score_pct,
        "totalCssPropsPassed": total_css_passed,
        "totalCssPropsChecked": total_css_checked,
        "dimensions": {
            "typography": acc.dim_typo.to_json(),
            "spacing": acc.dim_spacing.to_json(),
            "surface": acc.dim_surface.to_json(),
            "shadow": acc.dim_shadow.to_json(),
            "text": acc.dim_text.to_json(),
        },
        "totalFigmaElements": figma_specs.len(),
        "totalLiveElements": live_specs.len(),
        "capturedUrl": captured_url,
        "checks": checks,
    });

    let report_path = screen_dir.join("live-audit-report.json");
    let _ = std::fs::write(&report_path, serde_json::to_vec_pretty(&report)?);
    Ok(report)
}

pub fn read_saved_live_audit(screen_dir: &Path) -> Result<Value> {
    let report_path = screen_dir.join("live-audit-report.json");
    if report_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&report_path) {
            if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                if parsed.get("auditVersion").and_then(Value::as_u64) == Some(5) {
                    return Ok(parsed);
                }
            }
        }
    }
    audit_live_dom_vs_figma(screen_dir)
}

/// Automatically starts the project's local dev server (`npm run start` / `npm run dev`)
/// when targeting `localhost:<port>` and the port is not yet listening.
/// Returns `Ok(true)` if a new server was started and became ready, `Ok(false)` if already up or non-local.
pub fn ensure_local_dev_server(target_url: &str, repo_path: &str) -> Result<bool> {
    let trimmed = target_url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or("");
    let host_port = without_scheme.split('/').next().unwrap_or("");
    let (host, port_str) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_ascii_lowercase(), p),
        None => (
            host_port.to_ascii_lowercase(),
            if trimmed.starts_with("https://") { "443" } else { "80" },
        ),
    };
    if host != "localhost" && host != "127.0.0.1" {
        return Ok(false);
    }
    let Ok(port) = port_str.parse::<u16>() else {
        return Ok(false);
    };

    let port_listening = || -> bool {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(180)).is_ok()
    };

    if port_listening() {
        return Ok(false);
    }

    let repo = repo_path.trim();
    if repo.is_empty() {
        bail!(
            "Chưa chạy dev server tại localhost:{port} và chưa cấu hình thư mục Repo. Hãy chạy `npm start` hoặc chọn Repo trong Settings để Kounter tự bật."
        );
    }
    let repo_dir = Path::new(repo);
    let pkg_json = repo_dir.join("package.json");
    if !pkg_json.is_file() {
        bail!(
            "Chưa chạy dev server tại localhost:{port} (không tìm thấy package.json trong `{repo}` để tự bật)."
        );
    }
    let pkg_val: Value = std::fs::read_to_string(&pkg_json)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let scripts = pkg_val.get("scripts").and_then(Value::as_object);
    let script_name = if scripts.and_then(|m| m.get("start")).is_some() {
        "start"
    } else if scripts.and_then(|m| m.get("dev")).is_some() {
        "dev"
    } else {
        bail!(
            "Chưa chạy dev server tại localhost:{port} và package.json không có script `start` hoặc `dev`."
        );
    };

    let npm_bin = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let mut cmd = Command::new(npm_bin);
    util::no_window(&mut cmd);
    let mut child = cmd
        .args(["run", script_name])
        .current_dir(repo_dir)
        .env("PATH", util::augmented_path_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Không thể tự bật `npm run {script_name}` trong `{repo}`"))?;

    let err_tail = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    if let Some(se) = child.stderr.take() {
        let tail_ref = std::sync::Arc::clone(&err_tail);
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader};
            let reader = BufReader::new(se);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut buf) = tail_ref.lock() {
                    buf.push(line);
                    if buf.len() > 24 {
                        let drop_n = buf.len() - 24;
                        buf.drain(0..drop_n);
                    }
                }
            }
        });
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    while std::time::Instant::now() < deadline {
        if port_listening() {
            std::thread::sleep(std::time::Duration::from_millis(600));
            return Ok(true);
        }
        if let Ok(Some(status)) = child.try_wait() {
            let tail = err_tail
                .lock()
                .map(|b| b.iter().rev().take(6).cloned().collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | "))
                .unwrap_or_default();
            bail!("Tự bật `npm run {script_name}` thất bại (exit {status}): {tail}");
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }

    let _ = child.kill();
    let _ = child.wait();
    bail!(
        "Đã tự bật `npm run {script_name}` nhưng sau 45s vẫn chưa thấy localhost:{port} phản hồi. Hãy kiểm tra terminal xem code có lỗi biên dịch không."
    );
}

fn extract_url_path(url: &str) -> String {
    let trimmed = url.trim().to_ascii_lowercase();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(&trimmed);
    let path_start = without_scheme.find('/').unwrap_or(without_scheme.len());
    let path_with_q = &without_scheme[path_start..];
    let path_only = path_with_q
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/');
    path_only.to_string()
}

/// Scores every non-reference Figma frame in `task` against the live tab's URL + extracted DOM texts
/// so 1-click "Soi màn đang mở" automatically finds the right Screen or Modal without manual picking.
pub fn pick_best_matching_screen(
    tasks_dir: &Path,
    task: &Value,
    captured_url: &str,
    dom_json: &Value,
    fallback_screen_id: &str,
) -> Option<(String, String, f64)> {
    let task_id = task.get("id").and_then(Value::as_str).unwrap_or("");
    let screens = task.get("screens").and_then(Value::as_array)?;
    if screens.is_empty() {
        return None;
    }

    let live_texts: HashSet<String> = load_live_dom_specs(dom_json)
        .into_iter()
        .map(|s| s.norm)
        .collect();
    let live_path = extract_url_path(captured_url);

    // Map screen id -> routeHint so child states/modals inherit their parent screen's routeHint
    let route_by_id: std::collections::HashMap<String, String> = screens
        .iter()
        .filter_map(|s| {
            let sid = s.get("id").and_then(Value::as_str)?.to_string();
            let rh = s
                .get("routeHint")
                .and_then(Value::as_str)
                .map(|v| extract_url_path(v))
                .unwrap_or_default();
            Some((sid, rh))
        })
        .collect();

    let mut best: Option<(String, String, f64)> = None;

    for scr in screens {
        let role = scr.get("frameRole").and_then(Value::as_str).unwrap_or("screen");
        if role == "reference" {
            continue;
        }
        let sid = scr.get("id").and_then(Value::as_str).unwrap_or("");
        if sid.is_empty() {
            continue;
        }
        let name = scr
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Screen")
            .to_string();

        let mut score = 0.0f64;

        // 1. Route / URL match (screen's own routeHint or its parent's routeHint)
        let own_route = route_by_id.get(sid).cloned().unwrap_or_default();
        let parent_id = scr
            .get("parentScreenId")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .or_else(|| scr.get("stateOfScreenId").and_then(Value::as_str))
            .unwrap_or("");
        let eff_route = if !own_route.is_empty() {
            own_route
        } else {
            route_by_id.get(parent_id).cloned().unwrap_or_default()
        };
        if !eff_route.is_empty() && !live_path.is_empty() {
            if live_path == eff_route {
                score += 42.0;
            } else if live_path.contains(&eff_route) || eff_route.contains(&live_path) {
                score += 28.0;
            }
        }

        // 2. Figma IR static UI text overlap against live DOM texts
        if !live_texts.is_empty() {
            if let Ok(s_dir) = crate::tasks::screen_dir(tasks_dir, task_id, sid) {
                let ir_path = s_dir.join("design-ir.json");
                if let Ok(raw) = std::fs::read_to_string(&ir_path) {
                    if let Ok(ir) = serde_json::from_str::<Value>(&raw) {
                        let root_w = ir
                            .pointer("/layout/width")
                            .and_then(Value::as_f64)
                            .filter(|v| *v > 0.0)
                            .unwrap_or(1440.0);
                        let root_h = ir
                            .pointer("/layout/height")
                            .and_then(Value::as_f64)
                            .filter(|v| *v > 0.0)
                            .unwrap_or(900.0);
                        let mut fg_specs = Vec::new();
                        let mut seen = HashSet::new();
                        let mut claimed = HashSet::new();
                        collect_figma_text_specs(
                            &ir,
                            root_w,
                            root_h,
                            None,
                            None,
                            0,
                            &mut seen,
                            &mut claimed,
                            &mut fg_specs,
                        );
                        let static_specs: Vec<&FigmaTextSpec> =
                            fg_specs.iter().filter(|f| !f.is_dynamic_hint).collect();
                        if !static_specs.is_empty() {
                            let matched = static_specs
                                .iter()
                                .filter(|f| live_texts.contains(&f.norm))
                                .count();
                            let recall = matched as f64 / static_specs.len() as f64;
                            let precision = matched as f64 / live_texts.len().max(1) as f64;
                            // Weighted F-score + absolute matched anchor count
                            score += recall * 90.0 + precision * 35.0 + (matched.min(25) as f64) * 1.4;
                        }
                    }
                }
            }
        }

        // 3. Mild tie-breaker for root Screen frames over nested variants when overlap is equal
        if role == "screen" && parent_id.is_empty() {
            score += 4.0;
        }
        if sid == fallback_screen_id {
            score += 1.0;
        }

        if best.as_ref().map(|b| score > b.2).unwrap_or(true) {
            best = Some((sid.to_string(), name, score));
        }
    }

    best
}

/// Aggregates CSS Spec audit reports across multiple screens in a feature cluster and
/// deduplicates identical repeated mismatches (e.g., shared header/button/card CSS) into 1 clean Self-Check list.
pub fn aggregate_cluster_live_audit(
    tasks_dir: &Path,
    task: &Value,
    target_screen_ids: &[String],
) -> Result<Value> {
    let task_id = task.get("id").and_then(Value::as_str).unwrap_or("");
    let screens = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let filter_set: HashSet<&str> = target_screen_ids.iter().map(String::as_str).collect();

    let mut dim_totals: std::collections::HashMap<&str, (usize, usize)> = [
        ("typography", (0, 0)),
        ("spacing", (0, 0)),
        ("surface", (0, 0)),
        ("shadow", (0, 0)),
        ("text", (0, 0)),
    ]
    .into_iter()
    .collect();

    struct MergedCheck {
        status: String,
        category: String,
        label: String,
        selector: String,
        shared_component: String,
        detail: String,
        figma_rect: Option<Value>,
        live_rect: Option<Value>,
        figma_text: String,
        live_text: String,
        match_kind: String,
        props: Option<Value>,
        css_fix_block: String,
        screen_ids: Vec<String>,
        screen_names: Vec<String>,
    }

    let mut issue_order: Vec<String> = Vec::new();
    let mut issue_map: std::collections::HashMap<String, MergedCheck> = std::collections::HashMap::new();
    let mut ok_order: Vec<String> = Vec::new();
    let mut ok_map: std::collections::HashMap<String, MergedCheck> = std::collections::HashMap::new();

    let mut scanned_ids: Vec<String> = Vec::new();
    let mut scanned_names: Vec<String> = Vec::new();
    let mut total_raw_issues = 0usize;
    let mut total_css_passed = 0usize;
    let mut total_css_checked = 0usize;

    for scr in &screens {
        let role = scr.get("frameRole").and_then(Value::as_str).unwrap_or("screen");
        if role == "reference" {
            continue;
        }
        let sid = scr.get("id").and_then(Value::as_str).unwrap_or("");
        if sid.is_empty() {
            continue;
        }
        if !filter_set.is_empty() && !filter_set.contains(sid) {
            continue;
        }
        if filter_set.is_empty() && scr.get("hasLivePreview") != Some(&Value::Bool(true)) {
            continue;
        }

        let Ok(s_dir) = crate::tasks::screen_dir(tasks_dir, task_id, sid) else {
            continue;
        };
        let Ok(rep) = read_saved_live_audit(&s_dir) else {
            continue;
        };
        if rep.get("available").and_then(Value::as_bool) != Some(true) {
            continue;
        }

        let sname = scr
            .get("screenName")
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .or_else(|| scr.get("name").and_then(Value::as_str))
            .unwrap_or("Screen")
            .to_string();
        scanned_ids.push(sid.to_string());
        scanned_names.push(sname.clone());

        total_css_passed += rep.get("totalCssPropsPassed").and_then(Value::as_u64).unwrap_or(0) as usize;
        total_css_checked += rep.get("totalCssPropsChecked").and_then(Value::as_u64).unwrap_or(0) as usize;

        if let Some(dims) = rep.get("dimensions").and_then(Value::as_object) {
            for k in ["typography", "spacing", "surface", "shadow", "text"] {
                if let Some(d) = dims.get(k) {
                    let p = d.get("passed").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let f = d.get("failed").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let entry = dim_totals.entry(k).or_insert((0, 0));
                    entry.0 += p;
                    entry.1 += f;
                }
            }
        }

        let checks = rep
            .get("checks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for ch in checks {
            let status = ch.get("status").and_then(Value::as_str).unwrap_or("mismatch").to_string();
            let category = ch.get("category").and_then(Value::as_str).unwrap_or("style").to_string();
            let label = ch.get("label").and_then(Value::as_str).unwrap_or("").to_string();
            let selector = ch.get("selector").and_then(Value::as_str).unwrap_or("").to_string();
            let shared_component = ch
                .get("sharedComponent")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let detail = ch.get("detail").and_then(Value::as_str).unwrap_or("").to_string();
            let figma_rect = ch.get("figmaRect").filter(|v| v.is_object()).cloned();
            let live_rect = ch.get("liveRect").filter(|v| v.is_object()).cloned();
            let figma_text = ch.get("figmaText").and_then(Value::as_str).unwrap_or("").to_string();
            let live_text = ch.get("liveText").and_then(Value::as_str).unwrap_or("").to_string();
            let match_kind = ch.get("matchKind").and_then(Value::as_str).unwrap_or("").to_string();
            let props = ch.get("props").filter(|v| v.is_array()).cloned();
            let css_fix_block = ch.get("cssFixBlock").and_then(Value::as_str).unwrap_or("").to_string();

            if status == "ok" {
                let key = norm_text(&label);
                if let Some(existing) = ok_map.get_mut(&key) {
                    if existing.shared_component.is_empty() && !shared_component.is_empty() {
                        existing.shared_component = shared_component;
                    }
                    if !existing.screen_ids.iter().any(|x| x == sid) {
                        existing.screen_ids.push(sid.to_string());
                        existing.screen_names.push(sname.clone());
                    }
                } else {
                    ok_order.push(key.clone());
                    ok_map.insert(
                        key,
                        MergedCheck {
                            status,
                            category,
                            label,
                            selector,
                            shared_component,
                            detail,
                            figma_rect,
                            live_rect,
                            figma_text,
                            live_text,
                            match_kind,
                            props,
                            css_fix_block,
                            screen_ids: vec![sid.to_string()],
                            screen_names: vec![sname.clone()],
                        },
                    );
                }
            } else {
                total_raw_issues += 1;
                let key = if !selector.trim().is_empty() {
                    format!("{}|{}|{}", category, selector.trim().to_ascii_lowercase(), norm_text(&detail))
                } else {
                    format!("{}|{}|{}", category, norm_text(&label), norm_text(&detail))
                };
                if let Some(existing) = issue_map.get_mut(&key) {
                    if existing.shared_component.is_empty() && !shared_component.is_empty() {
                        existing.shared_component = shared_component;
                    }
                    if !existing.screen_ids.iter().any(|x| x == sid) {
                        existing.screen_ids.push(sid.to_string());
                        existing.screen_names.push(sname.clone());
                    }
                } else {
                    issue_order.push(key.clone());
                    issue_map.insert(
                        key,
                        MergedCheck {
                            status,
                            category,
                            label,
                            selector,
                            shared_component,
                            detail,
                            figma_rect,
                            live_rect,
                            figma_text,
                            live_text,
                            match_kind,
                            props,
                            css_fix_block,
                            screen_ids: vec![sid.to_string()],
                            screen_names: vec![sname.clone()],
                        },
                    );
                }
            }
        }
    }

    if scanned_ids.is_empty() {
        return Ok(json!({
            "ok": true,
            "available": false,
            "isCluster": true,
            "screenCount": 0,
            "screenIds": [],
            "screenNames": [],
            "okCount": 0,
            "issueCount": 0,
            "cssIssueCount": 0,
            "dedupSavedCount": 0,
            "specScorePct": null,
            "checks": [],
        }));
    }

    let mut checks: Vec<Value> = Vec::new();
    let mut css_issue_count = 0usize;
    let mut unique_issue_count = 0usize;
    for (idx, k) in issue_order.iter().enumerate() {
        if let Some(m) = issue_map.get(k) {
            unique_issue_count += 1;
            if m.category != "missing" {
                css_issue_count += 1;
            }
            let mut item = serde_json::Map::new();
            item.insert("id".into(), json!(format!("cl-iss-{idx}")));
            item.insert("status".into(), json!(m.status));
            item.insert("category".into(), json!(m.category));
            item.insert("label".into(), json!(m.label));
            item.insert("selector".into(), json!(m.selector));
            if !m.shared_component.is_empty() {
                item.insert("sharedComponent".into(), json!(m.shared_component));
            }
            item.insert("detail".into(), json!(m.detail));
            item.insert("screenIds".into(), json!(m.screen_ids));
            item.insert("screenNames".into(), json!(m.screen_names));
            if let Some(fr) = &m.figma_rect {
                item.insert("figmaRect".into(), fr.clone());
            }
            if let Some(lr) = &m.live_rect {
                item.insert("liveRect".into(), lr.clone());
            }
            if !m.figma_text.is_empty() {
                item.insert("figmaText".into(), json!(m.figma_text));
            }
            if !m.live_text.is_empty() {
                item.insert("liveText".into(), json!(m.live_text));
            }
            if !m.match_kind.is_empty() {
                item.insert("matchKind".into(), json!(m.match_kind));
            }
            if let Some(props) = &m.props {
                item.insert("props".into(), props.clone());
            }
            if !m.css_fix_block.is_empty() {
                item.insert("cssFixBlock".into(), json!(m.css_fix_block));
            }
            checks.push(Value::Object(item));
        }
    }

    let ok_count = ok_order.len();
    for (idx, k) in ok_order.iter().take(50).enumerate() {
        if let Some(m) = ok_map.get(k) {
            let mut item = serde_json::Map::new();
            item.insert("id".into(), json!(format!("cl-ok-{idx}")));
            item.insert("status".into(), json!(m.status));
            item.insert("category".into(), json!(m.category));
            item.insert("label".into(), json!(m.label));
            item.insert("selector".into(), json!(m.selector));
            if !m.shared_component.is_empty() {
                item.insert("sharedComponent".into(), json!(m.shared_component));
            }
            item.insert("detail".into(), json!(m.detail));
            item.insert("screenIds".into(), json!(m.screen_ids));
            item.insert("screenNames".into(), json!(m.screen_names));
            if let Some(fr) = &m.figma_rect {
                item.insert("figmaRect".into(), fr.clone());
            }
            if let Some(lr) = &m.live_rect {
                item.insert("liveRect".into(), lr.clone());
            }
            if !m.figma_text.is_empty() {
                item.insert("figmaText".into(), json!(m.figma_text));
            }
            if !m.live_text.is_empty() {
                item.insert("liveText".into(), json!(m.live_text));
            }
            if !m.match_kind.is_empty() {
                item.insert("matchKind".into(), json!(m.match_kind));
            }
            if let Some(props) = &m.props {
                item.insert("props".into(), props.clone());
            }
            checks.push(Value::Object(item));
        }
    }

    let spec_score_pct = if total_css_checked > 0 {
        Some(((total_css_passed as f64 / total_css_checked as f64) * 1000.0).round() / 10.0)
    } else {
        None
    };

    let dedup_saved = total_raw_issues.saturating_sub(unique_issue_count);
    let dim_val = |k: &str| {
        let (p, f) = dim_totals.get(k).copied().unwrap_or((0, 0));
        json!({ "passed": p, "failed": f })
    };

    Ok(json!({
        "ok": true,
        "available": true,
        "isCluster": true,
        "screenCount": scanned_ids.len(),
        "screenIds": scanned_ids,
        "screenNames": scanned_names,
        "okCount": ok_count,
        "issueCount": unique_issue_count,
        "cssIssueCount": css_issue_count,
        "dedupSavedCount": dedup_saved,
        "specScorePct": spec_score_pct,
        "totalCssPropsPassed": total_css_passed,
        "totalCssPropsChecked": total_css_checked,
        "dimensions": {
            "typography": dim_val("typography"),
            "spacing": dim_val("spacing"),
            "surface": dim_val("surface"),
            "shadow": dim_val("shadow"),
            "text": dim_val("text"),
        },
        "checks": checks,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_data_url_png_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("screens/s1/live-preview.png");
        let raw = vec![0x89u8; 128];
        let b64 = base64::engine::general_purpose::STANDARD.encode(&raw);
        let data_url = format!("data:image/png;base64,{b64}");
        let written = save_base64_image(&data_url, &out).unwrap();
        assert_eq!(written, 128);
        assert!(out.is_file());
        assert_eq!(std::fs::read(&out).unwrap(), raw);
    }

    #[test]
    fn rejects_invalid_base64_and_bad_urls() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("bad.png");
        assert!(save_base64_image("not-valid-base64!!!", &out).is_err());
        assert!(save_base64_image("", &out).is_err());
        assert!(validate_http_url("http://localhost:4200/oa/employees").is_ok());
        assert!(validate_http_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn filters_devtools_and_extension_tabs() {
        let raw = json!([
            { "id": "1", "type": "page", "title": "Viettel OA", "url": "http://localhost:4200/oa/employees" },
            { "id": "2", "type": "page", "title": "DevTools", "url": "devtools://devtools/bundled/inspector.html" },
            { "id": "3", "type": "background_page", "title": "BG", "url": "chrome-extension://abc" }
        ]);
        let tabs = filter_page_tabs(&raw);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0]["id"], "1");
    }

    #[test]
    fn parses_chrome_devtools_active_port_and_css_vars_tokens() {
        let (port, ws) =
            parse_devtools_active_port_content("54321\n/devtools/browser/abc-123\n").unwrap();
        assert_eq!(port, 54321);
        assert_eq!(ws, "/devtools/browser/abc-123");

        assert_eq!(
            parse_primary_font_family("var(--Font-family-body, \"Google Sans Flex\")"),
            Some("Google Sans Flex".into())
        );
        assert_eq!(
            parse_css_px("var(--Line-height-text-sm, 20px) /* 142.857% */"),
            Some(20.0)
        );
        let c = parse_css_rgba("var(--text-primary, #E03)").unwrap();
        assert_eq!((c.r, c.g, c.b), (238, 0, 51));
        assert!(parse_css_rgba("rgba(0, 0, 0, 0)").is_none());

        let sh_fg = parse_shadow("0 1px 4px 0 var(--alpha-black-20, rgba(0, 0, 0, 0.20))").unwrap();
        let sh_lv = parse_shadow("rgba(0, 0, 0, 0.2) 0px 1px 4px 0px").unwrap();
        assert!(shadows_match(&sh_fg, &sh_lv));
    }

    #[test]
    fn audits_full_10_property_css_design_spec_parity() {
        let tmp = tempfile::tempdir().unwrap();
        let sdir = tmp.path();
        std::fs::write(
            sdir.join("design-ir.json"),
            serde_json::to_string(&json!({
                "id": "root",
                "name": "Root",
                "layout": { "width": 1440, "height": 1024 },
                "children": [
                    {
                        "id": "title",
                        "name": "Title",
                        "text": "Quản lý gói",
                        "css": {
                            "font-family": "var(--font-body, \"Google Sans Flex\")",
                            "font-size": "20px",
                            "font-weight": "600",
                            "line-height": "28px",
                            "color": "#1D1D1D"
                        }
                    },
                    {
                        "id": "btn-export",
                        "name": "Button Default",
                        "css": {
                            "background": "var(--bg-dark, #1D1D1D)",
                            "border": "1px solid #1D1D1D",
                            "border-radius": "var(--radius-full, 9999px)",
                            "box-shadow": "0 2px 8px 0 rgba(0, 0, 0, 0.16)",
                            "padding": "var(--spacing-md, 8px) var(--spacing-lg, 12px)",
                            "gap": "8px"
                        },
                        "layout": {
                            "width": 154,
                            "height": 44,
                            "layoutMode": "HORIZONTAL",
                            "itemSpacing": 8,
                            "paddingTop": 8,
                            "paddingRight": 12,
                            "paddingBottom": 8,
                            "paddingLeft": 12
                        },
                        "children": [
                            { "id": "btn-ic", "name": "Icon" },
                            {
                                "id": "btn-lbl",
                                "name": "Label",
                                "text": "Xuất báo cáo",
                                "css": {
                                    "font-family": "\"Google Sans Flex\"",
                                    "font-size": "14px",
                                    "font-weight": "500",
                                    "line-height": "20px",
                                    "color": "#FFFFFF"
                                }
                            }
                        ]
                    },
                    {
                        "id": "clear-btn",
                        "name": "ClearBtn",
                        "text": "Xoá bộ lọc",
                        "css": { "font-size": "14px", "color": "#4B5563" }
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        std::fs::write(
            sdir.join("live-dom-audit.json"),
            serde_json::to_string(&json!({
                "url": "http://localhost:4200/packages",
                "elements": [
                    {
                        "tag": "h1",
                        "selector": "h1.page-title",
                        "text": "Quản lý gói",
                        "fontFamily": "\"Google Sans Flex\", sans-serif",
                        "fontSize": "20px",
                        "fontWeight": "600",
                        "lineHeight": "28px",
                        "color": "rgb(29, 29, 29)",
                        "boxes": []
                    },
                    {
                        "tag": "span",
                        "selector": "span.btn-text",
                        "text": "Xuất báo cáo",
                        "fontFamily": "Inter, sans-serif",
                        "fontSize": "12px",
                        "fontWeight": "400",
                        "lineHeight": "16px",
                        "color": "rgb(255, 255, 255)",
                        "boxes": [
                            {
                                "selector": "button.btn-export",
                                "tag": "button",
                                "width": 140,
                                "height": 36,
                                "backgroundColor": "rgb(238, 0, 51)",
                                "backgroundImage": "",
                                "borderWidth": 0,
                                "borderStyle": "none",
                                "borderColor": "",
                                "borderRadius": "6px",
                                "borderRadiusPx": 6,
                                "boxShadow": "",
                                "padding": [4, 16, 4, 16],
                                "gap": [4, 4],
                                "textLen": 12
                            }
                        ]
                    },
                    {
                        "tag": "button",
                        "selector": "button.clear-btn",
                        "text": "Xóa bộ lọc",
                        "fontFamily": "\"Google Sans Flex\", sans-serif",
                        "fontSize": "14px",
                        "fontWeight": "400",
                        "lineHeight": "20px",
                        "color": "rgb(75, 85, 99)",
                        "boxes": []
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let report = audit_live_dom_vs_figma(sdir).unwrap();
        assert_eq!(report["okCount"].as_u64(), Some(1), "Quản lý gói should match 100%: {report}");
        assert!(report["specScorePct"].as_f64().unwrap() > 0.0);
        assert!(report["specScorePct"].as_f64().unwrap() < 100.0);
        let checks = report["checks"].as_array().unwrap();
        assert!(checks.iter().any(|c| c["category"] == "typography" && c["detail"].as_str().unwrap().contains("font-family")));
        assert!(checks.iter().any(|c| c["category"] == "typography" && c["detail"].as_str().unwrap().contains("line-height")));
        assert!(checks.iter().any(|c| c["category"] == "spacing" && c["detail"].as_str().unwrap().contains("min-height: Figma 44px ≠ Live 36px")));
        assert!(checks.iter().any(|c| c["category"] == "spacing" && c["detail"].as_str().unwrap().contains("padding: Figma 8px 12px ≠ Live 4px 16px")));
        assert!(checks.iter().any(|c| c["category"] == "spacing" && c["detail"].as_str().unwrap().contains("gap: Figma 8px ≠ Live 4px")));
        assert!(checks.iter().any(|c| c["category"] == "surface" && c["detail"].as_str().unwrap().contains("background: Figma #1D1D1D ≠ Live #EE0033")));
        assert!(checks.iter().any(|c| c["category"] == "surface" && c["detail"].as_str().unwrap().contains("border: thiếu viền")));
        assert!(checks.iter().any(|c| c["category"] == "surface" && c["detail"].as_str().unwrap().contains("border-radius: Figma 9999px (pill) ≠ Live 6px")));
        assert!(checks.iter().any(|c| c["category"] == "shadow" && c["detail"].as_str().unwrap().contains("box-shadow: thiếu shadow")));
        assert!(checks.iter().any(|c| c["category"] == "text" && c["detail"].as_str().unwrap().contains("Xoá bộ lọc")));
        assert!(sdir.join("live-audit-report.json").is_file());
    }

    #[test]
    fn auto_matches_open_tab_and_deduplicates_cluster_css_issues() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path();
        let tid = "feat-demo";
        let s1_dir = tasks_dir.join(tid).join("screens/s1");
        let s2_dir = tasks_dir.join(tid).join("screens/s2");
        std::fs::create_dir_all(&s1_dir).unwrap();
        std::fs::create_dir_all(&s2_dir).unwrap();

        let shared_btn = json!({
            "id": "btn",
            "name": "ExportBtn",
            "css": { "background": "#1D1D1D", "border-radius": "9999px" },
            "layout": { "width": 150, "height": 44 },
            "children": [{ "id": "b-lbl", "text": "Xuất báo cáo", "css": { "font-size": "14px", "color": "#FFFFFF" } }]
        });
        std::fs::write(
            s1_dir.join("design-ir.json"),
            serde_json::to_string(&json!({
                "id": "r1",
                "children": [
                    { "id": "t1", "text": "Thống kê bài viết", "css": { "font-size": "20px", "color": "#1D1D1D" } },
                    shared_btn
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            s2_dir.join("design-ir.json"),
            serde_json::to_string(&json!({
                "id": "r2",
                "children": [
                    { "id": "t2", "text": "Quản lý chiến dịch", "css": { "font-size": "20px", "color": "#1D1D1D" } },
                    shared_btn
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let dom_s1 = json!({
            "url": "http://localhost:4200/analytics/posts",
            "elements": [
                { "selector": "h1.title", "text": "Thống kê bài viết", "fontSize": "20px", "color": "rgb(29, 29, 29)", "boxes": [] },
                { "selector": "button.export", "text": "Xuất báo cáo", "fontSize": "12px", "color": "rgb(255, 255, 255)", "boxes": [] }
            ]
        });
        let dom_s2 = json!({
            "url": "http://localhost:4200/campaigns",
            "elements": [
                { "selector": "h1.title", "text": "Quản lý chiến dịch", "fontSize": "20px", "color": "rgb(29, 29, 29)", "boxes": [] },
                { "selector": "button.export", "text": "Xuất báo cáo", "fontSize": "12px", "color": "rgb(255, 255, 255)", "boxes": [] }
            ]
        });
        std::fs::write(s1_dir.join("live-dom-audit.json"), serde_json::to_string(&dom_s1).unwrap()).unwrap();
        std::fs::write(s2_dir.join("live-dom-audit.json"), serde_json::to_string(&dom_s2).unwrap()).unwrap();

        let task = json!({
            "id": tid,
            "screens": [
                { "id": "s1", "name": "Màn 1: Bài viết", "frameRole": "screen", "routeHint": "/analytics/posts", "hasLivePreview": true },
                { "id": "s2", "name": "Màn 2: Chiến dịch", "frameRole": "screen", "routeHint": "/campaigns", "hasLivePreview": true }
            ]
        });

        let matched = pick_best_matching_screen(
            tasks_dir,
            &task,
            "http://localhost:4200/campaigns?tab=1",
            &dom_s2,
            "s1",
        )
        .unwrap();
        assert_eq!(matched.0, "s2", "Should auto-match /campaigns to s2");

        let cluster = aggregate_cluster_live_audit(tasks_dir, &task, &["s1".into(), "s2".into()]).unwrap();
        assert_eq!(cluster["screenCount"].as_u64(), Some(2));
        // Both screens share the same button's typography + surface mismatches (4 raw -> 2 deduped)
        assert_eq!(cluster["issueCount"].as_u64(), Some(2), "Expected 2 deduped issues: {cluster}");
        assert_eq!(cluster["dedupSavedCount"].as_u64(), Some(2));
        for ch in cluster["checks"].as_array().unwrap().iter().filter(|c| c["status"] == "mismatch") {
            assert_eq!(ch["screenIds"].as_array().unwrap().len(), 2);
        }

        // Verify chrome-error:// pages are rejected as available=false (never reported as 0 CSS issues)
        let err_dir = tasks_dir.join(tid).join("screens/s_err");
        std::fs::create_dir_all(&err_dir).unwrap();
        std::fs::copy(s1_dir.join("design-ir.json"), err_dir.join("design-ir.json")).unwrap();
        std::fs::write(
            err_dir.join("live-dom-audit.json"),
            serde_json::to_string(&json!({
                "url": "chrome-error://chromewebdata/",
                "elements": [{ "text": "This page isn't working", "boxes": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        let err_rep = audit_live_dom_vs_figma(&err_dir).unwrap();
        assert_eq!(err_rep["available"].as_bool(), Some(false));
        assert!(err_rep["error"].as_str().unwrap_or("").contains("chrome-error://"));
    }

    #[test]
    fn skips_global_header_preserves_outer_button_and_groups_by_selector() {
        let tmp = tempfile::tempdir().unwrap();
        let sdir = tmp.path();
        std::fs::write(
            sdir.join("design-ir.json"),
            serde_json::to_string(&json!({
                "id": "root",
                "name": "Page",
                "layout": { "width": 1440, "height": 1024 },
                "children": [
                    {
                        "id": "hdr",
                        "name": "Header - latest",
                        "layout": { "width": 1424, "height": 82, "ry": 8 },
                        "children": [
                            { "id": "nav1", "text": "Tin nhắn", "css": { "font-size": "14px", "color": "#1D1D1D" } }
                        ]
                    },
                    {
                        "id": "btn-outer",
                        "name": "Button Default",
                        "css": { "background": "#1D1D1D", "border-radius": "9999px" },
                        "layout": { "width": 154, "height": 44, "paddingTop": 8, "paddingRight": 12, "paddingBottom": 8, "paddingLeft": 12 },
                        "children": [
                            {
                                "id": "btn-inner-wrap",
                                "name": "Button",
                                "layout": { "width": 102, "height": 28, "paddingTop": 2, "paddingRight": 0, "paddingBottom": 2, "paddingLeft": 0 },
                                "children": [
                                    { "id": "btn-lbl", "text": "Xuất báo cáo", "css": { "font-size": "14px", "color": "#FFFFFF" } }
                                ]
                            }
                        ]
                    },
                    {
                        "id": "th1",
                        "name": "Col1",
                        "layout": { "width": 100, "height": 48, "paddingTop": 12, "paddingRight": 8, "paddingBottom": 12, "paddingLeft": 8 },
                        "children": [{ "id": "th1-t", "text": "STT", "css": { "font-size": "14px", "color": "#1D1D1D" } }]
                    },
                    {
                        "id": "th2",
                        "name": "Col2",
                        "layout": { "width": 140, "height": 48, "paddingTop": 12, "paddingRight": 8, "paddingBottom": 12, "paddingLeft": 8 },
                        "children": [{ "id": "th2-t", "text": "Tiêu đề", "css": { "font-size": "14px", "color": "#1D1D1D" } }]
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        std::fs::write(
            sdir.join("live-dom-audit.json"),
            serde_json::to_string(&json!({
                "url": "https://localhost:4200/analytics/post-interaction",
                "elements": [
                    {
                        "selector": "span",
                        "text": "Xuất báo cáo",
                        "fontSize": "14px",
                        "color": "rgb(255, 255, 255)",
                        "boxes": [{
                            "selector": "button.export-btn",
                            "width": 154,
                            "height": 44,
                            "backgroundColor": "rgb(29, 29, 29)",
                            "borderRadius": "9999px",
                            "borderRadiusPx": 9999,
                            "padding": [8, 12, 8, 12],
                            "textLen": 12
                        }]
                    },
                    {
                        "selector": "th",
                        "text": "STT",
                        "fontSize": "14px",
                        "color": "rgb(29, 29, 29)",
                        "boxes": [{ "selector": "th", "width": 100, "height": 45, "padding": [12, 20, 12, 20], "textLen": 3 }]
                    },
                    {
                        "selector": "th",
                        "text": "Tiêu đề",
                        "fontSize": "14px",
                        "color": "rgb(29, 29, 29)",
                        "boxes": [{ "selector": "th", "width": 140, "height": 45, "padding": [12, 20, 12, 20], "textLen": 7 }]
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let report = audit_live_dom_vs_figma(sdir).unwrap();
        let checks = report["checks"].as_array().unwrap();
        // Global header "Tin nhắn" must be skipped completely
        assert!(!checks.iter().any(|c| c["label"].as_str().unwrap_or("").contains("Tin nhắn")));
        // Outer 44px Button Default must match 100% (no false 28px mismatch!)
        assert!(checks.iter().any(|c| c["status"] == "ok" && c["label"] == "Xuất báo cáo"));
        // Both `th` mismatches must collapse into 1 grouped check with occurrences == 2
        let th_issues: Vec<&Value> = checks.iter().filter(|c| c["selector"] == "th" && c["status"] == "mismatch").collect();
        assert_eq!(th_issues.len(), 1, "Expected 1 grouped th check: {checks:?}");
        assert_eq!(th_issues[0]["occurrences"].as_u64(), Some(2));
    }

    #[test]
    fn infer_live_case_plan_detects_empty_error_loading_and_modal_trigger() {
        assert_eq!(
            infer_live_case_plan(&json!({
                "frameRole": "screen",
                "name": "Quản lý nhân sự",
                "stateLabel": "Mặc định"
            })),
            LiveCasePlan {
                api_mode: "none".into(),
                trigger_text: String::new(),
                label: "Data thật".into(),
            }
        );

        assert_eq!(
            infer_live_case_plan(&json!({
                "frameRole": "state",
                "name": "Quản lý nhân sự - Trống",
                "stateLabel": "Trống"
            }))
            .api_mode,
            "empty"
        );

        assert_eq!(
            infer_live_case_plan(&json!({
                "frameRole": "state",
                "name": "Màn danh sách - Lỗi server",
                "stateLabel": "Lỗi"
            }))
            .api_mode,
            "error"
        );

        assert_eq!(
            infer_live_case_plan(&json!({
                "frameRole": "state",
                "name": "Skeleton",
                "stateLabel": "Đang tải"
            }))
            .api_mode,
            "loading"
        );

        let modal_plan = infer_live_case_plan(&json!({
            "frameRole": "component",
            "componentName": "Modal Upload Excel",
            "displayCondition": "Khi bấm nút \"Import Excel\" trên toolbar"
        }));
        assert_eq!(modal_plan.api_mode, "none");
        assert_eq!(modal_plan.trigger_text, "Import Excel");
        assert_eq!(modal_plan.label, "Click: Import Excel");
    }

    #[test]
    fn audit_live_dom_matches_dynamic_real_data_spatially_without_false_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let sdir = tmp.path();
        std::fs::write(
            sdir.join("design-ir.json"),
            serde_json::to_string(&json!({
                "id": "root",
                "layout": { "width": 1440, "height": 900 },
                "children": [
                    {
                        "id": "hdr-name",
                        "text": "Họ và tên",
                        "layout": { "rx": 100, "ry": 120, "width": 160, "height": 24 },
                        "css": { "font-size": "14px", "color": "#1D1D1D" }
                    },
                    {
                        "id": "cell-name",
                        "text": "Nguyễn Văn A",
                        "layout": { "rx": 100, "ry": 200, "width": 180, "height": 22 },
                        "css": { "font-size": "14px", "color": "#1D1D1D" }
                    },
                    {
                        "id": "cell-salary",
                        "text": "15.000.000 đ",
                        "layout": { "rx": 360, "ry": 200, "width": 140, "height": 22 },
                        "css": { "font-size": "14px", "color": "#1D1D1D" }
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        std::fs::write(
            sdir.join("live-dom-audit.json"),
            serde_json::to_string(&json!({
                "url": "http://localhost:4200/employees",
                "viewportWidth": 1440,
                "viewportHeight": 900,
                "elements": [
                    {
                        "tag": "th",
                        "selector": "th.col-name",
                        "text": "Họ và tên",
                        "fontSize": "14px",
                        "color": "rgb(29, 29, 29)",
                        "rect": { "x": 100, "y": 120, "width": 160, "height": 24 },
                        "boxes": []
                    },
                    {
                        "tag": "td",
                        "selector": "td.emp-name",
                        "text": "Trần Thị Minh Châu",
                        "fontSize": "12px",
                        "color": "rgb(238, 0, 51)",
                        "rect": { "x": 108, "y": 204, "width": 190, "height": 22 },
                        "boxes": []
                    },
                    {
                        "tag": "td",
                        "selector": "td.emp-salary",
                        "text": "42.500.000 đ",
                        "fontSize": "14px",
                        "color": "rgb(29, 29, 29)",
                        "rect": { "x": 365, "y": 204, "width": 140, "height": 22 },
                        "boxes": []
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let report = audit_live_dom_vs_figma(sdir).unwrap();
        assert_eq!(report["auditVersion"].as_u64(), Some(5));
        assert_eq!(report["realDataMode"].as_bool(), Some(true));
        assert_eq!(report["spatialMatchedCount"].as_u64(), Some(2), "{report}");
        let checks = report["checks"].as_array().unwrap();
        // No false missing alerts for Figma placeholder name or amount
        assert!(!checks.iter().any(|c| c["category"] == "missing"), "{checks:?}");
        // Dynamic employee cell CSS mismatches ARE caught spatially WITH Visual Proof rects + props + cssFixBlock!
        let emp_issue = checks
            .iter()
            .find(|c| {
                c["category"] == "typography"
                    && c["selector"] == "td.emp-name"
                    && c["label"].as_str().unwrap_or("").contains("[Data động]")
            })
            .expect("Expected dynamic emp-name typography mismatch");
        assert!(emp_issue["figmaRect"]["x"].as_f64().is_some());
        assert!(emp_issue["liveRect"]["x"].as_f64().is_some());
        assert_eq!(emp_issue["matchKind"].as_str(), Some("spatial"));
        let props = emp_issue["props"].as_array().unwrap();
        assert!(props.iter().any(|p| p["prop"] == "font-size" && p["ok"] == false));
        let color_p = props.iter().find(|p| p["prop"] == "color").unwrap();
        assert_eq!(color_p["swatchFigma"].as_str(), Some("#1D1D1D"));
        assert_eq!(color_p["swatchLive"].as_str(), Some("#EE0033"));
        let fix_block = emp_issue["cssFixBlock"].as_str().unwrap();
        assert!(fix_block.contains("td.emp-name") && fix_block.contains("font-size: 14px;"), "{fix_block}");

        // OK checks also include rects & passed props
        let ok_hdr = checks.iter().find(|c| c["status"] == "ok" && c["label"] == "Họ và tên").unwrap();
        assert!(ok_hdr["figmaRect"]["w"].as_f64().is_some());
        assert!(ok_hdr["liveRect"]["w"].as_f64().is_some());
        assert!(ok_hdr["props"].as_array().unwrap().iter().all(|p| p["ok"] == true));
    }

    #[test]
    fn dedup_preserves_extra_rects_and_cluster_preserves_props_and_css_fix() {
        let tmp = tempfile::tempdir().unwrap();
        let tasks_dir = tmp.path();
        let tid = "feat-proof";
        let s1 = tasks_dir.join(tid).join("screens/s1");
        let s2 = tasks_dir.join(tid).join("screens/s2");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::create_dir_all(&s2).unwrap();

        let make_ir = |title: &str| {
            json!({
                "id": "r",
                "layout": { "width": 1440, "height": 900 },
                "children": [
                    { "id": "t", "text": title, "layout": { "rx": 40, "ry": 40, "width": 200, "height": 28 }, "css": { "font-size": "20px", "color": "#1D1D1D" } },
                    { "id": "c1", "text": "Cột 1", "layout": { "rx": 40, "ry": 120, "width": 80, "height": 20 }, "css": { "font-size": "14px", "color": "#1D1D1D" } },
                    { "id": "c2", "text": "Cột 2", "layout": { "rx": 180, "ry": 120, "width": 80, "height": 20 }, "css": { "font-size": "14px", "color": "#1D1D1D" } }
                ]
            })
        };
        std::fs::write(s1.join("design-ir.json"), serde_json::to_string(&make_ir("Màn một")).unwrap()).unwrap();
        std::fs::write(s2.join("design-ir.json"), serde_json::to_string(&make_ir("Màn hai")).unwrap()).unwrap();

        let make_dom = |title: &str| {
            json!({
                "url": "http://localhost:4200/demo",
                "viewportWidth": 1440,
                "viewportHeight": 900,
                "elements": [
                    { "selector": "h1", "text": title, "fontSize": "20px", "color": "rgb(29, 29, 29)", "rect": { "x": 40, "y": 40, "width": 200, "height": 28 }, "boxes": [] },
                    { "selector": "th.col", "sharedComponent": "app-base-table", "text": "Cột 1", "fontSize": "12px", "color": "rgb(29, 29, 29)", "rect": { "x": 40, "y": 120, "width": 80, "height": 20 }, "boxes": [] },
                    { "selector": "th.col", "text": "Cột 2", "fontSize": "12px", "color": "rgb(29, 29, 29)", "rect": { "x": 180, "y": 120, "width": 80, "height": 20 }, "boxes": [] }
                ]
            })
        };
        std::fs::write(s1.join("live-dom-audit.json"), serde_json::to_string(&make_dom("Màn một")).unwrap()).unwrap();
        std::fs::write(s2.join("live-dom-audit.json"), serde_json::to_string(&make_dom("Màn hai")).unwrap()).unwrap();

        let r1 = audit_live_dom_vs_figma(&s1).unwrap();
        let th_issue = r1["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["selector"] == "th.col" && c["status"] == "mismatch")
            .unwrap();
        assert_eq!(th_issue["occurrences"].as_u64(), Some(2));
        assert_eq!(th_issue["extraLiveRects"].as_array().unwrap().len(), 1);
        assert_eq!(th_issue["extraFigmaRects"].as_array().unwrap().len(), 1);

        let task = json!({
            "id": tid,
            "screens": [
                { "id": "s1", "name": "M1", "hasLivePreview": true },
                { "id": "s2", "name": "M2", "hasLivePreview": true }
            ]
        });
        let cluster = aggregate_cluster_live_audit(tasks_dir, &task, &["s1".into(), "s2".into()]).unwrap();
        let cl_iss = cluster["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["status"] == "mismatch" && c["selector"] == "th.col")
            .unwrap();
        assert!(!cl_iss["props"].as_array().unwrap().is_empty());
        assert!(cl_iss["cssFixBlock"].as_str().unwrap().contains("font-size: 14px;"));
        assert!(cl_iss["figmaRect"]["x"].as_f64().is_some());
        assert!(cl_iss["liveRect"]["x"].as_f64().is_some());
        assert_eq!(th_issue["sharedComponent"].as_str(), Some("app-base-table"));
        assert_eq!(cl_iss["sharedComponent"].as_str(), Some("app-base-table"));
    }
}
