//! Integration tests: temporary git repositories + the real Node.js engine.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use vdi_packager::{
    decode_ps1_manifest, list_vdi_files, pack_vdi_scripts, run_engine_in_sandbox, VdiOptions,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(dir: &Path, rel: &str, content: &[u8]) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn read(dir: &Path, rel: &str) -> String {
    String::from_utf8(fs::read(dir.join(rel)).unwrap()).unwrap()
}

fn commit_all(dir: &Path, msg: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "--no-verify", "-m", msg]);
}

const ROUTES_BASE: &str = "import { Routes } from '@angular/router';\n\
\n\
export const routes: Routes = [\n\
  { path: 'home', loadComponent: () => import('./home/home').then((m) => m.Home) },\n\
  { path: 'about', loadComponent: () => import('./about/about').then((m) => m.About) },\n\
  { path: 'contact', loadComponent: () => import('./contact/contact').then((m) => m.Contact) },\n\
];\n";

const NEW_ROUTE: &str =
    "  { path: 'employee', loadComponent: () => import('./features/emp/emp').then((m) => m.Emp) },";
const COLLEAGUE_ROUTE: &str =
    "  { path: 'colleague', loadComponent: () => import('./col/col').then((m) => m.Col) },";

const VI_BASE: &str = "{\n  \"A\": {\n    \"x\": \"Xin ch\u{e0}o\"\n  },\n  \"B\": \"b\"\n}\n";
const VI_TARGET: &str =
    "{\n  \"A\": {\n    \"x\": \"Xin ch\u{e0}o\",\n    \"y\": \"M\u{1edb}i\"\n  },\n  \"B\": \"b\",\n  \"C\": \"c\"\n}\n";

fn pseudo_random_bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Base repo on `master`, feature branch `feat` checked out.
fn setup_repo() -> tempfile::TempDir {
    let td = tempfile::tempdir().unwrap();
    let d = td.path();
    git(d, &["init", "-q"]);
    git(d, &["symbolic-ref", "HEAD", "refs/heads/master"]);
    git(d, &["config", "user.email", "t@example.com"]);
    git(d, &["config", "user.name", "Test"]);
    git(d, &["config", "core.autocrlf", "false"]);
    git(d, &["config", "commit.gpgsign", "false"]);
    write(d, "package.json", b"{\n  \"name\": \"x\"\n}\n");
    write(d, "angular.json", b"{}\n");
    write(d, "src/app/app.routes.ts", ROUTES_BASE.as_bytes());
    write(d, "src/assets/i18n/vi.json", VI_BASE.as_bytes());
    write(d, "src/app/features/old/old.ts", b"export const OLD = 1;\n");
    write(d, "src/app/features/keep/keep.ts", b"export const KEEP = 1;\n");
    commit_all(d, "base");
    git(d, &["checkout", "-q", "-b", "feat"]);
    td
}

fn apply_feature_changes(d: &Path) {
    write(
        d,
        "src/app/features/emp/emp.ts",
        "export class Emp {\n  title = 'Nh\u{e2}n vi\u{ea}n';\n}\n".as_bytes(),
    );
    let routes = ROUTES_BASE.replace(
        "m.About) },\n",
        &format!("m.About) }},\n{NEW_ROUTE}\n"),
    );
    write(d, "src/app/app.routes.ts", routes.as_bytes());
    write(d, "src/assets/i18n/vi.json", VI_TARGET.as_bytes());
    fs::remove_file(d.join("src/app/features/old/old.ts")).unwrap();
    write(d, "docs/notes.md", b"# docs\n");
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

fn output_content(res: &Value, idx: usize) -> String {
    res["outputs"][idx]["content"].as_str().unwrap().to_string()
}

fn is_zero_change(out: &str) -> bool {
    out.contains("Created new files   : 0")
        && out.contains("Updated files       : 0")
        && out.contains("Surgically patched  : 0")
}

#[test]
fn pack_branch_tiers_and_output_format() {
    let td = setup_repo();
    let d = td.path();
    apply_feature_changes(d);
    let png = pseudo_random_bytes(300, 7);
    write(d, "src/assets/images/icon.png", &png);

    let opts = VdiOptions {
        include_png: true,
        ..Default::default()
    };
    let res = pack_vdi_scripts(d, &opts).expect("pack");
    assert_eq!(res["ok"], true);
    assert_eq!(res["selfTestPassed"], true);
    assert_eq!(res["scope"]["scope"], "branch");
    assert_eq!(res["scope"]["cleanRef"], "master");
    assert_eq!(res["scope"]["targetRef"], "WORKTREE");
    assert_eq!(res["scope"]["includeWorkingTree"], true);
    let scope_keys: Vec<&String> = res["scope"].as_object().unwrap().keys().collect();
    assert_eq!(
        scope_keys,
        vec!["scope", "baseRef", "targetRef", "includeWorkingTree", "cleanRef", "label"]
    );

    let c = &res["counts"];
    assert_eq!(
        (c["tier1A"].as_u64(), c["tier1B"].as_u64(), c["tier2"].as_u64()),
        (Some(1), Some(1), Some(1))
    );
    assert_eq!((c["tier3"].as_u64(), c["deletes"].as_u64(), c["total"].as_u64()), (Some(1), Some(1), Some(5)));
    assert_eq!(strs(&res["files"]["tier1A"]), vec!["src/assets/images/icon.png"]);
    assert_eq!(strs(&res["files"]["tier1B"]), vec!["src/app/features/emp/emp.ts"]);
    assert_eq!(strs(&res["files"]["tier2"]), vec!["src/app/app.routes.ts (1 hunk)"]);
    assert_eq!(strs(&res["files"]["tier3"]), vec!["src/assets/i18n/vi.json"]);
    assert_eq!(strs(&res["files"]["deletes"]), vec!["src/app/features/old/old.ts"]);

    // Output file: pure 7-bit ASCII, CRLF only, 76-char base64 lines.
    let outputs = res["outputs"].as_array().unwrap();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0]["fileName"], "vdi-apply.ps1");
    let content = output_content(&res, 0);
    assert!(content.is_ascii(), "PS1 must be 7-bit ASCII");
    assert!(content.ends_with("\r\n"));
    assert!(!content.replace("\r\n", "").contains('\n'), "no bare LF");
    assert!(!content.replace("\r\n", "").contains('\r'), "no bare CR");
    let on_disk = fs::read(d.join("vdi-apply.ps1")).unwrap();
    assert_eq!(on_disk, content.as_bytes());
    assert_eq!(outputs[0]["sizeBytes"].as_u64().unwrap() as usize, content.len());
    let lines: Vec<&str> = content.split("\r\n").collect();
    let start = lines.iter().position(|l| *l == "$payloadB64 = @'").unwrap() + 1;
    let end = start + lines[start..].iter().position(|l| *l == "'@").unwrap();
    assert!(end > start);
    for (i, l) in lines[start..end].iter().enumerate() {
        if start + i + 1 < end {
            assert_eq!(l.len(), 76);
        } else {
            assert!(l.len() <= 76 && !l.is_empty());
        }
    }
    assert!(content.starts_with("$ErrorActionPreference = 'Stop'\r\n# VDI Universal Non-Destructive Packager (all | master ("));

    // Manifest: key order + item fields like the JS packager.
    let manifest = decode_ps1_manifest(&content).unwrap();
    assert!(manifest.starts_with("{\"tier1A\":[{\"path\":\"src/assets/images/icon.png\",\"b64\":\""));
    let m: Value = serde_json::from_str(&manifest).unwrap();
    let keys: Vec<&String> = m.as_object().unwrap().keys().collect();
    assert_eq!(keys, vec!["tier1A", "tier1B", "tier2", "tier3", "deletes"]);
    let t1b_keys: Vec<&String> = m["tier1B"][0].as_object().unwrap().keys().collect();
    assert_eq!(t1b_keys, vec!["path", "contentB64", "sha256"]);
    let h_keys: Vec<&String> = m["tier2"][0]["hunks"][0].as_object().unwrap().keys().collect();
    assert_eq!(h_keys, vec!["preContext", "removedLines", "addedLines", "postContext"]);
    assert_eq!(m["tier2"][0]["hunks"][0]["addedLines"][0], NEW_ROUTE);
    assert_eq!(m["tier2"][0]["hunks"][0]["removedLines"].as_array().unwrap().len(), 0);
    assert_eq!(m["tier3"][0]["delta"].to_string(), "{\"A\":{\"y\":\"M\u{1edb}i\"},\"C\":\"c\"}");
    let t1a_keys: Vec<&String> = m["tier1A"][0].as_object().unwrap().keys().collect();
    assert_eq!(t1a_keys, vec!["path", "b64", "sha256", "bytes"]);
    assert_eq!(m["tier1A"][0]["bytes"], 300);

    // .git/info/exclude updated, tracked files untouched by the self-test.
    let exclude = read(d, ".git/info/exclude");
    assert!(exclude.contains("vdi-apply*.ps1"));
    let status = git(d, &["status", "--porcelain"]);
    assert!(!status.contains("vdi-apply"), "vdi files must be ignored: {status}");
    assert_eq!(read(d, "src/assets/i18n/vi.json"), VI_TARGET);

    // Re-pack replaces the file and keeps working.
    let res2 = pack_vdi_scripts(d, &opts).expect("re-pack");
    assert_eq!(res2["counts"], res["counts"]);
    let listed = list_vdi_files(d);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["name"], "vdi-apply.ps1");
}

#[test]
fn shared_hunk_and_json_merge_on_crlf_vdi_with_colleague_changes() {
    let td = setup_repo();
    let d = td.path();
    apply_feature_changes(d);
    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack");
    let content = output_content(&res, 0);

    // Simulated VDI "features" branch: CRLF code, colleague route + colleague i18n key, LF json.
    let vdi = tempfile::tempdir().unwrap();
    let v = vdi.path();
    let routes_vdi = ROUTES_BASE
        .replace("m.Home) },\n", &format!("m.Home) }},\n{COLLEAGUE_ROUTE}\n"))
        .replace('\n', "\r\n");
    write(v, "src/app/app.routes.ts", routes_vdi.as_bytes());
    let vi_vdi = "{\n  \"A\": {\n    \"x\": \"Xin ch\u{e0}o\"\n  },\n  \"B\": \"b\",\n  \"Z\": \"colleague\"\n}\n";
    write(v, "src/assets/i18n/vi.json", vi_vdi.as_bytes());
    write(v, "src/app/features/old/old.ts", b"export const OLD = 1;\r\n");
    write(v, "package.json", b"{\r\n  \"name\": \"x\"\r\n}\r\n");

    let out1 = run_engine_in_sandbox(&content, v).expect("apply");
    assert!(out1.contains("Created new files   : 1"), "{out1}");
    assert!(out1.contains("Surgically patched  : 2"), "{out1}");

    let routes = read(v, "src/app/app.routes.ts");
    assert!(!routes.replace("\r\n", "").contains('\n'), "CRLF must be preserved");
    let lines: Vec<&str> = routes.split("\r\n").collect();
    assert!(lines.contains(&COLLEAGUE_ROUTE), "colleague line kept");
    let about = lines.iter().position(|l| l.contains("'about'")).unwrap();
    assert_eq!(lines[about + 1], NEW_ROUTE);
    assert_eq!(lines.len(), ROUTES_BASE.split('\n').count() + 2);

    let vi = read(v, "src/assets/i18n/vi.json");
    assert!(!vi.contains("\r\n"), "vi.json must stay LF");
    assert_eq!(
        vi,
        "{\n  \"A\": {\n    \"x\": \"Xin ch\u{e0}o\",\n    \"y\": \"M\u{1edb}i\"\n  },\n  \"B\": \"b\",\n  \"Z\": \"colleague\",\n  \"C\": \"c\"\n}\n"
    );
    // New code file follows the default EOL probed from package.json (CRLF on Windows VDI),
    // while vi.json preserves its own LF line endings.
    assert_eq!(
        read(v, "src/app/features/emp/emp.ts"),
        "export class Emp {\r\n  title = 'Nh\u{e2}n vi\u{ea}n';\r\n}\r\n"
    );
    assert!(!v.join("src/app/features/old/old.ts").exists());

    // Conversely, if package.json and vi.json are LF while only app.routes.ts drifted to CRLF,
    // new files must NOT inherit CRLF from app.routes.ts (vdi/SKILL.md Section 1.4).
    let vdi_lf = tempfile::tempdir().unwrap();
    let v_lf = vdi_lf.path();
    write(v_lf, "src/app/app.routes.ts", routes_vdi.as_bytes());
    write(v_lf, "src/assets/i18n/vi.json", vi_vdi.as_bytes());
    write(v_lf, "package.json", b"{\n  \"name\": \"x\"\n}\n");
    run_engine_in_sandbox(&content, v_lf).expect("apply lf");
    assert_eq!(
        read(v_lf, "src/app/features/emp/emp.ts"),
        "export class Emp {\n  title = 'Nh\u{e2}n vi\u{ea}n';\n}\n"
    );
    assert!(
        !read(v_lf, "src/app/app.routes.ts").replace("\r\n", "").contains('\n'),
        "app.routes.ts still keeps its own CRLF"
    );

    // Idempotency: second run changes nothing.
    let out2 = run_engine_in_sandbox(&content, v).expect("apply 2");
    assert!(is_zero_change(&out2), "{out2}");
    assert_eq!(read(v, "src/app/app.routes.ts"), routes);

    // Running on the dev worktree itself is also a no-op.
    let out3 = run_engine_in_sandbox(&content, d).expect("apply dev");
    assert!(is_zero_change(&out3), "{out3}");
}

#[test]
fn shared_hunk_with_modification_keeps_inner_context() {
    let td = setup_repo();
    let d = td.path();
    // Modify two lines separated by one unchanged line -> one coalesced hunk.
    let routes = ROUTES_BASE
        .replace("m.Home) }", "m.Home), title: 'Home' }")
        .replace("m.Contact) }", "m.Contact), title: 'Contact' }");
    write(d, "src/app/app.routes.ts", routes.as_bytes());
    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack");
    assert_eq!(strs(&res["files"]["tier2"]), vec!["src/app/app.routes.ts (1 hunk)"]);
    let m: Value = serde_json::from_str(&decode_ps1_manifest(&output_content(&res, 0)).unwrap()).unwrap();
    let h = &m["tier2"][0]["hunks"][0];
    assert_eq!(h["removedLines"].as_array().unwrap().len(), 3);
    assert_eq!(h["addedLines"].as_array().unwrap().len(), 3);
    assert_eq!(h["removedLines"][1], h["addedLines"][1]);

    let vdi = tempfile::tempdir().unwrap();
    let v = vdi.path();
    write(v, "src/app/app.routes.ts", ROUTES_BASE.replace('\n', "\r\n").as_bytes());
    run_engine_in_sandbox(&output_content(&res, 0), v).expect("apply");
    assert_eq!(read(v, "src/app/app.routes.ts"), routes.replace('\n', "\r\n"));
}

#[test]
fn png_only_with_include_png_and_binary_roundtrip() {
    let td = setup_repo();
    let d = td.path();
    let png = pseudo_random_bytes(1000, 42);
    write(d, "src/assets/images/a.png", &png);
    write(d, "src/assets/images/b.svg", b"<svg/>\n");

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack");
    assert_eq!(res["counts"]["tier1A"], 0);
    assert_eq!(strs(&res["files"]["tier1B"]), vec!["src/assets/images/b.svg"]);

    let res = pack_vdi_scripts(
        d,
        &VdiOptions {
            include_png: true,
            ..Default::default()
        },
    )
    .expect("pack png");
    assert_eq!(strs(&res["files"]["tier1A"]), vec!["src/assets/images/a.png"]);
    let vdi = tempfile::tempdir().unwrap();
    run_engine_in_sandbox(&output_content(&res, 0), vdi.path()).expect("apply");
    assert_eq!(fs::read(vdi.path().join("src/assets/images/a.png")).unwrap(), png);
}

#[test]
fn large_binaries_are_split_into_asset_scripts() {
    let td = setup_repo();
    let d = td.path();
    write(d, "src/app/features/emp/emp.ts", b"export const E = 1;\n");
    write(d, "src/assets/a.woff2", &pseudo_random_bytes(60_000, 1));
    write(d, "src/assets/b.woff2", &pseudo_random_bytes(60_000, 2));
    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack");
    let names: Vec<String> = res["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["fileName"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, vec!["vdi-apply.ps1", "vdi-apply-assets-1.ps1", "vdi-apply-assets-2.ps1"]);
    for o in res["outputs"].as_array().unwrap() {
        assert!(o["sizeBytes"].as_u64().unwrap() <= 145 * 1024);
    }
    assert!(output_content(&res, 0).contains("(code | master ("));
    assert!(output_content(&res, 1).contains("(assets-1 | master ("));
    let listed: Vec<String> = list_vdi_files(d)
        .iter()
        .map(|x| x["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(listed, names);
    // Re-pack with only code removes stale asset chunks.
    fs::remove_file(d.join("src/assets/a.woff2")).unwrap();
    fs::remove_file(d.join("src/assets/b.woff2")).unwrap();
    pack_vdi_scripts(d, &VdiOptions::default()).expect("pack 2");
    assert_eq!(list_vdi_files(d).len(), 1);
}

#[test]
fn list_vdi_files_ordering() {
    let td = tempfile::tempdir().unwrap();
    let d = td.path();
    for n in [
        "vdi-apply-assets-2.ps1",
        "VDI-APPLY-x.ps1",
        "vdi-apply-assets-10.ps1",
        "vdi-apply.ps1",
        "other.ps1",
        "vdi-apply.txt",
    ] {
        write(d, n, b"x");
    }
    fs::create_dir(d.join("vdi-apply-dir.ps1")).unwrap();
    let listed = list_vdi_files(d);
    let names: Vec<&str> = listed.iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec!["vdi-apply.ps1", "vdi-apply-assets-10.ps1", "vdi-apply-assets-2.ps1", "VDI-APPLY-x.ps1"]
    );
    let first = &listed[0];
    assert_eq!(first["sizeBytes"], 1);
    assert_eq!(
        PathBuf::from(first["absPath"].as_str().unwrap()),
        d.join("vdi-apply.ps1")
    );
    let ts = first["updatedAt"].as_str().unwrap();
    assert!(ts.ends_with('Z') && ts.len() == 24, "{ts}");
    assert!(list_vdi_files(&d.join("missing")).is_empty());
}

#[test]
fn custom_and_latest_scopes_with_state_file() {
    let td = setup_repo();
    let d = td.path();
    write(d, "src/app/features/a/a.ts", b"export const A = 1;\n");
    commit_all(d, "a");
    let sha_a = git(d, &["rev-parse", "HEAD"]).trim().to_string();
    write(d, "src/app/features/b/b.ts", b"export const B = 1;\n");
    commit_all(d, "b");

    let custom = |range: &str| {
        pack_vdi_scripts(
            d,
            &VdiOptions {
                scope: "custom".into(),
                custom_range: range.into(),
                ..Default::default()
            },
        )
        .expect("custom")
    };
    let r = custom("master..HEAD");
    assert_eq!(r["scope"]["label"], "master..HEAD");
    assert_eq!(r["scope"]["includeWorkingTree"], false);
    assert!(r["scope"].get("cleanRef").is_none());
    assert_eq!(r["counts"]["tier1B"], 2);
    let r = custom("master...HEAD");
    assert_eq!(r["scope"]["label"], "master...HEAD");
    assert_eq!(r["counts"]["tier1B"], 2);
    let r = custom(&sha_a);
    assert_eq!(strs(&r["files"]["tier1B"]), vec!["src/app/features/a/a.ts"]);
    let err = pack_vdi_scripts(
        d,
        &VdiOptions {
            scope: "custom".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("Vui lòng nhập dải commit"));

    // latest without state: HEAD~1..WORKTREE
    let state_dir = tempfile::tempdir().unwrap();
    let state = state_dir.path().join("nested/vdi-state.json");
    let latest = VdiOptions {
        scope: "latest".into(),
        state_path: Some(state.clone()),
        ..Default::default()
    };
    let r = pack_vdi_scripts(d, &latest).expect("latest");
    assert_eq!(r["scope"]["scope"], "latest");
    assert_eq!(strs(&r["files"]["tier1B"]), vec!["src/app/features/b/b.ts"]);
    let st: Value = serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(st["headSha"].as_str().unwrap(), git(d, &["rev-parse", "HEAD"]).trim());
    let st_keys: Vec<&String> = st.as_object().unwrap().keys().collect();
    assert_eq!(st_keys, vec!["headSha", "packedAt", "label"]);

    // latest with state: only changes after the recorded HEAD (incl. working tree).
    write(d, "src/app/features/c/c.ts", b"export const C = 1;\n");
    commit_all(d, "c");
    write(d, "src/app/features/d/d.ts", b"export const D = 1;\n");
    let r = pack_vdi_scripts(d, &latest).expect("latest 2");
    assert_eq!(
        strs(&r["files"]["tier1B"]),
        vec!["src/app/features/c/c.ts", "src/app/features/d/d.ts"]
    );
}

#[test]
fn renames_excludes_and_empty_errors() {
    let td = setup_repo();
    let d = td.path();
    let err = pack_vdi_scripts(d, &VdiOptions::default()).unwrap_err();
    assert!(err.to_string().starts_with("Không có file thay đổi nào trong phạm vi \"master ("), "{err}");

    git(d, &["mv", "src/app/features/keep/keep.ts", "src/app/features/keep/kept.ts"]);
    write(d, "src/app/features/skip/x.ts", b"export const X = 1;\n");
    write(d, "src/app/features/skip2/y.ts", b"export const Y = 1;\n");
    write(d, "docs/a.md", b"doc\n");
    let r = pack_vdi_scripts(
        d,
        &VdiOptions {
            extra_excludes: "src/app/features/skip, /src/app/features/skip2/\n".into(),
            ..Default::default()
        },
    )
    .expect("pack");
    assert_eq!(strs(&r["files"]["tier1B"]), vec!["src/app/features/keep/kept.ts"]);
    assert_eq!(strs(&r["files"]["deletes"]), vec!["src/app/features/keep/keep.ts"]);

    let r = pack_vdi_scripts(
        d,
        &VdiOptions {
            exclude_docs: false,
            ..Default::default()
        },
    )
    .expect("pack docs");
    assert!(strs(&r["files"]["tier1B"]).contains(&"docs/a.md".to_string()));

    // CRLF-only change -> nothing to package.
    let td2 = setup_repo();
    let d2 = td2.path();
    write(d2, "src/app/features/keep/keep.ts", b"export const KEEP = 1;\r\n");
    let err = pack_vdi_scripts(d2, &VdiOptions::default()).unwrap_err();
    assert!(err.to_string().contains("chỉ thay đổi CRLF/whitespace"), "{err}");

    let err = pack_vdi_scripts(Path::new("/definitely/missing/repo"), &VdiOptions::default())
        .unwrap_err();
    assert_eq!(err.to_string(), "Thư mục repo không tồn tại.");
}

#[test]
fn handles_jsonc_bom_unknown_binary_and_non_ascii_branch() {
    let td = setup_repo();
    let d = td.path();

    // Commit a JSONC file with comments (like tsconfig.json) and a UTF-8 BOM file on master
    git(d, &["checkout", "-q", "master"]);
    write(
        d,
        "tsconfig.json",
        b"{\n  // comment\n  \"compilerOptions\": {\n    \"strict\": true\n  }\n}\n",
    );
    write(
        d,
        "src/app/bom.ts",
        "\u{FEFF}export const A = 1;\nexport const B = 2;\nexport const C = 3;\n".as_bytes(),
    );
    commit_all(d, "add jsonc and bom");

    // Checkout a branch with Vietnamese characters
    git(d, &["checkout", "-q", "-b", "feature-nang-cap-nh\u{e2}n-s\u{1ef1}"]);

    // Modify JSONC (must fall back to Tier 2 without crashing self-test JSON sentinel)
    write(
        d,
        "tsconfig.json",
        b"{\n  // comment\n  \"compilerOptions\": {\n    \"strict\": true,\n    \"noImplicitAny\": true\n  }\n}\n",
    );
    // Modify BOM file
    write(
        d,
        "src/app/bom.ts",
        "\u{FEFF}export const A = 1;\nexport const B = 99;\nexport const C = 3;\n".as_bytes(),
    );
    // Add an unrecognized extension file containing NUL bytes -> must auto-route to Tier 1A
    write(d, "src/assets/data.bin", &[0x00, 0x01, 0xFF, 0xFE, 0x42]);

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack jsonc+bom+bin");
    assert_eq!(res["selfTestPassed"], true);
    assert!(strs(&res["files"]["tier1A"]).contains(&"src/assets/data.bin".to_string()));
    assert!(strs(&res["files"]["tier2"]).iter().any(|s| s.starts_with("tsconfig.json")));
    let ps1 = output_content(&res, 0);
    assert!(ps1.is_ascii());

    // Also test non-ASCII custom range label (branch name with Vietnamese chars)
    commit_all(d, "commit changes");
    let res_custom = pack_vdi_scripts(
        d,
        &VdiOptions {
            scope: "custom".into(),
            custom_range: "master..feature-nang-cap-nh\u{e2}n-s\u{1ef1}".into(),
            ..Default::default()
        },
    )
    .expect("pack custom non-ascii label");
    assert!(output_content(&res_custom, 0).is_ascii());

    // Verify BOM is preserved when applying Tier 2 hunk onto a BOM VDI file
    let vdi = tempfile::tempdir().unwrap();
    let v = vdi.path();
    write(
        v,
        "tsconfig.json",
        b"{\r\n  // comment\r\n  \"compilerOptions\": {\r\n    \"strict\": true\r\n  }\r\n}\r\n",
    );
    write(
        v,
        "src/app/bom.ts",
        "\u{FEFF}export const A = 1;\r\nexport const B = 2;\r\nexport const C = 3;\r\n".as_bytes(),
    );
    run_engine_in_sandbox(&ps1, v).expect("apply bom");
    let bom_after = read(v, "src/app/bom.ts");
    assert!(bom_after.starts_with('\u{FEFF}'), "UTF-8 BOM must be preserved");
    assert!(bom_after.contains("export const B = 99;\r\n"));
    assert_eq!(fs::read(v.join("src/assets/data.bin")).unwrap(), &[0x00, 0x01, 0xFF, 0xFE, 0x42]);
}

#[test]
fn atomic_abort_writes_zero_files_on_hunk_mismatch() {
    let td = setup_repo();
    let d = td.path();
    apply_feature_changes(d);
    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack");
    let content = output_content(&res, 0);

    // Simulated VDI where `app.routes.ts` diverged so Tier 2 fails -> ZERO files may be written!
    let vdi = tempfile::tempdir().unwrap();
    let v = vdi.path();
    write(v, "src/app/app.routes.ts", b"export const routes = [ /* completely different */ ];\r\n");
    write(v, "src/assets/i18n/vi.json", VI_BASE.as_bytes());
    write(v, "src/app/features/old/old.ts", b"export const OLD = 1;\n");

    let err = run_engine_in_sandbox(&content, v).expect_err("must safety-abort on unmatched hunk");
    assert!(err.to_string().contains("[SAFETY ABORT]"), "unexpected err: {err}");
    assert!(!v.join("src/app/features/emp/emp.ts").exists(), "Tier 1B must NOT be written on abort");
    assert_eq!(read(v, "src/assets/i18n/vi.json"), VI_BASE, "Tier 3 JSON must NOT be written on abort");
    assert!(v.join("src/app/features/old/old.ts").exists(), "Deletes must NOT run on abort");
}

#[test]
fn single_oversized_binary_splits_losslessly_under_145kb() {
    let td = setup_repo();
    let d = td.path();
    // 220KB incompressible PNG (> 145KB clipboard limit on its own!)
    let big_png = pseudo_random_bytes(220 * 1024, 99);
    write(d, "src/assets/images/hero-bg.png", &big_png);
    write(d, "src/app/features/emp/emp.ts", b"export const EMP = 1;\n");

    let res = pack_vdi_scripts(
        d,
        &VdiOptions {
            include_png: true,
            ..Default::default()
        },
    )
    .expect("pack oversized single binary");
    assert_eq!(res["selfTestPassed"], true);
    let outputs = res["outputs"].as_array().unwrap();
    assert!(outputs.len() >= 3, "expected code + multi-part asset scripts, got {}", outputs.len());
    for o in outputs {
        let size = o["sizeBytes"].as_u64().unwrap() as usize;
        assert!(
            size <= 145 * 1024,
            "{} exceeded 145KB clipboard cap ({size} bytes)",
            o["fileName"]
        );
    }

    // Apply on a fresh VDI sandbox in REVERSE order to prove order-independent SHA-256 reassembly!
    let vdi = tempfile::tempdir().unwrap();
    let v = vdi.path();
    for o in outputs.iter().rev() {
        run_engine_in_sandbox(o["content"].as_str().unwrap(), v).expect("apply chunk");
    }
    let reassembled = fs::read(v.join("src/assets/images/hero-bg.png")).unwrap();
    assert_eq!(reassembled, big_png, "reassembled binary must be byte-exact (lossless)");

    // Second pass of every script must report 0 changes (ALREADY up-to-date)
    for o in outputs {
        let out2 = run_engine_in_sandbox(o["content"].as_str().unwrap(), v).expect("2nd pass");
        assert!(is_zero_change(&out2), "expected 0 changes on 2nd pass:\n{out2}");
    }
}

#[test]
fn detect_clean_base_prefers_master_over_merged_features() {
    let td = setup_repo();
    let d = td.path();
    apply_feature_changes(d);
    commit_all(d, "feat work");
    // Simulate Viettel 2-branch flow: `features` already merged our branch (`features == HEAD`)!
    git(d, &["branch", "features", "HEAD"]);

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack must not pick 0-diff features");
    assert_eq!(res["scope"]["cleanRef"], "master");
    assert!(res["counts"]["total"].as_u64().unwrap() >= 3);
}

#[test]
fn rejects_flag_injection_and_skips_stray_docs() {
    let td = setup_repo();
    let d = td.path();
    write(d, "src/app/features/emp/emp.ts", b"export const E = 1;\n");
    write(d, "TLGP_notes.md", b"# notes\n");
    write(d, "spec.pdf", b"%PDF-1.4\n");
    write(d, "guide.docx", b"PK\x03\x04");
    commit_all(d, "add code and stray docs");

    let err = pack_vdi_scripts(
        d,
        &VdiOptions {
            scope: "custom".into(),
            custom_range: "--output=/tmp/x..HEAD".into(),
            ..Default::default()
        },
    )
    .expect_err("must reject flag-like custom ref");
    assert!(err.to_string().contains("không hợp lệ"), "got: {err}");

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack skipping stray docs");
    assert_eq!(strs(&res["files"]["tier1B"]), vec!["src/app/features/emp/emp.ts"]);
    assert!(strs(&res["files"]["tier1A"]).is_empty(), "stray pdf/docx must be skipped when exclude_docs=true");
}

#[test]
fn locate_hunk_survives_outer_context_edit_by_colleague() {
    let td = setup_repo();
    let d = td.path();
    // Base has 6 distinct lines so our hunk's outer pre[0] can be edited by a colleague on VDI
    let base_src = "export const L1 = 1;\nexport const L2 = 2;\nexport const L3 = 3;\nexport const L4 = 4;\nexport const L5 = 5;\nexport const L6 = 6;\n";
    let tgt_src = "export const L1 = 1;\nexport const L2 = 2;\nexport const L3 = 3;\nexport const NEW_LINE = 99;\nexport const L4 = 4;\nexport const L5 = 5;\nexport const L6 = 6;\n";
    git(d, &["checkout", "-q", "master"]);
    write(d, "src/app/core/shared.ts", base_src.as_bytes());
    commit_all(d, "add shared.ts");
    git(d, &["checkout", "-q", "-B", "feat"]);
    write(d, "src/app/core/shared.ts", tgt_src.as_bytes());

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack");
    let ps1 = output_content(&res, 0);

    // On VDI, colleague edited BOTH L1 (outer pre[0]) AND L4 (post[0]) — immediate preTail [L2, L3] still uniquely anchors!
    let vdi = tempfile::tempdir().unwrap();
    let v = vdi.path();
    let vdi_src = "export const L1 = 111;\r\nexport const L2 = 2;\r\nexport const L3 = 3;\r\nexport const L4 = 444;\r\nexport const L5 = 5;\r\nexport const L6 = 6;\r\n";
    write(v, "src/app/core/shared.ts", vdi_src.as_bytes());
    run_engine_in_sandbox(&ps1, v).expect("fallback preTail anchor must succeed");
    let after = read(v, "src/app/core/shared.ts");
    assert!(after.contains("export const L1 = 111;\r\n"));
    assert!(after.contains("export const NEW_LINE = 99;\r\n"));
    assert!(after.contains("export const L4 = 444;\r\n"));
    // 2nd pass idempotency!
    let out2 = run_engine_in_sandbox(&ps1, v).expect("2nd pass");
    assert!(is_zero_change(&out2), "expected 0 changes on 2nd pass:\n{out2}");
}

#[test]
fn pure_deletion_hunk_whose_tail_matches_pre_context_applies_and_is_cross_branch_safe() {
    let td = setup_repo();
    let d = td.path();
    let base_src = "\
export class OaMgmt {
  go(item: any): void {
    if (item.activeRole === AdminRoleType.CSKH) {
      this.router.navigate(['/community']);
      return;
    }

    if (item.activeRole === AdminRoleType.DIGITAL_UTILITY) {
      if (!item.verified) {
        this.toast.warning('unverified');
        return;
      }
      this.router.navigate(['/utilities']);
      return;
    }

    if (item.activeRole === AdminRoleType.PACKAGE_MANAGER) {
      this.router.navigate(['/subscription-package']);
      return;
    }
  }
}
";
    let tgt_src = "\
export class OaMgmt {
  go(item: any): void {
    if (item.activeRole === AdminRoleType.CSKH) {
      this.router.navigate(['/community']);
      return;
    }

    if (item.activeRole === AdminRoleType.PACKAGE_MANAGER) {
      this.router.navigate(['/subscription-package']);
      return;
    }
  }
}
";
    git(d, &["checkout", "-q", "master"]);
    write(d, "src/app/core/oa-mgmt.ts", base_src.as_bytes());
    commit_all(d, "add oa-mgmt");
    git(d, &["checkout", "-q", "-B", "feat"]);
    write(d, "src/app/core/oa-mgmt.ts", tgt_src.as_bytes());
    commit_all(d, "remove DIGITAL_UTILITY block");

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack pure deletion");
    assert_eq!(res["selfTestPassed"], true);
    let ps1 = output_content(&res, 0);

    // 1. Apply onto base (CRLF) deletes block + preserves CRLF + 2nd run is ALREADY
    let vdi1 = tempfile::tempdir().unwrap();
    write(
        vdi1.path(),
        "src/app/core/oa-mgmt.ts",
        base_src.replace('\n', "\r\n").as_bytes(),
    );
    run_engine_in_sandbox(&ps1, vdi1.path()).expect("apply onto base");
    let after1 = read(vdi1.path(), "src/app/core/oa-mgmt.ts");
    assert_eq!(after1, tgt_src.replace('\n', "\r\n"));
    let out1b = run_engine_in_sandbox(&ps1, vdi1.path()).expect("2nd pass base");
    assert!(is_zero_change(&out1b), "expected 0 changes on 2nd pass:\n{out1b}");

    // 2. Apply onto divergent branch where DIGITAL_UTILITY and PACKAGE_MANAGER never existed -> 0 changes (ALREADY)
    let vdi2 = tempfile::tempdir().unwrap();
    let divergent_src = "\
export class OaMgmt {\r
  go(item: any): void {\r
    if (item.activeRole === AdminRoleType.CSKH) {\r
      this.router.navigate(['/community']);\r
      return;\r
    }\r
\r
    this.router.navigate(['/oa-info']);\r
  }\r
}\r
";
    write(vdi2.path(), "src/app/core/oa-mgmt.ts", divergent_src.as_bytes());
    let out_div = run_engine_in_sandbox(&ps1, vdi2.path()).expect("divergent branch must not abort");
    assert!(is_zero_change(&out_div), "divergent branch must stay untouched:\n{out_div}");
    assert_eq!(read(vdi2.path(), "src/app/core/oa-mgmt.ts"), divergent_src);
}

#[test]
fn nearby_edits_separated_by_three_lines_stay_atomic_across_divergent_branch() {
    let td = setup_repo();
    let d = td.path();
    let base_src = "\
function run(flag: boolean): void {
  stepOne();
  stepTwo();
  middleAlpha();
  middleBeta();
  middleGamma();
  middleDelta();
  stepSeven();
  stepEight();
}
";
    let tgt_src = "\
function run(flag: boolean): void {
  stepOne();
  stepTwo();
  addedFirstHook();
  middleAlpha();
  middleBeta();
  middleGamma();
  middleDelta();
  addedSecondHook();
  stepSeven();
  stepEight();
}
";
    git(d, &["checkout", "-q", "master"]);
    write(d, "src/app/core/layout.ts", base_src.as_bytes());
    commit_all(d, "add layout");
    git(d, &["checkout", "-q", "-B", "feat"]);
    write(d, "src/app/core/layout.ts", tgt_src.as_bytes());

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack split hunks");
    let m: Value = serde_json::from_str(&decode_ps1_manifest(&output_content(&res, 0)).unwrap()).unwrap();
    assert_eq!(
        m["tier2"][0]["hunks"].as_array().unwrap().len(),
        2,
        "edits 4 lines apart must split into 2 independent atomic hunks under -U1"
    );
    let ps1 = output_content(&res, 0);

    // On VDI divergent branch, colleague changed the 4 middle lines!
    let vdi = tempfile::tempdir().unwrap();
    let vdi_src = "\
function run(flag: boolean): void {\r
  stepOne();\r
  stepTwo();\r
  colleagueCustomMiddle1();\r
  colleagueCustomMiddle2();\r
  stepSeven();\r
  stepEight();\r
}\r
";
    write(vdi.path(), "src/app/core/layout.ts", vdi_src.as_bytes());
    run_engine_in_sandbox(&ps1, vdi.path()).expect("apply both atomic hunks on divergent branch");
    let after = read(vdi.path(), "src/app/core/layout.ts");
    assert!(after.contains("addedFirstHook();\r\n"));
    assert!(after.contains("addedSecondHook();\r\n"));
    assert!(after.contains("colleagueCustomMiddle1();\r\n"));
    assert!(after.contains("colleagueCustomMiddle2();\r\n"));
    let out2 = run_engine_in_sandbox(&ps1, vdi.path()).expect("2nd pass");
    assert!(is_zero_change(&out2), "expected 0 changes on 2nd pass:\n{out2}");
}

#[test]
fn single_distinctive_anchor_blank_lines_and_eof_append_work_on_divergent_branch() {
    let td = setup_repo();
    let d = td.path();
    let base_src = "\
export class DemoService {
  private readonly primaryPermissionHandle = new Map<string, string>();

  // cache note below blank line
  private cache = new Map<string, any>();
  existingMethod(): void {}
}

export const EXISTING_MATRIX = { a: 1 };
";
    let tgt_src = "\
export class DemoService {
  private readonly primaryPermissionHandle = new Map<string, string>();
  private readonly categoryLookupCache = new Map<number, string>();

  // cache note below blank line
  private cache = new Map<string, any>();
  existingMethod(): void {}
}

export const EXISTING_MATRIX = { a: 1 };

export const UTILITIES_ALLOWED_CATEGORIES = ['Gi\u{00e1}o d\u{1ee5}c', 'Tr\u{01b0}\u{1edd}ng h\u{1ecdc}'];
";
    git(d, &["checkout", "-q", "master"]);
    write(d, "src/app/core/demo.service.ts", base_src.as_bytes());
    commit_all(d, "add demo.service");
    git(d, &["checkout", "-q", "-B", "feat"]);
    write(d, "src/app/core/demo.service.ts", tgt_src.as_bytes());

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack eof + distinctive anchor");
    let ps1 = output_content(&res, 0);

    // On VDI, colleague changed BOTH the cache comment/line below AND added extra exports right before EOF
    let vdi = tempfile::tempdir().unwrap();
    let vdi_src = "\
export class DemoService {\r
  private readonly primaryPermissionHandle = new Map<string, string>();\r
\r
  // colleague different comment\r
  private differentCache = new Set<string>();\r
  existingMethod(): void {}\r
}\r
\r
export const EXISTING_MATRIX = { a: 1 };\r
export const COLLEAGUE_EXTRA_CONST = true;\r
";
    write(vdi.path(), "src/app/core/demo.service.ts", vdi_src.as_bytes());
    run_engine_in_sandbox(&ps1, vdi.path()).expect("apply via distinctive anchor & atEof fallback");
    let after = read(vdi.path(), "src/app/core/demo.service.ts");
    assert!(after.contains("private readonly categoryLookupCache = new Map<number, string>();\r\n"));
    assert!(after.contains("private differentCache = new Set<string>();\r\n"));
    assert!(after.contains("export const COLLEAGUE_EXTRA_CONST = true;\r\n"));
    assert!(after.contains("export const UTILITIES_ALLOWED_CATEGORIES = "));
    let out2 = run_engine_in_sandbox(&ps1, vdi.path()).expect("2nd pass");
    assert!(is_zero_change(&out2), "expected 0 changes on 2nd pass:\n{out2}");
}

#[test]
fn skip_unmatched_pass2_is_idempotent_and_does_not_corrupt_newly_added_method() {
    let td = setup_repo();
    let d = td.path();
    let base_src = "\
export class LayoutCmp {
  other(flag: boolean): void {
    if (flag) {
      stepA();
    }
  }

  check(oaId: string): void {
    if (this.unverified) {
      this.router.navigate(['/oa-management/verify-management'], {
        queryParams: { oaAccountId: oaId },
      });
    }
  }

  keepBetween(): number {
    const a = 1;
    const b = 2;
    return a + b;
  }

  isRouteActive(): boolean {
    return true;
  }
}
";
    let tgt_src = "\
export class LayoutCmp {
  other(flag: boolean): void {
    if (flag) {
      stepA();
    }
  }

  check(oaId: string): void {
    if (this.unverified) {
      this.router.navigate(['/oa-management/verify-management'], {
        queryParams: { oaAccountId: oaId },
      });
    } else if (
      this.router.url.startsWith('/utilities') &&
      !this.canShowUtilitiesTab()
    ) {
      this.redirectIfUtilitiesNotAllowed(oaId);
    }
  }

  keepBetween(): number {
    const a = 1;
    const b = 2;
    return a + b;
  }

  private redirectIfUtilitiesNotAllowed(oaId: string): void {
    if (
      this.router.url.startsWith('/utilities') &&
      !this.canShowUtilitiesTab()
    ) {
      this.router.navigate(['/oa-management/oa-info'], {
        queryParams: { oaAccountId: oaId },
      });
    }
  }

  isRouteActive(): boolean {
    return true;
  }
}
";
    git(d, &["checkout", "-q", "master"]);
    write(d, "src/app/layouts/layout.ts", base_src.as_bytes());
    commit_all(d, "add layout");
    git(d, &["checkout", "-q", "-B", "feat"]);
    write(d, "src/app/layouts/layout.ts", tgt_src.as_bytes());
    commit_all(d, "add redirectIfUtilitiesNotAllowed");

    let res = pack_vdi_scripts(d, &VdiOptions::default()).expect("pack layout");
    let ps1 = output_content(&res, 0);

    // Divergent branch does NOT have `/oa-management/verify-management` or unique `}\n  }` tail in `check()`,
    // only `/oa-management/oa-info` inside the newly inserted method after pass 1.
    let vdi = tempfile::tempdir().unwrap();
    let divergent_src = "\
export class LayoutCmp {\r
  other(flag: boolean): void {\r
    if (flag) {\r
      stepA();\r
    }\r
  }\r
\r
  check(oaId: string): void {\r
    if (this.unverified) {\r
      this.router.navigate(['/oa-management/oa-info'], {\r
        queryParams: { oaAccountId: oaId },\r
      });\r
      this.onlyInDivergent();\r
      return;\r
    }\r
  }\r
\r
  keepBetween(): number {\r
    const a = 1;\r
    const b = 2;\r
    return a + b;\r
  }\r
\r
  isRouteActive(): boolean {\r
    return true;\r
  }\r
}\r
";
    write(vdi.path(), "src/app/layouts/layout.ts", divergent_src.as_bytes());

    let mut pass1_cmd = Command::new("node");
    let extract = "const fs=require('fs'),cp=require('child_process');\
         const ps=fs.readFileSync('p.ps1','utf8');\
         const b=ps.match(/\\$payloadB64\\s*=\\s*@'\\r?\\n([\\s\\S]*?)\\r?\\n'@/)[1].replace(/\\r?\\n/g,'');\
         const e=ps.match(/\\$engineJs\\s*=\\s*@'\\r?\\n([\\s\\S]*?)\\r?\\n'@/)[1];\
         fs.writeFileSync('.p.b64',b);fs.writeFileSync('.e.cjs',e);\
         cp.execFileSync(process.execPath,['.e.cjs','.p.b64'],{stdio:'inherit'});";
    write(vdi.path(), "p.ps1", ps1.as_bytes());
    write(vdi.path(), "package.json", b"{\"name\":\"x\"}\n");
    write(vdi.path(), "angular.json", b"{}\n");
    pass1_cmd
        .current_dir(vdi.path())
        .env("VDI_SKIP_UNMATCHED", "1")
        .args(["-e", extract]);
    let out1 = pass1_cmd.output().expect("run pass1");
    assert!(
        out1.status.success(),
        "pass 1 failed: {}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let out1_txt = String::from_utf8_lossy(&out1.stdout);
    assert!(out1_txt.contains("Skipped branch hunks: 1"), "expected hunk #1 skipped in pass 1:\n{out1_txt}");
    let after1 = read(vdi.path(), "src/app/layouts/layout.ts");
    assert!(after1.contains("private redirectIfUtilitiesNotAllowed(oaId: string): void {"));
    assert_eq!(after1.matches("private redirectIfUtilitiesNotAllowed").count(), 1);

    let out2 = Command::new("node")
        .current_dir(vdi.path())
        .env("VDI_SKIP_UNMATCHED", "1")
        .args([".e.cjs", ".p.b64"])
        .output()
        .expect("run pass2");
    assert!(
        out2.status.success(),
        "pass 2 failed: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let after2 = read(vdi.path(), "src/app/layouts/layout.ts");
    assert_eq!(
        after2, after1,
        "pass 2 with VDI_SKIP_UNMATCHED=1 must remain byte-for-byte identical to pass 1"
    );
    assert_eq!(
        after2.matches("this.redirectIfUtilitiesNotAllowed(oaId);").count(),
        0,
        "skipped hunk #1 must not false-match inside newly inserted method"
    );
}

#[test]
fn dry_run_apply_on_ref_verifies_pass1_pass2_and_detects_conflicts_cleanly() {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-b", "master"]);
    git(repo.path(), &["config", "user.email", "t@viettel.local"]);
    git(repo.path(), &["config", "user.name", "Test"]);
    git(repo.path(), &["config", "core.autocrlf", "false"]);
    write(
        repo.path(),
        "src/app/shared/helper.ts",
        b"export function a() { return 1; }\nexport function b() { return 2; }\nexport function c() { return 3; }\n",
    );
    commit_all(repo.path(), "base");

    // Divergent colleague target branch `features`
    git(repo.path(), &["checkout", "-b", "features"]);
    write(
        repo.path(),
        "src/app/shared/helper.ts",
        b"export function a() { return 1; }\nexport function b() { return 2; }\nexport function c() { return 3; }\nexport function colleagueFn() { return 99; }\n",
    );
    commit_all(repo.path(), "colleague");

    // Divergent conflicting branch `features-conflict`
    git(repo.path(), &["checkout", "master"]);
    git(repo.path(), &["checkout", "-b", "features-conflict"]);
    write(
        repo.path(),
        "src/app/shared/helper.ts",
        b"export function totallyRewritten() { return 42; }\n",
    );
    commit_all(repo.path(), "rewrite");

    // Our feature branch off master
    git(repo.path(), &["checkout", "master"]);
    git(repo.path(), &["checkout", "-b", "feat/my-change"]);
    write(
        repo.path(),
        "src/app/shared/helper.ts",
        b"export function a() { return 10; }\nexport function b() { return 2; }\nexport function c() { return 3; }\n",
    );
    write(repo.path(), "src/app/features/new.ts", b"export const X = 1;\n");
    commit_all(repo.path(), "my change");

    let pack_res = pack_vdi_scripts(
        repo.path(),
        &VdiOptions {
            scope: "branch".into(),
            base_ref: "master".into(),
            ..Default::default()
        },
    )
    .expect("pack");
    assert_eq!(pack_res["ok"], serde_json::json!(true));

    // 1. Dry-run against `features` (colleague appended function) -> Pass 1 + Pass 2 idempotent!
    let ok_res = vdi_packager::dry_run_apply_on_ref(repo.path(), "features", &[]).expect("dry-run features");
    assert_eq!(ok_res["pass1Ok"], serde_json::json!(true));
    assert_eq!(ok_res["pass2Idempotent"], serde_json::json!(true));
    assert_eq!(ok_res["changedCount"], serde_json::json!(2));

    // 2. Dry-run against `features-conflict` -> cleanly reports pass1Ok=false without mutating repo!
    let conflict_res =
        vdi_packager::dry_run_apply_on_ref(repo.path(), "features-conflict", &[]).expect("dry-run conflict");
    assert_eq!(conflict_res["pass1Ok"], serde_json::json!(false));
    assert!(conflict_res["error"].as_str().unwrap_or("").contains("SAFETY ABORT"));

    // Real working tree remains untouched (still on feat/my-change with clean tracked files)
    assert!(read(repo.path(), "src/app/shared/helper.ts").contains("return 10"));
}

#[test]
fn replacement_hunk_not_skipped_when_identical_added_block_exists_elsewhere() {
    let repo = setup_repo();
    let d = repo.path();
    let base_scss = "\
.modal-primary-btn {
  box-sizing: border-box;

  &:hover:not(:disabled) {
    background: #2d2d48;
  }

  &:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
}

.other-section {
  display: flex;
  gap: 8px;
}

.toolbar-submit-btn {
  padding: 8px 16px;
  box-sizing: border-box;

  &:hover {
    background: #2d2d48;
  }
}
";
    let target_scss = "\
.modal-primary-btn {
  box-sizing: border-box;

  &:hover:not(:disabled) {
    background: #2d2d48;
  }

  &:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
}

.other-section {
  display: flex;
  gap: 8px;
}

.toolbar-submit-btn {
  padding: 8px 16px;
  box-sizing: border-box;

  &:hover:not(:disabled) {
    background: #2d2d48;
  }

  &:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
}
";

    git(d, &["checkout", "-q", "master"]);
    write(d, "src/app/features/employee-management.scss", base_scss.as_bytes());
    commit_all(d, "add employee-management.scss");

    git(d, &["checkout", "-q", "-B", "feat-scss-dup-block"]);
    write(d, "src/app/features/employee-management.scss", target_scss.as_bytes());
    commit_all(d, "update toolbar-submit-btn hover/disabled states");

    let res = pack_vdi_scripts(
        d,
        &VdiOptions {
            scope: "branch".into(),
            base_ref: "master".into(),
            ..Default::default()
        },
    )
    .expect("replacement hunk must not be falsely skipped when identical block exists earlier");
    assert_eq!(res["selfTestPassed"], serde_json::json!(true));
    assert_eq!(res["counts"]["tier2"], serde_json::json!(1));
}

#[test]
fn non_contiguous_commits_coalesce_files_untouched_by_skipped_commit() {
    let repo = setup_repo();
    let d = repo.path();

    git(d, &["checkout", "-q", "master"]);
    write(
        d,
        "src/app/features/employee-management.html",
        b"<div class=\"wrap\">\n  <div class=\"old-toolbar\">\n    <span>Old</span>\n  </div>\n  <div class=\"table\">Table</div>\n</div>\n",
    );
    write(
        d,
        "src/app/shared/permission.ts",
        b"export const ALLOW_ALL = true;\n",
    );
    commit_all(d, "base html and permission");

    git(d, &["checkout", "-q", "-B", "feat-skip-mid"]);
    // Commit 1: refactor toolbar in employee-management.html
    write(
        d,
        "src/app/features/employee-management.html",
        b"<div class=\"wrap\">\n  <div class=\"new-toolbar\">\n    <input type=\"text\" class=\"search\" />\n    <label class=\"item\">All</label>\n  </div>\n  <div class=\"table\">Table</div>\n</div>\n",
    );
    commit_all(d, "commit 1: new toolbar");
    let c1 = git(d, &["rev-parse", "HEAD"]);

    // Commit 2 (UNSELECTED intermediate commit): touches ONLY permission.ts, NOT employee-management.html
    write(
        d,
        "src/app/shared/permission.ts",
        b"export const ALLOW_ALL = false;\nexport const HIDE_UTILITIES = true;\n",
    );
    commit_all(d, "commit 2: skipped permission change");

    // Commit 3: modifies lines INSIDE commit 1's newly added toolbar (e.g. SonarQube a11y fixes)
    write(
        d,
        "src/app/features/employee-management.html",
        b"<div class=\"wrap\">\n  <div class=\"new-toolbar\">\n    <label for=\"s\" class=\"sr-only\">Search</label>\n    <input id=\"s\" type=\"text\" class=\"search\" />\n    <button type=\"button\" class=\"item\">All</button>\n  </div>\n  <div class=\"table\">Table</div>\n</div>\n",
    );
    commit_all(d, "commit 3: a11y fixes inside new toolbar");
    let c3 = git(d, &["rev-parse", "HEAD"]);

    // Pick C1 + C3 (skipping C2): must coalesce employee-management.html cleanly and pass self-test + Pass 2 idempotency!
    let res = pack_vdi_scripts(
        d,
        &VdiOptions {
            scope: "commits".into(),
            selected_commits: vec![c1, c3],
            ..Default::default()
        },
    )
    .expect("coalesced non-contiguous commits must pass self-test and idempotency");
    assert_eq!(res["selfTestPassed"], serde_json::json!(true));
    assert_eq!(res["counts"]["total"], serde_json::json!(1));
    assert_eq!(res["counts"]["tier2"], serde_json::json!(1));
}


