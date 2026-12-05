//! Sơ đồ nghiệp vụ (Business Flow) — `<taskDir>/bizflow/bizflow.json`.
//!
//! Pipeline: TLNV (.md/.docx) → deterministic parser (skeleton) → AI agent maps every
//! step / branch / rule to code + API → `normalize` (auto gaps, stats) → `validate`
//! (unique ids, cross refs, `file#Lx-Ly` really exist) → 5 views in the UI.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::tasks::{obj_mut, task_dir, task_id_of};
use crate::util::{self, js, path_str};

pub const SCHEMA_VERSION: u64 = 1;
const GAP_STATUSES: [&str; 3] = ["MISSING", "DEVIATION", "PARTIAL"];
const ARRAY_KEYS: [&str; 11] = [
    "glossary",
    "actors",
    "screens",
    "states",
    "transitions",
    "useCases",
    "rules",
    "apis",
    "messages",
    "persistence",
    "gaps",
];
/// Fields carried over from a previous (AI-mapped) flow when the TLNV is re-parsed.
const CARRY_KEYS: [&str; 12] = [
    "status", "code", "api", "outcome", "note", "owner", "impl", "state", "lane", "to", "screens", "deviation",
];

static RE_IMG_DEF: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*\[image\d+\]:\s*<?data:").unwrap());
static RE_IMG_INLINE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"!\[[^\]]*\]\[image\d+\]|!\[[^\]]*\]\(data:[^)]*\)").unwrap());
static RE_UC_HEAD: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\s*(?:\d+\.\s+)?#{1,4}\s*\**\s*UC\s*\\?[:：]\s*(.+)$").unwrap());
static RE_HEADING: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*(?:\d+\.\s+)?(#{1,6})\s*(.*)$").unwrap());
static RE_ANCHOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{#[^}]*\}").unwrap());
static RE_STRIKE: Lazy<Regex> = Lazy::new(|| Regex::new(r"~~[^~]*~~").unwrap());
static RE_SINGLE_STAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(^|[^\\])\*").unwrap());
static RE_ESC: Lazy<Regex> = Lazy::new(|| Regex::new(r#"\\([\\`*_{}\[\]()#+\-.!|<>=~&$"'])"#).unwrap());
static RE_LINK: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[([^\]]*)\]\((https?://[^)\s]+)\)").unwrap());
static RE_LOCAL_LINK: Lazy<Regex> = Lazy::new(|| Regex::new(r"\]\((?:#|\?)[^)]*\)").unwrap());
static RE_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"https?://[^\s)<>\]|]+").unwrap());
static RE_WS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static RE_MATH_ARROW: Lazy<Regex> = Lazy::new(|| Regex::new(r"\$\s*\\+rightarrow\s*\$").unwrap());
static RE_TEXT_ARROW: Lazy<Regex> = Lazy::new(|| Regex::new(r"[-—–]+\s*>").unwrap());
static RE_STEP: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:^|\s)(?:Bước\s*)?(\d{1,2})\s*[.:]\s+").unwrap());
static RE_BRANCH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?:^|[\s(•])(?:(Bước\s*\d+(?:\s*-\s*\d+)*[a-z])\b\s*[:\-–]?|(Bước\s*\d+)\s*:|([EA]\d+[a-z]?)\s*(?:\([^)]{0,60}\))?\s*[:\-–])",
    )
    .unwrap()
});
static RE_RULE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:^|[\s•(])(BR\s*_?\s*\d+)\s*(?:\(([^)]{0,80})\))?\s*:").unwrap());
static RE_RULE_REF: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bBR\s*_?\s*(\d+)").unwrap());
static RE_QUOTE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"[“"]([^”"]{3,240})[”"]"#).unwrap());
static RE_DIGITS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+").unwrap());
static RE_SEP_CELL: Lazy<Regex> = Lazy::new(|| Regex::new(r"^:?-{3,}:?$").unwrap());
static RE_VERSION: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)v(\d+(?:\.\d+)*)").unwrap());
static RE_CODE_REF: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(.+?)(?:#L(\d+)(?:-L?(\d+))?|:(\d+)(?:-(\d+))?)?$").unwrap());
static RE_FILE_EXT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\.[A-Za-z]{1,6}(?:#L\d+|:\d+|$)").unwrap());

// ---------------------------------------------------------------------------------------------
// Paths & persistence
// ---------------------------------------------------------------------------------------------

pub fn bizflow_dir(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    Ok(task_dir(tasks_dir, task_id)?.join("bizflow"))
}

pub fn bizflow_path(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    Ok(bizflow_dir(tasks_dir, task_id)?.join("bizflow.json"))
}

pub fn load(tasks_dir: &Path, task_id: &str) -> Result<Option<Value>> {
    let p = bizflow_path(tasks_dir, task_id)?;
    if !p.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&p)?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| anyhow!("bizflow.json khong hop le: {e}"))?;
    Ok(Some(v))
}

pub fn save(tasks_dir: &Path, task_id: &str, flow: &Value) -> Result<PathBuf> {
    let p = bizflow_path(tasks_dir, task_id)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&p, serde_json::to_string_pretty(flow)?)?;
    Ok(p)
}

/// `{ ok, exists, flow, validation, path }` used by `GET /bizflow` and every mutation.
pub fn load_response(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let path = bizflow_path(tasks_dir, &task_id)?;
    let tlnv_count = task.get("tlnvFiles").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
    let Some(flow) = load(tasks_dir, &task_id)? else {
        return Ok(json!({
            "ok": true,
            "exists": false,
            "flow": Value::Null,
            "validation": Value::Null,
            "path": path_str(&path),
            "tlnvCount": tlnv_count,
        }));
    };
    let repo = js::trim_str(task.get("repoPath"));
    let validation = validate(&flow, &util::resolve_abs(&repo));
    Ok(json!({
        "ok": true,
        "exists": true,
        "flow": flow,
        "validation": validation,
        "path": path_str(&path),
        "tlnvCount": tlnv_count,
    }))
}

// ---------------------------------------------------------------------------------------------
// TLNV → skeleton
// ---------------------------------------------------------------------------------------------

/// Builds a fresh skeleton from every TLNV file attached to the task.
pub fn build_skeleton(task: &Value) -> Result<Value> {
    let files = task.get("tlnvFiles").and_then(Value::as_array).cloned().unwrap_or_default();
    if files.is_empty() {
        bail!("Feature chua co file TLNV. Hay gan file TLNV (.md / .docx) truoc khi phan tich.");
    }
    let mut parsed: Vec<Value> = Vec::new();
    for f in &files {
        let abs = js::tpl(f.get("absPath"));
        let name = js::tpl(f.get("name"));
        let Some(text) = crate::prompts::read_tlnv_source(Path::new(&abs)) else {
            continue;
        };
        parsed.push(parse_tlnv_text(&text, &name, &abs));
    }
    if parsed.is_empty() {
        bail!("Khong doc duoc file TLNV nao (chi ho tro .md / .txt / .docx).");
    }
    let mut flow = merge_parsed(parsed);
    let title = js::trim_str(task.get("title"));
    let feature = obj_mut(&mut flow).entry("feature").or_insert_with(|| json!({}));
    if !title.is_empty() {
        obj_mut(feature).insert("id".into(), json!(slugify(&title)));
        if js::trim_str(feature.get("name")).is_empty() {
            obj_mut(feature).insert("name".into(), json!(title));
        }
    }
    let target = js::trim_str(task.get("targetFeatureDir"));
    obj_mut(feature).insert(
        "repo".into(),
        json!({
            "path": js::trim_str(task.get("repoPath")),
            "branch": Value::Null,
            "commit": Value::Null,
            "root": if target.is_empty() { Value::Null } else { json!(target) },
        }),
    );
    Ok(flow)
}

/// Concatenates several parsed TLNV files, renumbering UC ids sequentially.
fn merge_parsed(parsed: Vec<Value>) -> Value {
    if parsed.len() == 1 {
        return parsed.into_iter().next().unwrap_or(Value::Null);
    }
    let mut base = parsed[0].clone();
    for extra in parsed.iter().skip(1) {
        let offset = base["useCases"].as_array().map(|a| a.len()).unwrap_or(0);
        let mut text = serde_json::to_string(extra).unwrap_or_default();
        // Renumber UC ids (UC3 → UC{3+offset}) in every reference of the extra file.
        let mut ids: Vec<usize> = extra["useCases"]
            .as_array()
            .map(|a| a.iter().filter_map(|u| u["id"].as_str()?.strip_prefix("UC")?.parse().ok()).collect())
            .unwrap_or_default();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        for n in ids {
            let re = Regex::new(&format!(r#""(UC|BR|S){n}([.\-"])"#)).unwrap();
            text = re.replace_all(&text, format!("\"${{1}}{}${{2}}", n + offset).as_str()).to_string();
        }
        let extra: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        for key in ["useCases", "rules", "screens", "messages", "actors"] {
            let mut list = base[key].as_array().cloned().unwrap_or_default();
            for item in extra[key].as_array().cloned().unwrap_or_default() {
                let dup = item.get("id").is_some() && list.iter().any(|x| x.get("id") == item.get("id"));
                if !dup {
                    list.push(item);
                }
            }
            obj_mut(&mut base).insert(key.into(), Value::Array(list));
        }
        let mut sources = base.pointer("/feature/doc/sources").and_then(Value::as_array).cloned().unwrap_or_default();
        sources.extend(extra.pointer("/feature/doc/sources").and_then(Value::as_array).cloned().unwrap_or_default());
        if let Some(doc) = base.pointer_mut("/feature/doc") {
            obj_mut(doc).insert("sources".into(), Value::Array(sources));
        }
    }
    base
}

struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    heading: String,
}

struct UcBlock {
    title: String,
    line: usize,
    tables: Vec<Table>,
    notes: Vec<String>,
    links: Vec<String>,
}

struct Actors {
    list: Vec<(String, String, String)>,
}

impl Actors {
    fn new() -> Self {
        let mut a = Actors { list: Vec::new() };
        a.ensure("user");
        a.ensure("fe");
        a
    }

    fn ensure(&mut self, id: &str) -> String {
        if !self.list.iter().any(|(x, _, _)| x == id) {
            let (name, kind) = match id {
                "user" => ("Người dùng (Admin OA)", "human"),
                "fe" => ("Web OA (FE)", "frontend"),
                "be" => ("Backend", "backend"),
                "pkg" => ("Service Gói cước", "backend"),
                "order" => ("Service Đơn hàng", "backend"),
                "ctt" => ("Cổng thanh toán", "external"),
                "bccs" => ("BCCS", "external"),
                "cron" => ("Cronjob", "backend"),
                _ => (id, "backend"),
            };
            self.list.push((id.to_string(), name.to_string(), kind.to_string()));
        }
        id.to_string()
    }

    /// Maps a free-text actor name ("Khách hàng", "Backend Service", "Hệ thống BCCS") to a lane id.
    fn from_name(&mut self, raw: &str) -> String {
        let l = raw.to_lowercase();
        let id = if l.contains("khách hàng") || l.contains("người dùng") || l.contains("user") || l.contains("admin") {
            "user".to_string()
        } else if l.contains("bccs") {
            "bccs".to_string()
        } else if l.contains("ctt") || l.contains("cổng thanh toán") {
            "ctt".to_string()
        } else if l.contains("đơn hàng") || l.contains("order") {
            "order".to_string()
        } else if l.contains("gói cước") {
            "pkg".to_string()
        } else if l.contains("frontend") || l.contains("web oa") || l.contains("fe") {
            "fe".to_string()
        } else if l.contains("cronjob") {
            "cron".to_string()
        } else if l.contains("backend") || l.contains("service") {
            "be".to_string()
        } else {
            let slug = slugify(raw);
            if slug.is_empty() {
                "fe".to_string()
            } else {
                if !self.list.iter().any(|(x, _, _)| x == &slug) {
                    self.list.push((slug.clone(), clean_cell(raw), "backend".into()));
                }
                return slug;
            }
        };
        self.ensure(&id)
    }

    /// Lane heuristic for a free-text step of a "Luồng chính" cell.
    fn detect(&mut self, text: &str) -> (String, Option<String>) {
        let l = text.to_lowercase();
        let head: String = l.chars().take(48).collect();
        let to_backend = l.contains("gọi api") || l.contains("call api") || l.contains("gửi yêu cầu");
        if head.starts_with("hệ thống") || head.starts_with("web oa") || head.starts_with("giao diện") {
            let to = if to_backend { Some(self.ensure("be")) } else { None };
            return (self.ensure("fe"), to);
        }
        if head.contains("người dùng")
            || head.contains("khách hàng")
            || head.contains("tk admin")
            || head.contains("user ")
            || head.starts_with("user")
            || head.contains("admin")
        {
            return (self.ensure("user"), Some(self.ensure("fe")));
        }
        if head.starts_with("gói cước") {
            return (self.ensure("pkg"), Some(self.ensure("fe")));
        }
        if head.starts_with("đơn hàng") || head.starts_with("order") {
            return (self.ensure("order"), None);
        }
        if head.starts_with("ctt") {
            return (self.ensure("ctt"), None);
        }
        if head.starts_with("cronjob") || head.starts_with("tiến trình") {
            return (self.ensure("cron"), None);
        }
        let to = if to_backend { Some(self.ensure("be")) } else { None };
        (self.ensure("fe"), to)
    }

    fn to_json(&self) -> Value {
        Value::Array(
            self.list
                .iter()
                .map(|(id, name, kind)| json!({ "id": id, "name": name, "kind": kind }))
                .collect(),
        )
    }
}

/// Cleans one Markdown cell / line: drops strikethrough + emphasis, unescapes, normalises arrows.
pub fn clean_cell(s: &str) -> String {
    let s = RE_STRIKE.replace_all(s, "");
    let s = s.replace("***", "").replace("**", "");
    let s = RE_SINGLE_STAR.replace_all(&s, "$1");
    let s = RE_MATH_ARROW.replace_all(&s, "→");
    let s = RE_LINK.replace_all(&s, "$1");
    let s = RE_LOCAL_LINK.replace_all(&s, "]");
    let s = RE_ESC.replace_all(&s, "$1");
    let s = RE_TEXT_ARROW.replace_all(&s, "→");
    RE_WS.replace_all(&s, " ").trim().to_string()
}

fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.replace("\\|", "\u{1}")
        .split('|')
        .map(|c| c.replace('\u{1}', "|").trim().to_string())
        .collect()
}

fn is_sep_row(cells: &[String]) -> bool {
    !cells.is_empty() && cells.iter().all(|c| c.is_empty() || RE_SEP_CELL.is_match(c))
}

fn slugify(s: &str) -> String {
    let map = [
        ("àáạảãâầấậẩẫăằắặẳẵ", 'a'),
        ("èéẹẻẽêềếệểễ", 'e'),
        ("ìíịỉĩ", 'i'),
        ("òóọỏõôồốộổỗơờớợởỡ", 'o'),
        ("ùúụủũưừứựửữ", 'u'),
        ("ỳýỵỷỹ", 'y'),
        ("đ", 'd'),
    ];
    let mut out = String::new();
    let mut dash = false;
    for ch in s.to_lowercase().chars() {
        let mapped = map.iter().find(|(set, _)| set.contains(ch)).map(|(_, c)| *c).unwrap_or(ch);
        if mapped.is_ascii_alphanumeric() {
            out.push(mapped);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').chars().take(48).collect()
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let cut: String = s.chars().take(n).collect();
    format!("{}…", cut.trim_end())
}

fn collect_urls(raw: &str, out: &mut Vec<String>) {
    for m in RE_URL.find_iter(raw) {
        let u = m.as_str().trim_end_matches(['.', ',', ';']).replace("\\_", "_").replace("\\&", "&");
        let u = u.replace('\\', "");
        if !out.contains(&u) {
            out.push(u);
        }
    }
}

/// Splits `text` at every match of `re` (group 1 = label). Returns (preamble, [(label, body)]).
fn split_numbered_steps(text: &str) -> (String, Vec<(usize, String)>) {
    let mut marks: Vec<(usize, usize, usize)> = Vec::new(); // (start, end, n)
    let mut expected = 1usize;
    for c in RE_STEP.captures_iter(text) {
        let m = c.get(0).unwrap();
        let n: usize = c[1].parse().unwrap_or(0);
        if n == expected {
            marks.push((m.start(), m.end(), n));
            expected += 1;
        }
    }
    if marks.is_empty() {
        return (text.trim().to_string(), Vec::new());
    }
    let preamble = text[..marks[0].0].trim().to_string();
    let mut items = Vec::new();
    for (i, (_, end, n)) in marks.iter().enumerate() {
        let stop = marks.get(i + 1).map(|m| m.0).unwrap_or(text.len());
        items.push((*n, text[*end..stop].trim().to_string()));
    }
    (preamble, items)
}

fn split_branches(text: &str) -> Vec<(String, String)> {
    let mut marks: Vec<(usize, usize, String)> = Vec::new();
    for c in RE_BRANCH.captures_iter(text) {
        let m = c.get(0).unwrap();
        let label = c.get(1).or(c.get(2)).or(c.get(3)).map(|x| x.as_str()).unwrap_or("");
        marks.push((m.start(), m.end(), RE_WS.replace_all(label, "").to_string()));
    }
    if marks.is_empty() {
        let t = text.trim();
        return if t.is_empty() { Vec::new() } else { vec![(String::new(), t.to_string())] };
    }
    let mut items = Vec::new();
    let pre = text[..marks[0].0].trim();
    if pre.chars().count() > 12 {
        items.push((String::new(), pre.to_string()));
    }
    for (i, (_, end, label)) in marks.iter().enumerate() {
        let stop = marks.get(i + 1).map(|m| m.0).unwrap_or(text.len());
        let body = text[*end..stop].trim().to_string();
        if !body.is_empty() {
            items.push((label.clone(), body));
        }
    }
    items
}

fn split_rules(text: &str) -> Vec<(usize, Option<String>, String)> {
    let mut marks: Vec<(usize, usize, usize, Option<String>)> = Vec::new();
    for c in RE_RULE.captures_iter(text) {
        let m = c.get(0).unwrap();
        let n: usize = RE_DIGITS.find(&c[1]).and_then(|d| d.as_str().parse().ok()).unwrap_or(0);
        let title = c.get(2).map(|t| t.as_str().trim().to_string()).filter(|t| !t.is_empty());
        marks.push((m.start(), m.end(), n, title));
    }
    if marks.is_empty() {
        let t = text.trim();
        return if t.is_empty() { Vec::new() } else { vec![(1, None, t.to_string())] };
    }
    let mut items = Vec::new();
    for (i, (_, end, n, title)) in marks.iter().enumerate() {
        let stop = marks.get(i + 1).map(|m| m.0).unwrap_or(text.len());
        let body = text[*end..stop].trim().to_string();
        if !body.is_empty() {
            items.push((*n, title.clone(), body));
        }
    }
    items
}

fn rule_type(text: &str) -> &'static str {
    let l = text.to_lowercase();
    let has = |xs: &[&str]| xs.iter().any(|x| l.contains(x));
    if l.contains('=') && has(&["giá", "tiền", "*", "×", "%", "công thức"]) {
        "formula"
    } else if has(&["quyền", "permission"]) {
        "permission"
    } else if has(&["tối đa", "chỉ được", "chỉ dc", "giới hạn", "duy nhất", "không cho", "ko cho", "chặn"]) {
        "limit"
    } else if has(&["thứ tự", "sắp xếp"]) {
        "ordering"
    } else if has(&["ký tự", "định dạng", "validate", "bắt buộc nhập"]) {
        "validation"
    } else if has(&["hiển thị", "ẩn ", "disable", "enable"]) {
        "visibility"
    } else if has(&["trạng thái", "status"]) {
        "state"
    } else {
        "business"
    }
}

fn ui_type(text: &str) -> &'static str {
    let l = text.to_lowercase();
    if l.contains("toast") {
        "toast"
    } else if l.contains("inline") {
        "inline"
    } else if l.contains("banner") {
        "banner"
    } else if l.contains("popup") || l.contains("modal") {
        "modal"
    } else if l.contains("màn") && (l.contains("thất bại") || l.contains("thành công")) {
        "screen"
    } else if l.contains("disable") || l.contains("enable") || l.contains("ẩn") {
        "state"
    } else {
        "ui"
    }
}

fn uc_field(label: &str) -> Option<&'static str> {
    let l = clean_cell(label).to_lowercase();
    if l.contains("tên use case") || l.contains("tên uc") {
        Some("name")
    } else if l.contains("actor phụ") || l.contains("hệ thống liên quan") {
        Some("secondaryActors")
    } else if l.contains("actor") || l.contains("tác nhân") {
        Some("actor")
    } else if l.contains("mục đích") || l.contains("mô tả ngắn") {
        Some("purpose")
    } else if l.contains("trigger") {
        Some("trigger")
    } else if l.contains("hậu điều kiện") || l.contains("post-condition") {
        Some("post")
    } else if l.contains("tiền điều kiện") || l.contains("pre-condition") {
        Some("pre")
    } else if l.contains("ngoại lệ") || l.contains("exception") {
        Some("exception")
    } else if l.contains("thay thế") || l.contains("altern") {
        Some("alternate")
    } else if l.contains("quy tắc") || l.contains("business rule") {
        Some("rules")
    } else if l.contains("luồng chính") || l.contains("main flow") {
        Some("main")
    } else {
        None
    }
}

fn find_col(header: &[String], keys: &[&str]) -> Option<usize> {
    header.iter().position(|h| {
        let l = h.to_lowercase();
        keys.iter().any(|k| l.contains(k))
    })
}

fn split_into_blocks(text: &str) -> (Vec<String>, Vec<UcBlock>, String) {
    let mut doc_links: Vec<String> = Vec::new();
    let mut blocks: Vec<UcBlock> = Vec::new();
    let mut doc_title = String::new();
    let mut cur_heading = String::new();
    let mut table_lines: Vec<String> = Vec::new();

    fn flush_table(lines: &mut Vec<String>, heading: &str, blocks: &mut [UcBlock]) {
        if lines.is_empty() {
            return;
        }
        let mut rows: Vec<Vec<String>> = lines.iter().map(|l| split_row(l)).collect();
        lines.clear();
        let header: Vec<String> = rows.remove(0).iter().map(|c| clean_cell(c)).collect();
        let rows: Vec<Vec<String>> = rows
            .into_iter()
            .filter(|r| !is_sep_row(r))
            .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
            .collect();
        if let Some(b) = blocks.last_mut() {
            b.tables.push(Table { header, rows, heading: heading.to_string() });
        }
    }

    for (idx, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if RE_IMG_DEF.is_match(line) {
            continue;
        }
        let line = RE_IMG_INLINE.replace_all(line, "").to_string();
        let trimmed = line.trim();
        if trimmed.starts_with('|') {
            table_lines.push(trimmed.to_string());
            continue;
        }
        let heading_for_table = cur_heading.clone();
        flush_table(&mut table_lines, &heading_for_table, &mut blocks);

        if doc_title.is_empty() && trimmed.to_lowercase().contains("tài liệu mô tả nghiệp vụ") {
            let t = clean_cell(trimmed);
            doc_title = t.split_once(':').map(|(_, r)| r.trim().to_string()).unwrap_or(t);
        }
        if let Some(c) = RE_UC_HEAD.captures(&line) {
            let title = clean_cell(&RE_ANCHOR.replace_all(&c[1], ""));
            blocks.push(UcBlock { title, line: idx + 1, tables: Vec::new(), notes: Vec::new(), links: Vec::new() });
            cur_heading.clear();
            continue;
        }
        if let Some(c) = RE_HEADING.captures(&line) {
            let h = clean_cell(&RE_ANCHOR.replace_all(&c[2], ""));
            if !h.is_empty() {
                cur_heading = h;
            }
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        let mut urls = Vec::new();
        collect_urls(trimmed, &mut urls);
        match blocks.last_mut() {
            Some(b) => {
                for u in urls {
                    if !b.links.contains(&u) {
                        b.links.push(u);
                    }
                }
                let note = clean_cell(trimmed);
                if !note.is_empty() && !note.starts_with("http") && b.notes.len() < 30 && note.chars().count() > 1 {
                    b.notes.push(truncate(&note, 400));
                }
            }
            None => {
                for u in urls {
                    if !doc_links.contains(&u) {
                        doc_links.push(u);
                    }
                }
            }
        }
    }
    let heading_for_table = cur_heading.clone();
    flush_table(&mut table_lines, &heading_for_table, &mut blocks);
    (doc_links, blocks, doc_title)
}

/// Pure TLNV Markdown → bizflow skeleton (no IO). `source_name`/`source_path` are informative.
pub fn parse_tlnv_text(text: &str, source_name: &str, source_path: &str) -> Value {
    let (doc_links, blocks, doc_title) = split_into_blocks(text);
    let mut actors = Actors::new();
    let mut use_cases: Vec<Value> = Vec::new();
    let mut rules_all: Vec<Value> = Vec::new();
    let mut screens: Vec<Value> = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    let mut msg_index: HashMap<String, String> = HashMap::new();

    for (ui, b) in blocks.iter().enumerate() {
        let uc_no = ui + 1;
        let uc_id = format!("UC{uc_no}");
        let mut fields: HashMap<&'static str, String> = HashMap::new();
        let mut raw_fields: HashMap<&'static str, String> = HashMap::new();
        let mut comm: Vec<Value> = Vec::new();
        let mut blocks_json: Vec<Value> = Vec::new();
        let mut generic: Vec<Value> = Vec::new();
        let mut links = b.links.clone();

        for t in &b.tables {
            let h_lower: Vec<String> = t.header.iter().map(|h| h.to_lowercase()).collect();
            let label_hits = t.rows.iter().filter(|r| r.first().map(|c| uc_field(c).is_some()).unwrap_or(false)).count();
            let is_uc_table = t.header.len() == 2
                && (h_lower[0].contains("thành phần")
                    || h_lower[0].contains("mục")
                    || h_lower[0].contains("thuộc tính")
                    || label_hits >= 3);
            let is_screen = h_lower.iter().any(|h| h == "stt")
                && h_lower.iter().any(|h| {
                    h.contains("quy tắc") || h.contains("ràng buộc") || h.contains("hành vi") || h.contains("validation")
                });
            let is_comm = h_lower.first().map(|h| h.starts_with("bước")).unwrap_or(false)
                && h_lower.iter().any(|h| h.contains("tác nhân") || h.contains("actor"));

            if is_uc_table {
                for r in &t.rows {
                    let (Some(label), Some(val)) = (r.first(), r.get(1)) else { continue };
                    collect_urls(val, &mut links);
                    if let Some(key) = uc_field(label) {
                        let cleaned = clean_cell(val);
                        if cleaned.is_empty() {
                            continue;
                        }
                        fields
                            .entry(key)
                            .and_modify(|v| {
                                v.push(' ');
                                v.push_str(&cleaned);
                            })
                            .or_insert(cleaned);
                        raw_fields.entry(key).or_insert_with(|| val.clone());
                    }
                }
            } else if is_comm {
                let c_name = find_col(&t.header, &["tên bước", "hành động"]);
                let c_actor = find_col(&t.header, &["tác nhân", "actor"]);
                let c_desc = find_col(&t.header, &["mô tả"]).unwrap_or(t.header.len().saturating_sub(1));
                for (i, r) in t.rows.iter().enumerate() {
                    let n = r
                        .first()
                        .and_then(|c| RE_DIGITS.find(c))
                        .and_then(|d| d.as_str().parse::<usize>().ok())
                        .unwrap_or(i + 1);
                    let actor_raw = c_actor.and_then(|c| r.get(c)).map(|s| clean_cell(s)).unwrap_or_default();
                    let chain: Vec<String> =
                        actor_raw.split('→').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    let lane = chain.first().map(|a| actors.from_name(a)).unwrap_or_else(|| actors.ensure("fe"));
                    let to = chain.get(1).map(|a| actors.from_name(a));
                    let via: Vec<String> = chain.iter().skip(2).map(|a| actors.from_name(a)).collect();
                    let desc = r.get(c_desc).map(|s| clean_cell(s)).unwrap_or_default();
                    let name = c_name.and_then(|c| r.get(c)).map(|s| clean_cell(s)).unwrap_or_default();
                    comm.push(json!({
                        "n": n,
                        "lane": lane,
                        "to": to,
                        "via": via,
                        "action": if name.is_empty() { truncate(&desc, 140) } else { name },
                        "detail": desc,
                    }));
                }
            } else if is_screen {
                let c_name = find_col(&t.header, &["tên", "thành phần"]).unwrap_or(1.min(t.header.len().saturating_sub(1)));
                let c_comp = find_col(&t.header, &["loại", "kiểu"]);
                let c_req = find_col(&t.header, &["bắt buộc"]);
                let c_def = find_col(&t.header, &["mặc định"]);
                let c_rule = find_col(&t.header, &["quy tắc", "ràng buộc", "hành vi", "validation"])
                    .unwrap_or(t.header.len().saturating_sub(1));
                let get = |r: &Vec<String>, c: Option<usize>| c.and_then(|i| r.get(i)).map(|s| clean_cell(s)).unwrap_or_default();
                let fields_json: Vec<Value> = t
                    .rows
                    .iter()
                    .map(|r| {
                        let rule = get(r, Some(c_rule));
                        let comp = get(r, c_comp);
                        json!({
                            "no": get(r, Some(0)),
                            "name": get(r, Some(c_name)),
                            "component": comp,
                            "required": get(r, c_req),
                            "default": get(r, c_def),
                            "rule": rule,
                            "section": rule.is_empty() && comp.is_empty(),
                        })
                    })
                    .collect();
                let block_no = blocks_json.len() + 1;
                blocks_json.push(json!({
                    "id": format!("S{uc_no}.{block_no}"),
                    "name": if t.heading.is_empty() { "Mô tả màn hình".to_string() } else { t.heading.clone() },
                    "fields": fields_json,
                }));
            } else if generic.len() < 6 {
                generic.push(json!({
                    "title": t.heading,
                    "header": t.header,
                    "rows": t.rows.iter().take(40).map(|r| r.iter().map(|c| clean_cell(c)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                }));
            }
        }

        let uc_name = fields.get("name").cloned().unwrap_or_else(|| b.title.clone());

        // --- Rules ------------------------------------------------------------------------------
        let mut rule_ids: Vec<String> = Vec::new();
        let mut used_rule_ids: HashSet<String> = HashSet::new();
        if let Some(rtext) = fields.get("rules") {
            for (n, title, body) in split_rules(rtext) {
                let mut id = format!("BR{uc_no}.{n}");
                let mut k = 2;
                while used_rule_ids.contains(&id) {
                    id = format!("BR{uc_no}.{n}-{k}");
                    k += 1;
                }
                used_rule_ids.insert(id.clone());
                rule_ids.push(id.clone());
                rules_all.push(json!({
                    "id": id,
                    "origId": format!("BR{n}"),
                    "uc": [uc_id],
                    "title": title,
                    "type": rule_type(&body),
                    "statement": body,
                    "owner": Value::Null,
                    "impl": { "status": "UNKNOWN" },
                }));
            }
        }
        let rule_refs = |text: &str| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for c in RE_RULE_REF.captures_iter(text) {
                let id = format!("BR{uc_no}.{}", c[1].trim_start_matches('0'));
                if rule_ids.contains(&id) && !out.contains(&id) {
                    out.push(id);
                }
            }
            out
        };

        // --- Steps --------------------------------------------------------------------------------
        let main_text = fields.get("main").cloned().unwrap_or_default();
        let (preamble, numbered) = split_numbered_steps(&main_text);
        let refers_diagram = {
            let l = main_text.to_lowercase();
            l.contains("như sơ đồ") || l.contains("như mục") || l.contains("như bảng") || l.chars().count() < 40
        };
        let mut steps: Vec<Value> = Vec::new();
        if (numbered.len() < 2 || refers_diagram) && !comm.is_empty() {
            for c in &comm {
                let n = c["n"].as_u64().unwrap_or(0);
                let detail = js::tpl(c.get("detail"));
                let mut s = c.clone();
                obj_mut(&mut s).insert("id".into(), json!(format!("{uc_id}.{n}")));
                obj_mut(&mut s).insert("rules".into(), json!(rule_refs(&detail)));
                obj_mut(&mut s).insert("status".into(), json!("UNKNOWN"));
                steps.push(s);
            }
            // Communication tables only name the acting lane: point each arrow to the next lane.
            for i in 0..steps.len().saturating_sub(1) {
                if steps[i]["to"].is_null() {
                    let next = steps[i + 1]["lane"].clone();
                    if next != steps[i]["lane"] {
                        obj_mut(&mut steps[i]).insert("to".into(), next);
                    }
                }
            }
        } else {
            for (n, body) in &numbered {
                let (lane, to) = actors.detect(body);
                steps.push(json!({
                    "id": format!("{uc_id}.{n}"),
                    "n": n,
                    "lane": lane,
                    "to": to,
                    "action": truncate(body, 160),
                    "detail": body,
                    "rules": rule_refs(body),
                    "status": "UNKNOWN",
                }));
            }
            if steps.is_empty() && !preamble.is_empty() {
                let (lane, to) = actors.detect(&preamble);
                steps.push(json!({
                    "id": format!("{uc_id}.1"), "n": 1, "lane": lane, "to": to,
                    "action": truncate(&preamble, 160), "detail": preamble, "rules": rule_refs(&preamble), "status": "UNKNOWN",
                }));
            }
        }

        // --- Alternates & exceptions -------------------------------------------------------------
        let mut make_branches = |text: Option<&String>, prefix: &str| -> Vec<Value> {
            let Some(text) = text else { return Vec::new() };
            let mut used: HashSet<String> = HashSet::new();
            let mut out = Vec::new();
            for (i, (label, body)) in split_branches(text).into_iter().enumerate() {
                let at = RE_DIGITS.find(&label).map(|d| d.as_str().to_string());
                let mut short = if label.starts_with(['E', 'A']) && !label.starts_with("Bước") {
                    label.clone()
                } else if let Some(rest) = label.strip_prefix("Bước") {
                    format!("{prefix}{rest}")
                } else {
                    format!("{prefix}{}", i + 1)
                };
                let base = short.clone();
                let mut k = 2;
                while used.contains(&short) {
                    short = format!("{base}-{k}");
                    k += 1;
                }
                used.insert(short.clone());
                let (when, then) = match body.split_once('→') {
                    Some((w, t)) => (w.trim().to_string(), t.trim().to_string()),
                    None => (body.clone(), String::new()),
                };
                let quote = RE_QUOTE.captures(&body).map(|c| c[1].trim().to_string());
                let msg_id = quote.as_ref().map(|q| {
                    msg_index
                        .entry(q.clone())
                        .or_insert_with(|| {
                            let id = format!("MSG{}", messages.len() + 1);
                            messages.push(json!({ "id": id, "tlnv": q, "code": Value::Null, "match": Value::Null, "usedBy": [] }));
                            id
                        })
                        .clone()
                });
                let id = format!("{uc_id}.{short}");
                if let Some(mid) = &msg_id {
                    if let Some(m) = messages.iter_mut().find(|m| m["id"].as_str() == Some(mid.as_str())) {
                        if let Some(Value::Array(list)) = obj_mut(m).get_mut("usedBy") {
                            list.push(json!(id));
                        }
                    }
                }
                let l = body.to_lowercase();
                let recovery = if l.contains("thử lại") {
                    json!("retry")
                } else if l.contains("quay lại") {
                    json!("back")
                } else {
                    Value::Null
                };
                out.push(json!({
                    "id": id,
                    "label": short,
                    "at": at,
                    "when": truncate(&when, 220),
                    "then": then,
                    "detail": body,
                    "ui": { "type": ui_type(&body), "msg": msg_id, "text": quote },
                    "recovery": recovery,
                    "rules": rule_refs(&body),
                    "status": "UNKNOWN",
                }));
            }
            out
        };
        let alternates = make_branches(fields.get("alternate"), "A");
        let exceptions = make_branches(fields.get("exception"), "E");

        let figma: Vec<String> = links.iter().filter(|u| u.contains("figma.com")).cloned().collect();
        let screen_ids: Vec<String> = if blocks_json.is_empty() {
            Vec::new()
        } else {
            let sid = format!("S{uc_no}");
            screens.push(json!({ "id": sid, "name": uc_name, "uc": [uc_id], "blocks": blocks_json, "figma": figma }));
            vec![sid]
        };
        let actor_text = fields.get("actor").cloned().unwrap_or_default();

        use_cases.push(json!({
            "id": uc_id,
            "name": uc_name,
            "heading": b.title,
            "actor": actor_text,
            "secondaryActors": fields.get("secondaryActors"),
            "purpose": fields.get("purpose"),
            "trigger": fields.get("trigger"),
            "pre": fields.get("pre"),
            "post": fields.get("post"),
            "status": "UNKNOWN",
            "tlnv": {
                "source": source_name,
                "line": b.line,
                "main": fields.get("main"),
                "alternate": fields.get("alternate"),
                "exception": fields.get("exception"),
                "rules": fields.get("rules"),
            },
            "steps": steps,
            "sequence": if comm.is_empty() || steps.len() == comm.len() { Value::Null } else { json!(comm) },
            "alternates": alternates,
            "exceptions": exceptions,
            "rules": rule_ids,
            "screens": screen_ids,
            "figma": figma,
            "links": links,
            "notes": b.notes,
            "tables": generic,
        }));
    }

    let stem = Path::new(source_name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let version = RE_VERSION.captures(&stem).map(|c| c[1].to_string());
    let now = util::now_iso();
    json!({
        "version": SCHEMA_VERSION,
        "feature": {
            "id": slugify(&stem),
            "name": if doc_title.is_empty() { stem.clone() } else { doc_title },
            "doc": {
                "title": stem,
                "version": version,
                "sources": [{ "name": source_name, "path": source_path }],
                "diagrams": doc_links,
            },
        },
        "glossary": [],
        "actors": actors.to_json(),
        "screens": screens,
        "states": [],
        "transitions": [],
        "useCases": use_cases,
        "rules": rules_all,
        "apis": [],
        "messages": messages,
        "persistence": [],
        "gaps": [],
        "meta": { "parsedAt": now, "mappedAt": Value::Null, "updatedAt": now, "generator": "kounter-bizflow-parser@1" },
    })
}

// ---------------------------------------------------------------------------------------------
// Merge (re-parse keeps AI mapping), normalize, validate
// ---------------------------------------------------------------------------------------------

fn carry_fields(from: &Value, to: &mut Value) {
    for k in CARRY_KEYS {
        if let Some(v) = from.get(k) {
            let keep_parsed = matches!(k, "lane" | "to") && v.is_null();
            if !keep_parsed && !(k == "status" && v.as_str() == Some("UNKNOWN")) {
                obj_mut(to).insert(k.into(), v.clone());
            }
        }
    }
}

fn carry_list(prev: &Value, fresh: &mut Value, key: &str) {
    let prev_list = prev.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(Value::Array(list)) = obj_mut(fresh).get_mut(key) {
        for item in list.iter_mut() {
            let id = item.get("id").cloned();
            if let Some(old) = prev_list.iter().find(|x| x.get("id") == id.as_ref()) {
                carry_fields(old, item);
            }
        }
    }
}

/// Re-parse keeps everything the AI mapped (statuses, code refs, API catalog, state machine…).
pub fn merge_with_previous(prev: &Value, mut fresh: Value) -> Value {
    carry_list(prev, &mut fresh, "rules");
    let prev_ucs = prev.get("useCases").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(Value::Array(ucs)) = obj_mut(&mut fresh).get_mut("useCases") {
        for uc in ucs.iter_mut() {
            let id = uc.get("id").cloned();
            let Some(old) = prev_ucs.iter().find(|x| x.get("id") == id.as_ref()) else { continue };
            carry_fields(old, uc);
            for key in ["steps", "alternates", "exceptions"] {
                carry_list(old, uc, key);
                // Keep AI-added items (ids not present in the fresh parse).
                let fresh_ids: HashSet<String> = uc[key]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x["id"].as_str().map(String::from)).collect())
                    .unwrap_or_default();
                let extra: Vec<Value> = old[key]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter(|x| x["id"].as_str().map(|s| !fresh_ids.contains(s)).unwrap_or(false))
                            .filter(|x| js::truthy(x.get("code")) || x["status"].as_str() == Some("EXTRA"))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(Value::Array(list)) = obj_mut(uc).get_mut(key) {
                    list.extend(extra);
                }
            }
        }
    }
    for key in ["glossary", "states", "transitions", "apis", "persistence", "mainPath", "stories"] {
        if prev.get(key).and_then(Value::as_array).map(|a| !a.is_empty()).unwrap_or(false) {
            obj_mut(&mut fresh).insert(key.into(), prev[key].clone());
        }
    }
    // Messages: keep AI code text for the same TLNV text, keep AI-only messages.
    let prev_msgs = prev.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(Value::Array(list)) = obj_mut(&mut fresh).get_mut("messages") {
        for m in list.iter_mut() {
            if let Some(old) = prev_msgs.iter().find(|x| x.get("tlnv") == m.get("tlnv")) {
                for k in ["code", "match", "i18nKey"] {
                    if let Some(v) = old.get(k) {
                        obj_mut(m).insert(k.into(), v.clone());
                    }
                }
            }
        }
        let have: HashSet<String> = list.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect();
        for old in prev_msgs {
            let id = old["id"].as_str().unwrap_or("").to_string();
            if !id.is_empty() && !id.starts_with("MSG") && !have.contains(&id) {
                list.push(old);
            }
        }
    }
    let ai_gaps: Vec<Value> = prev
        .get("gaps")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|g| g["source"].as_str() != Some("auto")).cloned().collect())
        .unwrap_or_default();
    obj_mut(&mut fresh).insert("gaps".into(), Value::Array(ai_gaps));
    // Actors: union.
    let mut actors = fresh["actors"].as_array().cloned().unwrap_or_default();
    for a in prev.get("actors").and_then(Value::as_array).cloned().unwrap_or_default() {
        if let Some(i) = actors.iter().position(|x| x.get("id") == a.get("id")) {
            actors[i] = a;
        } else {
            actors.push(a);
        }
    }
    obj_mut(&mut fresh).insert("actors".into(), Value::Array(actors));
    if let (Some(prev_repo), Some(feature)) = (prev.pointer("/feature/repo").cloned(), fresh.get_mut("feature")) {
        if prev_repo.get("branch").map(|b| !b.is_null()).unwrap_or(false) {
            obj_mut(feature).insert("repo".into(), prev_repo);
        }
    }
    if let (Some(mapped), Some(meta)) = (prev.pointer("/meta/mappedAt").cloned(), fresh.get_mut("meta")) {
        obj_mut(meta).insert("mappedAt".into(), mapped);
    }
    fresh
}

fn status_of(v: &Value) -> String {
    v.get("status")
        .and_then(Value::as_str)
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "UNKNOWN".into())
}

fn ensure_status(v: &mut Value) {
    let s = status_of(v);
    obj_mut(v).insert("status".into(), json!(s));
}

/// Fills defaults, recomputes `source: auto` gaps and `meta.stats`. Idempotent.
pub fn normalize(flow: &mut Value) {
    if !flow.is_object() {
        *flow = json!({});
    }
    let root = obj_mut(flow);
    root.entry("version").or_insert(json!(SCHEMA_VERSION));
    for key in ARRAY_KEYS {
        let ok = root.get(key).map(Value::is_array).unwrap_or(false);
        if !ok {
            root.insert(key.into(), json!([]));
        }
    }
    for key in ["feature", "meta"] {
        let ok = root.get(key).map(Value::is_object).unwrap_or(false);
        if !ok {
            root.insert(key.into(), json!({}));
        }
    }

    let mut by_status: HashMap<String, u64> = HashMap::new();
    let mut bump = |s: &str| *by_status.entry(s.to_string()).or_insert(0) += 1;
    let (mut n_steps, mut n_branches) = (0u64, 0u64);
    let mut candidates: Vec<(String, String, String, String)> = Vec::new(); // ref, kind, title, severity

    if let Some(Value::Array(ucs)) = root.get_mut("useCases") {
        for uc in ucs.iter_mut() {
            ensure_status(uc);
            let uc_status = status_of(uc);
            bump(&uc_status);
            if GAP_STATUSES.contains(&uc_status.as_str()) {
                let sev = if uc_status == "MISSING" { "high" } else { "medium" };
                candidates.push((js::tpl(uc.get("id")), uc_status.clone(), js::tpl(uc.get("name")), sev.into()));
            }
            for key in ["steps", "alternates", "exceptions"] {
                let ok = uc.get(key).map(Value::is_array).unwrap_or(false);
                if !ok {
                    obj_mut(uc).insert(key.into(), json!([]));
                }
                if let Some(Value::Array(items)) = obj_mut(uc).get_mut(key) {
                    for it in items.iter_mut() {
                        ensure_status(it);
                        let s = status_of(it);
                        if key == "steps" {
                            n_steps += 1;
                        } else {
                            n_branches += 1;
                        }
                        if GAP_STATUSES.contains(&s.as_str()) {
                            let title = if key == "steps" { js::tpl(it.get("action")) } else { js::tpl(it.get("when")) };
                            let sev = match s.as_str() {
                                "MISSING" => "high",
                                "DEVIATION" => "medium",
                                _ => "low",
                            };
                            candidates.push((js::tpl(it.get("id")), s.clone(), truncate(&title, 160), sev.into()));
                        }
                    }
                }
            }
        }
    }
    if let Some(Value::Array(rules)) = root.get_mut("rules") {
        for r in rules.iter_mut() {
            let ok = r.get("impl").map(Value::is_object).unwrap_or(false);
            if !ok {
                obj_mut(r).insert("impl".into(), json!({}));
            }
            let s = r.pointer("/impl/status").and_then(Value::as_str).unwrap_or("UNKNOWN").to_ascii_uppercase();
            if let Some(imp) = r.get_mut("impl") {
                obj_mut(imp).insert("status".into(), json!(s));
            }
            if GAP_STATUSES.contains(&s.as_str()) {
                let sev = match s.as_str() {
                    "MISSING" => "high",
                    "DEVIATION" => "medium",
                    _ => "low",
                };
                candidates.push((js::tpl(r.get("id")), s.clone(), truncate(&js::tpl(r.get("statement")), 160), sev.into()));
            }
        }
    }
    if let Some(Value::Array(msgs)) = root.get("messages") {
        for m in msgs {
            if m.get("match") == Some(&Value::Bool(false)) {
                let title = format!("Text lệch: \"{}\" ≠ \"{}\"", js::tpl(m.get("tlnv")), js::tpl(m.get("code")));
                candidates.push((js::tpl(m.get("id")), "TEXT".into(), truncate(&title, 200), "low".into()));
            }
        }
    }

    let mut gaps: Vec<Value> = root
        .get("gaps")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|g| g["source"].as_str() != Some("auto")).cloned().collect())
        .unwrap_or_default();
    let manual_refs: HashSet<String> = gaps.iter().filter_map(|g| g["ref"].as_str().map(String::from)).collect();
    for (r, kind, title, sev) in candidates {
        if r.is_empty() || manual_refs.contains(&r) {
            continue;
        }
        gaps.push(json!({ "id": format!("G-{r}"), "ref": r, "kind": kind, "severity": sev, "title": title, "source": "auto" }));
    }
    let mut sev_count: HashMap<String, u64> = HashMap::new();
    for g in &gaps {
        *sev_count.entry(g["severity"].as_str().unwrap_or("low").to_string()).or_insert(0) += 1;
    }
    root.insert("gaps".into(), Value::Array(gaps));

    let count = |k: &str| root.get(k).and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
    let stats = json!({
        "useCases": count("useCases"),
        "steps": n_steps,
        "branches": n_branches,
        "rules": count("rules"),
        "apis": count("apis"),
        "states": count("states"),
        "gaps": count("gaps"),
        "byStatus": by_status,
        "gapsBySeverity": sev_count,
    });
    let meta = root.entry("meta").or_insert_with(|| json!({}));
    obj_mut(meta).insert("stats".into(), stats);
    obj_mut(meta).insert("updatedAt".into(), json!(util::now_iso()));
}

pub struct CodeRef {
    pub path: String,
    pub start: Option<usize>,
    pub end: Option<usize>,
}

pub fn parse_code_ref(s: &str) -> Option<CodeRef> {
    let t = s.trim().trim_start_matches("file://");
    let c = RE_CODE_REF.captures(t)?;
    let num = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<usize>().ok());
    let start = num(2).or(num(4));
    let end = num(3).or(num(5)).or(start);
    Some(CodeRef { path: c[1].trim().to_string(), start, end })
}

fn looks_like_code_ref(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !t.contains(' ') && (t.contains('/') || RE_FILE_EXT.is_match(t))
}

pub fn resolve_code_path(repo_root: &Path, feature_root: &str, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    let direct = repo_root.join(rel);
    if direct.exists() {
        return Some(direct);
    }
    if !feature_root.is_empty() {
        let nested = repo_root.join(feature_root).join(rel);
        if nested.exists() {
            return Some(nested);
        }
    }
    None
}

fn walk_code_refs(v: &Value, at: &str, out: &mut Vec<(String, String)>) {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if k == "code" {
                    match val {
                        Value::String(s) if looks_like_code_ref(s) => out.push((at.to_string(), s.clone())),
                        Value::Array(a) => {
                            for x in a {
                                if let Some(s) = x.as_str().filter(|s| looks_like_code_ref(s)) {
                                    out.push((at.to_string(), s.to_string()));
                                }
                            }
                        }
                        _ => {}
                    }
                } else {
                    walk_code_refs(val, &format!("{at}/{k}"), out);
                }
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                let label = x.get("id").and_then(Value::as_str).map(String::from).unwrap_or_else(|| i.to_string());
                walk_code_refs(x, &format!("{at}/{label}"), out);
            }
        }
        _ => {}
    }
}

fn ids_of(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.get("id").and_then(Value::as_str).map(String::from)).collect())
        .unwrap_or_default()
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    }
}

/// Checks unique ids, cross references and that every `file#Lx-Ly` exists inside the repo.
pub fn validate(flow: &Value, repo_root: &Path) -> Value {
    let mut issues: Vec<Value> = Vec::new();
    let mut push = |level: &str, at: &str, msg: String| {
        if issues.len() < 300 {
            issues.push(json!({ "level": level, "at": at, "message": msg }));
        }
    };

    let mut all_ids: HashMap<String, u32> = HashMap::new();
    let mut add_ids = |ids: Vec<String>| {
        for id in ids {
            *all_ids.entry(id).or_insert(0) += 1;
        }
    };
    let ucs = flow.get("useCases").and_then(Value::as_array).cloned().unwrap_or_default();
    add_ids(ids_of(flow.get("useCases")));
    for uc in &ucs {
        for key in ["steps", "alternates", "exceptions"] {
            add_ids(ids_of(uc.get(key)));
        }
    }
    for key in ["rules", "apis", "states", "messages", "screens", "actors"] {
        add_ids(ids_of(flow.get(key)));
    }
    for (id, n) in &all_ids {
        if *n > 1 {
            push("error", id, format!("Id `{id}` bị trùng {n} lần"));
        }
    }

    let rule_ids: HashSet<String> = ids_of(flow.get("rules")).into_iter().collect();
    let api_ids: HashSet<String> = ids_of(flow.get("apis")).into_iter().collect();
    let msg_ids: HashSet<String> = ids_of(flow.get("messages")).into_iter().collect();
    let state_ids: HashSet<String> = ids_of(flow.get("states")).into_iter().collect();
    let actor_ids: HashSet<String> = ids_of(flow.get("actors")).into_iter().collect();

    for uc in &ucs {
        let uc_id = js::tpl(uc.get("id"));
        for r in str_list(uc.get("rules")) {
            if !rule_ids.contains(&r) {
                push("warning", &uc_id, format!("Rule `{r}` không tồn tại trong `rules`"));
            }
        }
        for key in ["steps", "alternates", "exceptions"] {
            for it in uc.get(key).and_then(Value::as_array).cloned().unwrap_or_default() {
                let id = js::tpl(it.get("id"));
                for r in str_list(it.get("rules")) {
                    if !rule_ids.contains(&r) {
                        push("warning", &id, format!("Rule `{r}` không tồn tại"));
                    }
                }
                for a in str_list(it.get("api")) {
                    if !api_ids.contains(&a) {
                        push("warning", &id, format!("API `{a}` chưa khai báo trong `apis`"));
                    }
                }
                if let Some(m) = it.pointer("/ui/msg").and_then(Value::as_str) {
                    if !m.is_empty() && !msg_ids.contains(m) {
                        push("warning", &id, format!("Message `{m}` chưa khai báo trong `messages`"));
                    }
                }
                for lane_key in ["lane", "to"] {
                    if let Some(l) = it.get(lane_key).and_then(Value::as_str) {
                        if !l.is_empty() && !actor_ids.contains(l) {
                            push("warning", &id, format!("Lane `{l}` chưa khai báo trong `actors`"));
                        }
                    }
                }
            }
        }
    }
    for t in flow.get("transitions").and_then(Value::as_array).cloned().unwrap_or_default() {
        for k in ["from", "to"] {
            let s = js::tpl(t.get(k));
            if !s.is_empty() && !state_ids.contains(&s) {
                push("error", &format!("transition {}→{}", js::tpl(t.get("from")), js::tpl(t.get("to"))), format!("State `{s}` không tồn tại"));
            }
        }
    }

    let feature_root = flow.pointer("/feature/repo/root").and_then(Value::as_str).unwrap_or("").to_string();
    let mut refs: Vec<(String, String)> = Vec::new();
    walk_code_refs(flow, "", &mut refs);
    let mut line_cache: HashMap<PathBuf, usize> = HashMap::new();
    let mut checked = 0usize;
    let mut broken = 0usize;
    for (at, r) in refs.iter().take(600) {
        checked += 1;
        let Some(cr) = parse_code_ref(r) else { continue };
        if repo_root.as_os_str().is_empty() || !repo_root.is_dir() {
            continue;
        }
        let Some(abs) = resolve_code_path(repo_root, &feature_root, &cr.path) else {
            broken += 1;
            push("error", at, format!("File không tồn tại: `{}`", cr.path));
            continue;
        };
        if let Some(end) = cr.end {
            let lines = *line_cache.entry(abs.clone()).or_insert_with(|| {
                std::fs::read(&abs).map(|b| b.iter().filter(|c| **c == b'\n').count() + 1).unwrap_or(0)
            });
            if end > lines {
                broken += 1;
                push("warning", at, format!("`{r}` vượt quá số dòng của file ({lines})"));
            }
        }
    }

    let errors = issues.iter().filter(|i| i["level"] == "error").count();
    let warnings = issues.iter().filter(|i| i["level"] == "warning").count();
    json!({
        "ok": errors == 0,
        "errors": errors,
        "warnings": warnings,
        "checkedRefs": checked,
        "brokenRefs": broken,
        "issues": issues,
    })
}

// ---------------------------------------------------------------------------------------------
// AI mapping
// ---------------------------------------------------------------------------------------------

const MAP_PROMPT: &str = r#"# NHIỆM VỤ: MAP SƠ ĐỒ NGHIỆP VỤ (TLNV) ↔ CODE — Kounter Business Flow

Bạn là Senior Engineer + BA. File skeleton đã được parser tách từ TLNV:
- Skeleton (ĐỌC + GHI ĐÈ): `{{FLOW_PATH}}`
- TLNV digest (chỉ đọc, để tra đoạn gốc): `{{DIGEST_PATH}}`
- Repo (project hiện tại): `{{REPO}}`
- Thư mục feature gợi ý: `{{FEATURE_ROOT}}`

- Nhánh hiện tại: `{{BRANCH}}` @ `{{COMMIT}}` (Kounter đã điền sẵn vào `feature.repo`)

## Ràng buộc tuyệt đối
0. Phiên chạy headless, **mọi tool cần xin quyền sẽ bị từ chối và làm hỏng cả phiên**. Chỉ dùng tool built-in: đọc file, `grep_search`, `find_by_name`, `list_dir` và ghi file. **KHÔNG dùng MCP tool (`call_mcp_tool`, agy-fast…), KHÔNG chạy lệnh shell/terminal, KHÔNG mở browser, KHÔNG gọi subagent.**
1. **KHÔNG sửa bất kỳ file nào trong repo.** Chỉ được ghi đúng 1 file: `{{FLOW_PATH}}` (JSON UTF-8 hợp lệ, pretty-print 2 space).
2. **Giữ nguyên mọi `id` có sẵn** (UCx, UCx.n, UCx.E2a, BRx.n, MSGn, Sx). Chỉ được THÊM id mới (vd step code làm thêm: `UC5.X1`, api: `API1..n`, message code-only: `MSG_PRICE_CHANGED`).
3. Mọi tham chiếu code dạng `đường/dẫn/tương/đối/từ/repo.ts#L120-L160`. **Phải mở file đọc xác nhận dòng trước khi ghi** — Kounter tự kiểm tra, ref sai sẽ bị đánh lỗi đỏ. Không bịa.
4. Viết tiếng Việt ngắn gọn, mỗi `note` ≤ 200 ký tự.

## Các bước
1. Giữ nguyên `feature.repo.branch` / `feature.repo.commit`. Xác định `feature.repo.root` (thư mục feature thực tế, tương đối từ repo).
2. Tìm route/guard/menu, page điều phối, store/state, service gọi API, component UI của feature.
3. Với **mỗi UC / step / alternate / exception**: điền `status`, `code` (string hoặc mảng), `api` (mảng id API), `outcome` (enum/kind trong code nếu có), `note` (lệch so với TLNV). Chỉnh `lane`/`to` cho đúng thực tế (FE hay BE làm). Step BE thuần không có code FE → `status: "BE_ONLY"`.
4. Với **mỗi rule** (`rules[]`): điền `owner` (`FE` | `BE` | `BOTH`), `impl.status`, `impl.code`, `impl.note`.
5. Điền các phần còn trống:
   - `glossary[]`: `{ term, formula, fields[], owner }` — đặc biệt các khái niệm tiền (giá gốc, thành tiền, tổng thanh toán…) ↔ field code/API.
   - `actors[]`: bổ sung/sửa lane thực tế (`{ id, name, kind: human|frontend|backend|external }`).
   - `states[]` `{ id, name, screen, kind: normal|loading|external|terminal, code }` + `transitions[]` `{ from, to, trigger, guard, uc, code }`: máy trạng thái màn hình THỰC TẾ trong code (URL step, enum step, kết quả…).
   - `apis[]`: `{ id: "API1", method, path, req: [fields], res: [fields], usedBy: [step ids], errors: [{ errorCode, meaning, handledBy, ui }], code }`.
   - `messages[]`: với mỗi MSG có sẵn điền `code` (text thực tế hiển thị), `i18nKey`, `match` (true/false). Thêm message code-only nếu quan trọng.
   - `persistence[]`: `{ key, storage: [session|local|url], payload, clearedBy, risk }`.
   - `gaps[]`: `{ id: "G1", ref, kind: MISSING|DEVIATION|EXTRA|RISK|DOC_CONFLICT, severity: high|medium|low, title, note, source: "ai" }` — các điểm lệch đáng chú ý nhất (thiếu chức năng, sai text, giới hạn khác, mâu thuẫn trong chính TLNV, rủi ro bảo mật).
   - `mainPath[]` *(tuỳ chọn)*: mảng `state.id` theo thứ tự luồng chính (Happy Path) để tô nổi bật tuyến chính.
   - `stories[]` *(tuỳ chọn)*: 2–3 kịch bản walkthrough ngắn (`{ id, title, summary, steps: [{ targetId, caption }] }`, vd Luồng mua trả phí, Luồng đơn 0đ, Luồng lỗi/gap).
6. `meta.mappedAt` = thời điểm ISO hiện tại.

## Giá trị status hợp lệ
`DONE` (đúng TLNV) · `PARTIAL` (làm một phần) · `DEVIATION` (làm khác TLNV) · `MISSING` (chưa làm) · `BE_ONLY` (BE đảm nhiệm, FE không có code) · `EXTRA` (code làm thêm ngoài TLNV) · `UNKNOWN`.

## Kết thúc
Ghi đè `{{FLOW_PATH}}` bằng JSON đầy đủ (giữ toàn bộ dữ liệu cũ + phần bạn bổ sung). Sau đó trả lời 5–10 dòng tóm tắt: số UC DONE/PARTIAL/MISSING và 3 gap nghiêm trọng nhất.
{{EXTRA}}"#;

/// Reads `branch` + short `commit` of the repo (Kounter fills them so the agent never needs a shell).
pub fn repo_git_head(repo: &Path) -> (Option<String>, Option<String>) {
    let run = |args: &[&str]| -> Option<String> {
        let mut cmd = std::process::Command::new("git");
        util::no_window(&mut cmd);
        let out = cmd.args(args).current_dir(repo).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !s.is_empty()).then_some(s)
    };
    (run(&["rev-parse", "--abbrev-ref", "HEAD"]), run(&["rev-parse", "--short", "HEAD"]))
}

/// Stamps `feature.repo.{path,branch,commit}` (and `root` when missing) before an AI run.
pub fn stamp_repo(flow: &mut Value, task: &Value) {
    let repo = js::trim_str(task.get("repoPath"));
    let (branch, commit) = repo_git_head(&util::resolve_abs(&repo));
    let target = js::trim_str(task.get("targetFeatureDir"));
    let feature = obj_mut(flow).entry("feature").or_insert_with(|| json!({}));
    let repo_obj = obj_mut(feature).entry("repo").or_insert_with(|| json!({}));
    let m = obj_mut(repo_obj);
    m.insert("path".into(), json!(repo));
    m.insert("branch".into(), json!(branch));
    m.insert("commit".into(), json!(commit));
    let has_root = m.get("root").and_then(Value::as_str).map(|s| !s.is_empty()).unwrap_or(false);
    if !has_root && !target.is_empty() {
        m.insert("root".into(), json!(target));
    }
}

pub fn build_map_prompt(tasks_dir: &Path, task: &Value, extra: &str) -> Result<String> {
    let task_id = task_id_of(task);
    let flow_path = bizflow_path(tasks_dir, &task_id)?;
    let flow = load(tasks_dir, &task_id)?.unwrap_or(Value::Null);
    let branch = flow.pointer("/feature/repo/branch").and_then(Value::as_str).unwrap_or("?").to_string();
    let commit = flow.pointer("/feature/repo/commit").and_then(Value::as_str).unwrap_or("?").to_string();
    let digest = crate::prompts::compile_tlnv_digest(tasks_dir, task)
        .map(|p| path_str(&p))
        .unwrap_or_else(|_| "(không có)".into());
    let feature_root = {
        let t = js::trim_str(task.get("targetFeatureDir"));
        if t.is_empty() {
            "(tự tìm theo tên UC / route)".to_string()
        } else {
            t
        }
    };
    let extra_block = if extra.trim().is_empty() {
        String::new()
    } else {
        format!("\n## Ghi chú thêm từ người dùng\n{}\n", extra.trim())
    };
    Ok(MAP_PROMPT
        .replace("{{FLOW_PATH}}", &path_str(&flow_path))
        .replace("{{DIGEST_PATH}}", &digest)
        .replace("{{REPO}}", &js::trim_str(task.get("repoPath")))
        .replace("{{FEATURE_ROOT}}", &feature_root)
        .replace("{{BRANCH}}", &branch)
        .replace("{{COMMIT}}", &commit)
        .replace("{{EXTRA}}", &extra_block))
}

/// Backs up the current file before an AI run (`bizflow.prev.json`).
pub fn backup(tasks_dir: &Path, task_id: &str) -> Result<()> {
    let p = bizflow_path(tasks_dir, task_id)?;
    if p.exists() {
        std::fs::copy(&p, p.with_file_name("bizflow.prev.json"))?;
    }
    Ok(())
}

/// `on_close` hook of the AI mapping run: re-validate the JSON written by the agent,
/// restore the backup when it is broken, otherwise normalise + save + bump `task.bizflowUpdatedAt`.
pub fn finalize_after_map(tasks_dir: &Path, task: &mut Value) -> Result<()> {
    let task_id = task_id_of(task);
    let p = bizflow_path(tasks_dir, &task_id)?;
    let prev = p.with_file_name("bizflow.prev.json");
    let parsed = std::fs::read_to_string(&p)
        .map_err(|e| anyhow!("{e}"))
        .and_then(|raw| serde_json::from_str::<Value>(&raw).map_err(|e| anyhow!("{e}")));
    match parsed {
        Ok(mut flow) => {
            normalize(&mut flow);
            if flow.pointer("/meta/mappedAt").map(Value::is_null).unwrap_or(true) {
                if let Some(meta) = flow.get_mut("meta") {
                    obj_mut(meta).insert("mappedAt".into(), json!(util::now_iso()));
                }
            }
            save(tasks_dir, &task_id, &flow)?;
        }
        Err(err) => {
            if prev.exists() {
                std::fs::copy(&prev, &p)?;
            }
            obj_mut(task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
            bail!("AI ghi bizflow.json khong hop le ({err}). Da khoi phuc ban truoc do.");
        }
    }
    obj_mut(task).insert("bizflowUpdatedAt".into(), json!(util::now_iso()));
    Ok(())
}

pub fn write_export(tasks_dir: &Path, task_id: &str, markdown: &str) -> Result<PathBuf> {
    write_export_file(tasks_dir, task_id, "bizflow.md", markdown)
}

pub fn write_export_file(tasks_dir: &Path, task_id: &str, file_name: &str, content: &str) -> Result<PathBuf> {
    let clean = Path::new(file_name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let allowed_ext = clean.ends_with(".md") || clean.ends_with(".html") || clean.ends_with(".svg");
    if clean.is_empty() || !allowed_ext {
        bail!("Ten file export khong hop le (chi ho tro .md, .html, .svg)");
    }
    let p = bizflow_dir(tasks_dir, task_id)?.join(&clean);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&p, content)?;
    Ok(p)
}

/// Reads an inline verified code snippet (`file#Lx-Ly`) safely within `repo_root`
/// for the Archify-style Semantic Passport source evidence preview.
pub fn read_code_snippet(repo_root: &Path, feature_root: &str, reference: &str) -> Result<Value> {
    let cr = parse_code_ref(reference).ok_or_else(|| anyhow!("Tham chieu code khong hop le"))?;
    let abs = resolve_code_path(repo_root, feature_root, &cr.path)
        .ok_or_else(|| anyhow!("Khong tim thay file: {}", cr.path))?;
    let canon_root = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let canon = std::fs::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
    if !canon.starts_with(&canon_root) {
        bail!("File nam ngoai repo");
    }
    let raw = std::fs::read_to_string(&canon).map_err(|e| anyhow!("Khong doc duoc file: {e}"))?;
    let all_lines: Vec<&str> = raw.lines().collect();
    let total = all_lines.len();
    let hl_start = cr.start.unwrap_or(1).max(1).min(total.max(1));
    let hl_end = cr.end.unwrap_or(hl_start).max(hl_start).min(total.max(1));
    let win_start = hl_start.saturating_sub(3).max(1);
    let win_end = (hl_end + 3).min(total).min(win_start + 74);
    let lines: Vec<Value> = if total == 0 {
        Vec::new()
    } else {
        (win_start..=win_end)
            .map(|no| json!({ "no": no, "text": all_lines[no - 1] }))
            .collect()
    };
    Ok(json!({
        "ok": true,
        "ref": reference,
        "path": cr.path,
        "absPath": path_str(&canon),
        "startLine": win_start,
        "endLine": win_end,
        "highlightStart": hl_start,
        "highlightEnd": hl_end,
        "totalLines": total,
        "truncated": (hl_end + 3).min(total) > win_end,
        "lines": lines,
    }))
}

/// Opens `path#Lx` in the first available editor CLI (Antigravity → Cursor → VS Code),
/// falling back to the OS default app.
pub fn open_code_ref(repo_root: &Path, feature_root: &str, reference: &str) -> Result<String> {
    let cr = parse_code_ref(reference).ok_or_else(|| anyhow!("Tham chieu code khong hop le"))?;
    let abs = resolve_code_path(repo_root, feature_root, &cr.path)
        .ok_or_else(|| anyhow!("Khong tim thay file: {}", cr.path))?;
    let canon_root = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let canon = std::fs::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
    if !canon.starts_with(&canon_root) {
        bail!("File nam ngoai repo");
    }
    let target = format!("{}:{}", path_str(&abs), cr.start.unwrap_or(1));
    for cli in ["antigravity", "cursor", "code"] {
        let mut cmd = std::process::Command::new(cli);
        util::no_window(&mut cmd);
        if let Ok(status) = cmd.arg("-g").arg(&target).status() {
            if status.success() {
                return Ok(cli.to_string());
            }
        }
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(&abs);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]).arg(&abs);
        c
    };
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&abs);
        c
    };
    util::no_window(&mut cmd);
    cmd.status()?;
    Ok("default".into())
}

/// Convenience used by tests / router: parse + optional merge + normalize.
pub fn reparse(task: &Value, previous: Option<&Value>, keep_mapping: bool) -> Result<Value> {
    let fresh = build_skeleton(task)?;
    let mut flow = match previous {
        Some(prev) if keep_mapping => merge_with_previous(prev, fresh),
        _ => fresh,
    };
    normalize(&mut flow);
    Ok(flow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const SAMPLE: &str = r#"**TÀI LIỆU MÔ TẢ NGHIỆP VỤ: Luồng mua gói cước trên web OA**

[Link sơ đồ](https://drive.google.com/file/d/abc/view)

## **UC: \[Web OA\] Lựa chọn gói chính thêm vào giỏ hàng** {#uc:-a}

1. ### ***Mô tả UC*** {#mô-tả-uc-1}

| Thành phần Use Case | Nội dung chi tiết |
| :---- | :---- |
| **Tên Use Case (UC)** | Lựa chọn gói chính thêm vào giỏ hàng |
| **Actor chính** | Người dùng (Admin OA) |
| **Trigger** | Người dùng click vào nút "Chọn gói" |
| **Luồng chính (Main flow \- Khi chọn gói trả phí)** | 1\. Người dùng click "Chọn gói" tại một gói chính  2\. Hệ thống đưa gói chính vào Giỏ hàng theo BR\_01 3\. Hệ thống gọi api tính giá |
| **Luồng thay thế (Alternate flow)** | Bước 4a: Chọn gói chính có giá bán \= 0đ→  Hệ thống disable vùng add-on Bước 5:  user đổi sang gói trả phí→ enable lại |
| **Luồng ngoại lệ (Exception flow)** | Bước 2a: lỗi mạng → hiển thị toast “Thất bại. Vui lòng kiểm tra lại kết nối.” → cho phép user thử lại Bước 2b: lỗi hệ thống→ hiển thị toast “Hệ thống bận. Vui lòng thử lại sau.” |
| **Quy tắc nghiệp vụ (Business Rule)** | BR\_01 (Giới hạn số lượng): Mỗi giỏ hàng chỉ được phép chứa tối đa 01 gói OA chính. BR\_03 (Chặn Add-on): ~~cũ~~ thành tiền= (giá gốc \- KM)\*1,1 |

| STT | Tên trường / Thành phần | Loại component | Bắt buộc (\*) | Dữ liệu mặc định | Quy tắc nghiệp vụ & Validation (Business Rules) |
| :---- | :---- | :---- | :---- | :---- | :---- |
| 1 | Tiêu đề khối | Label | Có | Gói chính | Hiển thị \| cố định |

## **UC: \[web OA\] Nhập mã nhân viên giới thiệu** {#uc:-b}

| Bước | Tác nhân / Hệ thống | Mô tả ngắn gọn nghiệp vụ |
| :---- | :---- | :---- |
| 1 | Khách hàng | Nhập mã nhân viên và bấm Áp dụng. |
| 2 | Backend Service | Gọi SOAP sang BCCS. |

| Thành phần | Nội dung chi tiết |
| :---- | :---- |
| **Tên Use Case** | Nhập mã nhân viên giới thiệu |
| **Luồng chính (Main Flow)** | Như mục luồng giao tiếp  |
| **Luồng ngoại lệ**  | **Bước 2a**: Khách hàng để trống ô nhập liệu → FE hiển thị inlined “Vui lòng nhập thông tin” **Bước 4-5-6b**: lỗi mạng → hiển thị toast “Thất bại. Vui lòng kiểm tra lại kết nối.” |

[image1]: <data:image/png;base64,AAAA>
"#;

    #[test]
    fn parses_use_cases_steps_branches_rules() {
        let flow = parse_tlnv_text(SAMPLE, "TLNV_Goi cuoc_v0.2.md", "/tmp/x.md");
        let ucs = flow["useCases"].as_array().unwrap();
        assert_eq!(ucs.len(), 2);
        assert_eq!(flow["feature"]["doc"]["version"], "0.2");
        assert_eq!(flow["feature"]["name"], "Luồng mua gói cước trên web OA");
        assert!(flow["feature"]["doc"]["diagrams"][0].as_str().unwrap().contains("drive.google.com"));

        let uc1 = &ucs[0];
        assert_eq!(uc1["name"], "Lựa chọn gói chính thêm vào giỏ hàng");
        let steps = uc1["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0]["lane"], "user");
        assert_eq!(steps[1]["rules"][0], "BR1.1");
        assert_eq!(steps[2]["to"], "be");

        let alts = uc1["alternates"].as_array().unwrap();
        assert_eq!(alts.len(), 2);
        assert_eq!(alts[0]["id"], "UC1.A4a");
        assert_eq!(alts[1]["id"], "UC1.A5");

        let exc = uc1["exceptions"].as_array().unwrap();
        assert_eq!(exc.len(), 2);
        assert_eq!(exc[0]["id"], "UC1.E2a");
        assert_eq!(exc[0]["ui"]["type"], "toast");
        assert_eq!(exc[0]["recovery"], "retry");
        assert_eq!(exc[0]["ui"]["text"], "Thất bại. Vui lòng kiểm tra lại kết nối.");

        let rules = flow["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["id"], "BR1.1");
        assert_eq!(rules[0]["title"], "Giới hạn số lượng");
        assert_eq!(rules[0]["type"], "limit");
        assert_eq!(rules[1]["type"], "formula");
        assert!(!rules[1]["statement"].as_str().unwrap().contains("cũ"));
        assert!(rules[1]["statement"].as_str().unwrap().contains("*1,1"));

        let screens = flow["screens"].as_array().unwrap();
        assert_eq!(screens.len(), 1);
        assert_eq!(screens[0]["blocks"][0]["fields"][0]["rule"], "Hiển thị | cố định");

        // Same quoted message reused across UCs → one catalog entry.
        let msgs = flow["messages"].as_array().unwrap();
        let net = msgs.iter().find(|m| m["tlnv"] == "Thất bại. Vui lòng kiểm tra lại kết nối.").unwrap();
        assert_eq!(net["usedBy"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn falls_back_to_communication_table_for_steps() {
        let flow = parse_tlnv_text(SAMPLE, "x.md", "/tmp/x.md");
        let uc2 = &flow["useCases"][1];
        let steps = uc2["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["lane"], "user");
        assert_eq!(steps[1]["lane"], "be");
        let exc = uc2["exceptions"].as_array().unwrap();
        assert_eq!(exc[0]["ui"]["type"], "inline");
        assert_eq!(exc[1]["id"], "UC2.E4-5-6b");
    }

    #[test]
    fn normalize_builds_auto_gaps_and_merge_keeps_mapping() {
        let mut flow = parse_tlnv_text(SAMPLE, "x.md", "/tmp/x.md");
        flow["useCases"][0]["steps"][1]["status"] = json!("MISSING");
        flow["useCases"][0]["steps"][1]["code"] = json!("src/a.ts#L1-L2");
        flow["rules"][0]["impl"] = json!({ "status": "DEVIATION", "note": "50 vs 100" });
        flow["apis"] = json!([{ "id": "API1", "method": "GET", "path": "/x" }]);
        normalize(&mut flow);
        let gaps = flow["gaps"].as_array().unwrap();
        assert!(gaps.iter().any(|g| g["ref"] == "UC1.2" && g["severity"] == "high"));
        assert!(gaps.iter().any(|g| g["ref"] == "BR1.1" && g["kind"] == "DEVIATION"));
        assert_eq!(flow["meta"]["stats"]["steps"], 5);

        let fresh = parse_tlnv_text(SAMPLE, "x.md", "/tmp/x.md");
        let merged = merge_with_previous(&flow, fresh);
        assert_eq!(merged["useCases"][0]["steps"][1]["code"], "src/a.ts#L1-L2");
        assert_eq!(merged["rules"][0]["impl"]["status"], "DEVIATION");
        assert_eq!(merged["apis"][0]["id"], "API1");
    }

    #[test]
    fn validate_checks_ids_refs_and_code_lines() {
        let tmp = tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("src")).unwrap();
        std::fs::write(tmp.path().join("src/a.ts"), "1\n2\n3\n").unwrap();
        let flow = json!({
            "actors": [{ "id": "fe" }],
            "useCases": [{ "id": "UC1", "rules": ["BR9.9"], "steps": [
                { "id": "UC1.1", "lane": "fe", "code": "src/a.ts#L1-L3" },
                { "id": "UC1.2", "lane": "ghost", "code": ["src/a.ts#L2-L40", "src/missing.ts#L1"] }
            ], "alternates": [], "exceptions": [] }],
            "rules": [], "states": [{ "id": "s1" }], "transitions": [{ "from": "s1", "to": "s2" }],
            "apis": [{ "id": "API1", "errors": [{ "code": "ORD4003" }] }],
        });
        let v = validate(&flow, tmp.path());
        assert_eq!(v["checkedRefs"], 3);
        assert_eq!(v["brokenRefs"], 2);
        assert_eq!(v["errors"], 2); // missing file + unknown state
        let msgs: Vec<String> = v["issues"].as_array().unwrap().iter().map(|i| i["message"].as_str().unwrap().to_string()).collect();
        assert!(msgs.iter().any(|m| m.contains("ghost")));
        assert!(msgs.iter().any(|m| m.contains("BR9.9")));
    }

    /// Manual smoke test on a real TLNV: `BIZFLOW_SAMPLE=/path/TLNV.md cargo test --lib bizflow::tests::real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_tlnv_smoke() {
        let Ok(path) = std::env::var("BIZFLOW_SAMPLE") else { return };
        let text = crate::prompts::read_tlnv_source(Path::new(&path)).unwrap();
        let mut flow = parse_tlnv_text(&text, "sample.md", &path);
        normalize(&mut flow);
        for uc in flow["useCases"].as_array().unwrap() {
            println!(
                "{} | {} | steps={} alt={} exc={} rules={} screens={}",
                uc["id"].as_str().unwrap(),
                uc["name"].as_str().unwrap_or(""),
                uc["steps"].as_array().map(|a| a.len()).unwrap_or(0),
                uc["alternates"].as_array().map(|a| a.len()).unwrap_or(0),
                uc["exceptions"].as_array().map(|a| a.len()).unwrap_or(0),
                uc["rules"].as_array().map(|a| a.len()).unwrap_or(0),
                uc["screens"].as_array().map(|a| a.len()).unwrap_or(0),
            );
            for s in uc["steps"].as_array().unwrap() {
                println!("    {} [{}→{}] {}", s["id"], s["lane"], s["to"], truncate(s["action"].as_str().unwrap_or(""), 70));
            }
            for s in uc["exceptions"].as_array().unwrap().iter().chain(uc["alternates"].as_array().unwrap()) {
                println!("    {} ({}) {}", s["id"], s["ui"]["type"], truncate(s["when"].as_str().unwrap_or(""), 70));
            }
        }
        println!("actors={} messages={} rules={}", flow["actors"], flow["messages"].as_array().unwrap().len(), flow["rules"].as_array().unwrap().len());
        if let Ok(out) = std::env::var("BIZFLOW_OUT") {
            std::fs::write(out, serde_json::to_string_pretty(&flow).unwrap()).unwrap();
        }
    }

    #[test]
    fn parses_code_refs() {
        let r = parse_code_ref("src/app/x.ts#L10-L20").unwrap();
        assert_eq!((r.path.as_str(), r.start, r.end), ("src/app/x.ts", Some(10), Some(20)));
        let r = parse_code_ref("x.ts:7").unwrap();
        assert_eq!((r.start, r.end), (Some(7), Some(7)));
        assert!(!looks_like_code_ref("ORD4003"));
        assert!(looks_like_code_ref("a/b.ts"));
    }

    #[test]
    fn reads_snippet_safely_within_repo() {
        let tmp = tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/demo.ts"), "l1\nl2\nl3\nl4\nl5\nl6\n").unwrap();
        std::fs::write(tmp.path().join("secret.txt"), "nope").unwrap();

        let sn = read_code_snippet(&repo, "", "src/demo.ts#L3-L4").unwrap();
        assert_eq!(sn["highlightStart"], 3);
        assert_eq!(sn["highlightEnd"], 4);
        assert_eq!(sn["lines"].as_array().unwrap().len(), 6);

        assert!(read_code_snippet(&repo, "", "../secret.txt#L1").is_err());
    }
}
