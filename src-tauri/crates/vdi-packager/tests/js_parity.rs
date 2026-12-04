//! Byte-level parity against the legacy Node.js packager (skipped when the legacy
//! script is not present next to the Rust project).

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use vdi_packager::{decode_ps1_manifest, pack_vdi_scripts, VdiOptions};

fn legacy_script() -> Option<PathBuf> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../figma-agy-studio/desktop/scripts/vdi-packager.mjs");
    p.exists().then(|| p.canonicalize().unwrap())
}

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
}

fn write(dir: &Path, rel: &str, content: &[u8]) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

/// Runs the legacy JS packager, returns (result without outputs[].content, [contents]).
fn run_js(script: &Path, repo: &Path, opts_json: &str) -> (Value, Vec<String>) {
    let code = format!(
        "import({:?}).then(m=>{{const r=m.packVdiScripts({:?},{});process.stdout.write(JSON.stringify(r));}}).catch(e=>{{console.error(e.message);process.exit(3);}})",
        format!("file://{}", script.display()),
        repo.display().to_string(),
        opts_json
    );
    let out = Command::new("node").arg("-e").arg(code).output().expect("node");
    assert!(out.status.success(), "legacy failed: {}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let contents = v["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["content"].as_str().unwrap().to_string())
        .collect();
    (v, contents)
}

fn strip_payload(ps: &str) -> String {
    let re = regex::Regex::new(r"(?s)\$payloadB64 = @'\r\n.*?\r\n'@").unwrap();
    re.replace(ps, "<payload>").into_owned()
}

fn compare(repo: &Path, opts_json: &str, opts: &VdiOptions) {
    let Some(script) = legacy_script() else {
        eprintln!("legacy script not found, skipping parity test");
        return;
    };
    let (js, js_contents) = run_js(&script, repo, opts_json);
    let rs = pack_vdi_scripts(repo, opts).expect("rust pack");
    eprintln!("parity counts={} files={}", rs["counts"], rs["files"]);
    assert_eq!(rs["scope"], js["scope"]);
    assert_eq!(rs["counts"], js["counts"]);
    assert_eq!(rs["files"], js["files"]);
    let rs_outputs = rs["outputs"].as_array().unwrap();
    assert_eq!(rs_outputs.len(), js_contents.len());
    for (o, js_c) in rs_outputs.iter().zip(js_contents.iter()) {
        let rs_c = o["content"].as_str().unwrap();
        assert_eq!(decode_ps1_manifest(rs_c).unwrap(), decode_ps1_manifest(js_c).unwrap());
        assert_eq!(strip_payload(rs_c), strip_payload(js_c));
    }
    let names = |v: &Value| -> Vec<String> {
        v["outputs"].as_array().unwrap().iter().map(|o| o["fileName"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names(&rs), names(&js));
}

#[test]
fn parity_with_legacy_js_packager() {
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("node not available, skipping");
        return;
    }
    let td = tempfile::tempdir().unwrap();
    let d = td.path();
    git(d, &["init", "-q"]);
    git(d, &["symbolic-ref", "HEAD", "refs/heads/master"]);
    git(d, &["config", "user.email", "t@example.com"]);
    git(d, &["config", "user.name", "Test"]);
    git(d, &["config", "core.autocrlf", "false"]);
    git(d, &["config", "commit.gpgsign", "false"]);
    let routes: String = (0..40)
        .map(|i| format!("  {{ path: 'p{}', component: C{} }},\n", i % 7, i))
        .collect();
    write(d, "src/app/app.routes.ts", format!("export const routes = [\n{routes}];\n").as_bytes());
    write(
        d,
        "src/assets/i18n/vi.json",
        "{\n  \"10\": \"m\u{1b0}\u{1edd}i\",\n  \"2\": \"hai\",\n  \"A\": {\n    \"x\": \"Xin ch\u{e0}o\",\n    \"n\": 1.5\n  },\n  \"B\": [1, 2]\n}\n".as_bytes(),
    );
    write(d, "src/app/core/index.ts", b"export * from './a';\r\nexport * from './b';\r\n");
    write(d, "src/app/features/Old.ts", b"old\n");
    write(d, "src/app/features/_x/z.ts", b"z\n");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "--no-verify", "-m", "base"]);
    git(d, &["checkout", "-q", "-b", "feat"]);

    // repeated lines -> context expansion; modifications + additions + deletions
    let mut lines: Vec<String> = routes.lines().map(str::to_string).collect();
    lines.insert(10, "  { path: 'p3', component: NEW1 },".into());
    lines[20] = "  { path: 'changed', component: CHG },".into();
    lines.remove(30);
    lines.push("  { path: 'tail', component: TAIL },".into());
    write(
        d,
        "src/app/app.routes.ts",
        format!("export const routes = [\n{}\n];\n", lines.join("\n")).as_bytes(),
    );
    write(
        d,
        "src/assets/i18n/vi.json",
        "{\n  \"2\": \"hai2\",\n  \"10\": \"m\u{1b0}\u{1edd}i\",\n  \"A\": {\n    \"x\": \"Xin ch\u{e0}o\",\n    \"n\": 2.0,\n    \"new\": \"M\u{1edb}i \\u0001 \\\"q\\\"\"\n  },\n  \"B\": [1, 2, 3],\n  \"1\": true\n}\n"
            .as_bytes(),
    );
    write(d, "src/app/core/index.ts", b"export * from './a';\r\nexport * from './b';\r\nexport * from './c';\r\n");
    fs::remove_file(d.join("src/app/features/Old.ts")).unwrap();
    write(d, "src/app/features/new-thing/New.ts", "// m\u{1edb}i\nexport const N = 1;\n".as_bytes());
    write(d, "src/app/features/new-thing/a_b.ts", b"x\n");
    write(d, "src/app/features/new-thing/a-b.ts", b"x\n");
    write(d, "src/app/features/new-thing/A.ts", b"x\n");
    write(d, "src/assets/img/i.png", &[0x89, b'P', b'N', b'G', 0, 0xff, 0xfe, 1, 2, 3]);
    git(d, &["mv", "src/app/features/_x/z.ts", "src/app/features/_x/zz.ts"]);

    compare(
        d,
        "{scope:'branch',includePng:true,excludeDocs:true}",
        &VdiOptions {
            include_png: true,
            ..Default::default()
        },
    );
    compare(d, "{scope:'branch'}", &VdiOptions::default());

    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "--no-verify", "-m", "feat"]);
    compare(
        d,
        "{scope:'custom',customRange:'master..HEAD',includePng:true}",
        &VdiOptions {
            scope: "custom".into(),
            custom_range: "master..HEAD".into(),
            include_png: true,
            ..Default::default()
        },
    );
}
