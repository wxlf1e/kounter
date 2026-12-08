//! Regression tests for TLGP Google Docs numbering, prefix deduplication, and Python-identical
//! table column widths across both native-list docs (Tháng 10) and explicit-numbered docs (Tháng 11).

use serde_json::{json, Value};
use tlgp_engine::auto_gen::parse_cli_args;
use tlgp_engine::gdocs_push::builder::{
    build_step_a_requests_native, compute_python_table_col_widths_pt, populate_builder_from_specs,
    DocBlockBuilder,
};
use tlgp_engine::gdocs_push::plan::{
    native_list_module_number, plan_insertion_zone, preceding_text_numbered_module,
};
use tlgp_engine::gdocs_push::util::format_prefixed_title;
use tlgp_engine::gdocs_push::{push_to_google_doc, PushOptions};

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

/// Doc shaped like `CMS_OA_MTYCTD_ Tháng 10`: every sibling module uses Google Docs' native list.
fn native_list_doc_body() -> Vec<Value> {
    let l = Some("kix.list.2");
    vec![
        json!({ "startIndex": 1, "endIndex": 50, "tableOfContents": { "content": [] } }),
        mk_p(100, 120, "YÊU CẦU THAY ĐỔI\n", "HEADING_1", l, 0),
        mk_p(120, 140, "Nguồn gốc thay đổi\n", "HEADING_2", l, 1),
        mk_p(140, 160, "Đánh giá\n", "HEADING_2", l, 1),
        mk_p(160, 180, "Nội dung thay đổi\n", "HEADING_2", l, 1),
        mk_p(180, 200, "Chi tiết các chức năng yêu cầu\n", "HEADING_2", l, 1),
        mk_p(200, 220, "Phân hệ Gói cước\n", "HEADING_3", l, 2),
        mk_p(220, 260, "Nội dung gói cước\n", "NORMAL_TEXT", None, 0),
        mk_p(260, 293, "Chi tiết các nghiệp vụ ảnh hưởng\n", "HEADING_3", l, 2),
        mk_p(293, 310, "Không có\n", "NORMAL_TEXT", None, 0),
    ]
}

/// Doc shaped like `CMS_OA_MTYCTD_ Tháng 11`: `1.3` uses native list `kix.list.2`, `1.4` H2 was
/// removed, and `1.4.1`..`1.4.4` modules are text-numbered without bullets before the native stop.
fn thang11_shaped_body() -> Vec<Value> {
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
        mk_p(300, 340, "1.4.4 Phân hệ Gửi tin nhắn cộng đồng\n", "HEADING_3", None, 0),
        mk_p(340, 380, "1.4.4.18 Component Cảnh báo thông tin chưa lưu\n", "HEADING_4", None, 0),
        mk_p(380, 413, "Chi tiết các nghiệp vụ ảnh hưởng\n", "HEADING_3", l, 2),
        mk_p(413, 430, "Không có\n", "NORMAL_TEXT", None, 0),
        mk_p(430, 450, "Điều kiện đảm bảo\n", "HEADING_2", Some("kix.list.4"), 1),
    ]
}

#[test]
fn thang11_continues_1_4_4_to_1_4_5_instead_of_jumping_back_to_1_3_5() {
    let body = thang11_shaped_body();
    let plan = plan_insertion_zone(&body, "upsert_module", "1.4", "", "Quản lý", "");
    assert_eq!(plan.insert_at, 380);
    assert_eq!(plan.delete_end, 380);
    assert_eq!(plan.action_taken, "insert_before_stop");
    assert_eq!(plan.resolved_module_title, "Phân hệ Quản lý");
    assert_eq!(
        preceding_text_numbered_module(&body, &plan),
        Some(("1.4.5".to_string(), 0))
    );

    // End-to-end dry-run through push_to_google_doc must emit 1.4.5 & 1.4.5.1 (never 1.3.5!).
    let tmp = tempfile::tempdir().unwrap();
    let body_path = tmp.path().join("body.json");
    std::fs::write(&body_path, json!({ "body": { "content": body } }).to_string()).unwrap();
    let spec_path = tmp.path().join("spec.json");
    std::fs::write(
        &spec_path,
        json!({
            "rootId": "root",
            "nodes": [
                { "id": "root", "label": "Component Popup cảnh báo", "description": "Popup", "childrenIds": [], "interactions": [] }
            ]
        })
        .to_string(),
    )
    .unwrap();
    let res = push_to_google_doc(&PushOptions {
        doc_id: "mock".into(),
        mode: "upsert_module".into(),
        section_prefix: "1.4".into(),
        module_title: "Quản lý".into(),
        specs: vec![spec_path],
        dry_run: true,
        mock_body_file: Some(body_path),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(res["nativeModuleNumber"], json!("1.4.5"));
    assert_eq!(res["autoNumberBullets"], json!(false));
    let inserted = res["stepAOpsPreview"][0]["raw_request"]["insertText"]["text"]
        .as_str()
        .unwrap();
    assert!(inserted.contains("1.4.5 Phân hệ Quản lý\n"), "{inserted}");
    assert!(
        inserted.contains("1.4.5.1 Component Popup cảnh báo\n"),
        "must not duplicate 'Màn hình Component': {inserted}"
    );
    assert!(!inserted.contains("1.3."), "{inserted}");
}

#[test]
fn empty_module_title_continues_1_4_4_18_to_1_4_4_19() {
    let body = thang11_shaped_body();
    let plan = plan_insertion_zone(&body, "append_section", "1.4", "", "", "");
    assert_eq!(plan.insert_at, 380);
    assert_eq!(
        preceding_text_numbered_module(&body, &plan),
        Some(("1.4.4".to_string(), 18))
    );
}

#[test]
fn native_list_doc_joins_document_list_without_new_bullets() {
    let body = native_list_doc_body();
    let mut plan = plan_insertion_zone(&body, "upsert_module", "1.4", "", "Quản lý", "");
    assert_eq!(preceding_text_numbered_module(&body, &plan), None);
    plan.native_module_number = native_list_module_number(&body, &plan).unwrap();
    assert_eq!(plan.native_module_number, "1.4.2");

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
    assert!(lines[2].starts_with("1.4.2.1 "), "H4 numbered from native number: {}", lines[2]);

    let ops = build_step_a_requests_native(&b, &plan, None);
    let reqs: Vec<&Value> = ops.iter().map(|o| &o["raw_request"]).collect();
    assert!(reqs.iter().all(|r| r.get("createParagraphBullets").is_none()));
    assert_eq!(reqs[0]["insertText"]["location"]["index"], json!(260));
    assert!(!reqs[0]["insertText"]["text"].as_str().unwrap().contains('\t'));

    let (h3s, h3e, _) = *b.heading_spans.iter().find(|s| s.2 == 3).unwrap();
    for r in &reqs {
        if let Some(d) = r.get("deleteParagraphBullets") {
            let s = d["range"]["startIndex"].as_u64().unwrap() as usize;
            let e = d["range"]["endIndex"].as_u64().unwrap() as usize;
            assert!(e <= 260 + h3s || s >= 260 + h3e, "module heading keeps its native bullet");
        }
    }
}

#[test]
fn python_table_column_widths_fill_page_width_without_squishing() {
    let ui = compute_python_table_col_widths_pt(7, 466.0);
    assert_eq!(ui.len(), 7);
    let sum: f64 = ui.iter().sum();
    assert!((sum - 466.0).abs() < 0.5, "sum={sum}");
    assert!(ui[0] >= 32.0, "STT column must not squish: {}", ui[0]);
    assert!(ui[4] >= 50.0, "Độ dài tối đa column must not squish: {}", ui[4]);
    assert!(ui[6] >= 120.0, "Mô tả column gets generous width: {}", ui[6]);

    let inter = compute_python_table_col_widths_pt(2, 466.0);
    assert_eq!(inter.len(), 2);
    assert!((inter.iter().sum::<f64>() - 466.0).abs() < 0.5);
    assert!(inter[1] > inter[0]);
}

#[test]
fn format_prefixed_title_never_duplicates_man_hinh_component() {
    assert_eq!(
        format_prefixed_title("Component Popup cảnh báo", "Màn hình"),
        "Component Popup cảnh báo"
    );
    assert_eq!(
        format_prefixed_title("Quản lý danh sách nhân sự", "Màn hình"),
        "Màn hình Quản lý danh sách nhân sự"
    );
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
