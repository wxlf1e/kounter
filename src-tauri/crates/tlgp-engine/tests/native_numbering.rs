//! Regression: TLGP push into a real Viettel doc whose sections are numbered by Google Docs'
//! own list (e.g. "Nội dung thay đổi" = 1.3) and that also contains old hardcoded "1.4.x"
//! modules. The new module must land right above "Chi tiết các nghiệp vụ ảnh hưởng" and take
//! the document's native number instead of a hardcoded/restarted one.

use serde_json::{json, Value};
use tlgp_engine::auto_gen::parse_cli_args;
use tlgp_engine::gdocs_push::builder::{
    build_step_a_requests_native, populate_builder_from_specs, DocBlockBuilder,
};
use tlgp_engine::gdocs_push::plan::{native_list_module_number, plan_insertion_zone};

fn mk_p(s: usize, e: usize, text: &str, style: &str, lid: Option<&str>, nest: usize) -> Value {
    let mut p = json!({
        "paragraphStyle": { "namedStyleType": style },
        "elements": [{ "startIndex": s, "endIndex": e, "textRun": { "content": text } }],
    });
    if let Some(list_id) = lid {
        p["bullet"] = json!({ "listId": list_id, "nestingLevel": nest });
    }
    json!({ "startIndex": s, "endIndex": e, "paragraph": p })
}

fn real_shaped_body() -> Vec<Value> {
    let l = Some("kix.list.2");
    vec![
        json!({ "startIndex": 1, "endIndex": 50, "tableOfContents": { "content": [] } }),
        mk_p(100, 120, "YÊU CẦU THAY ĐỔI\n", "HEADING_1", l, 0),
        mk_p(120, 140, "Nguồn gốc thay đổi\n", "HEADING_2", l, 1),
        mk_p(140, 160, "Đánh giá\n", "HEADING_2", l, 1),
        mk_p(160, 180, "Nội dung thay đổi\n", "HEADING_2", l, 1),
        mk_p(180, 200, "Mô tả chung\n", "HEADING_3", l, 2),
        mk_p(200, 220, "Tuân thủ\n", "HEADING_3", l, 2),
        mk_p(220, 240, "Quy tắc a\n", "NORMAL_TEXT", l, 3),
        mk_p(240, 280, "1.4.1 Phân hệ Nâng cấp Bài viết\n", "HEADING_3", None, 0),
        mk_p(280, 300, "Nội dung bài viết\n", "NORMAL_TEXT", None, 0),
        mk_p(300, 320, "1.4.1.1 Component X\n", "HEADING_4", None, 0),
        mk_p(320, 353, "Chi tiết các nghiệp vụ ảnh hưởng\n", "HEADING_3", l, 2),
        mk_p(353, 370, "Không có\n", "NORMAL_TEXT", None, 0),
        mk_p(370, 390, "Điều kiện đảm bảo\n", "HEADING_2", Some("kix.list.4"), 1),
    ]
}

#[test]
fn inserts_above_stop_heading_even_with_hardcoded_1_4_modules() {
    let body = real_shaped_body();
    for mode in ["upsert_module", "append_section"] {
        let plan = plan_insertion_zone(&body, mode, "1.4", "", "Quản lý", "");
        assert_eq!(plan.insert_at, 320, "mode {mode}");
        assert_eq!(plan.delete_end, 320, "mode {mode}");
        assert_eq!(plan.action_taken, "insert_before_stop");
        assert_eq!(plan.anchor_heading_text, "Nội dung thay đổi");
        assert_eq!(plan.resolved_module_title, "Phân hệ Quản lý");
        assert_eq!(native_list_module_number(&body, &plan).as_deref(), Some("1.3.3"));
    }
}

#[test]
fn re_push_replaces_only_the_same_module() {
    let mut body = real_shaped_body();
    body.truncate(11);
    let l = Some("kix.list.2");
    body.extend([
        mk_p(320, 340, "Phân hệ Quản lý\n", "HEADING_3", l, 2),
        mk_p(340, 400, "Nội dung cũ\n", "NORMAL_TEXT", None, 0),
        mk_p(400, 433, "Chi tiết các nghiệp vụ ảnh hưởng\n", "HEADING_3", l, 2),
        mk_p(433, 450, "Không có\n", "NORMAL_TEXT", None, 0),
    ]);
    let plan = plan_insertion_zone(&body, "upsert_module", "1.4", "", "Quản lý", "");
    assert_eq!(plan.action_taken, "replace_module");
    assert_eq!((plan.insert_at, plan.delete_end), (320, 400));
    // The replaced module keeps the same native number.
    assert_eq!(native_list_module_number(&body, &plan).as_deref(), Some("1.3.3"));
}

#[test]
fn native_step_a_joins_document_list_without_new_bullets() {
    let body = real_shaped_body();
    let mut plan = plan_insertion_zone(&body, "upsert_module", "1.4", "", "Quản lý", "");
    plan.native_module_number = native_list_module_number(&body, &plan).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let spec_path = tmp.path().join("spec.json");
    let spec = json!({
        "rootId": "root",
        "nodes": [
            { "id": "c1", "label": "Bảng nhân sự", "description": "Bảng", "childrenIds": [], "interactions": [] },
            { "id": "root", "label": "Danh sách nhân sự", "description": "Màn hình", "childrenIds": ["c1"], "interactions": [] }
        ]
    });
    std::fs::write(&spec_path, spec.to_string()).unwrap();
    let mut b = DocBlockBuilder::new("", "[[S]]", "[[E]]");
    populate_builder_from_specs(&mut b, &[spec_path], &plan, "1.4", "", "Quản lý", false).unwrap();

    let text = b.full_text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[1], "Phân hệ Quản lý", "module heading text has no hardcoded number");
    assert!(lines[2].starts_with("1.3.3.1 "), "H4 numbered from native number: {}", lines[2]);
    assert_eq!(lines[3], "1.3.3.1.1 Thông tin chung về chức năng:");
    assert!(!text.contains("1.4."), "no stale 1.4.x numbering");

    let ops = build_step_a_requests_native(&b, &plan, None);
    let reqs: Vec<&Value> = ops.iter().map(|o| &o["raw_request"]).collect();
    assert!(reqs.iter().all(|r| r.get("createParagraphBullets").is_none()));
    assert_eq!(reqs[0]["insertText"]["location"]["index"], json!(320));
    assert!(!reqs[0]["insertText"]["text"].as_str().unwrap().contains('\t'));

    let (h3s, h3e, _) = *b.heading_spans.iter().find(|s| s.2 == 3).unwrap();
    for r in &reqs {
        if let Some(d) = r.get("deleteParagraphBullets") {
            let s = d["range"]["startIndex"].as_u64().unwrap() as usize;
            let e = d["range"]["endIndex"].as_u64().unwrap() as usize;
            assert!(e <= 320 + h3s || s >= 320 + h3e, "module heading keeps its native bullet");
        }
    }
}

#[test]
fn doc_mode_flag_forces_upgrade() {
    let args: Vec<String> = ["--blueprint", "b.json", "--out-dir", "o", "--doc-mode", "upgrade"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let opts = parse_cli_args(&args).unwrap();
    assert_eq!(opts.doc_mode, "upgrade");
}
