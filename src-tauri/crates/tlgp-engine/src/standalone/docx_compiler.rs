//! Native Rust TLGP Word (`.docx`) compiler.
//!
//! Zero `python-docx` / `Pillow` dependency: fills the embedded team template
//! (`assets/tlgp_template/`, unpacked from `CMS_OA_MTYCTD_ Quản lý nhân sự.docx`) — cover page,
//! change log, TOC, signature page, sections 1–2, headers/footers and styles stay exactly as in
//! the template — and writes the generated "1.4.1" feature block (Heading 3/4/5 with explicit
//! numbers, full-width PNGs, 7-column UI tables and 2-column interaction tables) in the same
//! paragraph/table formatting the template uses.

use crate::gdocs_push::builder::{collect_dfs_components, parse_bool};
use crate::gdocs_push::util::{format_prefixed_title, strip_leading_numbering, INTERACTION_HEADERS, UI_HEADERS};
use anyhow::{anyhow, Result};
use chrono::Datelike;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_UNITS_WARN: usize = 20;

static DIGITS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+").unwrap());


fn value_as_str(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(other) => other.to_string(),
    }
}

pub fn validate_spec(spec: &Value) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let Some(nodes) = spec.get("nodes").and_then(Value::as_array) else {
        errors.push("spec.json không có danh sách nodes.".to_string());
        return (errors, warnings);
    };
    if nodes.is_empty() {
        errors.push("spec.json không có danh sách nodes.".to_string());
        return (errors, warnings);
    }

    let root_id = spec
        .get("rootId")
        .and_then(|v| if v.is_null() { None } else { Some(value_as_str(Some(v))) })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "root".to_string());

    let mut nodes_map: HashMap<String, &Value> = HashMap::new();
    for n in nodes {
        if n.is_object() {
            if let Some(id_v) = n.get("id").filter(|v| !v.is_null()) {
                nodes_map.insert(value_as_str(Some(id_v)), n);
            }
        }
    }
    let Some(root) = nodes_map.get(&root_id) else {
        errors.push(format!("Thiếu node gốc '{root_id}'."));
        return (errors, warnings);
    };

    let screen_lbl = {
        let l = value_as_str(root.get("label"));
        if l.is_empty() { root_id.clone() } else { l }
    };

    for n in nodes {
        if !n.is_object() {
            continue;
        }
        let nid = value_as_str(n.get("id"));
        let lbl = value_as_str(n.get("label"));
        let ct = value_as_str(n.get("controlType"));
        let desc = value_as_str(n.get("description"));
        let kids_len = n
            .get("childrenIds")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        let disp = if lbl.is_empty() { nid.as_str() } else { lbl.as_str() };

        if lbl.contains("[TODO:") {
            errors.push(format!("[{screen_lbl}] Node '{nid}' còn placeholder TODO ở Tên."));
        }
        if ct.contains("[TODO:") {
            errors.push(format!(
                "[{screen_lbl}] Node '{disp}' còn placeholder TODO ở Loại Control."
            ));
        }
        if desc.contains("[TODO:") {
            errors.push(format!(
                "[{screen_lbl}] Node '{disp}' còn placeholder TODO ở Mô tả."
            ));
        }
        if kids_len > MAX_UNITS_WARN {
            warnings.push(format!(
                "[{screen_lbl}] '{disp}' có {kids_len} đơn vị (> {MAX_UNITS_WARN}) — nên cân nhắc tách thành Component con."
            ));
        }
    }

    (errors, warnings)
}

/// `sectionPrefix` → number of the module heading (Heading 3) inside the template.
/// `1.4` (default) → `1.4.1`; an explicit 3-part prefix such as `1.4.3` is used as-is.
fn module_number_from_prefix(prefix: &str) -> String {
    let nums: Vec<u32> = DIGITS_RE
        .find_iter(prefix)
        .filter_map(|m| m.as_str().parse::<u32>().ok())
        .filter(|&n| n > 0)
        .collect();
    match nums.as_slice() {
        [] => "1.4.1".to_string(),
        [a] => format!("{a}.4.1"),
        [a, b] => format!("{a}.{b}.1"),
        [a, b, c, ..] => format!("{a}.{b}.{c}"),
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Strip illegal XML 1.0 control characters (keep tab, LF, CR)
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Embedded TLGP template (`assets/tlgp_template/`).
//
// Unpacked from the team's reference file `CMS_OA_MTYCTD_ Quản lý nhân sự.docx`: cover page,
// change log, TOC, signature page, sections 1–2, headers/footers, styles and numbering are kept
// byte-for-byte. Only the sample feature block under "1.4 Chi tiết các chức năng yêu cầu" was
// replaced by the `{{KOUNTER_TLGP_FEATURES}}` marker, plus these markers:
//   `{{KOUNTER_COVER_TITLE}}` (was `<<TÊN CHỨC NĂNG>>`), `{{KOUNTER_YEAR}}` (cover year),
//   `{{KOUNTER_TOC_MODULE}}` (static TOC line of the module heading).
// The Google Docs round-trip `customXML` part and unused sample images were dropped, and
// `w:updateFields` was added to `settings.xml` so Word refreshes the TOC page numbers on open.
// ---------------------------------------------------------------------------

macro_rules! tpl_part {
    ($p:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/tlgp_template/", $p))
    };
}

/// Template parts copied verbatim into every generated `.docx`.
const TEMPLATE_STATIC_PARTS: &[(&str, &[u8])] = &[
    ("[Content_Types].xml", tpl_part!("[Content_Types].xml")),
    ("_rels/.rels", tpl_part!("_rels/.rels")),
    ("word/fontTable.xml", tpl_part!("word/fontTable.xml")),
    ("word/footer1.xml", tpl_part!("word/footer1.xml")),
    ("word/footer2.xml", tpl_part!("word/footer2.xml")),
    ("word/header1.xml", tpl_part!("word/header1.xml")),
    ("word/header2.xml", tpl_part!("word/header2.xml")),
    ("word/header3.xml", tpl_part!("word/header3.xml")),
    ("word/numbering.xml", tpl_part!("word/numbering.xml")),
    ("word/settings.xml", tpl_part!("word/settings.xml")),
    ("word/styles.xml", tpl_part!("word/styles.xml")),
    ("word/theme/theme1.xml", tpl_part!("word/theme/theme1.xml")),
];
const TEMPLATE_MEDIA_PARTS: &[(&str, &[u8])] = &[("word/media/image2.png", tpl_part!("word/media/image2.png"))];
const TEMPLATE_DOCUMENT_XML: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/tlgp_template/word/document.xml"
));
const TEMPLATE_DOCUMENT_RELS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/tlgp_template/word/_rels/document.xml.rels"
));

const MARKER_FEATURES: &str = "<w:p><w:r><w:t>{{KOUNTER_TLGP_FEATURES}}</w:t></w:r></w:p>";
const MARKER_COVER_TITLE: &str = "{{KOUNTER_COVER_TITLE}}";
const MARKER_YEAR: &str = "{{KOUNTER_YEAR}}";
const MARKER_TOC_MODULE: &str = "{{KOUNTER_TOC_MODULE}}";
/// Bookmark the template's static TOC line already links to (`w:hyperlink w:anchor`).
const TOC_MODULE_ANCHOR: &str = "_heading=h.qrchv45p3dbo";

// Exact column widths (twips) of the template tables (`tblW` = 9320).
const UI_WIDTHS_TWIPS: [u32; 7] = [680, 1880, 1200, 960, 1080, 960, 2560];
const INTER_WIDTHS_TWIPS: [u32; 2] = [3510, 5810];
const TABLE_WIDTH_TWIPS: u32 = 9320;

// Image box of the template: full text width (6.47") and at most 8.2" tall.
const IMG_MAX_W_EMU: f64 = 5_914_080.0;
const IMG_MAX_H_EMU: f64 = 7_498_080.0;

/// Paragraph properties shared by every body line of the feature block in the template.
const BODY_PPR: &str = r#"<w:pPr><w:tabs><w:tab w:val="left" w:leader="none" w:pos="792"/></w:tabs><w:spacing w:after="60" w:before="40" w:lineRule="auto"/><w:ind w:left="0"/><w:rPr/></w:pPr>"#;
const TAB_792: &str = r#"<w:tabs><w:tab w:val="left" w:leader="none" w:pos="792"/></w:tabs>"#;
const CELL_BORDERS: &str = r#"<w:tcBorders><w:top w:color="7f7f7f" w:space="0" w:sz="6" w:val="single"/><w:left w:color="7f7f7f" w:space="0" w:sz="6" w:val="single"/><w:bottom w:color="7f7f7f" w:space="0" w:sz="6" w:val="single"/><w:right w:color="7f7f7f" w:space="0" w:sz="6" w:val="single"/></w:tcBorders>"#;
const CELL_MARGINS: &str = r#"<w:tcMar><w:top w:w="90.0" w:type="dxa"/><w:left w:w="110.0" w:type="dxa"/><w:bottom w:w="90.0" w:type="dxa"/><w:right w:w="110.0" w:type="dxa"/></w:tcMar>"#;

/// Text runs exactly like the template: inherited font, `w:rtl=0`, optional bold/italic/grey/size.
#[derive(Clone, Copy, Default)]
struct RunFmt {
    bold: bool,
    italic: bool,
    grey: bool,
    /// Half-points (`w:sz`), `None` = inherit the paragraph style.
    size: Option<u32>,
}

fn rpr_inner(f: RunFmt) -> String {
    let mut out = String::new();
    if f.bold {
        out.push_str(r#"<w:b w:val="1"/><w:bCs w:val="1"/>"#);
    }
    if f.italic {
        out.push_str(r#"<w:i w:val="1"/><w:iCs w:val="1"/>"#);
    }
    if f.grey {
        out.push_str(r#"<w:color w:val="666666"/>"#);
    }
    if let Some(sz) = f.size {
        out.push_str(&format!(r#"<w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/>"#));
    }
    out
}

fn push_run_xml(out: &mut String, text: &str, f: RunFmt) {
    let clean = text.replace("\r\n", "\n").replace('\r', "\n");
    out.push_str("<w:r><w:rPr>");
    out.push_str(&rpr_inner(f));
    out.push_str(r#"<w:rtl w:val="0"/></w:rPr>"#);
    for (idx, line) in clean.split('\n').enumerate() {
        if idx > 0 {
            out.push_str("<w:br/>");
        }
        out.push_str(r#"<w:t xml:space="preserve">"#);
        out.push_str(&xml_escape(line));
        out.push_str("</w:t>");
    }
    out.push_str("</w:r>");
}

struct MediaEntry {
    rel_id: String,
    zip_path: String,
    bytes: Vec<u8>,
}

struct DocxBuilder {
    body_xml: String,
    media: Vec<MediaEntry>,
    table_count: usize,
    next_drawing_id: u32,
    next_bookmark_id: u32,
    /// e.g. `1.4.1` — prefix of every Heading 4/5 number below the module heading.
    module_number: String,
    module_title: String,
    section_idx: u32,
    sub_idx: u32,
}

impl DocxBuilder {
    fn new(section_prefix: &str) -> Self {
        Self {
            body_xml: String::with_capacity(32_768),
            media: Vec::new(),
            table_count: 0,
            // Template ids stay below 100; keep generated ids clear of them.
            next_drawing_id: 1000,
            next_bookmark_id: 9000,
            module_number: module_number_from_prefix(section_prefix),
            module_title: String::new(),
            section_idx: 0,
            sub_idx: 0,
        }
    }

    fn push_heading(&mut self, style: &str, spacing: &str, ind: &str, size: u32, text: &str, bookmark: Option<&str>) {
        self.body_xml.push_str("<w:p><w:pPr>");
        self.body_xml.push_str(&format!(r#"<w:pStyle w:val="{style}"/>"#));
        self.body_xml.push_str(TAB_792);
        self.body_xml.push_str(spacing);
        self.body_xml.push_str(ind);
        self.body_xml.push_str(&format!(
            r#"<w:rPr><w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr></w:pPr>"#
        ));
        if let Some(name) = bookmark {
            let id = self.next_bookmark_id;
            self.next_bookmark_id += 1;
            self.body_xml.push_str(&format!(
                r#"<w:bookmarkStart w:colFirst="0" w:colLast="0" w:name="{}" w:id="{id}"/><w:bookmarkEnd w:id="{id}"/>"#,
                xml_escape(name)
            ));
        }
        push_run_xml(&mut self.body_xml, text, RunFmt { size: Some(size), ..Default::default() });
        self.body_xml.push_str("</w:p>");
    }

    /// Heading 3 `1.4.1 <Phân hệ>` (14pt+1, 12pt before / 6pt after).
    fn add_module_heading(&mut self, title: &str) {
        let clean = strip_leading_numbering(title);
        self.module_title = clean.clone();
        let text = format!("{} {}", self.module_number, clean);
        self.push_heading(
            "Heading3",
            r#"<w:spacing w:after="120" w:before="240" w:lineRule="auto"/>"#,
            r#"<w:ind w:left="0"/>"#,
            30,
            &text,
            Some(TOC_MODULE_ANCHOR),
        );
    }

    /// Heading 4 `1.4.1.N <Component/Màn hình …>`.
    fn add_section_heading(&mut self, title: &str) {
        self.section_idx += 1;
        self.sub_idx = 0;
        let text = format!("{}.{} {}", self.module_number, self.section_idx, strip_leading_numbering(title));
        self.push_heading(
            "Heading4",
            r#"<w:spacing w:after="80" w:lineRule="auto"/>"#,
            r#"<w:ind w:left="0"/>"#,
            28,
            &text,
            None,
        );
    }

    /// Heading 5 `1.4.1.N.k <label>:`.
    fn add_sub_heading(&mut self, label: &str) {
        self.sub_idx += 1;
        let text = format!(
            "{}.{}.{} {}:",
            self.module_number,
            self.section_idx,
            self.sub_idx,
            label.trim_end_matches(':')
        );
        self.push_heading(
            "Heading5",
            r#"<w:spacing w:after="80" w:before="160" w:lineRule="auto"/>"#,
            r#"<w:ind w:left="0" w:firstLine="0"/>"#,
            28,
            &text,
            None,
        );
    }

    /// `**Vai trò nghiệp vụ:** value` line.
    fn add_labeled_para(&mut self, label_txt: &str, val_txt: &str) {
        self.body_xml.push_str("<w:p>");
        self.body_xml.push_str(BODY_PPR);
        push_run_xml(&mut self.body_xml, label_txt.trim_end(), RunFmt { bold: true, ..Default::default() });
        push_run_xml(&mut self.body_xml, &format!(" {}", val_txt.trim()), RunFmt::default());
        self.body_xml.push_str("</w:p>");
    }

    /// Italic grey 11pt note line, e.g. `(Không có luồng sự kiện tương tác)`.
    fn add_note_line(&mut self, txt: &str) {
        let f = RunFmt { italic: true, grey: true, size: Some(22), ..Default::default() };
        self.body_xml.push_str("<w:p><w:pPr>");
        self.body_xml.push_str(TAB_792);
        self.body_xml.push_str(r#"<w:spacing w:after="60" w:before="40" w:lineRule="auto"/><w:ind w:left="0"/><w:rPr>"#);
        self.body_xml.push_str(&rpr_inner(f));
        self.body_xml.push_str("</w:rPr></w:pPr>");
        push_run_xml(&mut self.body_xml, txt, f);
        self.body_xml.push_str("</w:p>");
    }

    fn add_empty_para(&mut self) {
        self.body_xml.push_str("<w:p>");
        self.body_xml.push_str(BODY_PPR);
        self.body_xml.push_str(r#"<w:r><w:rPr><w:rtl w:val="0"/></w:rPr></w:r></w:p>"#);
    }

    /// Left-aligned inline PNG at full text width (like the template), capped at 8.2" tall.
    fn add_image(&mut self, img_path: &Path) -> Result<()> {
        let bytes = std::fs::read(img_path)?;
        let (iw, ih) = read_png_dimensions(&bytes)
            .or_else(|| image::open(img_path).ok().map(|im| (im.width(), im.height())))
            .unwrap_or((1200, 720));
        let aspect = (ih.max(1) as f64) / (iw.max(1) as f64);
        let mut w = IMG_MAX_W_EMU;
        let mut h = w * aspect;
        if h > IMG_MAX_H_EMU {
            h = IMG_MAX_H_EMU;
            w = h / aspect;
        }
        let cx = w.round().max(1.0) as u64;
        let cy = h.round().max(1.0) as u64;

        let media_idx = self.media.len() + 1;
        let rel_id = format!("rId{}", 1000 + media_idx);
        let file_name = format!("kounter_image{media_idx}.png");
        let draw_id = self.next_drawing_id;
        self.next_drawing_id += 1;
        self.media.push(MediaEntry {
            rel_id: rel_id.clone(),
            zip_path: format!("word/media/{file_name}"),
            bytes,
        });

        self.body_xml.push_str("<w:p>");
        self.body_xml.push_str(BODY_PPR);
        self.body_xml.push_str("<w:r><w:rPr/><w:drawing>");
        self.body_xml.push_str(&format!(
            r#"<wp:inline distB="114300" distT="114300" distL="114300" distR="114300"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent b="0" l="0" r="0" t="0"/><wp:docPr id="{draw_id}" name="{file_name}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="{file_name}"/><pic:cNvPicPr preferRelativeResize="0"/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel_id}"/><a:srcRect b="0" l="0" r="0" t="0"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"/><a:ln/></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline>"#
        ));
        self.body_xml.push_str("</w:drawing></w:r></w:p>");
        Ok(())
    }

    /// Bordered table exactly like the template (`Table2` = 7-column UI table, `Table3` = 2-column flow).
    fn add_table(&mut self, style_id: &str, headers: &[&str], widths_twips: &[u32], rows: &[Vec<String>], center_data_cols: &[usize]) {
        self.table_count += 1;
        self.body_xml.push_str("<w:tbl><w:tblPr>");
        self.body_xml.push_str(&format!(r#"<w:tblStyle w:val="{style_id}"/>"#));
        self.body_xml.push_str(&format!(r#"<w:tblW w:w="{TABLE_WIDTH_TWIPS}.0" w:type="dxa"/><w:jc w:val="left"/>"#));
        self.body_xml.push_str(r#"<w:tblBorders><w:top w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:left w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:bottom w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:right w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:insideH w:color="000000" w:space="0" w:sz="8" w:val="single"/><w:insideV w:color="000000" w:space="0" w:sz="8" w:val="single"/></w:tblBorders>"#);
        self.body_xml.push_str(r#"<w:tblLayout w:type="fixed"/><w:tblLook w:val="0600"/></w:tblPr><w:tblGrid>"#);
        for &w in widths_twips {
            self.body_xml.push_str(&format!(r#"<w:gridCol w:w="{w}"/>"#));
        }
        self.body_xml.push_str("</w:tblGrid>");

        self.body_xml.push_str(r#"<w:tr><w:trPr><w:cantSplit w:val="0"/><w:tblHeader w:val="0"/></w:trPr>"#);
        for &hdr in headers {
            self.push_cell(hdr, true, true, "f2f2f2");
        }
        self.body_xml.push_str("</w:tr>");

        for row in rows {
            self.body_xml.push_str(r#"<w:tr><w:trPr><w:cantSplit w:val="0"/><w:tblHeader w:val="0"/></w:trPr>"#);
            for (c, val) in row.iter().enumerate() {
                self.push_cell(val, false, center_data_cols.contains(&c), "auto");
            }
            self.body_xml.push_str("</w:tr>");
        }
        self.body_xml.push_str("</w:tbl>");
    }

    fn push_cell(&mut self, text: &str, bold: bool, center: bool, fill: &str) {
        self.body_xml.push_str("<w:tc><w:tcPr>");
        self.body_xml.push_str(CELL_BORDERS);
        self.body_xml.push_str(&format!(r#"<w:shd w:fill="{fill}" w:val="clear"/>"#));
        self.body_xml.push_str(CELL_MARGINS);
        self.body_xml.push_str(r#"<w:vAlign w:val="top"/></w:tcPr><w:p><w:pPr><w:spacing w:after="40" w:before="40" w:line="240" w:lineRule="auto"/><w:ind w:left="0"/>"#);
        if center {
            self.body_xml.push_str(r#"<w:jc w:val="center"/>"#);
        }
        let f = RunFmt { bold, ..Default::default() };
        self.body_xml.push_str("<w:rPr>");
        self.body_xml.push_str(&rpr_inner(f));
        self.body_xml.push_str("</w:rPr></w:pPr>");
        push_run_xml(&mut self.body_xml, text, f);
        self.body_xml.push_str("</w:p></w:tc>");
    }

    fn add_ui_table(&mut self, rows: &[Vec<String>]) {
        self.add_table("Table2", &UI_HEADERS, &UI_WIDTHS_TWIPS, rows, &[0]);
    }

    fn add_interaction_block(&mut self, inters: &[Vec<String>]) {
        self.add_sub_heading("Xử lý luồng sự kiện tương tác");
        if inters.is_empty() {
            self.add_note_line("(Không có luồng sự kiện tương tác)");
        } else {
            self.add_table("Table3", &INTERACTION_HEADERS, &INTER_WIDTHS_TWIPS, inters, &[]);
            self.add_empty_para();
        }
    }

    /// One Heading 4 block: info → screen image + UI table → interaction table.
    #[allow(clippy::too_many_arguments)]
    fn render_block(
        &mut self,
        title: &str,
        description: &str,
        change_summary: &str,
        location: &str,
        image_paths: &[PathBuf],
        ui_rows: Option<&[Vec<String>]>,
        inters: &[Vec<String>],
    ) {
        self.add_section_heading(title);
        self.add_sub_heading("Thông tin chung về chức năng");
        self.add_labeled_para("Vai trò nghiệp vụ:", description);
        if !change_summary.trim().is_empty() {
            self.add_labeled_para("Phạm vi nâng cấp:", change_summary);
        }
        if !location.trim().is_empty() {
            self.add_labeled_para("Vị trí màn hình:", location);
        }

        self.add_sub_heading("Mô tả các thành phần trên màn hình");
        let mut inserted_img = false;
        for p in image_paths {
            if p.is_file() && self.add_image(p).is_ok() {
                inserted_img = true;
            }
        }
        if !inserted_img {
            self.add_note_line("[Placeholder: Input ảnh minh họa màn hình tại đây]");
        }
        if let Some(rows) = ui_rows {
            self.add_empty_para();
            self.add_ui_table(rows);
            self.add_empty_para();
        }
        self.add_interaction_block(inters);
    }

    fn build_docx_bytes(&self) -> Result<Vec<u8>> {
        let doc = TEMPLATE_DOCUMENT_XML;
        if !doc.contains(MARKER_FEATURES) {
            return Err(anyhow!("Mẫu TLGP nhúng sẵn bị hỏng: thiếu vị trí chèn mục 1.4.1."));
        }
        let cover_title = if self.module_title.trim().is_empty() {
            "&lt;&lt;TÊN CHỨC NĂNG&gt;&gt;".to_string()
        } else {
            xml_escape(&self.module_title.to_uppercase())
        };
        let toc_line = xml_escape(&format!("{} {}", self.module_number, self.module_title).trim().to_string());
        let year = chrono::Local::now().year().to_string();
        let document_xml = doc
            .replacen(MARKER_FEATURES, &self.body_xml, 1)
            .replacen(MARKER_COVER_TITLE, &cover_title, 1)
            .replacen(MARKER_YEAR, &year, 1)
            .replacen(MARKER_TOC_MODULE, &toc_line, 1);

        let mut media_rels = String::new();
        for m in &self.media {
            let target = m.zip_path.strip_prefix("word/").unwrap_or(&m.zip_path);
            media_rels.push_str(&format!(
                r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{}"/>"#,
                m.rel_id, target
            ));
        }
        let doc_rels = TEMPLATE_DOCUMENT_RELS.replacen("</Relationships>", &format!("{media_rels}</Relationships>"), 1);

        let mut zip = MiniZipWriter::new();
        for (name, bytes) in TEMPLATE_STATIC_PARTS {
            zip.add_deflated(name, bytes)?;
        }
        zip.add_deflated("word/_rels/document.xml.rels", doc_rels.as_bytes())?;
        zip.add_deflated("word/document.xml", document_xml.as_bytes())?;
        for (name, bytes) in TEMPLATE_MEDIA_PARTS {
            zip.add_stored(name, bytes);
        }
        for m in &self.media {
            // PNG is already zlib-compressed; storing avoids wasted CPU and keeps files valid.
            zip.add_stored(&m.zip_path, &m.bytes);
        }
        Ok(zip.finish())
    }
}

fn yes_no(v: bool) -> String {
    if v { "Có".to_string() } else { "Không".to_string() }
}

fn max_length_cell(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        other => value_as_str(other),
    }
}

fn interaction_rows(v: Option<&Value>) -> Vec<Vec<String>> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|it| it.is_object())
                .filter_map(|it| {
                    let a = value_as_str(it.get("action"));
                    let r = value_as_str(it.get("reaction"));
                    if a.trim().is_empty() && r.trim().is_empty() {
                        None
                    } else {
                        Some(vec![a, r])
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn image_paths(v: Option<&Value>, base_dir: &Path) -> Vec<PathBuf> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|rel| value_as_str(Some(rel)).trim().to_string())
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p = Path::new(&s);
                    if p.is_absolute() { p.to_path_buf() } else { base_dir.join(p) }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn render_spec_section(
    doc: &mut DocxBuilder,
    node: &Value,
    title: &str,
    spec_dir: &Path,
    spec_raw: &Value,
    nodes_map: &HashMap<String, Value>,
    is_screen: bool,
) {
    let node_loc = value_as_str(node.get("screenLocation")).trim().to_string();
    let explicit_loc = if !node_loc.is_empty() {
        node_loc
    } else if is_screen {
        value_as_str(spec_raw.get("screenLocation")).trim().to_string()
    } else {
        String::new()
    };
    let location = if explicit_loc == title { String::new() } else { explicit_loc };

    let ui_rows: Option<Vec<Vec<String>>> = node
        .get("childrenIds")
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty())
        .map(|child_ids| {
            child_ids
                .iter()
                .enumerate()
                .map(|(r_idx, cid_v)| {
                    let cid = value_as_str(Some(cid_v));
                    let ch = nodes_map.get(&cid);
                    let has_kids = ch
                        .and_then(|c| c.get("childrenIds"))
                        .and_then(Value::as_array)
                        .map(|a| !a.is_empty())
                        .unwrap_or(false);
                    let ct = if has_kids {
                        "Component".to_string()
                    } else {
                        value_as_str(ch.and_then(|c| c.get("controlType")))
                    };
                    let lbl = {
                        let s = value_as_str(ch.and_then(|c| c.get("label")));
                        if s.is_empty() { format!("Node {cid}") } else { s }
                    };
                    vec![
                        (r_idx + 1).to_string(),
                        lbl,
                        ct,
                        yes_no(parse_bool(ch.and_then(|c| c.get("required")))),
                        max_length_cell(ch.and_then(|c| c.get("maxLength"))),
                        yes_no(parse_bool(ch.and_then(|c| c.get("editable")))),
                        value_as_str(ch.and_then(|c| c.get("description"))),
                    ]
                })
                .collect()
        });

    doc.render_block(
        title,
        value_as_str(node.get("description")).trim(),
        value_as_str(node.get("changeSummary")).trim(),
        &location,
        &image_paths(node.get("annotatedImages"), spec_dir),
        ui_rows.as_deref(),
        &interaction_rows(node.get("interactions")),
    );
}

fn read_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

struct ZipRecord {
    name: Vec<u8>,
    method: u16,
    crc: u32,
    comp_len: u32,
    uncomp_len: u32,
    local_offset: u32,
}

struct MiniZipWriter {
    buf: Vec<u8>,
    records: Vec<ZipRecord>,
}

impl MiniZipWriter {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(65_536),
            records: Vec::new(),
        }
    }

    fn add_stored(&mut self, name: &str, data: &[u8]) {
        self.write_entry(name, data, data, 0);
    }

    fn add_deflated(&mut self, name: &str, data: &[u8]) -> Result<()> {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)?;
        let compressed = enc.finish()?;
        self.write_entry(name, data, &compressed, 8);
        Ok(())
    }

    fn write_entry(&mut self, name: &str, raw: &[u8], payload: &[u8], method: u16) {
        let crc = crc32fast::hash(raw);
        let name_bytes = name.as_bytes().to_vec();
        let local_offset = self.buf.len() as u32;
        let comp_len = payload.len() as u32;
        let uncomp_len = raw.len() as u32;

        // Local file header
        self.buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed 2.0
        self.buf.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        self.buf.extend_from_slice(&method.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        self.buf.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date (1980-01-01)
        self.buf.extend_from_slice(&crc.to_le_bytes());
        self.buf.extend_from_slice(&comp_len.to_le_bytes());
        self.buf.extend_from_slice(&uncomp_len.to_le_bytes());
        self.buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        self.buf.extend_from_slice(&name_bytes);
        self.buf.extend_from_slice(payload);

        self.records.push(ZipRecord {
            name: name_bytes,
            method,
            crc,
            comp_len,
            uncomp_len,
            local_offset,
        });
    }

    fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.buf.len() as u32;
        for rec in &self.records {
            self.buf.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
            self.buf.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
            self.buf.extend_from_slice(&rec.method.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes());
            self.buf.extend_from_slice(&0x0021u16.to_le_bytes());
            self.buf.extend_from_slice(&rec.crc.to_le_bytes());
            self.buf.extend_from_slice(&rec.comp_len.to_le_bytes());
            self.buf.extend_from_slice(&rec.uncomp_len.to_le_bytes());
            self.buf.extend_from_slice(&(rec.name.len() as u16).to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk start
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.buf.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.buf.extend_from_slice(&rec.local_offset.to_le_bytes());
            self.buf.extend_from_slice(&rec.name);
        }
        let cd_size = (self.buf.len() as u32) - cd_offset;
        let count = self.records.len() as u16;

        // End of central directory
        self.buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&cd_size.to_le_bytes());
        self.buf.extend_from_slice(&cd_offset.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf
    }
}

/// Compile 1+ `spec.json` files into the team TLGP template (`.docx`) natively in Rust.
pub fn compile_specs_to_docx(out_path: &Path, spec_files: &[PathBuf]) -> Result<Value> {
    if spec_files.is_empty() {
        return Ok(json!({
            "valid": false,
            "errors": ["Không có spec.json nào để biên dịch .docx."],
            "warnings": [],
        }));
    }

    let mut loaded: Vec<(PathBuf, Value)> = Vec::with_capacity(spec_files.len());
    let mut all_errors: Vec<String> = Vec::new();
    let mut all_warnings: Vec<String> = Vec::new();

    for sp in spec_files {
        let abs_sp = sp.canonicalize().unwrap_or_else(|_| sp.clone());
        let txt = std::fs::read_to_string(&abs_sp)
            .map_err(|e| anyhow!("Không đọc được spec.json {}: {e}", abs_sp.display()))?;
        let raw: Value = serde_json::from_str(&txt)
            .map_err(|e| anyhow!("spec.json không hợp lệ {}: {e}", abs_sp.display()))?;
        let (errs, warns) = validate_spec(&raw);
        all_errors.extend(errs);
        all_warnings.extend(warns);
        let parent = abs_sp
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        loaded.push((parent, raw));
    }

    if !all_errors.is_empty() {
        return Ok(json!({
            "valid": false,
            "errors": all_errors,
            "warnings": all_warnings,
        }));
    }

    let Some((_, first_spec)) = loaded.first() else {
        return Ok(json!({ "valid": false, "errors": ["Không có spec.json nào để biên dịch .docx."], "warnings": [] }));
    };
    let prefix = value_as_str(first_spec.get("sectionPrefix"));
    let mut doc = DocxBuilder::new(&prefix);
    // "1.4 Chi tiết các chức năng yêu cầu" (Heading 2) already lives in the template.
    let mod_title = {
        let t = value_as_str(first_spec.get("moduleTitle")).trim().to_string();
        if t.is_empty() { "Phân hệ".to_string() } else { t }
    };
    doc.add_module_heading(&mod_title);

    for (spec_dir, spec_raw) in &loaded {
        let (sub_components, screen_node, nodes_map) = collect_dfs_components(spec_raw);
        for comp in sub_components {
            let title = format_prefixed_title(&value_as_str(comp.get("label")), "Component");
            render_spec_section(&mut doc, &comp, &title, spec_dir, spec_raw, &nodes_map, false);
        }
        if let Some(screen) = screen_node {
            let title = format_prefixed_title(&value_as_str(screen.get("label")), "Màn hình");
            render_spec_section(&mut doc, &screen, &title, spec_dir, spec_raw, &nodes_map, true);
        }
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = doc.build_docx_bytes()?;
    std::fs::write(out_path, bytes)?;
    let abs_out = out_path.canonicalize().unwrap_or_else(|_| out_path.to_path_buf());

    Ok(json!({
        "valid": true,
        "output_path": abs_out.to_string_lossy().to_string(),
        "screens": loaded.len(),
        "tables": doc.table_count,
        "warnings": all_warnings,
        "engine": "rust",
    }))
}

/// Compile `auto_gen` `processed_sections` directly into the team TLGP template (`.docx`).
pub fn compile_processed_sections_to_docx(
    module_title: &str,
    sections: &[Value],
    out_dir: &Path,
    docx_path: &Path,
    section_prefix: &str,
) -> Result<()> {
    let mut doc = DocxBuilder::new(section_prefix);
    doc.add_module_heading(module_title);

    for sec in sections {
        let items = sec
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let rows: Vec<Vec<String>> = items
            .iter()
            .enumerate()
            .map(|(r_idx, it)| {
                vec![
                    (r_idx + 1).to_string(),
                    value_as_str(it.get("label")),
                    value_as_str(it.get("controlType")),
                    yes_no(it.get("required").and_then(Value::as_bool).unwrap_or(false)),
                    max_length_cell(it.get("maxLength")),
                    yes_no(it.get("editable").and_then(Value::as_bool).unwrap_or(false)),
                    value_as_str(it.get("description")),
                ]
            })
            .collect();

        doc.render_block(
            &value_as_str(sec.get("title")),
            &value_as_str(sec.get("description")),
            &value_as_str(sec.get("changeSummary")),
            "",
            &image_paths(sec.get("annotatedImages"), out_dir),
            Some(&rows),
            &interaction_rows(sec.get("interactions")),
        );
    }

    if let Some(parent) = docx_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = doc.build_docx_bytes()?;
    std::fs::write(docx_path, bytes)?;
    Ok(())
}
