//! The generated `.docx` must be the team TLGP template with the feature block filled in.

use serde_json::json;
use std::io::Read;
use std::path::Path;

/// Minimal reader for the archives `MiniZipWriter` produces (stored / deflate entries).
fn read_zip_entry(bytes: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let mut i = 0usize;
    while i + 30 <= bytes.len() && bytes[i..i + 4] == [0x50, 0x4b, 0x03, 0x04] {
        let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]) as usize;
        let u32_at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
        let method = u16_at(i + 8);
        let comp_len = u32_at(i + 18);
        let name_len = u16_at(i + 26);
        let extra_len = u16_at(i + 28);
        let name = std::str::from_utf8(&bytes[i + 30..i + 30 + name_len]).ok()?;
        let data_start = i + 30 + name_len + extra_len;
        let payload = &bytes[data_start..data_start + comp_len];
        if name == wanted {
            return Some(if method == 8 {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(payload).read_to_end(&mut out).ok()?;
                out
            } else {
                payload.to_vec()
            });
        }
        i = data_start + comp_len;
    }
    None
}

fn write_png(path: &Path, w: u32, h: u32) {
    image::RgbImage::from_pixel(w, h, image::Rgb([240, 240, 240])).save(path).unwrap();
}

#[test]
fn processed_sections_fill_the_embedded_template() {
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path();
    std::fs::create_dir_all(out_dir.join("annotated")).unwrap();
    write_png(&out_dir.join("annotated/popup.png"), 800, 600);

    let sections = vec![
        json!({
            "title": "Component Popup cảnh báo đạt giới hạn",
            "description": "Cảnh báo quản trị viên khi chạm trần hạn mức.",
            "changeSummary": "",
            "annotatedImages": ["annotated/popup.png"],
            "items": [
                { "label": "Biểu tượng cảnh báo", "controlType": "Image", "required": false, "editable": false,
                  "description": "[Thêm mới] Hiển thị biểu tượng cảnh báo." },
                { "label": "Nút đóng", "controlType": "Button", "maxLength": 20, "required": true, "editable": true,
                  "description": "Đóng popup <X> & hủy" }
            ],
            "interactions": [ { "action": "Nhấn Thêm nhân sự", "reaction": "Mở popup" } ]
        }),
        json!({
            "title": "Màn hình Quản lý danh sách nhân sự",
            "description": "Màn hình quản lý nhân sự.",
            "changeSummary": "Bổ sung hạn mức danh thiếp số.",
            "items": [],
            "interactions": []
        }),
    ];

    let docx = out_dir.join("TLGP.docx");
    tlgp_engine::standalone::docx_compiler::compile_processed_sections_to_docx(
        "Quản lý nhân sự",
        &sections,
        out_dir,
        &docx,
        "1.4",
    )
    .unwrap();
    let bytes = std::fs::read(&docx).unwrap();
    if let Ok(dump) = std::env::var("KOUNTER_TLGP_DOCX_DUMP") {
        std::fs::write(dump, &bytes).unwrap();
    }

    let doc = String::from_utf8(read_zip_entry(&bytes, "word/document.xml").unwrap()).unwrap();
    // Template front matter is kept verbatim.
    for kept in [
        "TÀI LIỆU MÔ TẢ YÊU CẦU",
        "BẢNG GHI NHẬN THAY ĐỔI",
        "MỤC LỤC",
        "TRANG KÝ",
        "YÊU CẦU THAY ĐỔI",
        "Chi tiết các nghiệp vụ ảnh hưởng",
        "GIẢI PHÁP CHO KIỂM SOÁT",
    ] {
        assert!(doc.contains(kept), "template text missing: {kept}");
    }
    assert!(!doc.contains("{{KOUNTER_"), "unreplaced template marker");
    assert!(doc.contains("QUẢN LÝ NHÂN SỰ"), "cover title not filled");
    assert!(doc.contains(">1.4.1 Quản lý nhân sự</w:t>"), "TOC/module heading missing");

    // Explicit numbering exactly like the template (Heading 3/4/5, no auto numbering).
    for numbered in [
        "1.4.1.1 Component Popup cảnh báo đạt giới hạn",
        "1.4.1.1.1 Thông tin chung về chức năng:",
        "1.4.1.1.2 Mô tả các thành phần trên màn hình:",
        "1.4.1.1.3 Xử lý luồng sự kiện tương tác:",
        "1.4.1.2 Màn hình Quản lý danh sách nhân sự",
        "1.4.1.2.3 Xử lý luồng sự kiện tương tác:",
    ] {
        assert!(doc.contains(numbered), "heading missing: {numbered}");
    }
    assert!(doc.contains("Phạm vi nâng cấp:"));
    assert!(doc.contains("(Không có luồng sự kiện tương tác)"));
    assert!(doc.contains("Đóng popup &lt;X&gt; &amp; hủy"), "cell text must be XML-escaped");

    // Generated block sits before "1.4.2 Chi tiết các nghiệp vụ ảnh hưởng".
    let feat = doc.find("1.4.1.1 Component").unwrap();
    let next = doc.find(">1.4.2</w:t>").unwrap();
    assert!(feat < next);

    // Template table formatting.
    assert!(doc.contains(r#"<w:gridCol w:w="680"/><w:gridCol w:w="1880"/>"#));
    assert!(doc.contains(r#"<w:gridCol w:w="3510"/><w:gridCol w:w="5810"/>"#));

    // Image is packaged and related.
    let rels = String::from_utf8(read_zip_entry(&bytes, "word/_rels/document.xml.rels").unwrap()).unwrap();
    assert!(rels.contains(r#"Id="rId1001""#) && rels.contains("media/kounter_image1.png"));
    assert!(read_zip_entry(&bytes, "word/media/kounter_image1.png").is_some());
    assert!(read_zip_entry(&bytes, "word/media/image2.png").is_some(), "cover logo kept");
    assert!(read_zip_entry(&bytes, "word/header1.xml").is_some());
    let settings = String::from_utf8(read_zip_entry(&bytes, "word/settings.xml").unwrap()).unwrap();
    assert!(settings.contains("w:updateFields"));
}

#[test]
fn explicit_three_part_prefix_is_used_as_module_number() {
    let tmp = tempfile::tempdir().unwrap();
    let docx = tmp.path().join("TLGP.docx");
    let sections = vec![json!({ "title": "Màn hình A", "description": "x", "items": [], "interactions": [] })];
    tlgp_engine::standalone::docx_compiler::compile_processed_sections_to_docx("A", &sections, tmp.path(), &docx, "1.4.3")
        .unwrap();
    let doc = String::from_utf8(read_zip_entry(&std::fs::read(&docx).unwrap(), "word/document.xml").unwrap()).unwrap();
    assert!(doc.contains(">1.4.3 A</w:t>"));
    assert!(doc.contains("1.4.3.1 Màn hình A"));
}
