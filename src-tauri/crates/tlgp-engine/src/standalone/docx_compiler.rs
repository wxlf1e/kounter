//! Native Rust TLGP 2 Word (`.docx`) Compiler (1:1 port of `cmd_compile` in `tlgp_standalone_engine.py`).
//!
//! Zero `python-docx` / `Pillow` dependency: builds a standards-compliant OOXML `.docx`
//! archive directly using `flate2` + `crc32fast` + `image`, matching Viettel OA TLGP 2
//! A4 margins, Times New Roman styles, multilevel heading numbering, centered DrawingML PNGs,
//! 7-column UI tables, and 2-column interaction tables.

use crate::gdocs_push::builder::{collect_dfs_components, parse_bool};
use crate::gdocs_push::util::{format_prefixed_title, strip_leading_numbering, INTERACTION_HEADERS, UI_HEADERS};
use anyhow::{anyhow, Result};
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

// Exact column widths matching `tlgp_standalone_engine.py`: Inches * 1440 twips
const UI_WIDTHS_TWIPS: [u32; 7] = [648, 1944, 1224, 936, 1080, 936, 2779];
const INTER_WIDTHS_TWIPS: [u32; 2] = [3600, 5947];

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

fn parse_section_prefix_starts(prefix: &str) -> [u32; 5] {
    let nums: Vec<u32> = DIGITS_RE
        .find_iter(prefix)
        .filter_map(|m| m.as_str().parse::<u32>().ok())
        .filter(|&n| n > 0)
        .collect();
    let mut starts = [1, 4, 1, 1, 1];
    if let Some(&n0) = nums.first() {
        starts[0] = n0;
    }
    if let Some(&n1) = nums.get(1) {
        starts[1] = n1;
    }
    if let Some(&n2) = nums.get(2) {
        starts[2] = n2;
    }
    starts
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

fn push_run_xml(out: &mut String, text: &str, size_pt: f64, bold: bool, italic: bool, hex_rgb: &str) {
    let sz_half_pt = (size_pt * 2.0).round() as u32;
    let clean = text.replace("\r\n", "\n").replace('\r', "\n");
    out.push_str("<w:r><w:rPr>");
    out.push_str(r#"<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman" w:eastAsia="Times New Roman"/>"#);
    if bold {
        out.push_str("<w:b/>");
    }
    if italic {
        out.push_str("<w:i/>");
    }
    out.push_str(&format!(r#"<w:color w:val="{hex_rgb}"/>"#));
    out.push_str(&format!(r#"<w:sz w:val="{sz_half_pt}"/><w:szCs w:val="{sz_half_pt}"/>"#));
    out.push_str("</w:rPr>");

    let lines: Vec<&str> = clean.split('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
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
}

impl DocxBuilder {
    fn new() -> Self {
        Self {
            body_xml: String::with_capacity(32_768),
            media: Vec::new(),
            table_count: 0,
            next_drawing_id: 1,
        }
    }

    fn add_heading(&mut self, text: &str, level: u8, pt_size: f64) {
        let lvl = level.clamp(1, 5);
        let ilvl = lvl.saturating_sub(1);
        let before_twips = if lvl <= 4 { 200 } else { 120 }; // 10pt or 6pt
        let after_twips = 80; // 4pt
        self.body_xml.push_str("<w:p><w:pPr>");
        self.body_xml.push_str(&format!(r#"<w:pStyle w:val="Heading{lvl}"/>"#));
        self.body_xml.push_str("<w:keepNext/>");
        self.body_xml.push_str(&format!(
            r#"<w:numPr><w:ilvl w:val="{ilvl}"/><w:numId w:val="99"/></w:numPr>"#
        ));
        self.body_xml.push_str(&format!(
            r#"<w:spacing w:before="{before_twips}" w:after="{after_twips}"/>"#
        ));
        self.body_xml.push_str("</w:pPr>");
        let clean = strip_leading_numbering(text);
        push_run_xml(&mut self.body_xml, &clean, pt_size, true, false, "000000");
        self.body_xml.push_str("</w:p>");
    }

    fn add_labeled_para(&mut self, label_txt: &str, val_txt: &str) {
        self.body_xml.push_str(r#"<w:p><w:pPr><w:spacing w:before="40" w:after="80"/></w:pPr>"#);
        push_run_xml(&mut self.body_xml, label_txt, 12.0, true, false, "000000");
        push_run_xml(&mut self.body_xml, val_txt, 12.0, false, false, "000000");
        self.body_xml.push_str("</w:p>");
    }

    fn add_plain_line(&mut self, txt: &str, size_pt: f64, italic: bool, hex_rgb: &str) {
        self.body_xml.push_str(r#"<w:p><w:pPr><w:spacing w:before="20" w:after="60"/></w:pPr>"#);
        push_run_xml(&mut self.body_xml, txt, size_pt, false, italic, hex_rgb);
        self.body_xml.push_str("</w:p>");
    }

    fn add_centered_png(&mut self, img_path: &Path) -> Result<()> {
        let bytes = std::fs::read(img_path)?;
        let (iw, ih) = read_png_dimensions(&bytes).or_else(|| {
            image::open(img_path).ok().map(|im| (im.width(), im.height()))
        }).unwrap_or((1200, 720));

        let max_w_in = 6.5_f64;
        let max_h_in = 8.2_f64;
        let aspect = (ih as f64) / (iw.max(1) as f64);
        let target_w_in = max_w_in.min(max_h_in / aspect.max(0.01));
        let target_h_in = target_w_in * aspect;

        let cx = (target_w_in * 914_400.0).round().max(1.0) as u64;
        let cy = (target_h_in * 914_400.0).round().max(1.0) as u64;

        let media_idx = self.media.len() + 1;
        let rel_id = format!("rId{}", 10 + media_idx);
        let zip_path = format!("word/media/image{media_idx}.png");
        let draw_id = self.next_drawing_id;
        self.next_drawing_id += 1;

        self.media.push(MediaEntry {
            rel_id: rel_id.clone(),
            zip_path,
            bytes,
        });

        self.body_xml.push_str(
            r#"<w:p><w:pPr><w:jc w:val="center"/><w:spacing w:before="80" w:after="120"/></w:pPr><w:r><w:drawing>"#,
        );
        self.body_xml.push_str(&format!(
            r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{draw_id}" name="Picture {draw_id}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{draw_id}" name="image{media_idx}.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel_id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline>"#
        ));
        self.body_xml.push_str("</w:drawing></w:r></w:p>");
        Ok(())
    }

    fn add_table(
        &mut self,
        headers: &[&str],
        widths_twips: &[u32],
        rows: &[Vec<String>],
        center_data_cols: &[usize],
    ) {
        self.table_count += 1;
        let total_w: u32 = widths_twips.iter().sum();
        self.body_xml.push_str("<w:tbl><w:tblPr>");
        self.body_xml.push_str(r#"<w:tblStyle w:val="TableGrid"/>"#);
        self.body_xml.push_str(&format!(r#"<w:tblW w:w="{total_w}" w:type="dxa"/>"#));
        self.body_xml.push_str(r#"<w:jc w:val="center"/>"#);
        self.body_xml.push_str(
            r#"<w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/><w:left w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/><w:right w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="7F7F7F"/></w:tblBorders>"#,
        );
        self.body_xml.push_str(r#"<w:tblLayout w:type="fixed"/>"#);
        self.body_xml.push_str("</w:tblPr><w:tblGrid>");
        for &w in widths_twips {
            self.body_xml.push_str(&format!(r#"<w:gridCol w:w="{w}"/>"#));
        }
        self.body_xml.push_str("</w:tblGrid>");

        // Header row
        self.body_xml.push_str("<w:tr><w:trPr><w:tblHeader/></w:trPr>");
        for (c, &hdr) in headers.iter().enumerate() {
            let w = widths_twips.get(c).copied().unwrap_or(1000);
            self.push_cell(hdr, w, true, true, Some("F2F2F2"));
        }
        self.body_xml.push_str("</w:tr>");

        // Data rows
        for row in rows {
            self.body_xml.push_str("<w:tr>");
            for (c, val) in row.iter().enumerate() {
                let w = widths_twips.get(c).copied().unwrap_or(1000);
                let center = center_data_cols.contains(&c);
                self.push_cell(val, w, false, center, None);
            }
            self.body_xml.push_str("</w:tr>");
        }
        self.body_xml.push_str("</w:tbl>");
    }

    fn push_cell(&mut self, text: &str, width_twips: u32, bold: bool, center: bool, shade: Option<&str>) {
        self.body_xml.push_str("<w:tc><w:tcPr>");
        self.body_xml.push_str(&format!(r#"<w:tcW w:w="{width_twips}" w:type="dxa"/>"#));
        if let Some(fill) = shade {
            self.body_xml.push_str(&format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{fill}"/>"#));
        }
        self.body_xml.push_str(r#"<w:vAlign w:val="center"/>"#);
        self.body_xml.push_str("</w:tcPr><w:p><w:pPr>");
        self.body_xml.push_str(r#"<w:spacing w:before="40" w:after="40"/>"#);
        if center {
            self.body_xml.push_str(r#"<w:jc w:val="center"/>"#);
        }
        self.body_xml.push_str("</w:pPr>");
        push_run_xml(&mut self.body_xml, text, 11.0, bold, false, "000000");
        self.body_xml.push_str("</w:p></w:tc>");
    }

    fn render_section(
        &mut self,
        node: &Value,
        title: &str,
        spec_dir: &Path,
        spec_raw: &Value,
        nodes_map: &HashMap<String, Value>,
        is_screen: bool,
    ) {
        self.add_heading(title, 4, 14.0);
        self.add_heading("Thông tin chung về chức năng", 5, 13.0);
        self.add_labeled_para("Vai trò nghiệp vụ: ", value_as_str(node.get("description")).trim());

        let change_summary = value_as_str(node.get("changeSummary")).trim().to_string();
        if !change_summary.is_empty() {
            self.add_labeled_para("Phạm vi nâng cấp: ", &change_summary);
        }

        let node_loc = value_as_str(node.get("screenLocation")).trim().to_string();
        let explicit_loc = if !node_loc.is_empty() {
            node_loc
        } else if is_screen {
            value_as_str(spec_raw.get("screenLocation")).trim().to_string()
        } else {
            String::new()
        };
        if !explicit_loc.is_empty() && explicit_loc != title {
            self.add_labeled_para("Vị trí màn hình: ", &explicit_loc);
        }

        self.add_heading("Mô tả các thành phần trên màn hình", 5, 13.0);
        let mut inserted_img = false;
        if let Some(imgs) = node.get("annotatedImages").and_then(Value::as_array) {
            for rel_img in imgs {
                let rel_s = value_as_str(Some(rel_img)).trim().to_string();
                if rel_s.is_empty() {
                    continue;
                }
                let p = Path::new(&rel_s);
                let img_abs = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    spec_dir.join(p)
                };
                if img_abs.is_file() && self.add_centered_png(&img_abs).is_ok() {
                    inserted_img = true;
                }
            }
        }
        if !inserted_img {
            self.add_plain_line(
                "[Placeholder: Input ảnh minh họa màn hình tại đây]",
                11.0,
                true,
                "666666",
            );
        }

        if let Some(child_ids) = node.get("childrenIds").and_then(Value::as_array) {
            if !child_ids.is_empty() {
                let mut rows: Vec<Vec<String>> = Vec::with_capacity(child_ids.len());
                for (r_idx, cid_v) in child_ids.iter().enumerate() {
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
                    let ml = match ch.and_then(|c| c.get("maxLength")) {
                        None | Some(Value::Null) => String::new(),
                        other => value_as_str(other),
                    };
                    rows.push(vec![
                        (r_idx + 1).to_string(),
                        lbl,
                        ct,
                        if parse_bool(ch.and_then(|c| c.get("required"))) {
                            "Có".to_string()
                        } else {
                            "Không".to_string()
                        },
                        ml,
                        if parse_bool(ch.and_then(|c| c.get("editable"))) {
                            "Có".to_string()
                        } else {
                            "Không".to_string()
                        },
                        value_as_str(ch.and_then(|c| c.get("description"))),
                    ]);
                }
                self.add_table(&UI_HEADERS, &UI_WIDTHS_TWIPS, &rows, &[0, 3, 4, 5]);
            }
        }

        self.add_heading("Xử lý luồng sự kiện tương tác", 5, 13.0);
        let inters: Vec<Vec<String>> = node
            .get("interactions")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|it| {
                        if !it.is_object() {
                            return None;
                        }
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
            .unwrap_or_default();

        if !inters.is_empty() {
            self.add_table(&INTERACTION_HEADERS, &INTER_WIDTHS_TWIPS, &inters, &[]);
        } else {
            self.add_plain_line("(Không có luồng sự kiện tương tác)", 11.0, true, "666666");
        }
    }

    fn build_docx_bytes(&self, starts: [u32; 5]) -> Result<Vec<u8>> {
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
</Types>"#;

        let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

        let mut doc_rels = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
"#,
        );
        for m in &self.media {
            let target = m.zip_path.strip_prefix("word/").unwrap_or(&m.zip_path);
            doc_rels.push_str(&format!(
                "  <Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{}\"/>\n",
                m.rel_id, target
            ));
        }
        doc_rels.push_str("</Relationships>");

        let styles_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults>
    <w:rPrDefault><w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman" w:eastAsia="Times New Roman"/>
      <w:color w:val="000000"/>
      <w:sz w:val="24"/><w:szCs w:val="24"/>
    </w:rPr></w:rPrDefault>
  </w:docDefaults>
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal">
    <w:name w:val="Normal"/>
    <w:rPr>
      <w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman" w:eastAsia="Times New Roman"/>
      <w:color w:val="000000"/>
      <w:sz w:val="24"/><w:szCs w:val="24"/>
    </w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="34"/><w:szCs w:val="34"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="30"/><w:szCs w:val="30"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading4"><w:name w:val="heading 4"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="3"/></w:pPr><w:rPr><w:b/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading5"><w:name w:val="heading 5"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="4"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style>
  <w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/></w:style>
</w:styles>"#;

        let numbering_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:abstractNum w:abstractNumId="99">
    <w:multiLevelType w:val="multilevel"/>
    <w:lvl w:ilvl="0"><w:start w:val="{}"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="432" w:hanging="432"/></w:pPr></w:lvl>
    <w:lvl w:ilvl="1"><w:start w:val="{}"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="576" w:hanging="576"/></w:pPr></w:lvl>
    <w:lvl w:ilvl="2"><w:start w:val="{}"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="720"/></w:pPr></w:lvl>
    <w:lvl w:ilvl="3"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3.%4"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="864" w:hanging="864"/></w:pPr></w:lvl>
    <w:lvl w:ilvl="4"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2.%3.%4.%5"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="0" w:firstLine="0"/></w:pPr></w:lvl>
  </w:abstractNum>
  <w:num w:numId="99"><w:abstractNumId w:val="99"/></w:num>
</w:numbering>"#,
            starts[0], starts[1], starts[2]
        );

        let document_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>{}<w:sectPr><w:pgSz w:w="11909" w:h="16834"/><w:pgMar w:top="1152" w:right="1181" w:bottom="1152" w:left="1181" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body>
</w:document>"#,
            self.body_xml
        );

        let mut zip = MiniZipWriter::new();
        zip.add_deflated("[Content_Types].xml", content_types.as_bytes())?;
        zip.add_deflated("_rels/.rels", root_rels.as_bytes())?;
        zip.add_deflated("word/_rels/document.xml.rels", doc_rels.as_bytes())?;
        zip.add_deflated("word/styles.xml", styles_xml.as_bytes())?;
        zip.add_deflated("word/numbering.xml", numbering_xml.as_bytes())?;
        zip.add_deflated("word/document.xml", document_xml.as_bytes())?;
        for m in &self.media {
            // PNG is already zlib-compressed; storing avoids wasted CPU and keeps files valid.
            zip.add_stored(&m.zip_path, &m.bytes);
        }
        Ok(zip.finish())
    }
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

/// Compile 1+ `spec.json` files into a Viettel OA TLGP 2 `.docx` file natively in Rust.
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

    let first_spec = &loaded[0].1;
    let prefix = {
        let p = value_as_str(first_spec.get("sectionPrefix"));
        if p.trim().is_empty() { "1.4".to_string() } else { p }
    };
    let starts = parse_section_prefix_starts(&prefix);

    let mut doc = DocxBuilder::new();
    let sec_title = value_as_str(first_spec.get("sectionTitle")).trim().to_string();
    let mod_title = value_as_str(first_spec.get("moduleTitle")).trim().to_string();
    if !sec_title.is_empty() {
        doc.add_heading(&sec_title, 2, 16.0);
    }
    if !mod_title.is_empty() {
        doc.add_heading(&mod_title, 3, 15.0);
    }

    for (spec_dir, spec_raw) in &loaded {
        let (sub_components, screen_node, nodes_map) = collect_dfs_components(spec_raw);
        for comp in sub_components {
            let title = format_prefixed_title(&value_as_str(comp.get("label")), "Component");
            doc.render_section(&comp, &title, spec_dir, spec_raw, &nodes_map, false);
        }
        if let Some(screen) = screen_node {
            let title = format_prefixed_title(&value_as_str(screen.get("label")), "Màn hình");
            doc.render_section(&screen, &title, spec_dir, spec_raw, &nodes_map, true);
        }
    }

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = doc.build_docx_bytes(starts)?;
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

/// Compile `auto_gen` `processed_sections` directly into a Viettel OA TLGP 2 `.docx`
/// (1:1 match with `tlgp_auto_generate.py::_compile_docx`).
pub fn compile_processed_sections_to_docx(
    module_title: &str,
    sections: &[Value],
    out_dir: &Path,
    docx_path: &Path,
    section_prefix: &str,
) -> Result<()> {
    let starts = parse_section_prefix_starts(if section_prefix.trim().is_empty() {
        "1.4"
    } else {
        section_prefix
    });

    let mut doc = DocxBuilder::new();
    doc.add_heading(module_title, 3, 15.0);

    for sec in sections {
        let title = value_as_str(sec.get("title"));
        let desc = value_as_str(sec.get("description"));
        let change_summary = value_as_str(sec.get("changeSummary"));

        doc.add_heading(&title, 4, 14.0);
        doc.add_heading("Thông tin chung về chức năng", 5, 13.0);
        doc.add_labeled_para("Vai trò nghiệp vụ: ", &desc);
        if !change_summary.is_empty() {
            doc.add_labeled_para("Phạm vi nâng cấp: ", &change_summary);
        }

        doc.add_heading("Mô tả các thành phần trên màn hình", 5, 13.0);
        if let Some(imgs) = sec.get("annotatedImages").and_then(Value::as_array) {
            for rel_v in imgs {
                let rel_s = value_as_str(Some(rel_v));
                if rel_s.is_empty() {
                    continue;
                }
                let img_abs = out_dir.join(&rel_s);
                if img_abs.is_file() {
                    let _ = doc.add_centered_png(&img_abs);
                }
            }
        }

        let items = sec
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut rows: Vec<Vec<String>> = Vec::with_capacity(items.len());
        for (r_idx, it) in items.iter().enumerate() {
            let ml = match it.get("maxLength") {
                None | Some(Value::Null) => String::new(),
                other => value_as_str(other),
            };
            rows.push(vec![
                (r_idx + 1).to_string(),
                value_as_str(it.get("label")),
                value_as_str(it.get("controlType")),
                if it.get("required").and_then(Value::as_bool).unwrap_or(false) {
                    "Có".to_string()
                } else {
                    "Không".to_string()
                },
                ml,
                if it.get("editable").and_then(Value::as_bool).unwrap_or(false) {
                    "Có".to_string()
                } else {
                    "Không".to_string()
                },
                value_as_str(it.get("description")),
            ]);
        }
        doc.add_table(&UI_HEADERS, &UI_WIDTHS_TWIPS, &rows, &[0, 3, 4, 5]);

        doc.add_heading("Xử lý luồng sự kiện tương tác", 5, 13.0);
        let inters: Vec<Vec<String>> = sec
            .get("interactions")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|it| it.is_object())
                    .map(|it| vec![value_as_str(it.get("action")), value_as_str(it.get("reaction"))])
                    .collect()
            })
            .unwrap_or_default();
        if !inters.is_empty() {
            doc.add_table(&INTERACTION_HEADERS, &INTER_WIDTHS_TWIPS, &inters, &[]);
        }
    }

    if let Some(parent) = docx_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = doc.build_docx_bytes(starts)?;
    std::fs::write(docx_path, bytes)?;
    Ok(())
}
