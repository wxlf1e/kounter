//! TLNV digest + agent prompts (ports of `cleanTlnvMarkdown`, `compileTlnvDigest`,
//! `buildAgentPrompt`, `buildTlnvAuditPrompt`).

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

use crate::tasks::{screen_dir, task_dir, task_id_of};
use crate::util::{path_str, js};

static RE_IMAGE_LINE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\s*\[image\d+\]:\s*<?data:image/").unwrap());
static RE_INLINE_BASE64_IMG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)!\[[^\]]*\]\(\s*data:image/[^)]+\)").unwrap());
static RE_HTML_BASE64_IMG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?is)<img\b[^>]*\bsrc\s*=\s*['"]data:image/[^'"]+['"][^>]*>"#).unwrap());
static RE_PLANTUML: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)https?:\\?/\\?/www\.plantuml\.com/plantuml/[^\s)]+").unwrap()
});
static RE_EMPTY_TABLE_ROW: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\|\s*(?:\|\s*)+$").unwrap());
static RE_MULTI_NL: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());
static RE_UC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:UC\s*[:0-9-]|BR[-_\s]*\d+\s*:|E\d+\s*:|Luồng ngoại lệ|Quy tắc nghiệp vụ)").unwrap()
});
static RE_HEADING: Lazy<Regex> = Lazy::new(|| Regex::new(r"^#{1,6}\s+").unwrap());
static RE_MD_CHARS: Lazy<Regex> = Lazy::new(|| Regex::new(r"[#*_`]").unwrap());
static RE_ANCHOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{#.*?\}").unwrap());

/// Decode UTF-8 (stripping BOM) or UTF-16 LE/BE bytes cleanly into a String.
fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Extract headings, paragraphs & Markdown tables from a `.docx` file using Python stdlib.
fn extract_docx_as_markdown(path: &Path) -> Result<String> {
    const DOCX_EXTRACT_PY: &str = r#"
import re, sys, zipfile
import xml.etree.ElementTree as ET

NS = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"

def text_of(el):
    parts = []
    for node in el.iter():
        if node.tag == W + "t" and node.text:
            parts.append(node.text)
        elif node.tag == W + "tab":
            parts.append(" ")
        elif node.tag in (W + "br", W + "cr"):
            parts.append("\n")
    return "".join(parts).strip()

with zipfile.ZipFile(sys.argv[1], "r") as zf:
    xml_bytes = zf.read("word/document.xml")

root = ET.fromstring(xml_bytes)
body = root.find("w:body", NS)
if body is None:
    sys.exit(0)

out = []
for child in body:
    if child.tag == W + "p":
        txt = text_of(child)
        if not txt:
            continue
        style_el = child.find("./w:pPr/w:pStyle", NS)
        style_val = (style_el.get(W + "val") or "") if style_el is not None else ""
        m = re.match(r"(?i)heading\s*(\d)", style_val)
        if m:
            lvl = max(1, min(6, int(m.group(1))))
            out.append(f"{'#' * lvl} {txt}")
        else:
            out.append(txt)
    elif child.tag == W + "tbl":
        rows = []
        prev_row = []
        for tr in child.findall("w:tr", NS):
            cells = []
            col_i = 0
            for tc in tr.findall("w:tc", NS):
                tcpr = tc.find("w:tcPr", NS)
                span = 1
                vmerge = None
                if tcpr is not None:
                    gs = tcpr.find("w:gridSpan", NS)
                    if gs is not None:
                        try:
                            span = max(1, int(gs.get(W + "val") or 1))
                        except Exception:
                            span = 1
                    vm = tcpr.find("w:vMerge", NS)
                    if vm is not None:
                        vmerge = vm.get(W + "val") or "continue"
                paras = [text_of(p) for p in tc.findall("w:p", NS)]
                val = " <br> ".join(p for p in paras if p).replace("|", "\\|").replace("\n", " <br> ")
                if vmerge == "continue" and not val and col_i < len(prev_row):
                    val = prev_row[col_i]
                for s_i in range(span):
                    cells.append(val if s_i == 0 else "")
                    col_i += 1
            if any(c.strip() for c in cells):
                rows.append(cells)
                prev_row = cells
        if rows:
            max_c = max(len(r) for r in rows)
            norm_rows = [r + [""] * (max_c - len(r)) for r in rows]
            out.append("| " + " | ".join(norm_rows[0]) + " |")
            out.append("| " + " | ".join(["---"] * max_c) + " |")
            for r in norm_rows[1:]:
                out.append("| " + " | ".join(r) + " |")
            out.append("")

print("\n".join(out))
"#;
    let py_bin = if cfg!(windows) { "python" } else { "python3" };
    let mut cmd = std::process::Command::new(py_bin);
    crate::util::no_window(&mut cmd);
    let out = cmd
        .args(["-c", DOCX_EXTRACT_PY, &path_str(path)])
        .output()
        .map_err(|e| anyhow!("Khong chay duoc {py_bin} de doc file .docx: {e}"))?;
    if !out.status.success() {
        bail!(
            "Khong trich xuat duoc noi dung .docx ({}): {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Result of reading a TLNV or API document source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocReadResult {
    Text(String),
    ScannedEmpty,
    Unreadable,
}

/// Extracts readable UTF-8 text from a PDF file using macOS built-in PDFKit (capped at 200 pages),
/// or `pdftotext` on non-macOS platforms.
pub fn extract_pdf_as_text(path: &Path) -> Result<String> {
    if !path.is_file() {
        bail!("Khong tim thay file PDF: {}", path.display());
    }
    #[cfg(target_os = "macos")]
    {
        const PDF_EXTRACT_JXA: &str = r#"
ObjC.import("Foundation");
ObjC.import("PDFKit");
ObjC.import("stdlib");

function run(argv) {
  if (!argv || argv.length === 0) { $.exit(1); }
  const url = $.NSURL.fileURLWithPath($(argv[0]));
  const doc = $.PDFDocument.alloc.initWithURL(url);
  if (!doc || doc.isNil()) { $.exit(1); }
  const count = Math.min(Number(doc.pageCount), 200);
  const parts = [];
  for (let i = 0; i < count; i++) {
    const page = doc.pageAtIndex(i);
    if (!page || page.isNil()) continue;
    const raw = page.string;
    if (!raw || raw.isNil()) continue;
    const txt = String(ObjC.unwrap(raw) || "").trim();
    if (txt) {
      parts.push("--- Trang " + (i + 1) + " ---\n" + txt);
    }
  }
  const out = parts.join("\n\n");
  if (out.length > 0) {
    const nsOut = $(out).dataUsingEncoding($.NSUTF8StringEncoding);
    $.NSFileHandle.fileHandleWithStandardOutput.writeData(nsOut);
  }
}
"#;
        let mut cmd = std::process::Command::new("osascript");
        crate::util::no_window(&mut cmd);
        let out = cmd
            .args(["-l", "JavaScript", "-e", PDF_EXTRACT_JXA, &path_str(path)])
            .output()
            .map_err(|e| anyhow!("Khong chay duoc osascript/PDFKit de doc file .pdf: {e}"))?;
        if !out.status.success() {
            bail!(
                "Khong trich xuat duoc noi dung .pdf ({}): {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut cmd = std::process::Command::new("pdftotext");
        crate::util::no_window(&mut cmd);
        let out = cmd
            .args([&path_str(path), "-"])
            .output()
            .map_err(|e| anyhow!("Khong chay duoc pdftotext de doc file .pdf: {e}"))?;
        if !out.status.success() {
            bail!(
                "Khong trich xuat duoc noi dung .pdf ({}): {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
}

/// Reads a TLNV or API document source file (`.md` / `.markdown` / `.txt` / `.docx` / `.pdf`,
/// plus `.json` / `.yaml` / `.yml` when `allow_structured_api` is true).
/// Distinguishes readable text from scanned/empty documents (`ScannedEmpty`) and errors (`Unreadable`).
pub fn read_doc_source(p: &Path, allow_structured_api: bool) -> DocReadResult {
    if !p.is_file() {
        return DocReadResult::Unreadable;
    }
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "md" | "txt" | "markdown" => match std::fs::read(p) {
            Ok(bytes) => DocReadResult::Text(decode_text_bytes(&bytes)),
            Err(_) => DocReadResult::Unreadable,
        },
        "json" | "yaml" | "yml" if allow_structured_api => match std::fs::read(p) {
            Ok(bytes) => DocReadResult::Text(decode_text_bytes(&bytes)),
            Err(_) => DocReadResult::Unreadable,
        },
        "docx" => match extract_docx_as_markdown(p) {
            Ok(text) => {
                if text.trim().is_empty() {
                    DocReadResult::ScannedEmpty
                } else {
                    DocReadResult::Text(text)
                }
            }
            Err(_) => DocReadResult::Unreadable,
        },
        "pdf" => match extract_pdf_as_text(p) {
            Ok(text) => {
                if text.trim().is_empty() {
                    DocReadResult::ScannedEmpty
                } else {
                    DocReadResult::Text(text)
                }
            }
            Err(_) => DocReadResult::Unreadable,
        },
        _ => DocReadResult::Unreadable,
    }
}

/// Reads a TLNV source file (`.md` / `.txt` / `.markdown` / `.docx` / `.pdf`) as raw text.
/// Returns `None` for unsupported, unreadable, or scanned/empty files.
pub fn read_tlnv_source(p: &Path) -> Option<String> {
    match read_doc_source(p, false) {
        DocReadResult::Text(text) => Some(text),
        DocReadResult::ScannedEmpty | DocReadResult::Unreadable => None,
    }
}

/// Port of `cleanTlnvMarkdown`: drops base64 images, shortens PlantUML links, removes empty table rows.
pub fn clean_tlnv_markdown(raw: &str) -> String {
    let mut cleaned: Vec<String> = Vec::new();
    for line in raw.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if RE_IMAGE_LINE.is_match(line) {
            continue;
        }
        let line = RE_INLINE_BASE64_IMG.replace_all(line, "[Ảnh minh họa]").to_string();
        let line = RE_HTML_BASE64_IMG.replace_all(&line, "[Ảnh minh họa]").to_string();
        let line = RE_PLANTUML.replace_all(&line, "[PlantUML Diagram Link]").to_string();
        if RE_EMPTY_TABLE_ROW.is_match(line.trim()) {
            continue;
        }
        cleaned.push(line);
    }
    RE_MULTI_NL
        .replace_all(&cleaned.join("\n"), "\n\n")
        .trim()
        .to_string()
}

/// Array of `{absPath,...}` file records of a task (`task.tlnvFiles` / `task.apiFiles`).
pub fn file_list(task: &Value, key: &str) -> Vec<Value> {
    task.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// `files.map(f => '- ' + f.absPath).join('\n') || fallback`.
pub fn abs_path_list(task: &Value, key: &str, fallback: &str) -> String {
    let s = file_list(task, key)
        .iter()
        .map(|f| format!("- {}", js::tpl(f.get("absPath"))))
        .collect::<Vec<_>>()
        .join("\n");
    if s.is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

/// Port of `compileTlnvDigest`: writes `<taskDir>/docs/tlnv-digest.md` and returns its path.
/// Uses a two-pass offset calculation so `(digest L<n>)` links match actual line numbers in the output file.
pub fn compile_tlnv_digest(tasks_dir: &Path, task: &Value) -> Result<PathBuf> {
    let digest_path = task_dir(tasks_dir, &task_id_of(task))?.join("docs").join("tlnv-digest.md");
    if let Some(parent) = digest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // Track (section_text, Vec<(relative_line_0based_in_section, file_name, cleaned_title)>)
    let mut sections: Vec<(String, Vec<(usize, String, String)>)> = Vec::new();

    for f in file_list(task, "tlnvFiles") {
        let abs = js::tpl(f.get("absPath"));
        let name = js::tpl(f.get("name"));
        let p = Path::new(&abs);
        if !p.exists() {
            sections.push((
                format!("## [CANH BAO] File TLNV khong ton tai: {name}\n- Path bi thieu: {abs}\n"),
                Vec::new(),
            ));
            continue;
        }
        let raw = match read_doc_source(p, false) {
            DocReadResult::Text(text) => text,
            DocReadResult::ScannedEmpty => {
                sections.push((
                    format!(
                        "## File TLNV dang anh/scan (chua co lop text): {name}\n- Path: {abs}\n- Hay doc truc tiep file PDF nay neu can chi tiet.\n"
                    ),
                    Vec::new(),
                ));
                continue;
            }
            DocReadResult::Unreadable => {
                sections.push((
                    format!("## File TLNV (non-markdown): {name}\n- Path: {abs}\n"),
                    Vec::new(),
                ));
                continue;
            }
        };
        let clean = clean_tlnv_markdown(&raw);
        let header = format!("## Nguon TLNV: {name}\n- File goc: {abs}\n\n");
        let header_lines = header.matches('\n').count(); // 3 lines before `clean`
        let mut entries: Vec<(usize, String, String)> = Vec::new();
        for (idx, l) in clean.split('\n').enumerate() {
            if RE_UC.is_match(l) || RE_HEADING.is_match(l) {
                // Strip `{#anchor}` BEFORE stripping `#` so `{#intro}` never leaks as `{intro}`.
                let title = RE_ANCHOR.replace_all(l, "");
                let title = RE_MD_CHARS.replace_all(&title, "");
                let title = title.trim();
                if !title.is_empty() && js::utf16_len(title) < 180 {
                    entries.push((header_lines + idx, name.clone(), title.to_string()));
                }
            }
        }
        sections.push((format!("{header}{clean}"), entries));
    }

    let scope = js::trim_str(task.get("tlnvScope"));

    let total_entries: usize = sections.iter().map(|(_, e)| e.len()).sum();
    let index_line_count = if total_entries == 0 { 1 } else { total_entries.min(120) };

    // Calculate exact 1-based line offset where the first section begins.
    let mut prefix_parts: Vec<String> = vec![format!("# TLNV DIGEST — {}", js::tpl(task.get("title")))];
    if !scope.is_empty() {
        prefix_parts.push(format!("> **PHAM VI UU TIEN (Filter):** {scope}\n"));
    }
    prefix_parts.push("## Muc luc Use Case & Phan muc phat hien duoc".to_string());
    let mut lines_before_sections = prefix_parts.join("\n").split('\n').count() + index_line_count;
    // Account for `---` separator line right before sections
    lines_before_sections += 1;

    let mut uc_index: Vec<String> = Vec::new();
    let mut cur_line_1based = lines_before_sections + 1;
    let mut rendered_sections: Vec<String> = Vec::new();
    for (s_idx, (sec_text, entries)) in sections.into_iter().enumerate() {
        if s_idx > 0 {
            // Joined with "\n\n---\n\n" -> 3 separator lines between sections
            cur_line_1based += 3;
        }
        for (rel_idx, fname, title) in entries {
            if uc_index.len() < 120 {
                uc_index.push(format!("- {fname} (digest L{}): {title}", cur_line_1based + rel_idx));
            }
        }
        cur_line_1based += sec_text.split('\n').count();
        rendered_sections.push(sec_text);
    }

    let parts: Vec<String> = vec![
        format!("# TLNV DIGEST — {}", js::tpl(task.get("title"))),
        if scope.is_empty() {
            String::new()
        } else {
            format!("> **PHAM VI UU TIEN (Filter):** {scope}\n")
        },
        "## Muc luc Use Case & Phan muc phat hien duoc".to_string(),
        if uc_index.is_empty() {
            "- (Khong phat hien tieu de UC)".to_string()
        } else {
            uc_index.join("\n")
        },
        "---".to_string(),
        rendered_sections.join("\n\n---\n\n"),
    ];
    let body = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    std::fs::write(&digest_path, body)?;
    Ok(digest_path)
}

fn screen_file(tasks_dir: &Path, task_id: &str, screen: &Value, file: &str) -> Result<String> {
    let dir = screen_dir(tasks_dir, task_id, &js::tpl(screen.get("id")))?;
    Ok(path_str(&dir.join(file)))
}

/// `x || '?'` rendering.
fn or_q(v: Option<&Value>) -> String {
    js::or_str(v, "?")
}

#[derive(Default, Clone, PartialEq, Eq)]
struct NodeSnap {
    display_name: String,
    css_map: std::collections::BTreeMap<String, String>,
    variant_sig: String,
    asset: String,
}

fn extract_component_variant_sig(obj: &serde_json::Map<String, Value>, display_name: &str) -> String {
    // 1. Primary schema written by Kounter Figma plugin (`code.js`):
    //    `component: { setId, setName, variantName, properties: { ... } }`
    if let Some(comp) = obj.get("component").and_then(Value::as_object) {
        let set_name = comp
            .get("setName")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let props_str = comp
            .get("properties")
            .and_then(Value::as_object)
            .map(|props| {
                let mut pairs: Vec<String> = props
                    .iter()
                    .filter_map(|(k, v)| {
                        let val = v
                            .as_str()
                            .map(str::trim)
                            .map(str::to_string)
                            .unwrap_or_else(|| v.to_string());
                        if val.is_empty() {
                            None
                        } else {
                            Some(format!("{k}={val}"))
                        }
                    })
                    .collect();
                pairs.sort();
                pairs.join(", ")
            })
            .unwrap_or_default();
        let variant_name = comp
            .get("variantName")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let detail = if !props_str.is_empty() {
            props_str
        } else {
            variant_name.to_string()
        };
        if !detail.is_empty() {
            return if !set_name.is_empty() && !set_name.eq_ignore_ascii_case(display_name) {
                format!("{set_name} ({detail})")
            } else {
                detail
            };
        }
        if !set_name.is_empty() {
            return set_name.to_string();
        }
    }

    // 2. Legacy / external schema fallback (`variantProps` / `componentProperties`)
    obj.get("variantProps")
        .or_else(|| obj.get("componentProperties"))
        .and_then(Value::as_object)
        .map(|vp| {
            let mut pairs: Vec<String> = vp
                .iter()
                .map(|(k, v)| {
                    let val = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                    format!("{k}={val}")
                })
                .collect();
            pairs.sort();
            pairs.join(", ")
        })
        .unwrap_or_default()
}

fn format_changed_css_diff(
    before: &std::collections::BTreeMap<String, String>,
    after: &std::collections::BTreeMap<String, String>,
) -> String {
    let mut keys: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for k in before.keys() {
        keys.insert(k.as_str());
    }
    for k in after.keys() {
        keys.insert(k.as_str());
    }
    let mut parts = Vec::new();
    for k in keys {
        let bv = before.get(k).map(String::as_str).unwrap_or("none");
        let av = after.get(k).map(String::as_str).unwrap_or("none");
        if bv != av {
            parts.push(format!("{k}: {bv} -> {av}"));
        }
    }
    parts.join("; ")
}

fn collect_ir_snapshot(
    node: &Value,
    parent_path: &str,
    texts: &mut Vec<String>,
    nodes: &mut std::collections::BTreeMap<String, NodeSnap>,
) {
    let Some(obj) = node.as_object() else {
        return;
    };
    if let Some(t) = obj.get("text").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        if !texts.iter().any(|x| x == t) {
            texts.push(t.to_string());
        }
    }
    let raw_name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("node");
    // Normalize the root frame segment to "ROOT" so two frames of the same screen with different
    // Figma frame names (e.g. "S01 · Quản lý gói" vs "AF03 - Addon đã hết hạn") match child paths!
    let cur_path = if parent_path.is_empty() {
        "ROOT".to_string()
    } else {
        format!("{parent_path}/{raw_name}")
    };

    let mut css_map = std::collections::BTreeMap::new();
    if let Some(css) = obj.get("css").and_then(Value::as_object) {
        for k in [
            "background",
            "background-color",
            "color",
            "border",
            "border-color",
            "border-radius",
            "opacity",
            "display",
            "gap",
            "padding",
            "width",
            "height",
        ] {
            if let Some(v) = css.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                css_map.insert(k.to_string(), v.to_string());
            }
        }
    }

    let variant_sig = extract_component_variant_sig(obj, raw_name);
    let asset = obj
        .get("asset")
        .or_else(|| obj.get("backgroundAsset"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    // Skip recording the normalized root frame itself as an added/removed node noise item;
    // still compare root CSS if needed, and compare every child component/layer accurately.
    if !parent_path.is_empty() && (!css_map.is_empty() || !variant_sig.is_empty() || !asset.is_empty()) {
        let mut unique_key = cur_path.clone();
        let mut dup = 1usize;
        while nodes.contains_key(&unique_key) {
            dup += 1;
            unique_key = format!("{cur_path}[{dup}]");
        }
        nodes.insert(
            unique_key,
            NodeSnap {
                display_name: raw_name.to_string(),
                css_map,
                variant_sig,
                asset,
            },
        );
    }
    if let Some(Value::Array(kids)) = obj.get("children") {
        let mut seen_sibling: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for kid in kids {
            let kname = kid
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("node")
                .to_string();
            let count = seen_sibling.entry(kname.clone()).or_insert(0);
            *count += 1;
            let next_parent = if *count > 1 {
                format!("{cur_path}#{}", *count)
            } else {
                cur_path.clone()
            };
            collect_ir_snapshot(kid, &next_parent, texts, nodes);
        }
    }
}

pub struct StateDiffReport {
    pub new_assets: Vec<String>,
    pub shared_asset_count: usize,
    pub variant_changes: Vec<String>,
    pub style_changes: Vec<String>,
    pub asset_changes: Vec<String>,
    pub added_texts: Vec<String>,
    pub removed_texts: Vec<String>,
    pub added_nodes: Vec<String>,
    pub removed_nodes: Vec<String>,
}

pub fn compute_state_diff_report(
    tasks_dir: &Path,
    task_id: &str,
    base_screen: &Value,
    var_screen: &Value,
) -> StateDiffReport {
    let mut report = StateDiffReport {
        new_assets: Vec::new(),
        shared_asset_count: 0,
        variant_changes: Vec::new(),
        style_changes: Vec::new(),
        asset_changes: Vec::new(),
        added_texts: Vec::new(),
        removed_texts: Vec::new(),
        added_nodes: Vec::new(),
        removed_nodes: Vec::new(),
    };
    let Ok(base_dir) = screen_dir(tasks_dir, task_id, &js::tpl(base_screen.get("id"))) else {
        return report;
    };
    let Ok(var_dir) = screen_dir(tasks_dir, task_id, &js::tpl(var_screen.get("id"))) else {
        return report;
    };

    // Asset deduplication hint vs baseline
    let base_assets: std::collections::HashSet<String> = base_screen
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|a| js::tpl(a.get("fileName")))
        .filter(|s| !s.is_empty())
        .collect();
    let var_assets: Vec<String> = var_screen
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|a| js::tpl(a.get("fileName")))
        .filter(|s| !s.is_empty())
        .collect();
    report.new_assets = var_assets
        .iter()
        .filter(|name| !base_assets.contains(*name))
        .cloned()
        .collect();
    report.shared_asset_count = var_assets.len().saturating_sub(report.new_assets.len());

    // Structural IR text, added/removed nodes, component variants, icons & changed-only CSS diff vs baseline
    let base_ir_p = base_dir.join("design-ir.json");
    let var_ir_p = var_dir.join("design-ir.json");
    if let (Ok(bs), Ok(vs)) = (std::fs::read_to_string(base_ir_p), std::fs::read_to_string(var_ir_p)) {
        if let (Ok(bir), Ok(vir)) = (serde_json::from_str::<Value>(&bs), serde_json::from_str::<Value>(&vs)) {
            let mut b_texts = Vec::new();
            let mut b_nodes = std::collections::BTreeMap::new();
            let mut v_texts = Vec::new();
            let mut v_nodes = std::collections::BTreeMap::new();
            collect_ir_snapshot(&bir, "", &mut b_texts, &mut b_nodes);
            collect_ir_snapshot(&vir, "", &mut v_texts, &mut v_nodes);

            report.added_texts = v_texts.iter().filter(|t| !b_texts.contains(t)).take(10).cloned().collect();
            report.removed_texts = b_texts.iter().filter(|t| !v_texts.contains(t)).take(8).cloned().collect();

            for (path, v_snap) in &v_nodes {
                match b_nodes.get(path) {
                    Some(b_snap) => {
                        if b_snap.variant_sig != v_snap.variant_sig {
                            let from_v = if b_snap.variant_sig.is_empty() { "none" } else { &b_snap.variant_sig };
                            let to_v = if v_snap.variant_sig.is_empty() { "none" } else { &v_snap.variant_sig };
                            report.variant_changes.push(format!(
                                "`{}` ([{from_v}] -> [{to_v}])",
                                v_snap.display_name
                            ));
                        }
                        if b_snap.css_map != v_snap.css_map {
                            let delta = format_changed_css_diff(&b_snap.css_map, &v_snap.css_map);
                            if !delta.is_empty() {
                                report.style_changes.push(format!("`{}` ({delta})", v_snap.display_name));
                            }
                        }
                        if b_snap.asset != v_snap.asset {
                            let from_a = if b_snap.asset.is_empty() { "none" } else { &b_snap.asset };
                            let to_a = if v_snap.asset.is_empty() { "none" } else { &v_snap.asset };
                            report.asset_changes.push(format!(
                                "`{}` ({from_a} -> {to_a})",
                                v_snap.display_name
                            ));
                        }
                    }
                    None => {
                        report.added_nodes.push(format!("`{}`", v_snap.display_name));
                    }
                }
            }
            for (path, b_snap) in &b_nodes {
                if !v_nodes.contains_key(path) {
                    report.removed_nodes.push(format!("`{}`", b_snap.display_name));
                }
            }
        }
    }
    report
}

pub fn compute_state_diff_json(
    tasks_dir: &Path,
    task_id: &str,
    base_screen: &Value,
    var_screen: &Value,
) -> Value {
    let r = compute_state_diff_report(tasks_dir, task_id, base_screen, var_screen);
    let total = r.variant_changes.len()
        + r.style_changes.len()
        + r.asset_changes.len()
        + r.added_texts.len()
        + r.removed_texts.len()
        + r.added_nodes.len()
        + r.removed_nodes.len();
    serde_json::json!({
        "ok": true,
        "baseScreenId": js::tpl(base_screen.get("id")),
        "baseScreenName": js::tpl(base_screen.get("name")),
        "variantChanges": r.variant_changes.into_iter().take(12).collect::<Vec<_>>(),
        "styleChanges": r.style_changes.into_iter().take(12).collect::<Vec<_>>(),
        "assetChanges": r.asset_changes.into_iter().take(8).collect::<Vec<_>>(),
        "addedTexts": r.added_texts,
        "removedTexts": r.removed_texts,
        "addedNodes": r.added_nodes.into_iter().take(10).collect::<Vec<_>>(),
        "removedNodes": r.removed_nodes.into_iter().take(10).collect::<Vec<_>>(),
        "newAssets": r.new_assets,
        "sharedAssetCount": r.shared_asset_count,
        "totalChangeCount": total,
    })
}

fn summarize_state_diff(
    tasks_dir: &Path,
    task_id: &str,
    base_screen: &Value,
    var_screen: &Value,
    has_exported: &mut bool,
    has_unexported: &mut bool,
) -> Vec<String> {
    let r = compute_state_diff_report(tasks_dir, task_id, base_screen, var_screen);
    let mut notes = Vec::new();
    if !r.variant_changes.is_empty() {
        notes.push(format!(
            "  - variant_changes: {}",
            r.variant_changes.into_iter().take(8).collect::<Vec<_>>().join("; ")
        ));
    }
    if !r.style_changes.is_empty() {
        notes.push(format!(
            "  - style_changes: {}",
            r.style_changes.into_iter().take(8).collect::<Vec<_>>().join("; ")
        ));
    }
    if !r.asset_changes.is_empty() {
        notes.push(format!(
            "  - asset_changes: {}",
            r.asset_changes.into_iter().take(6).collect::<Vec<_>>().join("; ")
        ));
    }
    if !r.added_texts.is_empty() {
        notes.push(format!("  - added_texts: {}", r.added_texts.join(" | ")));
    }
    if !r.removed_texts.is_empty() {
        notes.push(format!("  - removed_texts: {}", r.removed_texts.join(" | ")));
    }
    if !r.added_nodes.is_empty() {
        notes.push(format!(
            "  - added_nodes: {}",
            r.added_nodes.into_iter().take(8).collect::<Vec<_>>().join(", ")
        ));
    }
    if !r.removed_nodes.is_empty() {
        notes.push(format!(
            "  - removed_nodes: {}",
            r.removed_nodes.into_iter().take(8).collect::<Vec<_>>().join(", ")
        ));
    }
    if !r.new_assets.is_empty() || r.shared_asset_count > 0 {
        let mut exported_by_src: std::collections::HashMap<String, (String, bool)> =
            std::collections::HashMap::new();
        if let Some(arr) = var_screen.get("exportedAssets").and_then(Value::as_array) {
            for ex in arr {
                let src = js::trim_str(ex.get("sourceFileName"));
                let rel = js::trim_str(ex.get("relPath"));
                let reused = ex.get("reusedFromRepo").and_then(Value::as_bool).unwrap_or(false);
                if !src.is_empty() && !rel.is_empty() {
                    exported_by_src.insert(src, (rel, reused));
                }
            }
        }
        let vs_id = js::tpl(var_screen.get("id"));
        let vs_dir = screen_dir(tasks_dir, task_id, &vs_id).ok();
        let resolved_new: Vec<String> = r
            .new_assets
            .iter()
            .map(|fname| {
                if let Some((rel, reused)) = exported_by_src.get(fname) {
                    *has_exported = true;
                    let tag = if *reused { "[REUSED]" } else { "[EXPORTED]" };
                    format!("{tag} {rel} (from {fname})")
                } else {
                    *has_unexported = true;
                    match &vs_dir {
                        Some(d) => format!("[UNEXPORTED] {}", path_str(&d.join("assets").join(fname))),
                        None => fname.clone(),
                    }
                }
            })
            .collect();
        let new_desc = if resolved_new.is_empty() {
            "none".to_string()
        } else {
            resolved_new.join(", ")
        };
        notes.push(format!(
            "  - assets_delta: +{} new ({new_desc}); reuses {} shared with base",
            r.new_assets.len(),
            r.shared_asset_count
        ));
    }
    notes
}

fn summarize_component_variants(path: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(Value::Array(sets)) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = Vec::new();
    for set in sets.iter().take(10) {
        let set_name = js::or_str(set.get("setName"), "Component");
        let vars = set
            .get("variants")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if vars.is_empty() {
            continue;
        }
        let preview_keys: Vec<String> = vars
            .iter()
            .take(8)
            .map(|v| {
                let enum_k = js::trim_str(v.get("suggestedEnumKey"));
                let obs = v
                    .get("observedTexts")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .or_else(|| {
                        v.get("sampleTexts")
                            .and_then(Value::as_array)
                            .and_then(|a| a.first())
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("");
                if !obs.is_empty() && !enum_k.is_empty() {
                    format!("{enum_k}(\"{obs}\")")
                } else if !enum_k.is_empty() {
                    enum_k
                } else {
                    js::or_str(v.get("variantName"), "variant")
                }
            })
            .collect();
        let more = if vars.len() > 8 {
            format!(", +{} more", vars.len() - 8)
        } else {
            String::new()
        };
        lines.push(format!(
            "  * ComponentSet \"{set_name}\" ({} variants): {}{more}",
            vars.len(),
            preview_keys.join(", ")
        ));
    }
    if sets.len() > 10 {
        lines.push(format!(
            "  * (+{} more ComponentSets — see component-variants.json)",
            sets.len() - 10
        ));
    }
    lines
}

fn format_prototype_links(meta: Option<&Value>) -> Option<String> {
    let links = meta?.get("prototypeLinks")?.as_array()?;
    let formatted: Vec<String> = links
        .iter()
        .filter_map(|lk| {
            let trig = lk
                .get("triggerText")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    lk.get("triggerNodeName")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                })?;
            let nav = lk.get("navigation").and_then(Value::as_str).unwrap_or("NAVIGATE");
            let dest = lk
                .get("destinationNodeName")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if dest.is_empty() {
                return None;
            }
            let verb = if nav.eq_ignore_ascii_case("OVERLAY") {
                "open Overlay"
            } else if nav.eq_ignore_ascii_case("SWAP") {
                "swap to"
            } else {
                "navigate to"
            };
            Some(format!("Click \"{trig}\" -> {verb} [{dest}]"))
        })
        .take(8)
        .collect();
    if formatted.is_empty() {
        None
    } else {
        Some(formatted.join("; "))
    }
}

fn is_fullscreen_backdrop_capture(parent_meta: Option<&Value>, comp_meta: Option<&Value>) -> bool {
    let (Some(pm), Some(cm)) = (parent_meta, comp_meta) else {
        return false;
    };
    let (Some(pw), Some(ph)) = (
        pm.get("width").and_then(Value::as_f64),
        pm.get("height").and_then(Value::as_f64),
    ) else {
        return false;
    };
    let (Some(cw), Some(ch)) = (
        cm.get("width").and_then(Value::as_f64),
        cm.get("height").and_then(Value::as_f64),
    ) else {
        return false;
    };
    if pw <= 0.0 || ph <= 0.0 || cw <= 0.0 || ch <= 0.0 {
        return false;
    }
    let w_ratio = cw / pw;
    let h_ratio = ch / ph;
    (0.90..=1.10).contains(&w_ratio) && (0.85..=1.15).contains(&h_ratio)
}

fn collect_screen_asset_keys(s: &Value) -> std::collections::HashSet<String> {
    let mut keys = std::collections::HashSet::new();
    if let Some(arr) = s.get("exportedAssets").and_then(Value::as_array) {
        for ex in arr {
            let rel = js::trim_str(ex.get("relPath"));
            if !rel.is_empty() {
                keys.insert(format!("rel:{}", rel.to_ascii_lowercase()));
            }
            let src = js::trim_str(ex.get("sourceFileName"));
            if !src.is_empty() {
                keys.insert(format!("src:{}", src.to_ascii_lowercase()));
                let stripped = crate::asset_export::strip_trailing_hash_suffix(&src);
                keys.insert(format!("stem:{}", stripped.to_ascii_lowercase()));
            }
        }
    }
    if let Some(arr) = s.get("assets").and_then(Value::as_array) {
        for a in arr {
            let fname = js::trim_str(a.get("fileName"));
            if !fname.is_empty() {
                keys.insert(format!("src:{}", fname.to_ascii_lowercase()));
                let stripped = crate::asset_export::strip_trailing_hash_suffix(&fname);
                keys.insert(format!("stem:{}", stripped.to_ascii_lowercase()));
            }
        }
    }
    keys
}

fn ensure_repo_context_md(tasks_dir: &Path, task: &Value) -> Option<PathBuf> {
    let id = task_id_of(task);
    let repo_raw = js::trim_str(task.get("repoPath"));
    if !repo_raw.is_empty() {
        let repo_root = crate::util::resolve_abs(&repo_raw);
        if repo_root.is_dir() {
            if let Ok(res) = crate::repo_scan::scan_repo_context(tasks_dir, task, &repo_root) {
                if let Some(p) = res.get("path").and_then(Value::as_str) {
                    let pb = PathBuf::from(p);
                    if pb.is_file() {
                        return Some(pb);
                    }
                }
            }
        }
    }
    task_dir(tasks_dir, &id)
        .ok()
        .map(|d| d.join("docs").join("repo-context.md"))
        .filter(|p| p.is_file())
}

/// Looks up shared screen-level business notes persisted on `task.screenGroupNotes`.
pub fn lookup_screen_group_note(task: &Value, screen_name: &str) -> String {
    let trimmed = screen_name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Some(map) = task.get("screenGroupNotes").and_then(Value::as_object) else {
        return String::new();
    };
    let lower = trimmed.to_lowercase();
    if let Some(v) = map.get(&lower).or_else(|| map.get(trimmed)) {
        return js::trim_str(Some(v));
    }
    for (k, v) in map {
        if k.trim().to_lowercase() == lower {
            return js::trim_str(Some(v));
        }
    }
    String::new()
}

/// Builds the structured English XML agent prompt while preserving all Vietnamese domain data verbatim.
pub fn build_agent_prompt(
    tasks_dir: &Path,
    task: &Value,
    user_followup: &str,
    selected_screen_ids: Option<&Value>,
) -> Result<String> {
    let id = task_id_of(task);
    let selected: Option<&Vec<Value>> = selected_screen_ids
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let screens: Vec<Value> = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| {
            let role = js::trim_str(s.get("frameRole"));
            if role == "reference" {
                return false;
            }
            match selected {
                Some(ids) => s.get("id").map(|sid| ids.contains(sid)).unwrap_or(false),
                None => s.get("included") != Some(&Value::Bool(false)),
            }
        })
        .collect();

    let is_plan = task.get("mode").and_then(Value::as_str) == Some("plan");
    if !user_followup.is_empty() && js::truthy(task.get("conversationId")) {
        let mode_reminder = if is_plan {
            "<mode_reminder mode=\"plan\">\nStay strictly aligned with Figma reference, TLNV rules, and repo conventions. Do NOT edit any source file in this turn — update the plan/solution only for user approval. Preserve all Vietnamese UI copy verbatim and respond in Vietnamese.\n</mode_reminder>"
        } else {
            "<mode_reminder mode=\"code\">\nStay strictly aligned with Figma reference, TLNV rules, and repo conventions. After any code edit, run type-check/build verification before concluding. Preserve all Vietnamese UI copy verbatim and respond in Vietnamese.\n</mode_reminder>"
        };
        return Ok([user_followup.trim(), "", mode_reminder].join("\n"));
    }

    let has_tlnv_files = task
        .get("tlnvFiles")
        .and_then(Value::as_array)
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let digest_path = if has_tlnv_files {
        Some(compile_tlnv_digest(tasks_dir, task)?)
    } else {
        None
    };
    let tlnv_list = abs_path_list(task, "tlnvFiles", "");
    let api_list = abs_path_list(task, "apiFiles", "");

    let effective_parent_of = |s: &Value| -> String {
        let p = js::trim_str(s.get("parentScreenId"));
        if !p.is_empty() {
            p
        } else {
            js::trim_str(s.get("stateOfScreenId"))
        }
    };

    let effective_role_of = |s: &Value| -> String {
        let r = js::trim_str(s.get("frameRole"));
        if !r.is_empty() {
            r
        } else if !effective_parent_of(s).is_empty() {
            "state".to_string()
        } else {
            "screen".to_string()
        }
    };

    let included_ids: std::collections::HashSet<String> = screens
        .iter()
        .map(|s| js::tpl(s.get("id")))
        .filter(|s| !s.is_empty())
        .collect();
    let name_by_id: std::collections::HashMap<String, String> = screens
        .iter()
        .map(|s| {
            let sn = js::trim_str(s.get("screenName"));
            let label = if sn.is_empty() {
                js::or_str(s.get("name"), "Frame")
            } else {
                sn
            };
            (js::tpl(s.get("id")), label)
        })
        .collect();

    // Organize frames into 3-level tree:
    // Top-level: `primaries` (screens) and `shared_components` (feature-wide shared components).
    // Children by parent id: split into `components_by_parent` and `variants_by_parent` (state + responsive).
    let mut primaries: Vec<Value> = Vec::new();
    let mut shared_components: Vec<Value> = Vec::new();
    let mut components_by_parent: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    let mut variants_by_parent: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();

    for s in &screens {
        let sid = js::tpl(s.get("id"));
        let role = effective_role_of(s);
        let pid = effective_parent_of(s);
        let valid_parent = !pid.is_empty() && pid != sid && included_ids.contains(&pid);

        if role == "shared-component" {
            shared_components.push(s.clone());
        } else if role == "component" && valid_parent {
            components_by_parent.entry(pid).or_default().push(s.clone());
        } else if (role == "state" || role == "responsive") && valid_parent {
            variants_by_parent.entry(pid).or_default().push(s.clone());
        } else {
            primaries.push(s.clone());
        }
    }

    let mut has_any_exported_assets = false;
    let mut has_any_unexported_assets = false;
    let mut has_any_variants_file = false;
    let mut has_any_responsive = false;
    let mut has_any_backdrop_modal = false;
    let mut has_multi_state_component = false;

    let format_assets = |s_dir: &Path,
                         s: &Value,
                         exclude_keys: Option<&std::collections::HashSet<String>>,
                         has_exp: &mut bool,
                         has_unexp: &mut bool|
     -> Option<String> {
        let mut exported_by_src: std::collections::HashMap<String, (String, bool)> =
            std::collections::HashMap::new();
        if let Some(arr) = s.get("exportedAssets").and_then(Value::as_array) {
            for ex in arr {
                let src = js::trim_str(ex.get("sourceFileName"));
                let rel = js::trim_str(ex.get("relPath"));
                let reused = ex.get("reusedFromRepo").and_then(Value::as_bool).unwrap_or(false);
                if !src.is_empty() && !rel.is_empty() {
                    exported_by_src.insert(src, (rel, reused));
                }
            }
        }
        let arr = s.get("assets").and_then(Value::as_array)?;
        if arr.is_empty() {
            return None;
        }
        let mut skipped_parent_count = 0usize;
        let mut formatted: Vec<String> = Vec::new();
        for a in arr {
            let fname = js::tpl(a.get("fileName"));
            let exported_entry = exported_by_src.get(&fname);
            if let Some(excl) = exclude_keys {
                let stripped = crate::asset_export::strip_trailing_hash_suffix(&fname);
                let in_parent = exported_entry
                    .map(|(rel, _)| excl.contains(&format!("rel:{}", rel.to_ascii_lowercase())))
                    .unwrap_or(false)
                    || excl.contains(&format!("src:{}", fname.to_ascii_lowercase()))
                    || excl.contains(&format!("stem:{}", stripped.to_ascii_lowercase()));
                if in_parent {
                    skipped_parent_count += 1;
                    continue;
                }
            }
            if let Some((rel, reused)) = exported_entry {
                *has_exp = true;
                let tag = if *reused { "[REUSED]" } else { "[EXPORTED]" };
                formatted.push(format!(
                    "  - {tag} {rel} (from {fname}, {}, {}x{})",
                    or_q(a.get("kind")),
                    or_q(a.get("width")),
                    or_q(a.get("height"))
                ));
            } else {
                *has_unexp = true;
                formatted.push(format!(
                    "  - [UNEXPORTED] {} ({}, {}x{})",
                    path_str(&s_dir.join("assets").join(&fname)),
                    or_q(a.get("kind")),
                    or_q(a.get("width")),
                    or_q(a.get("height"))
                ));
            }
        }
        if formatted.is_empty() {
            if skipped_parent_count > 0 {
                Some(format!(
                    "  - (reuses {skipped_parent_count} shared/background asset(s) already listed on parent Screen — no new component-specific assets)"
                ))
            } else {
                None
            }
        } else {
            if skipped_parent_count > 0 {
                formatted.push(format!(
                    "  - (plus {skipped_parent_count} shared/background asset(s) reused from parent Screen)"
                ));
            }
            Some(formatted.join("\n"))
        }
    };

    let mut total_variant_count = 0usize;
    let mut total_component_count = shared_components.len();
    let mut screen_sections: Vec<String> = Vec::new();

    let push_variant_block = |lines: &mut Vec<String>,
                              heading_prefix: &str,
                              parent_val: &Value,
                              vs: &Value,
                              is_component_substate: bool,
                              has_exp: &mut bool,
                              has_unexp: &mut bool,
                              has_resp: &mut bool|
     -> Result<()> {
        let vs_id = js::tpl(vs.get("id"));
        let vs_dir = screen_dir(tasks_dir, &id, &vs_id)?;
        let vs_meta = vs.get("meta");
        let role = effective_role_of(vs);
        let state_name = {
            let sl = js::trim_str(vs.get("stateLabel"));
            if sl.is_empty() {
                js::tpl(vs.get("name"))
            } else {
                sl
            }
        };
        let heading = if role == "responsive" {
            *has_resp = true;
            format!(
                "{heading_prefix} [RESPONSIVE BREAKPOINT — CSS @media/responsive only, NO new route]: \"{state_name}\" ({}x{} px | figma_frame: \"{}\")",
                or_q(vs_meta.and_then(|m| m.get("width"))),
                or_q(vs_meta.and_then(|m| m.get("height"))),
                js::tpl(vs.get("name"))
            )
        } else {
            format!(
                "{heading_prefix}: \"{state_name}\" ({}x{} px | figma_frame: \"{}\")",
                or_q(vs_meta.and_then(|m| m.get("width"))),
                or_q(vs_meta.and_then(|m| m.get("height"))),
                js::tpl(vs.get("name"))
            )
        };
        lines.push(String::new());
        lines.push(heading);
        let cond = js::trim_str(vs.get("displayCondition"));
        let parent_cond = js::trim_str(parent_val.get("displayCondition"));
        if !cond.is_empty() && !(is_component_substate && cond.eq_ignore_ascii_case(&parent_cond)) {
            let key = if is_component_substate {
                "data_condition"
            } else {
                "display_condition"
            };
            lines.push(format!("- {key}: {cond}"));
        }
        if js::truthy(vs.get("notes")) {
            lines.push(format!("- notes: {}", js::tpl(vs.get("notes"))));
        }
        if let Some(proto) = format_prototype_links(vs_meta) {
            lines.push(format!("- prototype_flow: {proto}"));
        }
        if js::truthy(vs.get("hasReferencePng")) {
            lines.push(format!(
                "- reference_png: {}",
                path_str(&vs_dir.join("reference.png"))
            ));
        }

        let diff_lines = summarize_state_diff(tasks_dir, &id, parent_val, vs, has_exp, has_unexp);
        if !diff_lines.is_empty() {
            lines.push("- state_diff_vs_base:".into());
            lines.extend(diff_lines);
            lines.push(format!(
                "- ir_if_needed: {}",
                path_str(&vs_dir.join("design-ir.json"))
            ));
        } else {
            let mut inspect_parts: Vec<String> = Vec::new();
            let vs_summary = vs_dir.join("design-summary.md");
            if vs_summary.exists() {
                inspect_parts.push(format!("summary={}", path_str(&vs_summary)));
            }
            inspect_parts.push(format!("ir={}", path_str(&vs_dir.join("design-ir.json"))));
            inspect_parts.push(format!("css={}", path_str(&vs_dir.join("raw.css"))));
            lines.push(format!("- inspect_if_needed: {}", inspect_parts.join(" | ")));
        }
        Ok(())
    };

    for (idx, s) in primaries.iter().enumerate() {
        let sid = js::tpl(s.get("id"));
        let s_dir = screen_dir(tasks_dir, &id, &sid)?;
        let parent_asset_keys = collect_screen_asset_keys(s);
        let assets_list = format_assets(
            &s_dir,
            s,
            None,
            &mut has_any_exported_assets,
            &mut has_any_unexported_assets,
        );
        let meta = s.get("meta");
        let child_variants = variants_by_parent.get(&sid).cloned().unwrap_or_default();
        let child_comps = components_by_parent.get(&sid).cloned().unwrap_or_default();
        total_component_count += child_comps.len();

        let lbl = js::trim_str(s.get("stateLabel"));
        let mut badges: Vec<String> = Vec::new();
        if !lbl.is_empty() {
            let key = if child_variants.is_empty() { "state" } else { "base_state" };
            badges.push(format!("{key}: \"{lbl}\""));
        }
        if !child_variants.is_empty() {
            badges.push(format!("{} sub-state(s)", child_variants.len()));
        }
        if !child_comps.is_empty() {
            badges.push(format!("{} component(s)", child_comps.len()));
        }
        let badge_suffix = if badges.is_empty() {
            String::new()
        } else {
            format!(" | {}", badges.join(" · "))
        };

        let screen_heading_name = {
            let sn = js::trim_str(s.get("screenName"));
            if sn.is_empty() {
                js::tpl(s.get("name"))
            } else {
                sn
            }
        };
        let mut lines: Vec<String> = vec![format!(
            "### Screen {}: \"{}\" ({}x{} px{badge_suffix})",
            idx + 1,
            screen_heading_name,
            or_q(meta.and_then(|m| m.get("width"))),
            or_q(meta.and_then(|m| m.get("height")))
        )];
        if js::truthy(s.get("routeHint")) {
            lines.push(format!("- route: `{}`", js::tpl(s.get("routeHint"))));
        }
        let group_note = lookup_screen_group_note(task, &screen_heading_name);
        if !group_note.is_empty() {
            lines.push(format!(
                "- screen_notes (shared across all frames of this screen): {group_note}"
            ));
        }
        if js::truthy(s.get("notes")) {
            lines.push(format!("- notes: {}", js::tpl(s.get("notes"))));
        }
        if let Some(proto) = format_prototype_links(meta) {
            lines.push(format!("- prototype_flow: {proto}"));
        }
        if js::truthy(s.get("hasReferencePng")) {
            lines.push(format!("- reference_png: {}", path_str(&s_dir.join("reference.png"))));
        }
        let summary_file = s_dir.join("design-summary.md");
        if summary_file.exists() {
            lines.push(format!("- design_summary (read first): {}", path_str(&summary_file)));
        }
        lines.push(format!(
            "- specs: ir={} | html={} | css={}",
            path_str(&s_dir.join("design-ir.json")),
            path_str(&s_dir.join("raw.html")),
            path_str(&s_dir.join("raw.css"))
        ));
        let variants_file = s_dir.join("component-variants.json");
        if variants_file.exists() {
            has_any_variants_file = true;
            lines.push(format!(
                "- component_variants (REQUIRED): {}",
                path_str(&variants_file)
            ));
            lines.extend(summarize_component_variants(&variants_file));
        }
        if let Some(alist) = assets_list {
            lines.push("- assets:".into());
            lines.push(alist);
        }

        for (v_idx, vs) in child_variants.iter().enumerate() {
            total_variant_count += 1;
            let prefix = format!("#### State {}.{}", idx + 1, v_idx + 1);
            push_variant_block(
                &mut lines,
                &prefix,
                s,
                vs,
                false,
                &mut has_any_exported_assets,
                &mut has_any_unexported_assets,
                &mut has_any_responsive,
            )?;
        }

        for (c_idx, comp) in child_comps.iter().enumerate() {
            let cid = js::tpl(comp.get("id"));
            let c_dir = screen_dir(tasks_dir, &id, &cid)?;
            let c_meta = comp.get("meta");
            let c_name = {
                let cn = js::trim_str(comp.get("componentName"));
                if cn.is_empty() { js::tpl(comp.get("name")) } else { cn }
            };
            let comp_variants = variants_by_parent.get(&cid).cloned().unwrap_or_default();
            let comp_data_variant_count = comp_variants
                .iter()
                .filter(|v| effective_role_of(v) != "responsive")
                .count();
            if comp_data_variant_count > 0 {
                has_multi_state_component = true;
            }
            let is_backdrop = is_fullscreen_backdrop_capture(meta, c_meta);
            if is_backdrop {
                has_any_backdrop_modal = true;
            }
            let comp_state = js::trim_str(comp.get("stateLabel"));
            let comp_state_tag = if comp_state.is_empty() {
                String::new()
            } else {
                let lbl_key = if comp_data_variant_count > 0 { "base_state" } else { "state" };
                format!(" [{lbl_key}: \"{comp_state}\"]")
            };
            let mut comp_notes_tags: Vec<String> = vec![
                format!("belongs to Screen {}", idx + 1),
                format!(
                    "{}x{} px",
                    or_q(c_meta.and_then(|m| m.get("width"))),
                    or_q(c_meta.and_then(|m| m.get("height")))
                ),
            ];
            if is_backdrop {
                comp_notes_tags.push(
                    "full-screen backdrop capture — implement ONLY the modal/overlay panel, NOT the background screen"
                        .into(),
                );
            } else {
                comp_notes_tags.push("extract as sub-component, NOT a new page".into());
            }
            if comp_data_variant_count > 0 {
                comp_notes_tags.push(format!(
                    "+{comp_data_variant_count} data/state variation(s) -> ONE data-driven component"
                ));
            }
            lines.push(String::new());
            lines.push(format!(
                "#### Component {}.{}: \"{c_name}\"{comp_state_tag} ({})",
                idx + 1,
                c_idx + 1,
                comp_notes_tags.join(" | ")
            ));
            if js::truthy(comp.get("displayCondition")) {
                lines.push(format!(
                    "- display_condition (REQUIRED): {}",
                    js::tpl(comp.get("displayCondition"))
                ));
            }
            if js::truthy(comp.get("routeHint")) {
                lines.push(format!("- route_or_query: `{}`", js::tpl(comp.get("routeHint"))));
            }
            if js::truthy(comp.get("notes")) {
                lines.push(format!("- notes: {}", js::tpl(comp.get("notes"))));
            }
            if let Some(proto) = format_prototype_links(c_meta) {
                lines.push(format!("- prototype_flow: {proto}"));
            }
            if js::truthy(comp.get("hasReferencePng")) {
                lines.push(format!("- reference_png: {}", path_str(&c_dir.join("reference.png"))));
            }
            let c_summary = c_dir.join("design-summary.md");
            if c_summary.exists() {
                lines.push(format!("- design_summary: {}", path_str(&c_summary)));
            }
            lines.push(format!(
                "- specs: ir={} | html={} | css={}",
                path_str(&c_dir.join("design-ir.json")),
                path_str(&c_dir.join("raw.html")),
                path_str(&c_dir.join("raw.css"))
            ));
            let c_variants_file = c_dir.join("component-variants.json");
            if c_variants_file.exists() {
                has_any_variants_file = true;
                lines.push(format!(
                    "- component_variants (REQUIRED): {}",
                    path_str(&c_variants_file)
                ));
                lines.extend(summarize_component_variants(&c_variants_file));
            }
            if let Some(c_assets) = format_assets(
                &c_dir,
                comp,
                if parent_asset_keys.is_empty() { None } else { Some(&parent_asset_keys) },
                &mut has_any_exported_assets,
                &mut has_any_unexported_assets,
            ) {
                lines.push("- assets:".into());
                lines.push(c_assets);
            }

            for (cv_idx, cvs) in comp_variants.iter().enumerate() {
                total_variant_count += 1;
                let prefix = format!("##### Sub-State {}.{}.{}", idx + 1, c_idx + 1, cv_idx + 1);
                push_variant_block(
                    &mut lines,
                    &prefix,
                    comp,
                    cvs,
                    true,
                    &mut has_any_exported_assets,
                    &mut has_any_unexported_assets,
                    &mut has_any_responsive,
                )?;
            }
        }

        screen_sections.push(lines.join("\n"));
    }

    if !shared_components.is_empty() {
        let mut sh_lines: Vec<String> = vec![
            "### Shared Components (extract into feature shared components directory; do NOT duplicate across screens)".into(),
        ];
        for (sc_idx, sc) in shared_components.iter().enumerate() {
            let sc_id = js::tpl(sc.get("id"));
            let sc_dir = screen_dir(tasks_dir, &id, &sc_id)?;
            let sc_meta = sc.get("meta");
            let sc_name = {
                let cn = js::trim_str(sc.get("componentName"));
                if cn.is_empty() { js::tpl(sc.get("name")) } else { cn }
            };
            let sc_variants = variants_by_parent.get(&sc_id).cloned().unwrap_or_default();
            let sc_data_variant_count = sc_variants
                .iter()
                .filter(|v| effective_role_of(v) != "responsive")
                .count();
            if sc_data_variant_count > 0 {
                has_multi_state_component = true;
            }
            let used_in: Vec<String> = sc
                .get("sharedInScreenIds")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter_map(|sid| name_by_id.get(sid).cloned())
                        .collect()
                })
                .unwrap_or_default();
            let used_tag = if used_in.is_empty() {
                "feature-wide".to_string()
            } else {
                format!("used_in: {}", used_in.join(", "))
            };
            let sc_state = js::trim_str(sc.get("stateLabel"));
            let sc_state_tag = if sc_state.is_empty() {
                String::new()
            } else {
                let lbl_key = if sc_data_variant_count > 0 { "base_state" } else { "state" };
                format!(" [{lbl_key}: \"{sc_state}\"]")
            };
            let mut sc_tags = vec![
                format!(
                    "{}x{} px",
                    or_q(sc_meta.and_then(|m| m.get("width"))),
                    or_q(sc_meta.and_then(|m| m.get("height")))
                ),
                used_tag,
            ];
            if sc_data_variant_count > 0 {
                sc_tags.push(format!(
                    "+{sc_data_variant_count} data/state variation(s) -> ONE data-driven component"
                ));
            }
            sh_lines.push(String::new());
            sh_lines.push(format!(
                "#### Shared Component {}: \"{sc_name}\"{sc_state_tag} ({})",
                sc_idx + 1,
                sc_tags.join(" | ")
            ));
            if js::truthy(sc.get("displayCondition")) {
                sh_lines.push(format!(
                    "- display_condition (REQUIRED): {}",
                    js::tpl(sc.get("displayCondition"))
                ));
            }
            if js::truthy(sc.get("notes")) {
                sh_lines.push(format!("- notes: {}", js::tpl(sc.get("notes"))));
            }
            if let Some(proto) = format_prototype_links(sc_meta) {
                sh_lines.push(format!("- prototype_flow: {proto}"));
            }
            if js::truthy(sc.get("hasReferencePng")) {
                sh_lines.push(format!("- reference_png: {}", path_str(&sc_dir.join("reference.png"))));
            }
            let sc_summary = sc_dir.join("design-summary.md");
            if sc_summary.exists() {
                sh_lines.push(format!("- design_summary: {}", path_str(&sc_summary)));
            }
            sh_lines.push(format!(
                "- specs: ir={} | html={} | css={}",
                path_str(&sc_dir.join("design-ir.json")),
                path_str(&sc_dir.join("raw.html")),
                path_str(&sc_dir.join("raw.css"))
            ));
            let sc_variants_file = sc_dir.join("component-variants.json");
            if sc_variants_file.exists() {
                has_any_variants_file = true;
                sh_lines.push(format!(
                    "- component_variants (REQUIRED): {}",
                    path_str(&sc_variants_file)
                ));
                sh_lines.extend(summarize_component_variants(&sc_variants_file));
            }
            if let Some(sc_assets) = format_assets(
                &sc_dir,
                sc,
                None,
                &mut has_any_exported_assets,
                &mut has_any_unexported_assets,
            ) {
                sh_lines.push("- assets:".into());
                sh_lines.push(sc_assets);
            }

            for (sv_idx, svs) in sc_variants.iter().enumerate() {
                total_variant_count += 1;
                let prefix = format!("##### Sub-State Shared {}.{}", sc_idx + 1, sv_idx + 1);
                push_variant_block(
                    &mut sh_lines,
                    &prefix,
                    sc,
                    svs,
                    true,
                    &mut has_any_exported_assets,
                    &mut has_any_unexported_assets,
                    &mut has_any_responsive,
                )?;
            }
        }
        screen_sections.push(sh_lines.join("\n"));
    }

    let scope = js::trim_str(task.get("tlnvScope"));
    let target_feature_dir = js::trim_str(task.get("targetFeatureDir"));
    let api_mode = js::trim_str(task.get("apiMode"));
    let active_wave = js::trim_str(task.get("activeWaveLabel"));
    let shared_comps: Vec<String> = task
        .get("selectedSharedComponents")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let uc_sections: Vec<String> = task
        .get("selectedUcSections")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    let shared_tokens_path = if screens.len() >= 2 {
        crate::cluster::compile_shared_tokens_md(tasks_dir, task)
            .ok()
            .map(|(p, _)| p)
    } else {
        None
    };
    let repo_context_path = ensure_repo_context_md(tasks_dir, task);

    let mode_attr = if is_plan { "plan" } else { "code" };
    let mut scope_parts: Vec<String> = vec![format!("{} primary screen(s)", primaries.len())];
    if total_component_count > 0 {
        scope_parts.push(format!("{total_component_count} component(s)"));
    }
    if total_variant_count > 0 {
        scope_parts.push(format!("{total_variant_count} state/responsive variant(s)"));
    }

    let mut sections: Vec<String> = Vec::new();

    // 1. <task>
    let mut task_lines = vec![
        format!(
            "<task mode=\"{mode_attr}\" feature=\"{}\" repo=\"{}\">",
            js::tpl(task.get("title")),
            js::tpl(task.get("repoPath"))
        ),
        format!("Scope: {}.", scope_parts.join(", ")),
    ];
    if !active_wave.is_empty() {
        task_lines.push(format!(
            "Active wave: \"{active_wave}\" — Implement ONLY the screens/components included in this wave while maintaining 100% consistency with the overall architecture, shared components, styling tokens, and services from the master plan."
        ));
    }
    task_lines.push("</task>".into());
    sections.push(task_lines.join("\n"));

    // 2. <repo_context> (omitted when empty)
    if shared_tokens_path.is_some()
        || repo_context_path.is_some()
        || !target_feature_dir.is_empty()
        || !shared_comps.is_empty()
    {
        let mut rc = vec!["<repo_context>".to_string()];
        if let Some(ref rcp) = repo_context_path {
            rc.push(format!("- repo_architecture (read first): {}", path_str(rcp)));
        }
        if let Some(ref stp) = shared_tokens_path {
            rc.push(format!("- shared_tokens: {}", path_str(stp)));
        }
        if !target_feature_dir.is_empty() {
            rc.push(format!(
                "- target_feature_dir: `{target_feature_dir}` (upgrade existing implementation in place; do NOT create duplicates)"
            ));
        }
        if !shared_comps.is_empty() {
            rc.push(format!(
                "- required_repo_components (MUST reuse): {}",
                shared_comps.join(", ")
            ));
        }
        rc.push("</repo_context>".into());
        sections.push(rc.join("\n"));
    }

    // 3. <figma_hierarchy>
    let mut figma_sec = vec!["<figma_hierarchy>".to_string()];
    if screen_sections.is_empty() {
        figma_sec.push("(No Figma screens selected)".into());
    } else {
        figma_sec.push(screen_sections.join("\n\n"));
    }
    figma_sec.push("</figma_hierarchy>".into());
    sections.push(figma_sec.join("\n"));

    // 4. <tlnv_spec> (omitted if no TLNV files, scope, UCs, or notes)
    let tlnv_note = js::trim_str(task.get("tlnvNote"));
    let has_tlnv =
        digest_path.is_some() || !scope.is_empty() || !uc_sections.is_empty() || !tlnv_note.is_empty();
    if has_tlnv {
        let mut tlnv_sec = vec!["<tlnv_spec>".to_string()];
        if let Some(ref dp) = digest_path {
            tlnv_sec.push(format!("- digest (read first): {}", path_str(dp)));
        }
        if !scope.is_empty() {
            tlnv_sec.push(format!("- scope: {scope}"));
        }
        if !uc_sections.is_empty() {
            tlnv_sec.push("- selected_uc_sections:".into());
            for u in &uc_sections {
                tlnv_sec.push(format!("  * {u}"));
            }
        }
        if !tlnv_list.is_empty() {
            tlnv_sec.push("- source_files:".into());
            for line in tlnv_list.lines() {
                tlnv_sec.push(format!("  {line}"));
            }
        }
        if !tlnv_note.is_empty() {
            tlnv_sec.push("- notes:".into());
            tlnv_sec.push(tlnv_note);
        }
        tlnv_sec.push("</tlnv_spec>".into());
        sections.push(tlnv_sec.join("\n"));
    }

    // 5. <api_contract> (omitted if no API files, no note, and no special api_mode)
    let api_note = js::trim_str(task.get("apiNote"));
    let has_api_mode_hint = api_mode == "mock" || api_mode == "existing";
    if has_api_mode_hint || !api_list.is_empty() || !api_note.is_empty() {
        let mut api_sec = vec!["<api_contract>".to_string()];
        match api_mode.as_str() {
            "mock" => {
                api_sec.push("- mode: MOCK_SERVICE — Backend API is not available yet. Create clean TypeScript interfaces + an isolated Mock Service (with realistic delay/error handling and `// TODO: replace with real API endpoint` markers) for drop-in BE wiring later.".into());
            }
            "existing" => {
                api_sec.push("- mode: REUSE_EXISTING_SERVICES — Inspect existing API services in the repo before adding any new method.".into());
            }
            _ => {}
        }
        if !api_list.is_empty() {
            api_sec.push("- spec_files:".into());
            for line in api_list.lines() {
                api_sec.push(format!("  {line}"));
            }
        }
        if !api_note.is_empty() {
            api_sec.push("- notes:".into());
            api_sec.push(api_note);
        }
        api_sec.push("</api_contract>".into());
        sections.push(api_sec.join("\n"));
    }

    // 6. <behavior_rules> (omitted when empty)
    let modal_triggers = js::trim_str(task.pointer("/behaviorNotes/modalTriggers"));
    let validation_rules = js::trim_str(task.pointer("/behaviorNotes/validationRules"));
    let permission_rules = js::trim_str(task.pointer("/behaviorNotes/permissionRules"));
    let extra = js::trim_str(task.get("extraPrompt"));
    if !modal_triggers.is_empty()
        || !validation_rules.is_empty()
        || !permission_rules.is_empty()
        || !extra.is_empty()
    {
        let mut beh = vec!["<behavior_rules>".to_string()];
        if !modal_triggers.is_empty() {
            beh.push(format!("- modal_and_state_triggers: {modal_triggers}"));
        }
        if !validation_rules.is_empty() {
            beh.push(format!("- validation_rules: {validation_rules}"));
        }
        if !permission_rules.is_empty() {
            beh.push(format!("- permissions_and_visibility: {permission_rules}"));
        }
        if !extra.is_empty() {
            beh.push("- additional_instructions:".into());
            beh.push(extra);
        }
        beh.push("</behavior_rules>".into());
        sections.push(beh.join("\n"));
    }

    // 7. <current_request> (only on initial run with explicit followup text)
    let followup = user_followup.trim();
    if !followup.is_empty() {
        sections.push(format!("<current_request>\n{followup}\n</current_request>"));
    }

    // 8. <execution_rules> (dynamically composed — zero irrelevant noise)
    let mut rules: Vec<String> = Vec::new();
    let mut push_rule = |body: String| {
        let n = rules.len() + 1;
        rules.push(format!("{n}. {body}"));
    };

    if has_tlnv {
        push_rule("Source-of-truth priority: (a) Explicit user instructions, `display_condition`, and frame `notes` -> (b) TLNV business logic, validation rules, and exact Vietnamese copy -> (c) Figma visual tokens, layout IR, and `reference.png` -> (d) Repo conventions (`repo-context.md`). Report any conflict between TLNV and Figma/API explicitly rather than silently guessing.".into());
        push_rule("Read order: Inspect `repo-context.md`, `shared-tokens.md`, and `tlnv-digest.md` first, then each screen's `reference.png`, `design-summary.md`, and `component-variants.json` (when listed). Open `design-ir.json` / `raw.css` / `raw.html` selectively only for exact spacing, typography, or state-diff details.".into());
        push_rule("100% TLNV & Vietnamese copy fidelity: Preserve every UI label, placeholder, toast, validation/exception message (E1/E2/3a/3b...), empty state, badge label, and calculation formula verbatim from TLNV/Figma in i18n/code — never paraphrase. Implement 100% of business rules (BR*), visibility/enable/disable conditions, combined filters, required markers (`*`), and max-length constraints.".into());
    } else {
        push_rule("Source-of-truth priority: (a) Explicit user instructions, `display_condition`, and frame `notes` -> (b) Figma visual tokens, layout IR, and `reference.png` -> (c) Repo conventions (`repo-context.md`).".into());
        push_rule("Read order: Inspect `repo-context.md` and `shared-tokens.md` (when listed) first, then each screen's `reference.png`, `design-summary.md`, and `component-variants.json` (when listed). Open `design-ir.json` / `raw.css` / `raw.html` selectively only for exact spacing, typography, or state-diff details.".into());
        push_rule("Vietnamese copy fidelity: Preserve every UI label, placeholder, badge, empty state, and message verbatim from Figma/user notes in i18n/code — never paraphrase.".into());
    }

    if !is_plan {
        push_rule("GIT BRANCH HYGIENE (MANDATORY WHEN STARTING A NEW FEATURE): Before editing or creating any code for a new feature, inspect the current git branch (`git status --short -b`). If you are on `master`/`main` or an unrelated feature branch (not already dedicated to this feature), FIRST pull the latest `master` (`git fetch origin && git checkout master && git pull origin master` — if there are unrelated uncommitted changes, preserve/warn safely instead of overwriting), then create and checkout a clean descriptive branch (`git checkout -b feat/<feature-slug>`) and implement all work on that new branch. If you are already on the dedicated branch for this feature, stay on it.".into());
    }

    push_rule("REUSE-FIRST (Components, Design Tokens & Utilities — MANDATORY): Read `repo-context.md` FIRST before writing any code. Always reuse existing shared components (tables, modals, date-pickers, selects, buttons, loaders, toasts, pipes, directives, services) instead of re-implementing them. For EVERY color, font-family, font-size, font-weight, line-height, border-radius, and box-shadow, import and reuse the EXACT matching SCSS variable / CSS custom property / `@mixin` from the repo's token files (`@use` paths listed in `repo-context.md`) — NEVER hardcode raw hex/font literals when a matching repo token exists, and NEVER pick an approximate color variable when an exact token matches the Figma hex.".into());

    push_rule("RESPONSIVE & PROPORTIONAL LAYOUT (STRICT — MINIMIZE HARDCODED DIMENSIONS): NEVER copy rigid Figma fixed `width`/`height` (e.g., `width: 1440px`, `width: 267px`, `height: 112px`, `height: 600px`) or `position: absolute` onto pages, sections, cards, charts, tables, or modals. Scale fluidly to viewport and container ratios using CSS Grid (`repeat(auto-fit, minmax(..., 1fr))` / `minmax(0, 1fr)`), Flexbox (`flex: 1 1 0; min-width: 0; flex-wrap: wrap`), `%` / `max-width` / `min(92vw, ...)` for modals, `aspect-ratio`, `clamp()`, and `min-height` (never rigid `height` that clips wrapped text). Add `@media` responsive rules using the repo's `$breakpoint-*` tokens from `repo-context.md` so layouts adapt cleanly across 1920px, 1440px, 1280px, 1024px, and mobile/tablet with zero horizontal overflow. Reserve fixed `px` sizes ONLY for micro primitives (icons, avatars, dots) and standard button/input `min-height`.".into());

    push_rule("100% Figma CSS Design Spec Accuracy (Zero Manual Hunting): Match exact Figma `font-family`, `font-size`, `font-weight`, `line-height`, colors (mapped to the exact matching repo variable), `padding`, `gap`, `border`, `border-radius`, and `box-shadow` directly from `design-summary.md` / `design-ir.json` on the first pass so zero manual CSS hunting is needed.".into());

    if has_any_unexported_assets {
        let exported_clause = if has_any_exported_assets {
            " For any asset marked `[EXPORTED]`/`[REUSED]`, reference its exact repo path directly without re-copying."
        } else {
            ""
        };
        push_rule(format!(
            "Assets: For `[UNEXPORTED]` assets, keep the `ic_` prefix (SVG icons <=64px -> repo icon directory, e.g. `src/assets/icon/`) and `img_` prefix (raster images or illustrations >64px -> repo image directory, e.g. `src/assets/images/<feature>/`). Strip the `-<8hex>` suffix when no filename collision exists. Never hand-author replacement SVGs.{exported_clause}"
        ));
    } else if has_any_exported_assets {
        push_rule("Assets: All required assets are already exported/reused inside the repo (`[EXPORTED]` / `[REUSED]`). Reference those exact repo paths directly — do NOT re-copy from Kounter task folders or hand-author replacement SVGs.".into());
    }

    if has_any_variants_file {
        push_rule("Component Variants, Badges & Enums: Read every listed `component-variants.json` to cover ALL variants (including states absent from sample rows) matching `height`, `padding`, `gap`, `borderRadius`, `background`, `border`, `dot.background`, `text.color`, `fontSize`, and `fontWeight` 100%. Define a TypeScript `enum` per status group (prefer API/TLNV values; fallback to `suggestedEnumKey` with `// TODO: map BE enum value`) and one centralized style map (`Record<StatusEnum, StyleConfig>`) — never scatter inline color conditionals in templates. Render status dots with pure CSS (`border-radius: 9999px`), never SVG files.".into());
    }

    if total_variant_count > 0 {
        push_rule("Multi-State Consolidation: `State` / `Sub-State` children are NOT separate pages or routes — NEVER duplicate screens/routes. Consolidate all states inside the parent screen/component using the repo's reactive state and conditional rendering patterns (per `repo-context.md`), reusing shared assets and applying every `state_diff_vs_base` delta.".into());
    }

    if total_component_count > 0 {
        let backdrop_clause = if has_any_backdrop_modal {
            " For any component marked `full-screen backdrop capture`, implement ONLY the foreground modal/overlay panel and backdrop — NEVER duplicate the parent screen behind it."
        } else {
            ""
        };
        push_rule(format!(
            "Component Boundaries: Extract each `Component` as a dedicated sub-component under its parent screen (mounted/shown strictly by its `display_condition`), and extract each `Shared Component` into the feature's shared components directory — never copy-paste markup across screens.{backdrop_clause}"
        ));
    }

    if has_multi_state_component {
        push_rule("Data-Driven Component / Modal Variations: Multiple `Sub-State` frames under the same `Component` or `Shared Component` represent different DATA scenarios of ONE single reusable component (e.g., empty list, expired status badge, warning banner, disabled action) — NEVER create separate modal/component copies or rigid mutually exclusive `switch(frameMode)` templates. Build ONE clean data-driven component whose sub-sections react independently to real domain data fields.".into());
    }

    if has_any_responsive {
        push_rule("Responsive Breakpoints: Implement `[RESPONSIVE BREAKPOINT]` frames via CSS `@media` / responsive utilities inside the parent screen — never create separate routes or duplicate components.".into());
    }

    let mut rules_sec = vec!["<execution_rules>".to_string()];
    rules_sec.extend(rules);
    rules_sec.push("</execution_rules>".into());
    sections.push(rules_sec.join("\n"));

    // 9. <output_contract>
    let mut out_sec = vec!["<output_contract>".to_string()];
    out_sec.push("- Respond in Vietnamese.".into());
    if is_plan {
        if has_tlnv {
            out_sec.push("- PLAN MODE (read-only): Do NOT modify any source file. Output a clear implementation plan plus a Traceability Matrix mapping every TLNV UC / BR / Exception Flow / UI component to target files, components, services, and state.".into());
        } else {
            out_sec.push("- PLAN MODE (read-only): Do NOT modify any source file. Output a clear implementation plan mapping every screen, sub-component, state, and interaction to target files, state, and services.".into());
        }
    } else if has_tlnv {
        out_sec.push("- CODE MODE: Wire routing, state, validation, API/mock services, and i18n completely. Run type-check/build verification after editing (never report pass without running it), then output a Traceability Matrix confirming every TLNV UC, BR, Exception Flow, and UI rule with exact file paths and line references.".into());
    } else {
        out_sec.push("- CODE MODE: Wire routing, state, validation, API/mock services, and i18n completely. Run type-check/build verification after editing (never report pass without running it), then summarize implemented screens, components, states, and modified files.".into());
    }
    out_sec.push("</output_contract>".into());
    sections.push(out_sec.join("\n"));

    Ok(sections.join("\n\n"))
}

/// Builds the structured read-only TLNV & Figma vs Code Audit prompt.
pub fn build_tlnv_audit_prompt(tasks_dir: &Path, task: &Value) -> Result<String> {
    let id = task_id_of(task);
    let digest_path = compile_tlnv_digest(tasks_dir, task)?;
    let mut refs: Vec<String> = Vec::new();
    let mut variant_refs: Vec<String> = Vec::new();
    for s in task.get("screens").and_then(Value::as_array).cloned().unwrap_or_default() {
        if s.get("included") == Some(&Value::Bool(false))
            || js::trim_str(s.get("frameRole")) == "reference"
        {
            continue;
        }
        let display = {
            let sn = js::trim_str(s.get("screenName"));
            if sn.is_empty() { js::tpl(s.get("name")) } else { sn }
        };
        if js::truthy(s.get("hasReferencePng")) {
            refs.push(format!(
                "  - {display}: {}",
                screen_file(tasks_dir, &id, &s, "reference.png")?
            ));
        }
        let vf = screen_dir(tasks_dir, &id, &js::tpl(s.get("id")))?.join("component-variants.json");
        if vf.exists() {
            variant_refs.push(format!("  - {display}: {}", path_str(&vf)));
        }
    }
    let api_list = abs_path_list(task, "apiFiles", "");
    let tlnv_note = js::trim_str(task.get("tlnvNote"));
    let api_note = js::trim_str(task.get("apiNote"));
    let scope = js::trim_str(task.get("tlnvScope"));
    let target_feature_dir = js::trim_str(task.get("targetFeatureDir"));

    let mut sections: Vec<String> = Vec::new();
    let mut header = vec![
        format!(
            "<audit_task mode=\"read-only\" feature=\"{}\" repo=\"{}\">",
            js::tpl(task.get("title")),
            js::tpl(task.get("repoPath"))
        ),
        "Objective: Perform a deep gap audit comparing TLNV specification, Figma references, and the current codebase.".into(),
    ];
    if !target_feature_dir.is_empty() {
        header.push(format!("Target feature directory: `{target_feature_dir}`"));
    }
    header.push("</audit_task>".into());
    sections.push(header.join("\n"));

    let mut tlnv_sec = vec![
        "<tlnv_spec>".to_string(),
        format!("- digest (read first): {}", path_str(&digest_path)),
        if scope.is_empty() {
            "- scope: All relevant UCs in TLNV".into()
        } else {
            format!("- scope: {scope}")
        },
    ];
    if !tlnv_note.is_empty() {
        tlnv_sec.push(format!("- notes:\n{tlnv_note}"));
    }
    tlnv_sec.push("</tlnv_spec>".into());
    sections.push(tlnv_sec.join("\n"));

    if !api_list.is_empty() || !api_note.is_empty() {
        let mut api_sec = vec!["<api_contract>".to_string()];
        if !api_list.is_empty() {
            api_sec.push(api_list);
        }
        if !api_note.is_empty() {
            api_sec.push(format!("- notes:\n{api_note}"));
        }
        api_sec.push("</api_contract>".into());
        sections.push(api_sec.join("\n"));
    }

    if !refs.is_empty() || !variant_refs.is_empty() {
        let mut fig_sec = vec!["<figma_references>".to_string()];
        if !refs.is_empty() {
            fig_sec.push("- reference_pngs:".into());
            fig_sec.extend(refs);
        }
        if !variant_refs.is_empty() {
            fig_sec.push("- component_variants:".into());
            fig_sec.extend(variant_refs);
        }
        fig_sec.push("</figma_references>".into());
        sections.push(fig_sec.join("\n"));
    }

    sections.push(
        "<audit_protocol>\n\
1. Read `tlnv-digest.md`, the listed Figma references / `component-variants.json`, and all relevant source files in the repo (components, templates, styles, state/stores, services, validators, i18n).\n\
2. Cross-check every UC, Business Rule (BR*), Exception Flow (E1/E2...), validation constraint, exact Vietnamese UI copy, visual token, and edge case.\n\
3. Do NOT modify any code in this audit turn — report exact discrepancies only for user review.\n\
</audit_protocol>"
            .into(),
    );

    sections.push(
        "<output_contract>\n\
- Respond in Vietnamese.\n\
- Output a Markdown Audit Table with columns: `Hạng mục (UC / BR / Exception / UI Rule)` | `Trạng thái (ĐÚNG / THIẾU / SAI LỆCH)` | `Vị trí code (file:line)` | `Chi tiết sai lệch & Đề xuất sửa`.\n\
- Group critical blockers first.\n\
</output_contract>"
            .into(),
    );

    Ok(sections.join("\n\n"))
}

/// Builds a targeted Visual Parity Fix prompt comparing Figma `reference.png` vs Live App `live-preview.png`.
pub fn build_visual_parity_prompt(
    tasks_dir: &Path,
    task: &Value,
    screen_id: &str,
    feedback_note: &str,
) -> Result<String> {
    let tid = task_id_of(task);
    let screens = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let scr = screens
        .iter()
        .find(|s| s.get("id").and_then(Value::as_str) == Some(screen_id))
        .or_else(|| screens.first())
        .ok_or_else(|| anyhow!("Feature chua co man hinh Figma nao de doi chieu."))?;
    let sid = js::tpl(scr.get("id"));
    let s_dir = screen_dir(tasks_dir, &tid, &sid)?;
    let ref_png = s_dir.join("reference.png");
    let live_png = s_dir.join("live-preview.png");
    let diff_png = s_dir.join("live-diff.png");
    let summary_md = s_dir.join("design-summary.md");
    let raw_css = s_dir.join("raw.css");
    let raw_html = s_dir.join("raw.html");

    let mut exported_lines: Vec<String> = Vec::new();
    if let Some(arr) = scr.get("exportedAssets").and_then(Value::as_array) {
        for ex in arr {
            let rel = js::trim_str(ex.get("relPath"));
            if !rel.is_empty() {
                exported_lines.push(format!("  - `{rel}`"));
            }
        }
    }

    let mut sections: Vec<String> = Vec::new();
    let mut header = vec![format!(
        "<visual_parity_task feature=\"{}\" screen=\"{}\" repo=\"{}\">",
        js::or_str(task.get("title"), "Feature"),
        js::or_str(scr.get("name"), "Screen"),
        js::tpl(task.get("repoPath"))
    )];
    if js::truthy(scr.get("routeHint")) {
        header.push(format!("- route: `{}`", js::tpl(scr.get("routeHint"))));
    }
    if js::truthy(scr.get("captureSelector")) {
        header.push(format!("- css_selector: `{}`", js::tpl(scr.get("captureSelector"))));
    }
    if js::truthy(scr.get("livePreviewUrl")) {
        header.push(format!(
            "- live_url: `{}` (viewport {}x{} px)",
            js::tpl(scr.get("livePreviewUrl")),
            or_q(scr.get("livePreviewWidth")),
            or_q(scr.get("livePreviewHeight"))
        ));
    }
    if let Some(sc) = scr.get("liveSpecScorePct").and_then(Value::as_f64) {
        header.push(format!("- current_css_spec_match: {sc:.1}%"));
    }
    if let Some(pct) = scr.get("liveDiffPct").and_then(Value::as_f64) {
        header.push(format!("- current_pixel_match: {pct:.1}%"));
    }
    header.push("</visual_parity_task>".into());
    sections.push(header.join("\n"));

    let mut visual = vec!["<visual_inputs>".to_string()];
    if ref_png.exists() {
        visual.push(format!("- figma_reference (@2x): `{}`", path_str(&ref_png)));
    } else {
        visual.push("- figma_reference: (missing reference.png)".into());
    }
    if live_png.exists() {
        visual.push(format!("- live_app_capture: `{}`", path_str(&live_png)));
    } else {
        visual.push("- live_app_capture: (not captured — inspect live app directly)".into());
    }
    if diff_png.exists() {
        visual.push(format!("- pixel_diff_heatmap (red = mismatch): `{}`", path_str(&diff_png)));
    }
    visual.push("</visual_inputs>".into());
    sections.push(visual.join("\n"));

    let mut tokens = vec!["<design_tokens>".to_string()];
    let mut has_tokens = false;
    if let Some(rcp) = ensure_repo_context_md(tasks_dir, task) {
        tokens.push(format!("- repo_tokens_and_shared_components (read first — REUSE FIRST): `{}`", path_str(&rcp)));
        has_tokens = true;
    }
    if summary_md.exists() {
        tokens.push(format!("- design_summary: `{}`", path_str(&summary_md)));
        has_tokens = true;
    }
    if raw_css.exists() {
        tokens.push(format!("- raw_css: `{}`", path_str(&raw_css)));
        has_tokens = true;
    }
    if raw_html.exists() {
        tokens.push(format!("- raw_html: `{}`", path_str(&raw_html)));
        has_tokens = true;
    }
    if !exported_lines.is_empty() {
        tokens.push("- exported_repo_assets (use exact paths):".into());
        tokens.extend(exported_lines);
        has_tokens = true;
    }
    if has_tokens {
        tokens.push("</design_tokens>".into());
        sections.push(tokens.join("\n"));
    }

    if !feedback_note.trim().is_empty() {
        sections.push(format!(
            "<user_feedback priority=\"highest\">\n{}\n</user_feedback>",
            feedback_note.trim()
        ));
    }

    sections.push(
        "<execution_rules>\n\
1. Goal is **100% Figma Design Spec Parity** (NOT matching dynamic live API data/dates/numbers/charts to Figma's static mock data): audit and align every CSS property — `font-family`, `font-size`, `font-weight`, `line-height`, text & background colors/gradients, spacing (`padding`/`gap`/`margin`), `border` (width/style/color), `border-radius`, `box-shadow`, alignment, and icon sizing — using `design_summary`, `raw_css`, and `figma_reference` as ground truth.\n\
2. **REUSE-FIRST (MANDATORY)**: Inspect `repo-context.md` first — ALWAYS reuse existing repo SCSS variables (`$color-*`, `$font-size-*`, `$font-weight-*`, `$line-height-*`, `$radius-*`, `$shadow-*`, `$breakpoint-*`), typography `@mixin`s, and shared components when applying fixes instead of hardcoding raw hex/font literals. Never modify global app layout (`main-layout`) or break shared components for a single feature tweak.\n\
3. **KEEP LAYOUT FLUID & RESPONSIVE**: Never introduce hardcoded fixed `width`/`height` on cards, sections, tables, or modals when fixing discrepancies — prefer `min-height`, `max-width`, `%`, `fr`, `clamp()`, `flex: 1; min-width: 0`, and repo `$breakpoint-*` media queries so the UI scales proportionally across screen sizes without clipping wrapped text.\n\
4. Resolve every confirmed discrepancy in `<user_feedback>` first (exact CSS selectors and Figma vs Live diffs from Self-Check), then inspect `figma_reference` vs `live_app_capture` for any remaining visual/spacing/token gaps.\n\
5. Ignore differences caused purely by real live data (different dates, numbers, table records, chart series). Edit templates and SCSS/CSS directly without breaking any business logic, bindings, i18n keys, or tests.\n\
6. Run compile/build verification to confirm 0 errors, then summarize exact CSS/style fixes in Vietnamese.\n\
</execution_rules>"
            .into(),
    );

    Ok(sections.join("\n\n"))
}

/// Builds ONE consolidated Visual Parity Fix prompt covering multiple frames (e.g., an entire Screen tree or Feature).
pub fn build_batch_visual_parity_prompt(
    tasks_dir: &Path,
    task: &Value,
    screen_ids: &[String],
    notes_by_id: &std::collections::HashMap<String, String>,
    scope_label: &str,
) -> Result<String> {
    let tid = task_id_of(task);
    let all_screens = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let id_set: std::collections::HashSet<&str> = screen_ids.iter().map(String::as_str).collect();
    let targets: Vec<Value> = all_screens
        .into_iter()
        .filter(|s| {
            let sid = js::tpl(s.get("id"));
            let role = js::trim_str(s.get("frameRole"));
            if role == "reference" {
                return false;
            }
            if id_set.is_empty() {
                s.get("included") != Some(&Value::Bool(false))
                    && (s.get("hasLivePreview") == Some(&Value::Bool(true))
                        || notes_by_id.get(&sid).map(|n| !n.trim().is_empty()).unwrap_or(false))
            } else {
                id_set.contains(sid.as_str())
            }
        })
        .collect();

    if targets.is_empty() {
        bail!("Chưa có frame nào được chụp Live App hoặc có ghi chú lệch để tạo prompt tổng hợp.");
    }

    let scope_txt = if scope_label.trim().is_empty() {
        format!("{} frame(s)", targets.len())
    } else {
        scope_label.trim().to_string()
    };

    let mut sections: Vec<String> = Vec::new();
    let mut header = vec![
        format!(
            "<batch_visual_parity_task feature=\"{}\" scope=\"{scope_txt}\" repo=\"{}\" frames=\"{}\">",
            js::or_str(task.get("title"), "Feature"),
            js::tpl(task.get("repoPath")),
            targets.len()
        ),
    ];
    if js::truthy(task.get("targetFeatureDir")) {
        header.push(format!("- target_feature_dir: `{}`", js::tpl(task.get("targetFeatureDir"))));
    }
    if let Some(rcp) = ensure_repo_context_md(tasks_dir, task) {
        header.push(format!("- repo_tokens_and_shared_components (read first — REUSE FIRST): `{}`", path_str(&rcp)));
    }
    header.push("</batch_visual_parity_task>".into());
    sections.push(header.join("\n"));

    let mut frames_sec = vec!["<frames>".to_string()];
    for (idx, scr) in targets.iter().enumerate() {
        let sid = js::tpl(scr.get("id"));
        let s_dir = screen_dir(tasks_dir, &tid, &sid)?;
        let ref_png = s_dir.join("reference.png");
        let live_png = s_dir.join("live-preview.png");
        let diff_png = s_dir.join("live-diff.png");
        let summary_md = s_dir.join("design-summary.md");
        let raw_css = s_dir.join("raw.css");

        let role = js::trim_str(scr.get("frameRole"));
        let role_label = match role.as_str() {
            "component" => "Component",
            "shared-component" => "Shared Component",
            "responsive" => "Responsive",
            "state" => "State",
            _ => "Screen",
        };
        let match_tag = scr
            .get("liveDiffPct")
            .and_then(Value::as_f64)
            .map(|p| format!(" | match: {p:.1}%"))
            .unwrap_or_default();

        if idx > 0 {
            frames_sec.push(String::new());
        }
        frames_sec.push(format!(
            "### {}. [{role_label}] \"{}\"{match_tag}",
            idx + 1,
            js::or_str(scr.get("name"), "Screen")
        ));
        if js::truthy(scr.get("routeHint")) {
            frames_sec.push(format!("- route: `{}`", js::tpl(scr.get("routeHint"))));
        }
        if js::truthy(scr.get("captureSelector")) {
            frames_sec.push(format!("- css_selector: `{}`", js::tpl(scr.get("captureSelector"))));
        }
        if ref_png.exists() {
            frames_sec.push(format!("- figma_reference (@2x): `{}`", path_str(&ref_png)));
        }
        if live_png.exists() {
            frames_sec.push(format!("- live_app_capture: `{}`", path_str(&live_png)));
        }
        if diff_png.exists() {
            frames_sec.push(format!("- pixel_diff_heatmap: `{}`", path_str(&diff_png)));
        }
        if summary_md.exists() {
            frames_sec.push(format!("- design_summary: `{}`", path_str(&summary_md)));
        }
        if raw_css.exists() {
            frames_sec.push(format!("- raw_css: `{}`", path_str(&raw_css)));
        }
        if let Some(note) = notes_by_id.get(&sid).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if note.contains('\n') {
                frames_sec.push("- user_feedback (PRIORITY):".into());
                for line in note.lines() {
                    frames_sec.push(format!("  {line}"));
                }
            } else {
                frames_sec.push(format!("- user_feedback (PRIORITY): {note}"));
            }
        }
    }
    frames_sec.push("</frames>".into());
    sections.push(frames_sec.join("\n"));

    sections.push(
        "<execution_rules>\n\
1. Goal is **100% Figma Design Spec Parity** (NOT forcing live dynamic data/numbers/charts to match Figma's mock data): align `font-family`, `font-size`, `font-weight`, `line-height`, colors/gradients, spacing (`padding`/`gap`/`margin`), `border`, `border-radius`, `box-shadow`, alignment, and button/modal states against each frame's `design_summary`, `raw_css`, and `figma_reference`.\n\
2. **REUSE-FIRST (MANDATORY)**: Read `repo-context.md` first — ALWAYS use existing repo SCSS variables/mixins (`$color-*`, `$font-*`, `$radius-*`, `$shadow-*`, `$breakpoint-*`) and shared components instead of hardcoding hex colors or duplicating shared UI. Never break global `main-layout` or unrelated features.\n\
3. **KEEP LAYOUT FLUID & RESPONSIVE**: Never introduce hardcoded fixed `width`/`height` on cards, sections, tables, or modals — scale proportionally with `%`, `fr`, `clamp()`, `min-height`, `max-width`, `min-width: 0`, and repo `$breakpoint-*` media queries so every screen adapts cleanly to viewport ratios.\n\
4. Prioritize frames with `<user_feedback>` (Self-Check confirmed CSS diffs) first.\n\
5. Edit templates/styles directly in the repo while preserving 100% of existing business logic, bindings, i18n, and tests.\n\
6. Run compile/build verification to confirm 0 errors, then report exact CSS fixes per frame in Vietnamese so the user can re-run Soi Live to confirm 100% Spec match.\n\
</execution_rules>"
            .into(),
    );

    Ok(sections.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cleans_markdown() {
        let raw = "# Title\r\n[image1]: <data:image/png;base64,AAAA>\n[image2]: data:image/jpeg;base64,BBBB\n<img src=\"data:image/png;base64,CCCC\" alt=\"x\"/>\nSee https://www.plantuml.com/plantuml/png/abcdef) ok\n| | |\n\n\n\nEnd  ";
        let out = clean_tlnv_markdown(raw);
        assert_eq!(out, "# Title\n[Ảnh minh họa]\nSee [PlantUML Diagram Link]) ok\n\nEnd");
    }

    #[test]
    fn compiles_digest_from_markdown() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý")).unwrap();
        let md = dir.join("tlnv.md");
        std::fs::write(&md, "# 1. Giới thiệu {#intro}\nNoi dung\n\n\n\n## **UC: Them nhan vien**\n| | |\ntext\n").unwrap();
        let pdf = dir.join("spec.pdf");
        std::fs::write(&pdf, b"%PDF").unwrap();
        task["tlnvFiles"] = json!([
            {"name": "tlnv.md", "absPath": md.to_string_lossy(), "sizeBytes": 1, "linked": true},
            {"name": "spec.pdf", "absPath": pdf.to_string_lossy(), "sizeBytes": 1, "linked": true},
            {"name": "gone.md", "absPath": "/nope/gone.md"}
        ]);
        task["tlnvScope"] = json!("  UC01  ");
        let p = compile_tlnv_digest(dir, &task).unwrap();
        let content = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<&str> = content.split('\n').collect();
        // Verify anchor `{#intro}` is completely stripped (no leftover `{intro}`),
        // and verify exact `(digest L<n>)` offsets point to the true lines in the digest.
        assert!(content.contains("- tlnv.md (digest L11): 1. Giới thiệu\n"), "got:\n{content}");
        assert_eq!(lines[10], "# 1. Giới thiệu {#intro}");
        assert!(content.contains("- tlnv.md (digest L14): UC: Them nhan vien\n"), "got:\n{content}");
        assert_eq!(lines[13], "## **UC: Them nhan vien**");
        assert!(content.contains("## File TLNV (non-markdown): spec.pdf\n- Path: "));
        assert!(content.contains("[CANH BAO] File TLNV khong ton tai: gone.md"));
        assert!(p.ends_with("docs/tlnv-digest.md"));
    }

    #[test]
    fn agent_prompt_contains_sections() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Feat")).unwrap();
        task["screens"] = json!([
            {"id": "scr-a", "name": "A", "included": true, "hasReferencePng": true, "meta": {"width": 10, "height": 20},
             "assets": [{"fileName": "i.svg", "kind": "svg", "width": 24, "height": 24}]},
            {"id": "scr-b", "name": "B", "included": false}
        ]);
        let p = build_agent_prompt(dir, &task, "", None).unwrap();
        assert!(p.starts_with("<task mode=\"plan\" feature=\"Feat\" repo=\"/repo\">\nScope: 1 primary screen(s)."), "got:\n{p}");
        assert!(p.contains("### Screen 1: \"A\" (10x20 px)"));
        assert!(p.contains("[UNEXPORTED]"));
        assert!(p.contains("i.svg (svg, 24x24)"));
        // Conditional rules: no component-variants.json & no TLNV => neither should clutter prompt
        assert!(!p.contains("Component Variants, Badges & Enums:"));
        assert!(!p.contains("<tlnv_spec>"));
        assert!(p.contains("PLAN MODE (read-only)"));
        assert!(p.contains("Respond in Vietnamese."));

        // Selecting a screen with no assets omits the Assets rule & assets block
        let p2 = build_agent_prompt(dir, &task, "", Some(&json!(["scr-b"]))).unwrap();
        assert!(p2.contains("### Screen 1: \"B\" (?x? px)"));
        assert!(!p2.contains("- assets:"));
        assert!(!p2.contains("Assets:"));

        // Follow-up turns keep user prompt clean and append concise XML mode reminder
        task["conversationId"] = json!("c1");
        let p3 = build_agent_prompt(dir, &task, "  sua lai  ", None).unwrap();
        assert!(p3.starts_with("sua lai\n\n<mode_reminder mode=\"plan\">"));
        task["mode"] = json!("accept-edits");
        let p4 = build_agent_prompt(dir, &task, "  sua lai  ", None).unwrap();
        assert!(p4.starts_with("sua lai\n\n<mode_reminder mode=\"code\">"));

        let audit = build_tlnv_audit_prompt(dir, &task).unwrap();
        assert!(audit.contains("<audit_task mode=\"read-only\" feature=\"Feat\" repo=\"/repo\">"));
        assert!(audit.contains("- reference_pngs:\n  - A: "));
        assert!(audit.contains("Respond in Vietnamese."));
    }

    #[test]
    fn conditional_asset_and_tlnv_rules_eliminate_prompt_bloat() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let md = dir.join("spec.md");
        std::fs::write(&md, "# UC01: Quản lý gói\nNội dung nghiệp vụ").unwrap();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý gói")).unwrap();
        task["mode"] = json!("accept-edits");
        task["tlnvFiles"] = json!([
            { "name": "spec.md", "absPath": md.to_string_lossy(), "sizeBytes": 40, "linked": true }
        ]);
        task["screens"] = json!([
            {
                "id": "scr-exp",
                "name": "Quản lý gói",
                "included": true,
                "assets": [
                    { "fileName": "ic_pkg-a1b2c3d4.svg", "kind": "svg", "width": 20, "height": 20 }
                ],
                "exportedAssets": [
                    { "sourceFileName": "ic_pkg-a1b2c3d4.svg", "relPath": "src/assets/icon/ic_pkg.svg", "reusedFromRepo": false }
                ]
            }
        ]);

        let p = build_agent_prompt(dir, &task, "", None).unwrap();
        assert!(p.contains("<task mode=\"code\" feature=\"Quản lý gói\" repo=\"/repo\">"));
        assert!(p.contains("<tlnv_spec>"));
        assert!(p.contains("tlnv-digest.md"));
        assert!(p.contains("[EXPORTED] src/assets/icon/ic_pkg.svg"));
        assert!(p.contains("All required assets are already exported/reused inside the repo"));
        assert!(!p.contains("Strip the `-<8hex>` suffix"), "exported-only prompt must not emit unexported copy rules:\n{p}");
        assert!(p.contains("Traceability Matrix confirming every TLNV UC"));
    }

    #[test]
    fn groups_variant_states_and_summarizes_ir_diff() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Gói cước")).unwrap();
        let tid = task_id_of(&task);
        let d1 = screen_dir(dir, &tid, "scr-1").unwrap();
        let d2 = screen_dir(dir, &tid, "scr-2").unwrap();
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::write(
            d1.join("design-ir.json"),
            serde_json::to_string(&json!({
                "name": "Root",
                "children": [
                    { "name": "StatusBadge", "text": "Chưa kích hoạt", "css": { "background-color": "#f3f4f6" } },
                    { "name": "Header", "text": "Gói OA" }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            d2.join("design-ir.json"),
            serde_json::to_string(&json!({
                "name": "Root",
                "children": [
                    { "name": "StatusBadge", "text": "Đang hoạt động", "css": { "background-color": "#dcfce7" } },
                    { "name": "Header", "text": "Gói OA" },
                    { "name": "ExpireNote", "text": "Hết hạn 30/12" }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        task["screens"] = json!([
            {
                "id": "scr-1",
                "name": "Gói OA",
                "routeHint": "/packages",
                "stateLabel": "Chưa kích hoạt",
                "included": true,
                "assets": [{"fileName": "ic_pkg.svg", "kind": "svg", "width": 20, "height": 20}]
            },
            {
                "id": "scr-2",
                "name": "Gói OA (Active)",
                "stateOfScreenId": "scr-1",
                "stateLabel": "Đã kích hoạt",
                "notes": "Hiển thị khi status == ACTIVE",
                "included": true,
                "assets": [
                    {"fileName": "ic_pkg.svg", "kind": "svg", "width": 20, "height": 20},
                    {"fileName": "ic_check.svg", "kind": "svg", "width": 16, "height": 16}
                ]
            }
        ]);

        let p = build_agent_prompt(dir, &task, "", None).unwrap();
        assert!(p.contains("Scope: 1 primary screen(s), 1 state/responsive variant(s)."));
        assert!(p.contains("base_state: \"Chưa kích hoạt\" · 1 sub-state(s)"));
        assert!(p.contains("#### State 1.1: \"Đã kích hoạt\""));
        assert!(p.contains("ic_check.svg"));
        assert!(p.contains("reuses 1 shared with base"));
        assert!(p.contains("Đang hoạt động"));
        assert!(p.contains("StatusBadge"));
        assert!(p.contains("Multi-State Consolidation:"));
    }

    #[test]
    fn builds_three_level_tree_prompt_with_shared_components_responsive_and_batch_parity() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/tmp"), json!("QLNS 23 frames")).unwrap();
        let tid = task_id_of(&task);
        for sid in ["m1", "c1", "c1s", "sh1", "ref1", "mob1"] {
            let sd = screen_dir(dir, &tid, sid).unwrap();
            std::fs::create_dir_all(&sd).unwrap();
            std::fs::write(sd.join("reference.png"), [0x89u8; 64]).unwrap();
            std::fs::write(sd.join("live-preview.png"), [0x89u8; 64]).unwrap();
            std::fs::write(sd.join("live-diff.png"), [0x89u8; 64]).unwrap();
        }
        task["screens"] = json!([
            { "id": "m1", "name": "Màn hình: Quản lý nhân sự - Có data (Filled)", "screenName": "Quản lý nhân sự", "frameRole": "screen", "stateLabel": "Có data (Filled)", "routeHint": "/oa/employees", "included": true, "hasReferencePng": true, "hasLivePreview": true, "liveDiffPct": 91.2, "meta": { "width": 1440, "height": 900 } },
            { "id": "c1", "name": "Màn hình Quản lý nhân sự - Component FilterSidebar", "screenName": "Quản lý nhân sự", "frameRole": "component", "parentScreenId": "m1", "stateOfScreenId": "m1", "componentName": "FilterSidebar", "stateLabel": "Đang mở bộ lọc", "displayCondition": "Khi bấm nút Bộ lọc trên thanh toolbar", "notes": "Giữ nguyên bộ lọc đã chọn khi đóng mở lại", "captureSelector": ".filter-drawer", "included": true, "hasReferencePng": true, "hasLivePreview": true, "liveDiffPct": 84.5, "meta": { "width": 420, "height": 900 } },
            { "id": "c1s", "name": "Bộ lọc — bỏ chọn tất cả", "frameRole": "state", "parentScreenId": "c1", "stateOfScreenId": "c1", "stateLabel": "Disable Áp dụng", "included": true, "hasReferencePng": true },
            { "id": "mob1", "name": "Danh sách nhân sự Mobile", "frameRole": "responsive", "parentScreenId": "m1", "stateOfScreenId": "m1", "stateLabel": "Mobile 375px", "included": true, "hasReferencePng": true, "meta": { "width": 375, "height": 812 } },
            { "id": "sh1", "name": "Modal cảnh báo hạn mức", "frameRole": "shared-component", "sharedInScreenIds": ["m1"], "stateLabel": "Hiển thị modal confirm", "displayCondition": "Khi vượt quá số lượng nhân sự của gói", "included": true, "hasReferencePng": true, "meta": { "width": 480, "height": 320 } },
            { "id": "ref1", "name": "Sơ đồ luồng tham khảo", "frameRole": "reference", "included": true }
        ]);

        let p = build_agent_prompt(dir, &task, "", None).unwrap();
        assert!(p.contains("### Screen 1: \"Quản lý nhân sự\""));
        assert!(p.contains("Có data (Filled)"));
        assert!(p.contains("#### Component 1.1: \"FilterSidebar\""));
        assert!(p.contains("Đang mở bộ lọc"));
        assert!(p.contains("Khi bấm nút Bộ lọc trên thanh toolbar"));
        assert!(p.contains("Giữ nguyên bộ lọc đã chọn khi đóng mở lại"));
        assert!(p.contains("##### Sub-State 1.1.1: \"Disable Áp dụng\""));
        assert!(p.contains("[RESPONSIVE BREAKPOINT"));
        assert!(p.contains("Responsive Breakpoints:"));
        assert!(p.contains("### Shared Components"));
        assert!(p.contains("Component Boundaries:"));
        assert!(p.contains("Modal cảnh báo hạn mức"));
        assert!(p.contains("used_in: Quản lý nhân sự"));
        assert!(p.contains("Khi vượt quá số lượng nhân sự của gói"));
        assert!(!p.contains("Sơ đồ luồng tham khảo"));

        let mut notes = std::collections::HashMap::new();
        notes.insert("c1".to_string(), "Nút Áp dụng lệch 4px sang phải".to_string());
        let batch = build_batch_visual_parity_prompt(
            dir,
            &task,
            &["m1".to_string(), "c1".to_string()],
            &notes,
            "Màn 1: Danh sách nhân sự",
        )
        .unwrap();
        assert!(batch.contains("<batch_visual_parity_task"));
        assert!(batch.contains("Màn 1: Danh sách nhân sự"));
        assert!(batch.contains("84.5%"));
        assert!(batch.contains("live-diff.png"));
        assert!(batch.contains("Nút Áp dụng lệch 4px sang phải"));
        assert!(batch.contains(".filter-drawer"));
    }

    #[test]
    fn state_diff_matches_different_root_frame_names_and_detects_figma_component_variants() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý gói")).unwrap();
        let tid = task_id_of(&task);
        let d1 = screen_dir(dir, &tid, "scr-base").unwrap();
        let d2 = screen_dir(dir, &tid, "scr-exp").unwrap();
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();

        std::fs::write(
            d1.join("design-ir.json"),
            serde_json::to_string(&json!({
                "name": "S01 · Quản lý gói",
                "type": "FRAME",
                "children": [
                    {
                        "name": "StatusBadge",
                        "type": "INSTANCE",
                        "text": "Đang hoạt động",
                        "component": {
                            "setName": "Badge",
                            "variantName": "Status=Active",
                            "properties": { "Status": "Active" }
                        },
                        "css": { "background-color": "#dcfce7", "padding": "8px" }
                    },
                    {
                        "name": "StatusIcon",
                        "type": "VECTOR",
                        "asset": "ic_check.svg"
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        std::fs::write(
            d2.join("design-ir.json"),
            serde_json::to_string(&json!({
                "name": "AF03 - Addon đã hết hạn",
                "type": "FRAME",
                "children": [
                    {
                        "name": "StatusBadge",
                        "type": "INSTANCE",
                        "text": "Đã hết hạn",
                        "component": {
                            "setName": "Badge",
                            "variantName": "Status=Expired",
                            "properties": { "Status": "Expired" }
                        },
                        "css": { "background-color": "#fee2e2", "padding": "8px" }
                    },
                    {
                        "name": "StatusIcon",
                        "type": "VECTOR",
                        "asset": "ic_warning.svg"
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let base_s = json!({ "id": "scr-base", "name": "S01 · Quản lý gói" });
        let var_s = json!({ "id": "scr-exp", "name": "AF03 - Addon đã hết hạn" });
        let diff = compute_state_diff_json(dir, &tid, &base_s, &var_s);
        let variants = diff["variantChanges"].as_array().unwrap();
        assert_eq!(variants.len(), 1);
        assert!(variants[0].as_str().unwrap().contains("Status=Active"));
        assert!(variants[0].as_str().unwrap().contains("Status=Expired"));

        let styles = diff["styleChanges"].as_array().unwrap();
        assert_eq!(styles.len(), 1);
        let st_str = styles[0].as_str().unwrap();
        assert!(st_str.contains("background-color: #dcfce7 -> #fee2e2"));
        assert!(!st_str.contains("padding"), "unchanged CSS props should not clutter diff: {st_str}");

        let assets = diff["assetChanges"].as_array().unwrap();
        assert_eq!(assets.len(), 1);
        assert!(assets[0].as_str().unwrap().contains("ic_check.svg -> ic_warning.svg"));
        assert!(diff["addedNodes"].as_array().unwrap().is_empty());
        assert!(diff["removedNodes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn optimizes_fullscreen_backdrop_modal_with_data_driven_substates_and_parent_asset_dedup() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý gói")).unwrap();
        let tid = task_id_of(&task);
        let d_base_modal = screen_dir(dir, &tid, "mod-base").unwrap();
        let d_sub_expired = screen_dir(dir, &tid, "mod-exp").unwrap();
        std::fs::create_dir_all(&d_base_modal).unwrap();
        std::fs::create_dir_all(&d_sub_expired).unwrap();
        std::fs::write(
            d_base_modal.join("design-ir.json"),
            serde_json::to_string(&json!({
                "name": "Modal Base",
                "children": [
                    { "name": "AddonStatus", "text": "Đang hoạt động", "css": { "background-color": "#dcfce7" } }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            d_sub_expired.join("design-ir.json"),
            serde_json::to_string(&json!({
                "name": "Modal Expired",
                "children": [
                    { "name": "AddonStatus", "text": "Đã hết hạn", "css": { "background-color": "#fee2e2" } }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        task["screens"] = json!([
            {
                "id": "scr-main",
                "name": "Màn hình: Quản lý gói",
                "screenName": "Quản lý gói",
                "frameRole": "screen",
                "included": true,
                "meta": { "width": 1440, "height": 1024 },
                "assets": [
                    { "fileName": "ic_sidebar-11111111.svg", "kind": "svg", "width": 20, "height": 20 }
                ],
                "exportedAssets": [
                    { "sourceFileName": "ic_sidebar-11111111.svg", "relPath": "src/assets/icon/ic_sidebar.svg", "reusedFromRepo": false }
                ]
            },
            {
                "id": "mod-base",
                "name": "Màn hình Quản lý gói - Component Modal chi tiết - Có data",
                "screenName": "Quản lý gói",
                "frameRole": "component",
                "parentScreenId": "scr-main",
                "componentName": "Modal chi tiết",
                "stateLabel": "Có data",
                "displayCondition": "Khi bấm nút Xem chi tiết",
                "included": true,
                "hasReferencePng": true,
                "meta": { "width": 1440, "height": 1024 },
                "assets": [
                    { "fileName": "ic_sidebar-22222222.svg", "kind": "svg", "width": 20, "height": 20 },
                    { "fileName": "ic_modal_close-33333333.svg", "kind": "svg", "width": 16, "height": 16 }
                ],
                "exportedAssets": [
                    { "sourceFileName": "ic_sidebar-22222222.svg", "relPath": "src/assets/icon/ic_sidebar.svg", "reusedFromRepo": false },
                    { "sourceFileName": "ic_modal_close-33333333.svg", "relPath": "src/assets/icon/ic_modal_close.svg", "reusedFromRepo": false }
                ]
            },
            {
                "id": "mod-exp",
                "name": "AF03 Addon hết hạn",
                "screenName": "Quản lý gói",
                "frameRole": "state",
                "parentScreenId": "mod-base",
                "componentName": "Modal chi tiết",
                "stateLabel": "Addon hết hạn",
                "displayCondition": "Khi addon.status === EXPIRED",
                "included": true,
                "hasReferencePng": true,
                "meta": { "width": 1440, "height": 1024 }
            },
            {
                "id": "mod-empty",
                "name": "AF02 Không có Addon",
                "screenName": "Quản lý gói",
                "frameRole": "state",
                "parentScreenId": "mod-base",
                "componentName": "Modal chi tiết",
                "stateLabel": "Không có Addon",
                "displayCondition": "Khi bấm nút Xem chi tiết",
                "included": true,
                "hasReferencePng": true,
                "meta": { "width": 1440, "height": 1024 }
            }
        ]);

        let p = build_agent_prompt(dir, &task, "", None).unwrap();
        // 1. Full-screen backdrop capture detected
        assert!(p.contains("full-screen backdrop capture — implement ONLY the modal/overlay panel"), "{p}");
        assert!(p.contains("+2 data/state variation(s) -> ONE data-driven component"), "{p}");
        // 2. Parent background icon deduplicated out of modal assets, keeping modal-specific icon
        assert!(p.contains("ic_modal_close.svg"), "{p}");
        assert!(p.contains("plus 1 shared/background asset(s) reused from parent Screen"), "{p}");
        // 3. Distinct data_condition emitted on mod-exp, duplicate trigger suppressed on mod-empty
        assert!(p.contains("- data_condition: Khi addon.status === EXPIRED"), "{p}");
        assert_eq!(p.matches("Khi bấm nút Xem chi tiết").count(), 1, "duplicate parent trigger must not repeat on sub-state:\n{p}");
        // 4. Compact ir_if_needed used when state_diff_vs_base succeeded
        assert!(p.contains("- ir_if_needed:"), "{p}");
        // 5. Data-Driven Component / Modal Variations rule emitted
        assert!(p.contains("Data-Driven Component / Modal Variations:"), "{p}");
        assert!(p.contains("NEVER duplicate the parent screen behind it"), "{p}");
    }

    #[test]
    fn read_doc_source_handles_markdown_structured_api_and_corrupt_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let md_path = tmp.path().join("spec.md");
        std::fs::write(&md_path, "# Nghiep vu\nNoi dung TLNV").unwrap();

        let json_path = tmp.path().join("openapi.json");
        std::fs::write(&json_path, r#"{"openapi":"3.0.0"}"#).unwrap();

        let bad_pdf_path = tmp.path().join("broken.pdf");
        std::fs::write(&bad_pdf_path, b"not a valid pdf").unwrap();

        assert_eq!(
            read_doc_source(&md_path, false),
            DocReadResult::Text("# Nghiep vu\nNoi dung TLNV".into())
        );
        assert_eq!(read_doc_source(&json_path, false), DocReadResult::Unreadable);
        assert_eq!(
            read_doc_source(&json_path, true),
            DocReadResult::Text(r#"{"openapi":"3.0.0"}"#.into())
        );
        assert_eq!(read_doc_source(&bad_pdf_path, true), DocReadResult::Unreadable);
        assert_eq!(
            read_doc_source(&tmp.path().join("missing.pdf"), true),
            DocReadResult::Unreadable
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn extract_pdf_as_text_reads_text_and_detects_blank_pdf() {
        let tmp = tempfile::tempdir().unwrap();
        let text_pdf = tmp.path().join("api-spec.pdf");
        let blank_pdf = tmp.path().join("scanned-empty.pdf");

        let create_pdf = |dest: &Path, text: &str| {
            let script = r#"
ObjC.import("Foundation");
ObjC.import("AppKit");
function run(argv) {
  const tv = $.NSTextView.alloc.initWithFrame($.NSMakeRect(0, 0, 400, 200));
  tv.setString($(argv[1] || ""));
  const data = tv.dataWithPDFInsideRect($.NSMakeRect(0, 0, 400, 200));
  data.writeToFileAtomically($(argv[0]), true);
}
"#;
            let out = std::process::Command::new("osascript")
                .args(["-l", "JavaScript", "-e", script, &path_str(dest), text])
                .output()
                .expect("osascript should create test pdf");
            assert!(
                out.status.success(),
                "osascript failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };

        create_pdf(&text_pdf, "GET /v1/packages Danh sach goi cuoc");
        create_pdf(&blank_pdf, "   ");

        let extracted = extract_pdf_as_text(&text_pdf).expect("should extract PDF text");
        assert!(extracted.contains("--- Trang 1 ---"), "{extracted}");
        assert!(extracted.contains("GET /v1/packages"), "{extracted}");
        assert_eq!(read_doc_source(&blank_pdf, true), DocReadResult::ScannedEmpty);
    }

    #[test]
    fn build_agent_prompt_includes_shared_screen_group_notes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task_id = "feat-group-note";
        std::fs::create_dir_all(dir.join(task_id).join("screens").join("scr-main")).unwrap();

        let task = json!({
            "id": task_id,
            "title": "Quản lý gói",
            "repoPath": "/repo",
            "tlnvFiles": [],
            "apiFiles": [],
            "screenGroupNotes": {
                "quản lý gói": "Chỉ OWNER và ADMIN được xem lịch sử thanh toán"
            },
            "screens": [
                {
                    "id": "scr-main",
                    "name": "Màn hình: Quản lý gói",
                    "screenName": "Quản lý gói",
                    "frameRole": "screen",
                    "routeHint": "/oa/packages",
                    "included": true,
                    "meta": { "width": 1440, "height": 900 }
                }
            ]
        });

        let p = build_agent_prompt(dir, &task, "", None).unwrap();
        assert!(
            p.contains("- screen_notes (shared across all frames of this screen): Chỉ OWNER và ADMIN được xem lịch sử thanh toán"),
            "{p}"
        );
    }
}
