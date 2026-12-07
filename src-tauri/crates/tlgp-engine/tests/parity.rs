//! 1:1 parity tests verifying `tlgp-engine` (Rust) matches `tlgp_gdocs_push.py` and
//! `tlgp_git_delta.py` across boundary planning, UTF-16 Step A/B batch requests,
//! distributed locks, fingerprint hashing, open-comment overlap, and git delta reports.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use tlgp_engine::gdocs_push::builder::{
    build_step_a_requests, build_step_b_requests, build_tabbed_heading_text,
    populate_builder_from_specs, DocBlockBuilder,
};
use tlgp_engine::gdocs_push::plan::plan_insertion_zone;
use tlgp_engine::gdocs_push::safety::{
    content_fingerprint_before_locks, extract_text_in_range, find_inserted_table_numbers,
    find_overlapping_open_comments, parse_doc_locks,
};
use tlgp_engine::gdocs_push::util::{normalize_nfc, prepare_image_for_upload, u16len};
use tlgp_engine::gdocs_push::{push_to_google_doc, PushOptions};

fn scripts_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("src")
        .join("scripts")
}

fn mk_p(s: usize, e: usize, text: &str, style: &str, lid: Option<&str>, nest: Option<usize>) -> Value {
    let mut p = json!({
        "paragraphStyle": { "namedStyleType": style },
        "elements": [{ "startIndex": s, "endIndex": e, "textRun": { "content": text } }],
    });
    if let Some(list_id) = lid {
        let mut b = json!({ "listId": list_id });
        if let Some(n) = nest {
            b["nestingLevel"] = json!(n);
        }
        p["bullet"] = b;
    }
    json!({ "startIndex": s, "endIndex": e, "paragraph": p })
}

fn sample_viettel_tlgp_body() -> Vec<Value> {
    // NFD decomposed Vietnamese ("Chi tiết các nghiệp vụ ảnh hưởng\n") to verify Unicode NFC parity!
    let nfd_stop = "Chi tie\u{0302}\u{0301}t ca\u{0301}c nghie\u{0323}\u{0302}p vu\u{0323} a\u{0309}nh hu\u{031b}o\u{031b}\u{0309}ng\n";
    vec![
        mk_p(100, 120, "YÊU CẦU THAY ĐỔI\n", "HEADING_1", Some("kix.list.3"), Some(0)),
        mk_p(120, 140, "Nguồn gốc thay đổi\n", "HEADING_2", Some("kix.list.3"), Some(1)),
        mk_p(140, 160, "Đánh giá\n", "HEADING_2", Some("kix.list.3"), Some(1)),
        mk_p(160, 180, "Nội dung thay đổi\n", "HEADING_2", Some("kix.list.3"), Some(1)),
        mk_p(2639, 2671, "Chi tiết các chức năng yêu cầu\n", "HEADING_2", Some("kix.list.3"), Some(1)),
        mk_p(2671, 2688, "Phân hệ Gói cước\n", "HEADING_3", Some("kix.list.3"), Some(2)),
        mk_p(2688, 32169, "Nội dung gói cước\n", "NORMAL_TEXT", None, None),
        mk_p(32169, 32170, "\n", "NORMAL_TEXT", None, None),
        mk_p(32170, 32203, nfd_stop, "HEADING_3", Some("kix.list.3"), Some(2)),
        mk_p(32203, 32334, "Không có chức năng bị ảnh hưởng\n", "NORMAL_TEXT", None, None),
        mk_p(32334, 32367, "1.5 Mô tả tiến trình và các APIs\n", "HEADING_2", None, None),
        mk_p(32367, 32400, "Cuối tài liệu\n", "NORMAL_TEXT", None, None),
    ]
}

#[test]
fn native_boundary_plan_locks_comments_and_table_scoping() {
    let body = sample_viettel_tlgp_body();

    // 1. upsert_module (first time): inserts at 32170 before stop heading
    let p1 = plan_insertion_zone(&body, "upsert_module", "1.4", "", "Quản lý", "");
    assert_eq!(p1.insert_at, 32170);
    assert_eq!(p1.delete_end, 32170);
    assert_eq!(p1.resolved_module_title, "Phân hệ Quản lý");
    assert_eq!(p1.next_module_index, 2);
    assert!(p1.skip_start_tag_bullet);
    assert_eq!(p1.bullet_base_nest, 2);
    assert_eq!(p1.action_taken, "insert_before_stop");
    assert!(normalize_nfc(&p1.stop_heading_text).to_lowercase().contains("nghiệp vụ ảnh hưởng"));

    // Leading tab calculation accounts for bridge nestingLevel=2: H3->0, H4->1, H5->2
    let mut b = DocBlockBuilder::new("", "[[S]]", "[[E]]");
    b.add_line("[[S]]");
    b.add_heading(3, "Phân hệ Quản lý");
    b.add_heading(4, "Component A");
    b.add_heading(5, "Thông tin chung");
    b.add_line("[[E]]");
    let tabbed = build_tabbed_heading_text(&b, p1.bullet_base_nest);
    let lines: Vec<&str> = tabbed.lines().collect();
    assert_eq!(lines[1], "Phân hệ Quản lý");
    assert_eq!(lines[2], "\tComponent A");
    assert_eq!(lines[3], "\t\tThông tin chung");

    let ops = build_step_a_requests(&b, &p1, true);
    let op_names: Vec<&str> = ops
        .iter()
        .map(|o| o["raw_request"].as_object().unwrap().keys().next().unwrap().as_str())
        .collect();
    let del_idx = op_names.iter().position(|&k| k == "deleteParagraphBullets").unwrap();
    let cre_idx = op_names.iter().position(|&k| k == "createParagraphBullets").unwrap();
    assert!(del_idx < cre_idx);

    // 2. append_section
    let p2 = plan_insertion_zone(&body, "append_section", "1.4", "", "Quản lý", "");
    assert_eq!(p2.insert_at, 32170);
    assert_eq!(p2.delete_end, 32170);
    assert_eq!(p2.bullet_base_nest, 2);

    // 3. replace_section protects stop heading
    let p3 = plan_insertion_zone(&body, "replace_section", "1.4", "", "Quản lý", "");
    assert_eq!(p3.insert_at, 2671);
    assert_eq!(p3.delete_end, 32170);
    assert!(!p3.skip_start_tag_bullet);
    assert_eq!(p3.bullet_base_nest, 1);

    // 4. upsert_module idempotent re-push replaces ONLY Phân hệ Quản lý
    let mut body2 = body[..8].to_vec();
    body2.extend([
        mk_p(32170, 32190, "Phân hệ Quản lý\n", "HEADING_3", Some("kix.list.3"), Some(2)),
        mk_p(32190, 35000, "Nội dung quản lý cũ\n", "NORMAL_TEXT", None, None),
        mk_p(35000, 35033, "Chi tiết các nghiệp vụ ảnh hưởng\n", "HEADING_3", Some("kix.list.3"), Some(2)),
        mk_p(35033, 35100, "Không có\n", "NORMAL_TEXT", None, None),
        mk_p(35100, 35140, "1.5 Mô tả tiến trình và các APIs\n", "HEADING_2", None, None),
    ]);
    let p4 = plan_insertion_zone(&body2, "upsert_module", "1.4", "", "Quản lý", "");
    assert_eq!(p4.insert_at, 32170);
    assert_eq!(p4.delete_end, 35000);
    assert_eq!(p4.action_taken, "replace_module");
    assert_eq!(p4.resolved_module_title, "Phân hệ Quản lý");
    assert_eq!(p4.next_module_index, 2);

    // 5. Distributed locks + fingerprint stability
    let mut lock_body = body2.clone();
    lock_body.extend([
        mk_p(35140, 35185, "[[TLGP_LOCK:AAA1111111:9999999999:devA]]\n", "NORMAL_TEXT", None, None),
        mk_p(35185, 35230, "[[TLGP_LOCK:BBB2222222:9999999999:devB]]\n", "NORMAL_TEXT", None, None),
        mk_p(35230, 35275, "[[TLGP_LOCK:OLD3333333:1000:devOld]]\n", "NORMAL_TEXT", None, None),
    ]);
    let (active, expired) = parse_doc_locks(&lock_body, Some(5_000_000_000.0));
    assert_eq!(
        active.iter().map(|l| l.lock_id.as_str()).collect::<Vec<_>>(),
        vec!["AAA1111111", "BBB2222222"]
    );
    assert_eq!(
        expired.iter().map(|l| l.lock_id.as_str()).collect::<Vec<_>>(),
        vec!["OLD3333333"]
    );
    assert_eq!(
        content_fingerprint_before_locks(&body2),
        content_fingerprint_before_locks(&lock_body)
    );
    let mut edited = body2.clone();
    edited[0] = mk_p(100, 125, "YÊU CẦU THAY ĐỔI v2\n", "HEADING_1", Some("kix.list.3"), Some(0));
    assert_ne!(
        content_fingerprint_before_locks(&edited),
        content_fingerprint_before_locks(&lock_body)
    );

    // 6. Open-comment overlap guard
    let comments = json!([
        {"id": "c1", "resolved": false, "author": {"displayName": "Sếp"}, "quotedFileContent": {"value": "Nội dung quản lý cũ"}, "content": "Sửa lại đoạn này"},
        {"id": "c2", "resolved": true, "author": {"displayName": "BA"}, "quotedFileContent": {"value": "Nội dung quản lý cũ"}, "content": "Đã xong"},
        {"id": "c3", "resolved": false, "author": {"displayName": "QA"}, "quotedFileContent": {"value": "Nội dung gói cước"}, "content": "Ở phân hệ khác"},
    ]);
    let del_txt = extract_text_in_range(&body2, p4.insert_at, p4.delete_end);
    let overlaps = find_overlapping_open_comments(&comments, &del_txt);
    assert_eq!(overlaps.len(), 1);
    assert_eq!(overlaps[0]["id"], json!("c1"));

    // 7. Table-scoped auto-fit
    let tbl_el = json!({ "startIndex": 1, "endIndex": 2, "table": { "tableRows": [] } });
    let mixed = vec![
        tbl_el.clone(),
        tbl_el.clone(),
        mk_p(10, 20, "[[S]]\n", "NORMAL_TEXT", None, None),
        tbl_el.clone(),
        tbl_el.clone(),
        mk_p(20, 30, "[[E]]\n", "NORMAL_TEXT", None, None),
        tbl_el,
    ];
    assert_eq!(find_inserted_table_numbers(&mixed, &b), vec![3, 4]);

    // 8. UTF-16 surrogate pair length (emoji = 2 UTF-16 code units!)
    assert_eq!(u16len("Hi 🚀 Việt"), 10);
}

#[test]
fn parity_step_a_step_b_and_fingerprint_match_python_exactly() {
    let py_script = scripts_dir().join("tlgp_gdocs_push.py");
    if !py_script.is_file() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let spec_path = tmp.path().join("spec.json");
    let spec = json!({
        "rootId": "root",
        "moduleTitle": "Quản lý",
        "screenLocation": "Menu Quản lý -> Danh sách nhân sự",
        "nodes": [
            {
                "id": "comp_filter",
                "label": "Bộ lọc tìm kiếm",
                "description": "Lọc danh sách theo từ khóa và trạng thái 🚀",
                "childrenIds": ["f1", "f2"],
                "interactions": [
                    { "action": "Click Tìm kiếm", "reaction": "Gọi API lấy danh sách" }
                ]
            },
            {
                "id": "f1",
                "label": "Từ khóa",
                "controlType": "TextBox",
                "required": false,
                "maxLength": 200,
                "editable": true,
                "description": "Nhập tên hoặc SĐT"
            },
            {
                "id": "f2",
                "label": "Tìm kiếm",
                "controlType": "Button",
                "required": false,
                "editable": false,
                "description": "Thực hiện tìm kiếm"
            },
            {
                "id": "root",
                "label": "Danh sách nhân sự",
                "description": "Màn hình quản lý danh sách nhân sự OA",
                "changeSummary": "Bổ sung cột Vai trò",
                "childrenIds": ["comp_filter"],
                "interactions": []
            }
        ]
    });
    std::fs::write(&spec_path, serde_json::to_string_pretty(&spec).unwrap()).unwrap();

    let body = sample_viettel_tlgp_body();
    let body_path = tmp.path().join("body.json");
    std::fs::write(&body_path, serde_json::to_string(&json!({ "body": { "content": body } })).unwrap()).unwrap();

    // Run Rust dry-run + deterministic builder for Step A & Step B
    let plan = plan_insertion_zone(&body, "upsert_module", "1.4", "", "Quản lý", "");
    let mut builder = DocBlockBuilder::new("t.0", "[[TLGP_START_FIXED12345]]", "[[TLGP_END_FIXED12345]]");
    let sec_cnt = populate_builder_from_specs(
        &mut builder,
        &[spec_path.clone()],
        &plan,
        "1.4",
        "",
        "Quản lý",
        false,
    )
    .unwrap();
    let rs_step_a = build_step_a_requests(&builder, &plan, true);

    // Synthetic post-Step-A body with 3 empty tables (comp_filter UI table, comp_filter interaction table, root UI table)
    let make_empty_table = |start: usize, rows: usize, cols: usize| -> Value {
        let mut t_rows = Vec::new();
        let mut cursor = start + 2;
        for _ in 0..rows {
            let mut t_cells = Vec::new();
            for _ in 0..cols {
                t_cells.push(json!({
                    "content": [{ "startIndex": cursor, "endIndex": cursor + 1, "paragraph": { "elements": [] } }]
                }));
                cursor += 2;
            }
            t_rows.push(json!({ "tableCells": t_cells }));
            cursor += 1;
        }
        json!({ "startIndex": start, "endIndex": cursor, "table": { "tableRows": t_rows } })
    };
    let post_a_body = vec![
        mk_p(100, 127, "[[TLGP_START_FIXED12345]]\n", "NORMAL_TEXT", None, None),
        make_empty_table(200, 3, 7),
        make_empty_table(400, 2, 2),
        make_empty_table(600, 2, 7),
        mk_p(800, 825, "[[TLGP_END_FIXED12345]]\n", "NORMAL_TEXT", None, None),
    ];
    let post_a_path = tmp.path().join("post_a.json");
    std::fs::write(&post_a_path, serde_json::to_string(&post_a_body).unwrap()).unwrap();

    let rs_step_b = build_step_b_requests(&post_a_body, &builder).unwrap();
    let rs_fp = content_fingerprint_before_locks(&body);

    // Run Python script on identical inputs
    let py_code = r#"
import importlib.util, json, sys
from pathlib import Path

spec_mod = importlib.util.spec_from_file_location("tlgp_gdocs_push", sys.argv[1])
mod = importlib.util.module_from_spec(spec_mod)
sys.modules["tlgp_gdocs_push"] = mod
spec_mod.loader.exec_module(mod)

body = mod.extract_body_elements(json.loads(Path(sys.argv[2]).read_text(encoding="utf-8")))
post_a = json.loads(Path(sys.argv[3]).read_text(encoding="utf-8"))
spec_p = Path(sys.argv[4])

plan = mod.plan_insertion_zone(body, "upsert_module", "1.4", "", "Quản lý", "")
builder = mod.DocBlockBuilder(tab_id="t.0", start_tag="[[TLGP_START_FIXED12345]]", end_tag="[[TLGP_END_FIXED12345]]")
sec_cnt = mod.populate_builder_from_specs(builder, [spec_p], plan, "1.4", "", "Quản lý", False)
step_a = mod.build_step_a_requests(builder, plan, auto_number_bullets=True)
step_b = mod.build_step_b_requests(post_a, builder)
fp = mod.content_fingerprint_before_locks(body)
print(json.dumps({"sec_cnt": sec_cnt, "step_a": step_a, "step_b": step_b, "fp": fp}, ensure_ascii=False))
"#;
    let out = Command::new("python3")
        .args([
            "-c",
            py_code,
            py_script.to_str().unwrap(),
            body_path.to_str().unwrap(),
            post_a_path.to_str().unwrap(),
            spec_path.to_str().unwrap(),
        ])
        .output()
        .expect("python3 must be available for parity test");
    assert!(
        out.status.success(),
        "python parity runner failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let py_res: Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(sec_cnt as u64, py_res["sec_cnt"].as_u64().unwrap());
    assert_eq!(rs_fp, py_res["fp"].as_str().unwrap());
    assert_eq!(Value::Array(rs_step_a), py_res["step_a"]);
    assert_eq!(Value::Array(rs_step_b), py_res["step_b"]);

    // Also verify high-level `push_to_google_doc` dry_run with mock_body_file
    let dry = push_to_google_doc(&PushOptions {
        doc_id: "DOC123".into(),
        tab: "t.0".into(),
        mode: "upsert_module".into(),
        section_prefix: "1.4".into(),
        module_title: "Quản lý".into(),
        specs: vec![spec_path],
        dry_run: true,
        mock_body_file: Some(body_path),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(dry["ok"], json!(true));
    assert_eq!(dry["dryRun"], json!(true));
    assert_eq!(dry["sectionCount"], json!(2));
    assert_eq!(dry["tableCount"], json!(3));
    assert_eq!(dry["plan"]["insertAt"], json!(32170));
    assert_eq!(dry["plan"]["actionTaken"], json!("insert_before_stop"));
}

#[test]
fn downscales_oversized_png_via_native_image_crate() {
    let tmp = tempfile::tempdir().unwrap();
    let big_png = tmp.path().join("wide.png");
    let img = image::RgbaImage::new(2000, 1000);
    img.save(&big_png).unwrap();

    let prepared = prepare_image_for_upload(big_png.to_str().unwrap(), tmp.path(), 0);
    assert_ne!(prepared, big_png.to_str().unwrap());
    let out_im = image::open(&prepared).unwrap();
    assert_eq!(out_im.width(), 1600);
    assert_eq!(out_im.height(), 800);
}

#[test]
fn parity_git_delta_matches_python_report_exactly() {
    let py_script = scripts_dir().join("tlgp_git_delta.py");
    if !py_script.is_file() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let git = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(repo).args(args).output().unwrap();
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-b", "master"]);
    git(&["config", "user.email", "parity@viettel.local"]);
    git(&["config", "user.name", "Parity"]);

    std::fs::create_dir_all(repo.join("src/app/features/demo/list")).unwrap();
    std::fs::create_dir_all(repo.join("src/app/features/demo/stable")).unwrap();
    std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();
    std::fs::write(
        repo.join("src/app/features/demo/list/list.component.html"),
        "<table><tr><th>{{ 'demo.colA' | translate }}</th></tr></table>\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("src/app/features/demo/stable/stable.component.html"),
        "<div>ok</div>\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("src/assets/i18n/vi.json"),
        r#"{"demo": {"colA": "Cột A"}, "other": {"keep": "1"}}"#,
    )
    .unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "init"]);

    git(&["checkout", "-b", "feat/parity"]);
    std::fs::write(
        repo.join("src/app/features/demo/list/list.component.html"),
        "<table><tr><th>{{ 'demo.colA' | translate }}</th><th>{{ 'demo.colB' | translate }}</th></tr></table>\n<app-role-chip (click)=\"openRole()\"></app-role-chip>\n",
    )
    .unwrap();
    std::fs::create_dir_all(repo.join("src/app/features/demo/new-dialog")).unwrap();
    std::fs::write(
        repo.join("src/app/features/demo/new-dialog/new-dialog.component.html"),
        "<div>{{ 'demo.dialogTitle' | translate }}</div>\n",
    )
    .unwrap();
    std::fs::create_dir_all(repo.join("src/app/features/demo/services")).unwrap();
    std::fs::write(
        repo.join("src/app/features/demo/services/demo.service.ts"),
        "// Load role list\ngetRoles() {\n  return this.api.get(`${this.baseUrl}/roles`);\n}\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("src/assets/i18n/vi.json"),
        r#"{"demo": {"colA": "Cột A v2", "colB": "Cột B", "dialogTitle": "Hộp thoại"}, "other": {"keep": "1", "skip": "2"}}"#,
    )
    .unwrap();

    let rs_rep =
        tlgp_engine::git_delta::analyze_git_delta(repo, "master", "HEAD", "src/app/features/demo")
            .unwrap();

    let py_out = Command::new("python3")
        .args([
            py_script.to_str().unwrap(),
            "--repo",
            repo.to_str().unwrap(),
            "--base",
            "master",
            "--scope",
            "src/app/features/demo",
        ])
        .output()
        .expect("python3 must be available");
    assert!(
        py_out.status.success(),
        "python git_delta failed: {}",
        String::from_utf8_lossy(&py_out.stderr)
    );
    let py_rep: Value = serde_json::from_slice(&py_out.stdout).unwrap();

    assert_eq!(rs_rep, py_rep);
}
