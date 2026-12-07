//! Distributed Google Doc mutex lock, live human-edit fingerprint guard,
//! open-comment overlap protection, table-scoped auto-fit discovery, and rollback helpers.
//!
//! Direct 1:1 port of lines 1513-1947 of `tlgp_gdocs_push.py`.

use super::builder::DocBlockBuilder;
use super::util::{
    extract_body_elements, json_usize, normalize_nfc, paragraph_nonempty_at, paragraph_text,
    run_gdocs, tab_loc, tab_range,
};
use anyhow::{bail, Result};
use once_cell::sync::Lazy;
use rand::Rng;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const LOCK_TTL_SECONDS: i64 = 240;
pub const LOCK_WAIT_TIMEOUT_SECONDS: f64 = 180.0;

static LOCK_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[\[TLGP_LOCK:([A-Z0-9]+):(\d+):([^\]]+)\]\]").unwrap());
static IN_FLIGHT_MARKER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[\[TLGP_(?:START|END|IMG)_[A-Z0-9_]+\]\]").unwrap());
static NON_WHO_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[^A-Za-z0-9._-]").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocLockInfo {
    pub lock_id: String,
    pub expires: i64,
    pub who: String,
    pub raw: String,
    #[serde(rename = "startIndex")]
    pub start_index: usize,
    #[serde(rename = "endIndex")]
    pub end_index: usize,
}

fn unix_now_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Return `(active_locks, expired_locks)` in document order (ascending `startIndex`).
pub fn parse_doc_locks(content: &[Value], now_ts: Option<f64>) -> (Vec<DocLockInfo>, Vec<DocLockInfo>) {
    let now = now_ts.unwrap_or_else(unix_now_f64);
    let mut active = Vec::new();
    let mut expired = Vec::new();
    for el in content {
        let txt = paragraph_text(el);
        let Some(cap) = LOCK_RE.captures(&txt) else {
            continue;
        };
        let expires = cap[2].parse::<i64>().unwrap_or(0);
        let info = DocLockInfo {
            lock_id: cap[1].to_string(),
            expires,
            who: cap[3].to_string(),
            raw: cap[0].to_string(),
            start_index: json_usize(el.get("startIndex"), 0),
            end_index: json_usize(el.get("endIndex"), 0),
        };
        if (info.expires as f64) > now {
            active.push(info);
        } else {
            expired.push(info);
        }
    }
    active.sort_by_key(|item| item.start_index);
    expired.sort_by_key(|item| item.start_index);
    (active, expired)
}

/// Find any in-flight `[[TLGP_START/END/IMG_...]]` markers present in the document.
pub fn find_in_flight_markers(content: &[Value]) -> Vec<String> {
    let mut found = Vec::new();
    for el in content {
        let txt = paragraph_text(el);
        if txt.contains("[[TLGP_") {
            for m in IN_FLIGHT_MARKER_RE.find_iter(&txt) {
                found.push(m.as_str().to_string());
            }
        }
    }
    found
}

/// Hash all document text & table shapes before any `[[TLGP_LOCK:...]]` line.
pub fn content_fingerprint_before_locks(content: &[Value]) -> String {
    let mut hasher = Sha256::new();
    for el in content {
        if el.get("paragraph").is_some() {
            let txt = paragraph_text(el);
            if txt.contains("[[TLGP_LOCK:") {
                break;
            }
            hasher.update(b"P:");
            hasher.update(txt.as_bytes());
        } else if let Some(tbl) = el.get("table").and_then(Value::as_object) {
            let rows = tbl
                .get("tableRows")
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or(&[]);
            let cols = rows
                .first()
                .and_then(|r| r.get("tableCells"))
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);
            hasher.update(format!("T:{}x{}:", rows.len(), cols).as_bytes());
        }
    }
    hex::encode(hasher.finalize())
}

/// Collect plain text overlapping `[start, end)` to detect open review comments.
pub fn extract_text_in_range(content: &[Value], start: usize, end: usize) -> String {
    if end <= start {
        return String::new();
    }
    let mut chunks = String::new();
    for el in content {
        let si = json_usize(el.get("startIndex"), 0);
        let ei = json_usize(el.get("endIndex"), 0);
        if ei <= start || si >= end {
            continue;
        }
        if el.get("paragraph").is_some() {
            chunks.push_str(&paragraph_text(el));
        } else if let Some(rows) = el
            .get("table")
            .and_then(|t| t.get("tableRows"))
            .and_then(Value::as_array)
        {
            for row in rows {
                if let Some(cells) = row.get("tableCells").and_then(Value::as_array) {
                    for cell in cells {
                        if let Some(cell_content) = cell.get("content").and_then(Value::as_array) {
                            for cel in cell_content {
                                if cel.get("paragraph").is_some() {
                                    chunks.push_str(&paragraph_text(cel));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    collapse_whitespace(&chunks)
}

/// Return open (unresolved) comments whose quoted anchor text sits inside `deleted_text`.
pub fn find_overlapping_open_comments(comments_raw: &Value, deleted_text: &str) -> Vec<Value> {
    if deleted_text.trim().is_empty() {
        return Vec::new();
    }
    let items: &[Value] = if let Some(arr) = comments_raw.as_array() {
        arr.as_slice()
    } else if let Some(arr) = comments_raw.get("comments").and_then(Value::as_array) {
        arr.as_slice()
    } else {
        return Vec::new();
    };
    let haystack = normalize_nfc(&collapse_whitespace(deleted_text)).to_lowercase();
    let mut hits = Vec::new();
    for cm in items {
        let Some(obj) = cm.as_object() else {
            continue;
        };
        if obj.get("resolved") == Some(&Value::Bool(true))
            || obj.get("deleted") == Some(&Value::Bool(true))
        {
            continue;
        }
        let status = obj
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if status == "resolved" || status == "deleted" {
            continue;
        }
        let q_raw = obj
            .get("quote")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                obj.get("quotedFileContent")
                    .and_then(Value::as_object)
                    .and_then(|qfc| qfc.get("value"))
                    .and_then(Value::as_str)
            })
            .unwrap_or("");
        let quote = normalize_nfc(&collapse_whitespace(q_raw));
        if quote.chars().count() < 3 {
            continue;
        }
        if haystack.contains(&quote.to_lowercase()) {
            let author = match obj.get("author") {
                Some(Value::Object(a)) => a
                    .get("displayName")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| a.get("emailAddress").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string(),
                Some(Value::String(s)) => s.clone(),
                _ => String::new(),
            };
            let author_final = if author.is_empty() {
                "Người nhận xét".to_string()
            } else {
                author
            };
            let id = obj
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let content_s = obj
                .get("content")
                .and_then(Value::as_str)
                .or_else(|| obj.get("comment").and_then(Value::as_str))
                .unwrap_or("");
            let quote_trunc: String = quote.chars().take(120).collect();
            let content_trunc: String = content_s.chars().take(160).collect();
            hits.push(json!({
                "id": id,
                "author": author_final,
                "quote": quote_trunc,
                "content": content_trunc,
            }));
        }
    }
    hits
}

/// Return 1-indexed global table numbers strictly between `builder.start_tag` and `builder.end_tag`.
pub fn find_inserted_table_numbers(content: &[Value], builder: &DocBlockBuilder) -> Vec<usize> {
    let mut table_idx = 0usize;
    let mut in_zone = false;
    let mut inserted_nums = Vec::new();
    for el in content {
        if el.get("paragraph").is_some() {
            let txt = paragraph_text(el);
            if txt.contains(&builder.start_tag) {
                in_zone = true;
            } else if in_zone && txt.contains(&builder.end_tag) {
                break;
            }
        } else if el.get("table").is_some() {
            table_idx += 1;
            if in_zone {
                inserted_nums.push(table_idx);
            }
        }
    }
    inserted_nums
}

pub fn delete_paragraphs_by_markers(
    gdocs_bin: &str,
    doc_id: &str,
    tab_flags: &[String],
    markers: &[String],
    tmp_dir: &Path,
    file_name: &str,
) {
    if markers.is_empty() {
        return;
    }
    let ops: Vec<Value> = markers
        .iter()
        .map(|m| json!({ "op": "delete-paragraph-by-text", "find": m }))
        .collect();
    let f = tmp_dir.join(file_name);
    if let Ok(payload) = serde_json::to_string(&ops) {
        if std::fs::write(&f, payload).is_ok() {
            let mut args = vec![
                "mutate".to_string(),
                "batch".to_string(),
                doc_id.to_string(),
            ];
            args.extend_from_slice(tab_flags);
            args.push("-f".to_string());
            args.push(f.to_string_lossy().into_owned());
            let _ = run_gdocs(gdocs_bin, &args, false, true);
        }
    }
}

fn current_username() -> String {
    let raw = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "kounter".to_string());
    let cleaned = NON_WHO_RE.replace_all(&raw, "");
    let trunc: String = cleaned.chars().take(24).collect();
    if trunc.is_empty() {
        "kounter".to_string()
    } else {
        trunc
    }
}

fn dump_body_elements(gdocs_bin: &str, doc_id: &str, tab_flags: &[String]) -> Result<Vec<Value>> {
    let mut args = vec![
        "readonly".to_string(),
        "dump-body".to_string(),
        doc_id.to_string(),
    ];
    args.extend_from_slice(tab_flags);
    args.push("--json".to_string());
    let raw = run_gdocs(gdocs_bin, &args, true, false)?.unwrap_or(Value::Null);
    Ok(extract_body_elements(&raw))
}

/// Acquire an exclusive cooperative mutex at the very end of the Google Doc.
pub fn acquire_doc_lock(
    gdocs_bin: &str,
    doc_id: &str,
    tab_id: &str,
    tab_flags: &[String],
    tmp_dir: &Path,
    wait_timeout: f64,
    lock_ttl: i64,
) -> Result<(String, Vec<Value>, usize)> {
    let lock_id = Uuid::new_v4().simple().to_string()[..10].to_uppercase();
    let raw_who = current_username();
    let deadline = Instant::now() + Duration::from_secs_f64(wait_timeout.max(15.0));
    let mut waited_cycles = 0usize;
    let mut in_flight_polls = 0usize;
    let mut expired_cleanup_attempts = 0usize;

    loop {
        let content = dump_body_elements(gdocs_bin, doc_id, tab_flags)?;
        let (active_locks, expired_locks) = parse_doc_locks(&content, None);
        let in_flight = find_in_flight_markers(&content);

        if let Some(first_active) = active_locks.first() {
            if Instant::now() >= deadline {
                bail!(
                    "Đồng nghiệp ({}) đang đẩy TLGP vào tài liệu này quá {}s. \
                    Đã dừng an toàn để không ghi đè lẫn nhau — vui lòng thử lại sau ít phút.",
                    first_active.who,
                    wait_timeout as i64
                );
            }
            waited_cycles += 1;
            let delay: f64 = rand::rng().random_range(3.5..6.5);
            thread::sleep(Duration::from_secs_f64(delay));
            continue;
        }

        if !in_flight.is_empty() {
            in_flight_polls += 1;
            if in_flight_polls <= 3 && Instant::now() < deadline {
                waited_cycles += 1;
                let delay: f64 = rand::rng().random_range(4.0..6.0);
                thread::sleep(Duration::from_secs_f64(delay));
                continue;
            }
            let preview: Vec<&str> = in_flight.iter().take(3).map(String::as_str).collect();
            bail!(
                "Phát hiện marker phiên ghi dang dở trong tài liệu ({}). \
                Có thể một đồng nghiệp khác đang dùng phiên bản cũ hoặc bị ngắt giữa chừng — \
                hãy kiểm tra tài liệu trước khi đẩy tiếp để bảo vệ dữ liệu gốc.",
                preview.join(", ")
            );
        }

        if !expired_locks.is_empty() {
            expired_cleanup_attempts += 1;
            if expired_cleanup_attempts > 3 || Instant::now() >= deadline {
                bail!(
                    "Không thể tự dọn khóa hết hạn [[TLGP_LOCK:...]] ở cuối Google Docs. \
                    Hãy mở tài liệu Google Docs và xóa thủ công dòng [[TLGP_LOCK:...]] cuối tài liệu rồi thử đẩy lại."
                );
            }
            let raw_markers: Vec<String> = expired_locks.into_iter().map(|lk| lk.raw).collect();
            delete_paragraphs_by_markers(
                gdocs_bin,
                doc_id,
                tab_flags,
                &raw_markers,
                tmp_dir,
                &format!("clean_expired_locks_{waited_cycles}_{expired_cleanup_attempts}.json"),
            );
            waited_cycles += 1;
            let sleep_s = (1.2 * expired_cleanup_attempts as f64).min(4.0);
            thread::sleep(Duration::from_secs_f64(sleep_s));
            continue;
        }

        let max_end = content
            .iter()
            .map(|el| json_usize(el.get("endIndex"), 2))
            .max()
            .unwrap_or(2);
        let safe_end = max_end.saturating_sub(1).max(1);
        let expires_at = (unix_now_f64() as i64) + lock_ttl;
        let lock_text = format!("[[TLGP_LOCK:{lock_id}:{expires_at}:{raw_who}]]");
        let insert_payload = if paragraph_nonempty_at(&content, safe_end) {
            format!("\n{lock_text}\n")
        } else {
            format!("{lock_text}\n")
        };
        let claim_ops = json!([{
            "op": "raw",
            "raw_request": {
                "insertText": {
                    "location": tab_loc(safe_end, tab_id),
                    "text": insert_payload,
                }
            }
        }]);
        let claim_file = tmp_dir.join(format!("lock_claim_{waited_cycles}.json"));
        std::fs::write(&claim_file, serde_json::to_string(&claim_ops)?)?;

        let mut claim_args = vec![
            "mutate".to_string(),
            "batch".to_string(),
            doc_id.to_string(),
        ];
        claim_args.extend_from_slice(tab_flags);
        claim_args.push("-f".to_string());
        claim_args.push(claim_file.to_string_lossy().into_owned());
        run_gdocs(gdocs_bin, &claim_args, false, false)?;

        let prop_jitter: f64 = rand::rng().random_range(0.0..0.5);
        thread::sleep(Duration::from_secs_f64(1.5 + prop_jitter));

        let check_content = dump_body_elements(gdocs_bin, doc_id, tab_flags)?;
        let (active_after, _) = parse_doc_locks(&check_content, None);
        if active_after
            .first()
            .map(|lk| lk.lock_id == lock_id)
            .unwrap_or(false)
        {
            let mut fp1 = content_fingerprint_before_locks(&check_content);
            thread::sleep(Duration::from_secs_f64(1.2));
            let mut stable_content = dump_body_elements(gdocs_bin, doc_id, tab_flags)?;
            let mut fp2 = content_fingerprint_before_locks(&stable_content);
            if fp1 == fp2 {
                return Ok((lock_text, stable_content, waited_cycles));
            }
            for _ in 0..5 {
                fp1 = fp2;
                thread::sleep(Duration::from_secs_f64(2.5));
                stable_content = dump_body_elements(gdocs_bin, doc_id, tab_flags)?;
                fp2 = content_fingerprint_before_locks(&stable_content);
                if fp1 == fp2 {
                    return Ok((lock_text, stable_content, waited_cycles));
                }
            }
            delete_paragraphs_by_markers(
                gdocs_bin,
                doc_id,
                tab_flags,
                &[lock_text],
                tmp_dir,
                "release_human_edit.json",
            );
            bail!(
                "Có người (sếp hoặc đồng nghiệp) đang trực tiếp gõ chỉnh sửa trên tài liệu Google Docs này. \
                Đã tự động tạm dừng an toàn để không làm xô lệch nội dung đang soạn — hãy thử lại sau vài giây."
            );
        }

        delete_paragraphs_by_markers(
            gdocs_bin,
            doc_id,
            tab_flags,
            &[lock_text],
            tmp_dir,
            &format!("lock_backoff_{waited_cycles}.json"),
        );
        if Instant::now() >= deadline {
            bail!(
                "Nhiều đồng nghiệp đang đẩy TLGP đồng thời quá thời gian chờ. \
                Đã hủy phiên ghi an toàn để bảo vệ tài liệu gốc — vui lòng thử lại."
            );
        }
        waited_cycles += 1;
        let backoff: f64 = rand::rng().random_range(4.0..8.0);
        thread::sleep(Duration::from_secs_f64(backoff));
    }
}

/// Atomically remove everything between START/END markers if Step B fails on a pure insert.
pub fn rollback_pure_insert(
    gdocs_bin: &str,
    doc_id: &str,
    tab_id: &str,
    tab_flags: &[String],
    builder: &DocBlockBuilder,
    tmp_dir: &Path,
) -> bool {
    let mut args = vec![
        "readonly".to_string(),
        "dump-body".to_string(),
        doc_id.to_string(),
    ];
    args.extend_from_slice(tab_flags);
    args.push("--json".to_string());
    let Ok(Some(raw)) = run_gdocs(gdocs_bin, &args, true, true) else {
        return false;
    };
    let content = extract_body_elements(&raw);
    let mut start_el: Option<&Value> = None;
    let mut end_el: Option<&Value> = None;
    let max_end = content
        .iter()
        .map(|el| json_usize(el.get("endIndex"), 2))
        .max()
        .unwrap_or(2);
    for el in &content {
        let txt = paragraph_text(el);
        if start_el.is_none() && txt.contains(&builder.start_tag) {
            start_el = Some(el);
        } else if start_el.is_some() && txt.contains(&builder.end_tag) {
            end_el = Some(el);
            break;
        }
    }
    let (Some(s_el), Some(e_el)) = (start_el, end_el) else {
        return false;
    };
    let s_idx = json_usize(s_el.get("startIndex"), 0);
    let e_idx = json_usize(e_el.get("endIndex"), 0).min(max_end.saturating_sub(1).max(1));
    if e_idx <= s_idx {
        return false;
    }
    let rb_ops = json!([{
        "op": "raw",
        "raw_request": {
            "deleteContentRange": { "range": tab_range(s_idx, e_idx, tab_id) }
        }
    }]);
    let rb_file = tmp_dir.join("rollback_step_a.json");
    if let Ok(payload) = serde_json::to_string(&rb_ops) {
        if std::fs::write(&rb_file, payload).is_ok() {
            let mut bargs = vec![
                "mutate".to_string(),
                "batch".to_string(),
                doc_id.to_string(),
            ];
            bargs.extend_from_slice(tab_flags);
            bargs.push("-f".to_string());
            bargs.push(rb_file.to_string_lossy().into_owned());
            let _ = run_gdocs(gdocs_bin, &bargs, false, true);
            return true;
        }
    }
    false
}

/// Replace any unuploaded `[[TLGP_IMG_...]]` tags so raw markers never leak to customers.
pub fn sanitize_leftover_img_markers(
    gdocs_bin: &str,
    doc_id: &str,
    tab_flags: &[String],
    markers: &[String],
    tmp_dir: &Path,
) {
    if markers.is_empty() {
        return;
    }
    let ops: Vec<Value> = markers
        .iter()
        .map(|m| {
            json!({
                "op": "replace",
                "find": m,
                "text": "[Chưa tải được ảnh minh họa — hãy đẩy lại phân hệ này]",
            })
        })
        .collect();
    let f = tmp_dir.join("sanitize_img_markers.json");
    if let Ok(payload) = serde_json::to_string(&ops) {
        if std::fs::write(&f, payload).is_ok() {
            let mut args = vec![
                "mutate".to_string(),
                "batch".to_string(),
                doc_id.to_string(),
            ];
            args.extend_from_slice(tab_flags);
            args.push("-f".to_string());
            args.push(f.to_string_lossy().into_owned());
            let _ = run_gdocs(gdocs_bin, &args, false, true);
        }
    }
}
