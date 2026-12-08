//! Core constants, UTF-16 helpers, Unicode NFC normalization, `gdocs` CLI runner,
//! and PNG upload downscaler for the native Rust TLGP Google Docs publisher.

use anyhow::{anyhow, bail, Result};
use icu_normalizer::ComposingNormalizerBorrowed;
use image::imageops::FilterType;
use once_cell::sync::Lazy;
use rand::Rng;
use regex::Regex;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const FONT_FAMILY: &str = "Times New Roman";
pub const BODY_FONT_PT: f64 = 12.0;
pub const TABLE_FONT_PT: f64 = 11.0;
pub const PLACEHOLDER_FONT_PT: f64 = 11.0;

pub const UI_HEADERS: [&str; 7] = [
    "STT",
    "Tên",
    "Loại Control",
    "Bắt buộc",
    "Độ dài tối đa",
    "Chỉnh sửa",
    "Mô tả",
];
pub const INTERACTION_HEADERS: [&str; 2] = ["Hành động của tác nhân", "Phản ứng của hệ thống"];

pub const BLACK: [f64; 3] = [0.0, 0.0, 0.0];
pub const MUTED_GRAY: [f64; 3] = [0.4, 0.4, 0.4];
pub const HEADER_BG: [f64; 3] = [242.0 / 255.0, 242.0 / 255.0, 242.0 / 255.0];
pub const BORDER_GRAY: [f64; 3] = [127.0 / 255.0, 127.0 / 255.0, 127.0 / 255.0];

pub const DEFAULT_STOP_HEADINGS: [&str; 3] = [
    "chi tiết các nghiệp vụ ảnh hưởng",
    "các nghiệp vụ ảnh hưởng",
    "nghiệp vụ ảnh hưởng",
];

static HEADING_LEVEL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^HEADING_([1-6])$").unwrap());
static LEADING_NUM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\s*\d+(?:\.\d+)*\.?\s+").unwrap());
static MODULE_PREFIX_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:phân hệ|module|chức năng)\s+").unwrap());
static MULTI_WS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());

pub fn heading_font_pt(level: u8) -> f64 {
    match level {
        1 => 17.0,
        2 => 16.0,
        3 => 15.0,
        4 => 14.0,
        5 => 13.0,
        _ => 13.0,
    }
}

/// Return Google Docs API character length (UTF-16 code units).
pub fn u16len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Normalize text to Unicode NFC (mirrors Python `unicodedata.normalize("NFC", text)`).
pub fn normalize_nfc(text: &str) -> String {
    let normalizer = ComposingNormalizerBorrowed::new_nfc();
    normalizer.normalize(text).into_owned()
}

/// Build a Docs API Location object.
pub fn tab_loc(index: usize, tab_id: &str) -> Value {
    if tab_id.is_empty() {
        json!({ "index": index })
    } else {
        json!({ "index": index, "tabId": tab_id })
    }
}

/// Build a Docs API Range object.
pub fn tab_range(start: usize, end: usize, tab_id: &str) -> Value {
    if tab_id.is_empty() {
        json!({ "startIndex": start, "endIndex": end })
    } else {
        json!({ "startIndex": start, "endIndex": end, "tabId": tab_id })
    }
}

/// Build a Docs API OptionalColor wrapper.
pub fn rgb_color(rgb: [f64; 3]) -> Value {
    json!({
        "color": {
            "rgbColor": {
                "red": rgb[0],
                "green": rgb[1],
                "blue": rgb[2],
            }
        }
    })
}

pub fn json_usize(v: Option<&Value>, default: usize) -> usize {
    match v {
        Some(Value::Number(n)) => n
            .as_u64()
            .map(|x| x as usize)
            .or_else(|| n.as_i64().map(|x| if x > 0 { x as usize } else { 0 }))
            .or_else(|| n.as_f64().map(|x| if x > 0.0 { x as usize } else { 0 }))
            .unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse::<usize>().unwrap_or(default),
        _ => default,
    }
}

pub fn json_i64(v: Option<&Value>, default: i64) -> i64 {
    match v {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|x| x as i64))
            .or_else(|| n.as_f64().map(|x| x as i64))
            .unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(default),
        _ => default,
    }
}

pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_on_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin_name);
        if is_executable(&cand) {
            return Some(cand);
        }
    }
    None
}

/// Find the `gdocs` CLI binary, preferring `PATH` so Antigravity plugin OAuth shims work first.
pub fn resolve_gdocs_bin(explicit: &str) -> Result<String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if !explicit.trim().is_empty() {
        candidates.push(PathBuf::from(explicit.trim()));
    }
    if let Ok(env_bin) = std::env::var("GDOCS_BIN") {
        if !env_bin.trim().is_empty() {
            candidates.push(PathBuf::from(env_bin.trim()));
        }
    }
    if let Some(which_hit) = find_on_path("gdocs") {
        candidates.push(which_hit);
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".gemini/antigravity/bin/gdocs"));
        candidates.push(home.join(".gemini/config/plugins/gdocs/skills/gdocs/scripts/gdocs"));
    }

    for cand in candidates {
        if is_executable(&cand) {
            return Ok(cand.to_string_lossy().into_owned());
        }
    }
    bail!(
        "Không tìm thấy lệnh `gdocs` CLI (~/.gemini/antigravity/bin/gdocs). \
        Hãy kiểm tra plugin Google Docs (`gdocs`) đã được cài đặt chưa."
    )
}

/// Translate raw `gdocs` CLI errors into actionable Vietnamese hints.
pub fn translate_gdocs_error(raw: &str) -> String {
    let low = raw.to_lowercase();
    if low.contains("must not be an office file") || low.contains("office file") {
        return "File đích trên Google Drive đang ở định dạng Word (.docx / Office), \
Google Docs API không cho ghi trực tiếp. Hãy mở file trên Drive -> \
Tệp (File) -> Lưu dưới dạng Google Tài liệu (Save as Google Docs) \
rồi dán link tài liệu mới."
            .to_string();
    }
    if low.contains("no credentials found")
        || low.contains("needs authentication")
        || low.contains("unauthenticated")
        || low.contains("invalid_grant")
        || low.contains("http 401")
        || low.contains("auth login")
    {
        return "Chưa đăng nhập Google Docs (`gdocs`). Hãy bấm nút 'Đăng nhập Google Docs' \
ngay trong giao diện (hoặc kết nối plugin `gdocs` trong Antigravity Plugins Manager) \
rồi thử lại."
            .to_string();
    }
    if low.contains("rate_limit_exceeded")
        || low.contains("ratelimitexceeded")
        || low.contains("quota exceeded")
        || low.contains("http 429")
        || low.contains("too many requests")
    {
        return "Google Drive/Docs API đang tạm giới hạn tần suất (RATE_LIMIT_EXCEEDED). \
Hãy đợi vài giây rồi thử lại."
            .to_string();
    }
    if low.contains("permission_denied")
        || low.contains("http 403")
        || low.contains("does not have permission")
        || low.contains("forbidden")
    {
        return "Tài khoản Google Docs hiện tại không có quyền Chỉnh sửa (Editor) trên tài liệu đích. \
Hãy cấp quyền Editor hoặc đăng nhập lại đúng tài khoản."
            .to_string();
    }
    if low.contains("http 404")
        || low.contains("requested entity was not found")
        || low.contains("file not found")
        || low.contains("document not found")
    {
        return "Không tìm thấy tài liệu Google Docs đích (sai DOC_ID hoặc chưa được chia sẻ)."
            .to_string();
    }
    raw.trim().to_string()
}

pub fn is_transient_rate_limit(msg: &str) -> bool {
    let low = msg.to_lowercase();
    [
        "rate_limit_exceeded",
        "ratelimitexceeded",
        "quota exceeded",
        "http 429",
        "error 429",
        "too many requests",
        "http 503",
        "error 503",
        "backenderror",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn spawn_with_timeout(bin: &str, args: &[String], timeout: Duration) -> Result<(i32, String, String)> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| anyhow!("Không chạy được lệnh `{bin}`: {e}"))?;

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = out_pipe.take() {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = err_pipe.take() {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    bail!("Lệnh `gdocs` quá thời gian (120s). Kiểm tra kết nối mạng và thử lại.");
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = out_handle.join();
                let _ = err_handle.join();
                bail!("Lỗi theo dõi tiến trình `gdocs`: {e}");
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok((status.code().unwrap_or(-1), stdout, stderr))
}

/// Invoke `gdocs` CLI with jittered exponential backoff on transient Drive/Docs rate limits.
pub fn run_gdocs(
    gdocs_bin: &str,
    args: &[String],
    expect_json: bool,
    allow_fail: bool,
) -> Result<Option<Value>> {
    let backoffs = [5.0_f64, 12.0, 25.0, 35.0];
    let mut attempt = 0usize;
    let stdout = loop {
        let (code, stdout_raw, stderr_raw) =
            spawn_with_timeout(gdocs_bin, args, Duration::from_secs(120))?;
        let stdout = stdout_raw.trim().to_string();
        let stderr = stderr_raw.trim().to_string();
        if code == 0 {
            break stdout;
        }
        let combined = format!("{stderr}\n{stdout}").trim().to_string();
        if attempt < backoffs.len() && is_transient_rate_limit(&combined) {
            let jitter: f64 = rand::rng().random_range(0.5..2.5);
            thread::sleep(Duration::from_secs_f64(backoffs[attempt] + jitter));
            attempt += 1;
            continue;
        }
        if allow_fail {
            return Ok(None);
        }
        let fallback = if combined.is_empty() {
            format!("gdocs exit code {code}")
        } else {
            combined
        };
        bail!("{}", translate_gdocs_error(&fallback));
    };

    if expect_json {
        if stdout.is_empty() {
            return Ok(Some(json!({})));
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(&stdout) {
            return Ok(Some(parsed));
        }
        let lines: Vec<&str> = stdout.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            let s = line.trim_start();
            if s.starts_with('{') || s.starts_with('[') {
                let candidate = lines[idx..].join("\n");
                if let Ok(parsed) = serde_json::from_str::<Value>(&candidate) {
                    return Ok(Some(parsed));
                }
            }
        }
        let preview: String = stdout.chars().take(300).collect();
        bail!("gdocs trả về JSON không hợp lệ: {preview}");
    }

    Ok(Some(Value::String(stdout)))
}

/// Normalize `gdocs readonly dump-body` output across possible JSON shapes.
pub fn extract_body_elements(raw_dump: &Value) -> Vec<Value> {
    if let Some(arr) = raw_dump.as_array() {
        return arr.iter().filter(|el| el.is_object()).cloned().collect();
    }
    if let Some(obj) = raw_dump.as_object() {
        if let Some(arr) = obj.get("content").and_then(Value::as_array) {
            return arr.iter().filter(|el| el.is_object()).cloned().collect();
        }
        if let Some(arr) = obj
            .get("body")
            .and_then(Value::as_object)
            .and_then(|b| b.get("content"))
            .and_then(Value::as_array)
        {
            return arr.iter().filter(|el| el.is_object()).cloned().collect();
        }
    }
    Vec::new()
}

/// Extract concatenated text from a paragraph StructuralElement.
pub fn paragraph_text(el: &Value) -> String {
    let Some(para) = el.get("paragraph").and_then(Value::as_object) else {
        return String::new();
    };
    let Some(elements) = para.get("elements").and_then(Value::as_array) else {
        return String::new();
    };
    let mut out = String::new();
    for pe in elements {
        if let Some(c) = pe
            .get("textRun")
            .and_then(Value::as_object)
            .and_then(|tr| tr.get("content"))
            .and_then(Value::as_str)
        {
            out.push_str(c);
        }
    }
    out
}

/// Return heading level (1..6) for a paragraph StructuralElement or None.
pub fn heading_level_of(el: &Value) -> Option<u8> {
    let para = el.get("paragraph").and_then(Value::as_object)?;
    let nst = para
        .get("paragraphStyle")
        .and_then(Value::as_object)
        .and_then(|ps| ps.get("namedStyleType"))
        .and_then(Value::as_str)?;
    let cap = HEADING_LEVEL_RE.captures(nst)?;
    cap[1].parse::<u8>().ok()
}

/// Normalize heading label for comparison (NFC, lowercase, collapsed whitespace, no trailing `:`).
pub fn normalize_heading_compare(text: &str) -> String {
    let nfc = normalize_nfc(text);
    let stripped = LEADING_NUM_RE.replace(nfc.trim(), "");
    let trimmed = stripped.trim_end_matches(':').trim().to_lowercase();
    MULTI_WS_RE.replace_all(&trimmed, " ").into_owned()
}

/// Normalize a module/subsystem title for matching (`'Quản lý' == 'Phân hệ Quản lý'`).
pub fn normalize_module_key(text: &str) -> String {
    let norm = normalize_heading_compare(text);
    MODULE_PREFIX_RE.replace(&norm, "").trim().to_string()
}

/// Return true when `heading_text` marks the post-feature boundary inside Mục 1.4.
pub fn is_stop_heading(heading_text: &str, explicit_stop: &str) -> bool {
    let norm = normalize_heading_compare(heading_text);
    if norm.is_empty() {
        return false;
    }
    if !explicit_stop.trim().is_empty() {
        let target = normalize_heading_compare(explicit_stop);
        return !target.is_empty() && (norm == target || norm.contains(&target));
    }
    for pat in DEFAULT_STOP_HEADINGS {
        if norm == pat
            || norm.starts_with(&format!("{pat} "))
            || norm.starts_with(&format!("{pat}:"))
        {
            return true;
        }
    }
    false
}

/// Strip leading numeric section prefixes like `'1.4 '` or `'1.4.1. '`.
pub fn strip_leading_numbering(text: &str) -> String {
    let nfc = normalize_nfc(text);
    LEADING_NUM_RE.replace(nfc.trim(), "").into_owned()
}

/// Prepend `'Component '` or `'Màn hình '` without duplicating existing prefixes/numbers.
pub fn format_prefixed_title(label: &str, prefix: &str) -> String {
    let clean = strip_leading_numbering(label);
    let low = clean.to_lowercase();
    let prefix_space = format!("{} ", prefix.to_lowercase());
    if low.starts_with(&prefix_space) {
        return clean;
    }
    // Never turn an already-prefixed component/popup title into "Màn hình Component ..."
    if prefix.eq_ignore_ascii_case("Màn hình")
        && (low.starts_with("component ")
            || low.starts_with("popup ")
            || low.starts_with("modal ")
            || low.starts_with("thành phần ")
            || low.starts_with("màn "))
    {
        return clean;
    }
    if clean.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix} {clean}")
    }
}

/// Return true if the paragraph containing `index` already contains non-newline text.
pub fn paragraph_nonempty_at(content: &[Value], index: usize) -> bool {
    for el in content {
        let start = json_usize(el.get("startIndex"), 0);
        let end = json_usize(el.get("endIndex"), 0);
        if start <= index && index <= end && el.get("paragraph").is_some() {
            let txt = paragraph_text(el);
            let trimmed = txt.trim_end_matches('\n');
            return !trimmed.is_empty();
        }
    }
    false
}

/// Downscale oversized PNGs (`>1600px` wide or `>700KB`) into `tmp_dir` to cut Drive upload load.
pub fn prepare_image_for_upload(img_path: &str, tmp_dir: &Path, idx: usize) -> String {
    let src = Path::new(img_path);
    let Ok(meta) = std::fs::metadata(src) else {
        return img_path.to_string();
    };
    let size_bytes = meta.len();
    let Ok(im) = image::open(src) else {
        return img_path.to_string();
    };
    let w = im.width();
    let h = im.height();
    if w <= 1600 && size_bytes <= 700_000 {
        return img_path.to_string();
    }
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("img");
    let out = tmp_dir.join(format!("upload_{idx}_{stem}.png"));
    let resized = if w > 1600 {
        let new_h = ((h as f64) * (1600.0 / (w as f64))).round().max(1.0) as u32;
        im.resize_exact(1600, new_h, FilterType::Lanczos3)
    } else {
        im
    };
    match resized.save_with_format(&out, image::ImageFormat::Png) {
        Ok(()) => out.to_string_lossy().into_owned(),
        Err(_) => img_path.to_string(),
    }
}
