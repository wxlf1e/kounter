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

fn find_docx_python() -> Option<String> {
    let mut cands = Vec::new();
    if let Some(home) = dirs::home_dir() {
        cands.push(home.join("tlgp-tools/.venv/bin/python").to_string_lossy().into_owned());
        cands.push(home.join(".kounter/venv/bin/python").to_string_lossy().into_owned());
    }
    cands.push("python3".to_string());
    for py in cands {
        if let Ok(out) = Command::new(&py)
            .args(["-c", "import PIL, docx; print('OK')"])
            .output()
        {
            if out.status.success() {
                return Some(py);
            }
        }
    }
    None
}

#[test]
fn parity_standalone_scaffold_and_docx_compiler_match_python() {
    let py_script = scripts_dir().join("tlgp_standalone_engine.py");
    if !py_script.is_file() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();

    // Create a realistic synthetic screenshot (1200x800 PNG)
    let src_png = tmp.path().join("screen.png");
    let mut img = image::RgbImage::new(1200, 800);
    for p in img.pixels_mut() {
        *p = image::Rgb([248, 250, 252]);
    }
    img.save(&src_png).unwrap();

    // Workspace with root boxes, nested sub-component children, cutLine, and an orphan to prune
    let ws_template = json!({
        "screen": { "name": "Danh sách nhân sự", "description": "Quản lý nhân sự OA" },
        "renderStyle": { "strokeWidth": 1.2, "badgeSize": "sm", "defaultPosition": "top_left", "badgePlacement": "edge" },
        "cutLines": [450],
        "rootComponents": ["comp_tbl", "comp_hdr"],
        "components": {
            "comp_hdr": {
                "id": "comp_hdr",
                "label": "Bộ lọc & tìm kiếm",
                "bounds": { "x": 40, "y": 30, "w": 1100, "h": 120 },
                "childrenIds": ["btn_search", "inp_kw"],
                "style": { "pillCorner": "top_left" }
            },
            "inp_kw": {
                "id": "inp_kw",
                "label": "Ô tìm kiếm",
                "bounds": { "x": 60, "y": 50, "w": 400, "h": 44 },
                "childrenIds": []
            },
            "btn_search": {
                "id": "btn_search",
                "label": "Nút Tìm kiếm",
                "bounds": { "x": 500, "y": 50, "w": 140, "h": 44 },
                "childrenIds": []
            },
            "comp_tbl": {
                "id": "comp_tbl",
                "label": "Bảng danh sách",
                "bounds": { "x": 40, "y": 500, "w": 1100, "h": 240 },
                "childrenIds": []
            },
            "orphan_x": {
                "id": "orphan_x",
                "label": "Bị bỏ",
                "bounds": { "x": 0, "y": 0, "w": 50, "h": 50 },
                "childrenIds": []
            }
        }
    });

    // Previous spec.json with filled controlTypes, descriptions, interactions & standalone modal
    let prev_spec = json!({
        "sectionPrefix": "1.4",
        "rootId": "root",
        "docMode": "upgrade",
        "baseRef": "master",
        "nodes": [
            {
                "id": "root",
                "label": "Danh sách nhân sự",
                "controlType": "Screen",
                "description": "Màn hình quản lý danh sách nhân sự OA & phân quyền",
                "changeSummary": "Bổ sung cột Vai trò",
                "interactions": [
                    { "action": "Mở màn hình", "reaction": "Hiển thị danh sách <nhân sự> mặc định" }
                ]
            },
            {
                "id": "comp_hdr",
                "label": "Bộ lọc & tìm kiếm",
                "controlType": "Component",
                "description": "Thanh lọc theo từ khóa",
                "interactions": [
                    { "action": "Nhấn Tìm kiếm", "reaction": "Gọi API tìm kiếm\nCập nhật bảng" }
                ]
            },
            {
                "id": "inp_kw",
                "label": "Ô tìm kiếm",
                "controlType": "TextBox",
                "required": false,
                "maxLength": 200,
                "editable": true,
                "description": "Nhập tên hoặc SĐT"
            },
            {
                "id": "btn_search",
                "label": "Nút Tìm kiếm",
                "controlType": "Button",
                "required": false,
                "editable": false,
                "description": "Thực hiện lọc"
            },
            {
                "id": "comp_tbl",
                "label": "Bảng danh sách",
                "controlType": "Table",
                "required": false,
                "editable": false,
                "description": "Bảng hiển thị dữ liệu"
            },
            {
                "id": "modal_confirm",
                "label": "Popup xác nhận xóa",
                "controlType": "Component",
                "description": "Hộp thoại xác nhận trước khi xóa",
                "childrenIds": ["modal_btn_ok"],
                "interactions": [{ "action": "Nhấn Đồng ý", "reaction": "Gọi API xóa" }]
            },
            {
                "id": "modal_btn_ok",
                "label": "Đồng ý",
                "controlType": "Button",
                "required": false,
                "editable": false,
                "description": "Xác nhận xóa"
            }
        ]
    });

    // Run Rust scaffold
    let rs_dir = tmp.path().join("rs_export");
    std::fs::create_dir_all(&rs_dir).unwrap();
    let rs_ws_path = rs_dir.join("workspace.json");
    std::fs::write(&rs_ws_path, serde_json::to_string_pretty(&ws_template).unwrap()).unwrap();
    std::fs::write(rs_dir.join("spec.json"), serde_json::to_string_pretty(&prev_spec).unwrap()).unwrap();

    let (rs_ws, rs_spec) = tlgp_engine::standalone::scaffold::scaffold_workspace(
        &tlgp_engine::standalone::scaffold::ScaffoldOptions {
            ws_path: rs_ws_path.clone(),
            img_path: src_png.clone(),
            export_dir: rs_dir.clone(),
            section_prefix: "1.4".into(),
            section_title: "Chi tiết các chức năng yêu cầu".into(),
            module_title: "Phân hệ Quản lý".into(),
            screen_location: "Menu Quản lý -> Nhân sự".into(),
        },
    )
    .unwrap();
    let rs_mapping: Value =
        serde_json::from_str(&std::fs::read_to_string(rs_dir.join("mapping.json")).unwrap()).unwrap();

    // Verify annotated PNGs were rendered natively with expected sliced & cropped dimensions
    let r1 = image::open(rs_dir.join("annotated/root_1.png")).unwrap();
    let r2 = image::open(rs_dir.join("annotated/root_2.png")).unwrap();
    assert_eq!((r1.width(), r1.height()), (1200, 450));
    assert_eq!((r2.width(), r2.height()), (1200, 350));
    // Verify red pixels actually exist on annotated slice (red box + pill rendered!)
    let has_red = r1.to_rgb8().pixels().any(|p| p[0] > 200 && p[1] < 80 && p[2] < 80);
    assert!(has_red, "annotated root_1.png must contain rendered red box/pill pixels");

    // Compile `.docx` natively with Rust
    let rs_docx = tmp.path().join("rs_out.docx");
    let rs_comp = tlgp_engine::standalone::docx_compiler::compile_specs_to_docx(
        &rs_docx,
        &[rs_dir.join("spec.json")],
    )
    .unwrap();
    assert_eq!(rs_comp["valid"], json!(true));
    assert!(rs_docx.is_file());

    // Now compare 1:1 against Python if PIL + python-docx are installed in this environment
    let Some(py) = find_docx_python() else {
        return;
    };

    let py_dir = tmp.path().join("py_export");
    std::fs::create_dir_all(&py_dir).unwrap();
    let py_ws_path = py_dir.join("workspace.json");
    std::fs::write(&py_ws_path, serde_json::to_string_pretty(&ws_template).unwrap()).unwrap();
    std::fs::write(py_dir.join("spec.json"), serde_json::to_string_pretty(&prev_spec).unwrap()).unwrap();

    let py_scaf = Command::new(&py)
        .args([
            py_script.to_str().unwrap(),
            "scaffold",
            py_ws_path.to_str().unwrap(),
            src_png.to_str().unwrap(),
            py_dir.to_str().unwrap(),
            "1.4",
            "Chi tiết các chức năng yêu cầu",
            "Phân hệ Quản lý",
            "Menu Quản lý -> Nhân sự",
        ])
        .output()
        .unwrap();
    assert!(
        py_scaf.status.success(),
        "python scaffold failed: {}",
        String::from_utf8_lossy(&py_scaf.stderr)
    );
    let py_ws: Value = serde_json::from_str(&std::fs::read_to_string(&py_ws_path).unwrap()).unwrap();
    let py_spec: Value = serde_json::from_str(&std::fs::read_to_string(py_dir.join("spec.json")).unwrap()).unwrap();
    let py_mapping: Value = serde_json::from_str(&std::fs::read_to_string(py_dir.join("mapping.json")).unwrap()).unwrap();

    // 100% exact JSON parity across workspace.json, spec.json, mapping.json!
    assert_eq!(rs_ws, py_ws);
    assert_eq!(rs_spec, py_spec);
    assert_eq!(rs_mapping, py_mapping);

    // Compile `.docx` with Python and compare BOTH `.docx` files via `python-docx`!
    let py_docx = tmp.path().join("py_out.docx");
    let py_comp = Command::new(&py)
        .args([
            py_script.to_str().unwrap(),
            "compile",
            py_docx.to_str().unwrap(),
            py_dir.join("spec.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        py_comp.status.success(),
        "python compile failed: {}",
        String::from_utf8_lossy(&py_comp.stderr)
    );

    // The Rust `.docx` is the team TLGP template (cover, TOC, sections 1–2…) with the feature
    // block filled in, so only that block is compared with the legacy Python output: same
    // headings (numbers stripped — Rust writes explicit 1.4.1.x numbers like the template),
    // same paragraphs, same feature tables and the same generated images.
    let inspect_py = r#"
import docx, json, re, sys
NUM = re.compile(r"^[0-9]+(?:\.[0-9]+)*\s+")
FEATURE_HEADERS = (["STT", "Tên", "Loại Control", "Bắt buộc", "Độ dài tối đa", "Chỉnh sửa", "Mô tả"], ["Hành động của tác nhân", "Phản ứng của hệ thống"])

def norm(p):
    return {"style": (p.style.name if p.style else "").lower(), "text": NUM.sub("", p.text.strip()).rstrip(":")}

def generated_images(d):
    n = 0
    for s in d.inline_shapes:
        rid = s._inline.graphic.graphicData.pic.blipFill.blip.embed
        if "kounter_image" in str(d.part.related_parts[rid].partname):
            n += 1
    return n

def feature_tables(d):
    return [[[c.text for c in r.cells] for r in t.rows] for t in d.tables if [c.text for c in t.rows[0].cells] in FEATURE_HEADERS]

def dump_rust(path):
    d = docx.Document(path)
    paras, inside = [], False
    for p in d.paragraphs:
        if not p.text.strip():
            continue
        style = p.style.name.lower()
        if style == "heading 2" and "Chi tiết các chức năng yêu cầu" in p.text:
            inside = True
            continue
        if inside and style == "heading 3" and p.text.startswith("1.4.2"):
            break
        if inside:
            paras.append(norm(p))
    return {"paras": paras, "tables": feature_tables(d), "images": generated_images(d)}

def dump_python(path):
    d = docx.Document(path)
    paras = [norm(p) for p in d.paragraphs if p.text.strip() and p.style.name.lower() != "heading 2"]
    return {"paras": paras, "tables": feature_tables(d), "images": len(d.inline_shapes)}

a = dump_rust(sys.argv[1])
b = dump_python(sys.argv[2])
assert a == b, f"DOCX mismatch!\nRUST:   {json.dumps(a, ensure_ascii=False)}\nPYTHON: {json.dumps(b, ensure_ascii=False)}"
print("DOCX_PARITY_OK", a["images"], len(a["tables"]))
"#;
    let cmp_out = Command::new(&py)
        .args(["-c", inspect_py, rs_docx.to_str().unwrap(), py_docx.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        cmp_out.status.success(),
        "DOCX structural parity check failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cmp_out.stdout),
        String::from_utf8_lossy(&cmp_out.stderr)
    );
    assert!(String::from_utf8_lossy(&cmp_out.stdout).contains("DOCX_PARITY_OK"));
}

#[test]
fn parity_auto_gen_optimizer_and_outputs_match_python() {
    let py_script = scripts_dir().join("tlgp_auto_generate.py");
    if !py_script.is_file() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();

    // 1. Unit optimizer parity: 23 items (2 dividers + 1 mergeGroup pair + 1 priority-2 item) -> capped <= 20
    let mut over_items: Vec<Value> = (1..=18)
        .map(|i| {
            json!({
                "label": format!("Field {i}"),
                "controlType": "Text",
                "required": false,
                "editable": false,
                "bounds": [10, i * 20, 200, i * 20 + 16],
                "priority": 1
            })
        })
        .collect();
    over_items.push(json!({
        "label": "Label Email",
        "controlType": "Text",
        "mergeGroup": "email",
        "bounds": [10, 400, 100, 416],
        "priority": 1
    }));
    over_items.push(json!({
        "label": "Input Email",
        "controlType": "TextField",
        "mergeGroup": "email",
        "bounds": [10, 418, 220, 450],
        "priority": 1
    }));
    over_items.push(json!({
        "label": "Divider 1",
        "controlType": "Divider",
        "bounds": [10, 460, 220, 462],
        "priority": 3
    }));
    over_items.push(json!({
        "label": "Divider 2",
        "controlType": "Divider",
        "bounds": [10, 470, 220, 472],
        "priority": 3
    }));
    over_items.push(json!({
        "label": "Icon trang trí",
        "controlType": "Icon",
        "bounds": [10, 480, 30, 500],
        "priority": 2
    }));

    let (rs_opt, rs_notes) =
        tlgp_engine::auto_gen::optimizer::optimize_component_items(&over_items, 20);
    assert_eq!(rs_opt.len(), 20);
    assert_eq!(rs_notes.len(), 3); // 2 dividers dropped + 1 mergeGroup merged -> 20!

    // 2. Full end-to-end blueprint with:
    //    - Tiny static component (<8 units) that Phase 1 Knapsack inlines into main screen
    //    - Protected modal (different captureRef / keyword "Popup") that stays separate
    //    - Large static component (>=8 units) nested inside main screen via refSectionId
    let main_png = tmp.path().join("main.png");
    let modal_png = tmp.path().join("modal.png");
    image::RgbImage::from_pixel(1400, 900, image::Rgb([245, 247, 250]))
        .save(&main_png)
        .unwrap();
    image::RgbImage::from_pixel(600, 400, image::Rgb([255, 255, 255]))
        .save(&modal_png)
        .unwrap();

    let table_items: Vec<Value> = (1..=8)
        .map(|i| {
            json!({
                "label": format!("Cột {i}"),
                "controlType": "Text",
                "required": false,
                "editable": false,
                "description": format!("Hiển thị cột {i}"),
                "bounds": [60 + (i - 1) * 140, 280, 180 + (i - 1) * 140, 320]
            })
        })
        .collect();

    let bp = json!({
        "moduleTitle": "Phân hệ Nhân sự",
        "sectionTitle": "Chi tiết các chức năng yêu cầu",
        "sectionPrefix": "1.4",
        "outputName": "TLGP_NhanSu",
        "docMode": "upgrade",
        "baseRef": "master",
        "sourceImage": main_png.to_str().unwrap(),
        "maxUnits": 20,
        "minComponentUnits": 8,
        "sections": [
            {
                "id": "tiny_header",
                "title": "Component Thanh tiêu đề",
                "isScreen": false,
                "description": "Tiêu đề trang",
                "crop": [40, 20, 1360, 110],
                "items": [
                    { "label": "Tiêu đề", "controlType": "Text", "required": false, "editable": false, "description": "Tên trang", "bounds": [50, 30, 300, 70] },
                    { "label": "Nút Thêm mới", "controlType": "Button", "required": false, "editable": false, "changeType": "added", "description": "Mở popup tạo mới", "bounds": [1150, 30, 1340, 72] }
                ],
                "interactions": [{ "action": "Click Thêm mới", "reaction": "Mở Popup tạo mới" }],
                "apis": []
            },
            {
                "id": "data_table",
                "title": "Component Bảng dữ liệu",
                "isScreen": false,
                "hasExpandedState": true,
                "description": "Bảng danh sách nhân sự",
                "crop": [40, 250, 1360, 700],
                "items": table_items,
                "interactions": [{ "action": "Click dòng", "reaction": "Mở chi tiết" }],
                "apis": []
            },
            {
                "id": "popup_create",
                "title": "Component Popup tạo mới",
                "isScreen": false,
                "sourceImage": modal_png.to_str().unwrap(),
                "description": "Popup thêm nhân sự mới",
                "crop": [0, 0, 600, 400],
                "items": [
                    { "label": "Họ tên", "controlType": "TextField", "required": true, "maxLength": 100, "editable": true, "changeType": "added", "description": "Nhập họ tên", "bounds": [40, 80, 560, 120] },
                    { "label": "Lưu", "controlType": "Button", "required": false, "editable": false, "description": "Lưu thông tin", "bounds": [420, 320, 560, 360] }
                ],
                "interactions": [{ "action": "Click Lưu", "reaction": "Gọi API tạo mới" }],
                "apis": []
            },
            {
                "id": "main_screen",
                "title": "Màn hình Danh sách nhân sự",
                "isScreen": true,
                "changeSummary": "Bổ sung nút Thêm mới và Popup tạo mới",
                "description": "Quản lý danh sách nhân sự OA",
                "crop": [0, 0, 1400, 900],
                "items": [
                    { "label": "Thanh tiêu đề", "controlType": "Component", "refSectionId": "tiny_header", "required": false, "editable": false, "description": "Khối tiêu đề", "bounds": [40, 20, 1360, 110] },
                    { "label": "Bảng dữ liệu", "controlType": "Component", "refSectionId": "data_table", "required": false, "editable": false, "description": "Khối bảng", "bounds": [40, 250, 1360, 700] }
                ],
                "interactions": [],
                "apis": []
            }
        ]
    });

    let rs_out_dir = tmp.path().join("rs_auto");
    let rs_res = tlgp_engine::auto_gen::pipeline::build_tlgp_outputs(&bp, &rs_out_dir, None).unwrap();
    assert_eq!(rs_res["ok"], json!(true));
    assert_eq!(rs_res["engine"], json!("rust"));
    assert!(PathBuf::from(rs_res["docxPath"].as_str().unwrap()).is_file());
    assert!(PathBuf::from(rs_res["verifyGridPath"].as_str().unwrap()).is_file());
    let rs_spec: Value =
        serde_json::from_str(&std::fs::read_to_string(rs_out_dir.join("spec.json")).unwrap()).unwrap();
    let rs_editable_idx: Value = serde_json::from_str(
        &std::fs::read_to_string(rs_out_dir.join("editable/editable_index.json")).unwrap(),
    )
    .unwrap();

    // Verify tiny_header was dissolved into main_screen, while data_table & popup_create stayed!
    let rs_budget = rs_res["budget"].as_array().unwrap();
    assert_eq!(rs_budget.len(), 3);
    assert_eq!(rs_budget[0]["title"], json!("Component Bảng dữ liệu"));
    assert_eq!(rs_budget[1]["title"], json!("Component Popup tạo mới"));
    assert_eq!(rs_budget[2]["title"], json!("Màn hình Danh sách nhân sự"));
    assert_eq!(rs_budget[2]["units"], json!(3)); // 2 inlined from tiny_header + 1 data_table

    // Compare 1:1 against Python `tlgp_auto_generate.py`
    let Some(py) = find_docx_python() else {
        return;
    };
    let bp_file = tmp.path().join("blueprint.json");
    std::fs::write(&bp_file, serde_json::to_string_pretty(&bp).unwrap()).unwrap();
    let py_out_dir = tmp.path().join("py_auto");
    let py_run = Command::new(&py)
        .args([
            py_script.to_str().unwrap(),
            "--blueprint",
            bp_file.to_str().unwrap(),
            "--out-dir",
            py_out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        py_run.status.success(),
        "python auto_generate failed: {}",
        String::from_utf8_lossy(&py_run.stderr)
    );
    let py_res: Value = serde_json::from_slice(&py_run.stdout).unwrap();
    let py_spec: Value =
        serde_json::from_str(&std::fs::read_to_string(py_out_dir.join("spec.json")).unwrap()).unwrap();
    let py_editable_idx: Value = serde_json::from_str(
        &std::fs::read_to_string(py_out_dir.join("editable/editable_index.json")).unwrap(),
    )
    .unwrap();

    // 100% exact parity on optimizer budget, spec.json, and reverse-sync editable_index.json!
    assert_eq!(rs_res["budget"], py_res["budget"]);
    assert_eq!(rs_spec, py_spec);
    assert_eq!(rs_editable_idx, py_editable_idx);

    // Verify Rust `.docx` opens cleanly in `python-docx` with exact tables and inline image count!
    let check_docx_py = r#"
import docx, sys
FEATURE_HEADERS = (["STT", "Tên", "Loại Control", "Bắt buộc", "Độ dài tối đa", "Chỉnh sửa", "Mô tả"], ["Hành động của tác nhân", "Phản ứng của hệ thống"])
def feature_tables(d):
    return [[[c.text for c in r.cells] for r in t.rows] for t in d.tables if [c.text for c in t.rows[0].cells] in FEATURE_HEADERS]
def generated_images(d):
    return sum(1 for s in d.inline_shapes if "kounter_image" in str(d.part.related_parts[s._inline.graphic.graphicData.pic.blipFill.blip.embed].partname))
rs_d = docx.Document(sys.argv[1])
py_d = docx.Document(sys.argv[2])
rs_tbls = feature_tables(rs_d)
py_tbls = feature_tables(py_d)
assert rs_tbls == py_tbls, f"Tables mismatch:\nRS: {rs_tbls}\nPY: {py_tbls}"
assert generated_images(rs_d) == len(py_d.inline_shapes), f"Images: {generated_images(rs_d)} vs {len(py_d.inline_shapes)}"
print("AUTO_GEN_DOCX_PARITY_OK", len(rs_tbls), generated_images(rs_d))
"#;
    let check_out = Command::new(&py)
        .args([
            "-c",
            check_docx_py,
            rs_res["docxPath"].as_str().unwrap(),
            py_res["docxPath"].as_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        check_out.status.success(),
        "auto_gen docx parity failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&check_out.stdout),
        String::from_utf8_lossy(&check_out.stderr)
    );
    assert!(String::from_utf8_lossy(&check_out.stdout).contains("AUTO_GEN_DOCX_PARITY_OK"));
}
