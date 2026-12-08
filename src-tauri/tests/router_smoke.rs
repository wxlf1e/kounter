//! Integration smoke test of the API router (no Tauri app, no HTTP port).

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use figma_agy_studio_lib::router::handle;
use figma_agy_studio_lib::split_url;
use figma_agy_studio_lib::state::AppState;
use serde_json::{json, Value};

async fn call(state: &Arc<AppState>, method: &str, url: &str, body: Value) -> (u16, Value) {
    let (path, query) = split_url(url);
    let r = handle(state.clone(), method, &path, &query, body).await;
    (r.status, r.data)
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

#[test]
fn split_url_decodes_path_and_query() {
    let (p, q) = split_url("/api/tasks/feat-1/vdi-content?fileName=vdi-apply%201.ps1&x=a+b&flag");
    assert_eq!(p, "/api/tasks/feat-1/vdi-content");
    assert_eq!(q.get("fileName").unwrap(), "vdi-apply 1.ps1");
    assert_eq!(q.get("x").unwrap(), "a b");
    assert_eq!(q.get("flag").unwrap(), "");
    let (p2, q2) = split_url("/api/tasks");
    assert_eq!(p2, "/api/tasks");
    assert!(q2.is_empty());
    let _: HashMap<String, String> = q2;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn router_smoke() {
    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let state = Arc::new(AppState::new(tasks_dir.clone(), repo.clone(), 0));
    let events = state.events.subscribe();

    // GET /api/tasks (empty)
    let (st, data) = call(&state, "GET", "/api/tasks", json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["ok"], true);
    assert_eq!(data["tasks"], json!([]));
    assert_eq!(data["defaultRepoPath"], repo.to_string_lossy().as_ref());

    // POST /api/tasks
    let (st, data) = call(&state, "POST", "/api/tasks", json!({ "title": "Smoke" })).await;
    assert_eq!(st, 201);
    let task_id = data["task"]["id"].as_str().unwrap().to_string();
    assert_eq!(data["task"]["title"], "Smoke");
    assert_eq!(data["task"]["repoPath"], repo.to_string_lossy().as_ref());
    assert_eq!(data["task"]["status"], "idle");
    assert_eq!(data["task"]["conversationId"], Value::Null);

    // PATCH /api/tasks/:id — only whitelisted keys are applied.
    let (st, data) = call(
        &state,
        "PATCH",
        &format!("/api/tasks/{task_id}"),
        json!({ "title": "Smoke 2", "tlnvScope": "UC01", "notAllowed": 1, "tlgpConfig": {"branches": "a"} }),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(data["task"]["title"], "Smoke 2");
    assert_eq!(data["task"]["tlnvScope"], "UC01");
    assert!(data["task"].get("notAllowed").is_none());
    assert_eq!(data["task"]["tlgpConfig"], json!({"branches": "a"}));

    // POST /api/figma-bundle?taskId=
    let bundle = json!({
        "meta": {"nodeId": "1:2", "nodeName": "Login", "fileName": "App", "pageName": "P", "width": 375, "height": 812},
        "referencePngBase64": b64(b"png"),
        "rawHtml": "<div></div>",
        "rawCss": "",
        "ir": {"type": "FRAME"},
        "assets": [{"fileName": "logo-1.svg", "mimeType": "image/svg+xml", "kind": "svg", "sizeBytes": 6, "base64": b64(b"<svg/>")}]
    });
    let (st, data) = call(&state, "POST", &format!("/api/figma-bundle?taskId={task_id}"), bundle).await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["ok"], true);
    assert_eq!(data["taskId"], task_id.as_str());
    let screen_id = data["screenId"].as_str().unwrap().to_string();
    assert_eq!(data["task"]["screens"][0]["id"], screen_id.as_str());
    assert_eq!(data["task"]["title"], "Smoke 2");
    assert!(tasks_dir.join(&task_id).join("screens").join(&screen_id).join("reference.png").exists());

    // Bundle without taskId creates a new task named after the Figma file.
    let (st, data) = call(&state, "POST", "/api/figma-bundle", json!({"meta": {"fileName": "Other"}})).await;
    assert_eq!(st, 200);
    let other_id = data["taskId"].as_str().unwrap().to_string();
    assert_eq!(data["task"]["title"], "Other");
    assert_eq!(data["task"]["screens"][0]["name"], "Screen 1");

    // PATCH screen
    let (st, data) = call(
        &state,
        "PATCH",
        &format!("/api/tasks/{task_id}/screens/{screen_id}"),
        json!({"routeHint": "/login", "included": false}),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(data["task"]["screens"][0]["routeHint"], "/login");
    assert_eq!(data["task"]["screens"][0]["included"], false);
    let (st, _) = call(&state, "PATCH", &format!("/api/tasks/{task_id}/screens/nope"), json!({})).await;
    assert_eq!(st, 404);

    // Docs (base64 markdown) → digest
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/docs"),
        json!({"category": "tlnv", "files": [{"name": "tlnv spec.md", "base64": b64("# UC: Đăng nhập\nabc".as_bytes())}]}),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["task"]["tlnvFiles"][0]["name"], "tlnv_spec.md");
    assert_eq!(data["task"]["tlnvFiles"][0]["linked"], false);
    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/tlnv-digest"), json!({})).await;
    assert_eq!(st, 200);
    let digest_content = data["content"].as_str().unwrap();
    let toc_line = digest_content
        .lines()
        .find(|l| l.starts_with("- tlnv_spec.md (digest L") && l.ends_with("): UC: Đăng nhập"))
        .expect("TOC line for UC: Đăng nhập");
    let ln_str = toc_line
        .split("(digest L")
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let ln: usize = ln_str.parse().unwrap();
    assert_eq!(digest_content.lines().nth(ln - 1), Some("# UC: Đăng nhập"));
    assert!(data["digestPath"]
        .as_str()
        .unwrap()
        .replace('\\', "/")
        .ends_with("docs/tlnv-digest.md"));

    // GET tlgp-info
    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/tlgp-info"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["ok"], true);
    for k in ["annotatorInstalled", "skillInstalled", "gdocsInstalled", "pythonDocxAvailable", "pillowAvailable"] {
        assert!(data["status"][k].is_boolean(), "{k}");
    }
    assert!(data["status"]["pythonBin"].is_string());
    assert_eq!(data["git"], json!({"currentBranch": "", "branches": []}));
    assert_eq!(data["files"], json!([]));
    assert!(data["history"].is_array());

    // 1-Click Export Screen Assets into Repo + verify Antigravity Context Packet & Visual Parity Prompt include them
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/export-screen-assets"),
        json!({ "screenId": screen_id, "iconDir": "src/assets/icon", "imageDir": "src/assets/images", "addPrefix": true }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["iconCount"], 1);
    assert_eq!(data["saved"][0]["relPath"], "src/assets/icon/ic_logo-1.svg");
    assert!(repo.join("src/assets/icon/ic_logo-1.svg").exists());

    // Re-include screen so agent-preview-prompt lists its exported repo asset path
    let (st, _) = call(
        &state,
        "PATCH",
        &format!("/api/tasks/{task_id}/screens/{screen_id}"),
        json!({"included": true}),
    )
    .await;
    assert_eq!(st, 200);
    let (st, ctx_data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/agent-preview-prompt"),
        json!({ "mode": "accept-edits" }),
    )
    .await;
    assert_eq!(st, 200, "{ctx_data}");
    let ctx_prompt = ctx_data["prompt"].as_str().unwrap();
    assert!(
        ctx_prompt.contains("[EXPORTED] src/assets/icon/ic_logo-1.svg"),
        "Context packet must include exported repo asset path: {ctx_prompt}"
    );

    // Visual Parity Prompt + safe URL guard on capture-live-screen
    let (st, vp) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/visual-parity-prompt"),
        json!({ "screenId": screen_id, "feedbackNote": "Padding header hoi rong 8px" }),
    )
    .await;
    assert_eq!(st, 200, "{vp}");
    let vp_text = vp["prompt"].as_str().unwrap();
    assert!(vp_text.contains("reference.png"), "{vp_text}");
    assert!(vp_text.contains("src/assets/icon/ic_logo-1.svg"), "{vp_text}");
    assert!(vp_text.contains("Padding header hoi rong 8px"), "{vp_text}");

    let (st, bad_cap) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/capture-live-screen"),
        json!({ "screenId": screen_id, "url": "file:///etc/passwd" }),
    )
    .await;
    assert_eq!(st, 500, "{bad_cap}");
    assert!(bad_cap["error"].as_str().unwrap_or("").contains("http://"));

    // VDI guards + listing + preflight & history fields
    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-content?fileName=evil.sh"), json!({})).await;
    assert_eq!(st, 500);
    assert_eq!(data, json!({"ok": false, "error": "Tên file .ps1 không hợp lệ"}));
    let (st, _) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-content"), json!({})).await;
    assert_eq!(st, 404);
    std::fs::write(repo.join("vdi-apply.ps1"), "Write-Host 'xin chào'").unwrap();
    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-content"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["fileName"], "vdi-apply.ps1");
    assert_eq!(data["sizeBytes"], "Write-Host 'xin chào'".len());
    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-files"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["files"][0]["name"], "vdi-apply.ps1");
    assert!(data["preflight"].is_object());
    assert!(data["history"].is_array());
    let (st, data) = call(&state, "DELETE", &format!("/api/tasks/{task_id}/vdi-file"), json!({"fileName": "vdi-apply.ps1"})).await;
    assert_eq!(st, 200);
    assert_eq!(data["files"], json!([]));

    // POST /api/export-assets: routes icons -> src/assets/icon and images/large illustrations -> src/assets/images.
    let raw_svg = r##"<svg width="24" height="24" fill="none" xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="paint0_linear"><stop stop-color="#EE0033"/></linearGradient></defs><g></g><path id="Layer 1" d="M2 2H22V22H2Z" fill="url(#paint0_linear)"/></svg>"##;
    let large_illu_svg = r##"<svg width="240" height="160" viewBox="0 0 240 160" fill="none" xmlns="http://www.w3.org/2000/svg"><rect width="240" height="160" fill="#F5F5F5"/></svg>"##;
    let (st, data) = call(
        &state,
        "POST",
        "/api/export-assets",
        json!({
            "taskId": task_id,
            "iconDir": "src/assets/icon",
            "imageDir": "src/assets/images/employee",
            "addPrefix": true,
            "options": {
                "preset": "clean",
                "prefixIds": true,
                "removeUnusedIds": true,
                "ensureViewBox": true,
                "cleanRedundant": true,
                "currentColor": false
            },
            "assets": [
                {
                    "fileName": "star.svg",
                    "kind": "svg",
                    "mimeType": "image/svg+xml",
                    "svg": raw_svg
                },
                {
                    "fileName": "empty-state.svg",
                    "kind": "svg",
                    "mimeType": "image/svg+xml",
                    "svg": large_illu_svg
                },
                {
                    "fileName": "hero.png",
                    "kind": "png@2x",
                    "mimeType": "image/png",
                    "base64": b64(b"\x89PNG\r\n\x1a\nfakepng"),
                    "width": 200,
                    "height": 100
                }
            ]
        }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["ok"], true);
    assert_eq!(data["iconCount"], 1);
    assert_eq!(data["imageCount"], 2);
    assert_eq!(data["saved"].as_array().unwrap().len(), 3);
    assert_eq!(data["saved"][0]["fileName"], "ic_star.svg");
    assert_eq!(data["saved"][0]["category"], "icon");
    assert_eq!(data["saved"][0]["relPath"], "src/assets/icon/ic_star.svg");
    assert_eq!(data["saved"][0]["prefixedIdCount"], 1);
    assert_eq!(data["saved"][1]["fileName"], "img_empty-state.svg");
    assert_eq!(data["saved"][1]["category"], "image");
    assert_eq!(data["saved"][1]["relPath"], "src/assets/images/employee/img_empty-state.svg");
    assert_eq!(data["saved"][2]["fileName"], "img_hero.png");
    assert_eq!(data["saved"][2]["category"], "image");
    assert_eq!(data["saved"][2]["relPath"], "src/assets/images/employee/img_hero.png");
    let saved_svg = std::fs::read_to_string(repo.join("src/assets/icon/ic_star.svg")).unwrap();
    assert!(saved_svg.contains("viewBox=\"0 0 24 24\""), "{saved_svg}");
    assert!(!saved_svg.contains("id=\"paint0_linear\""), "{saved_svg}");
    assert!(!saved_svg.contains("id=\"Layer 1\""), "{saved_svg}");
    assert!(!saved_svg.contains("<g></g>"), "{saved_svg}");
    assert!(repo.join("src/assets/images/employee/img_empty-state.svg").exists());
    assert!(repo.join("src/assets/images/employee/img_hero.png").exists());

    // Path traversal and empty assets must be rejected.
    let (st, data) = call(
        &state,
        "POST",
        "/api/export-assets",
        json!({
            "iconDir": "../outside",
            "assets": [{ "fileName": "a.svg", "svg": "<svg/>" }]
        }),
    )
    .await;
    assert_eq!(st, 500);
    assert!(data["error"].as_str().unwrap().contains("iconDir"));

    let (st, _) = call(&state, "POST", "/api/export-assets", json!({ "assets": [] })).await;
    assert_eq!(st, 400);

    // open-path outside allowed roots is rejected.
    let (st, data) = call(&state, "POST", &format!("/api/tasks/{task_id}/open-path"), json!({"absPath": "/etc/hosts"})).await;
    assert_eq!(st, 500);
    assert_eq!(data["error"], "Đường dẫn không hợp lệ hoặc không tồn tại");

    // Settings & environment diagnostics endpoints
    let (st, data) = call(&state, "GET", "/api/settings", json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["ok"], true);
    let (st, data) = call(&state, "GET", "/api/env-check", json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["ok"], true);

    // Run with a missing repo fails fast with a clear Vietnamese error before spawning `agy`.
    let (st, _) = call(&state, "PATCH", &format!("/api/tasks/{task_id}"), json!({"repoPath": "/definitely/missing/repo"})).await;
    assert_eq!(st, 200);
    let (st, data) = call(&state, "POST", &format!("/api/tasks/{task_id}/run"), json!({"mode": "plan"})).await;
    assert_eq!(st, 500, "{data}");
    assert_eq!(data["ok"], false);
    assert!(data["error"].as_str().unwrap_or("").contains("Thư mục Repo đích không tồn tại"), "{data}");
    let (st, _) = call(&state, "POST", &format!("/api/tasks/{task_id}/stop"), json!({})).await;
    assert_eq!(st, 200);
    let _ = events;

    // Unknown task / route
    let (st, data) = call(&state, "GET", "/api/tasks/feat-nope/tlgp-info", json!({})).await;
    assert_eq!(st, 404);
    assert_eq!(data, json!({"ok": false, "error": "Feature không tồn tại"}));
    let (st, _) = call(&state, "GET", &format!("/api/tasks/{task_id}/unknown"), json!({})).await;
    assert_eq!(st, 404);

    // DELETE screen + tasks
    let (st, data) = call(&state, "DELETE", &format!("/api/tasks/{task_id}/screens/{screen_id}"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["task"]["screens"], json!([]));
    assert!(!tasks_dir.join(&task_id).join("screens").join(&screen_id).exists());
    // Focus the task, then delete it and verify `.focus.json` is cleaned up.
    let (st, _) = call(&state, "POST", "/api/studio/focus", json!({"taskId": task_id, "tab": "inputs"})).await;
    assert_eq!(st, 200);
    assert!(tasks_dir.join(".focus.json").exists());

    for id in [&task_id, &other_id] {
        let (st, data) = call(&state, "DELETE", &format!("/api/tasks/{id}"), json!({})).await;
        assert_eq!(st, 200);
        assert_eq!(data, json!({"ok": true}));
        assert!(!tasks_dir.join(id).exists());
    }
    assert!(!tasks_dir.join(".focus.json").exists());
    let (_, data) = call(&state, "GET", "/api/tasks", json!({})).await;
    assert_eq!(data["tasks"], json!([]));
}

fn git(repo: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git").args(args).current_dir(repo).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn router_health_security_and_git_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "master"]);
    git(&repo, &["config", "user.email", "t@kounter.local"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("app.ts"), "export const a = 1;\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    git(&repo, &["branch", "feat/x"]);
    let state = Arc::new(AppState::new(tasks_dir.clone(), repo.clone(), 0));
    let repo_s = repo.to_string_lossy().to_string();

    // Health probe
    let (st, data) = call(&state, "GET", "/api/health", json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["ok"], true);
    assert!(data["version"].is_string());

    // Git Guard: a single space is reported as whitespace-only dirty
    std::fs::write(repo.join("app.ts"), "export const a = 1; \n").unwrap();
    let (st, data) = call(&state, "GET", "/api/git/status", json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(data["currentBranch"], "master");
    assert_eq!(data["dirtyCount"], 1);
    assert_eq!(data["whitespaceOnlyCount"], 1);

    // Dirty tree blocks switching by default
    let (st, data) = call(&state, "POST", "/api/git/switch", json!({ "repoPath": repo_s, "branch": "feat/x" })).await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["needsDirtyAction"], true);

    // Discard whitespace-only -> clean -> switch succeeds + emits branch-switched
    let mut events = state.events.subscribe();
    let (st, data) = call(&state, "POST", "/api/git/discard-whitespace", json!({ "repoPath": repo_s })).await;
    assert_eq!(st, 200);
    assert_eq!(data["count"], 1);
    let (st, data) = call(&state, "POST", "/api/git/switch", json!({ "repoPath": repo_s, "branch": "feat/x" })).await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["switched"], true);
    let mut saw_switch = false;
    while let Ok(ev) = events.try_recv() {
        if format!("{ev:?}").contains("branch-switched") {
            saw_switch = true;
        }
    }
    assert!(saw_switch, "branch-switched event must be broadcast");

    // Invalid branch / bad stash ref / missing repo are rejected
    let (st, _) = call(&state, "POST", "/api/git/switch", json!({ "repoPath": repo_s, "branch": "--force" })).await;
    assert_eq!(st, 500);
    let (st, _) = call(&state, "POST", "/api/git/stash-pop", json!({ "repoPath": repo_s, "stashRef": "HEAD" })).await;
    assert_eq!(st, 500);
    let (st, _) = call(&state, "POST", "/api/git/switch", json!({ "repoPath": "/definitely/missing", "branch": "x" })).await;
    assert_eq!(st, 500);

    // Security regression: open-path must never allow `/` or symlink escapes
    let (st, data) = call(&state, "POST", "/api/tasks", json!({ "title": "Sec" })).await;
    assert_eq!(st, 201);
    let task_id = data["task"]["id"].as_str().unwrap().to_string();
    let (st, _) = call(&state, "PATCH", &format!("/api/tasks/{task_id}"), json!({ "repoPath": "" })).await;
    assert_eq!(st, 200);
    let (st, data) = call(&state, "POST", &format!("/api/tasks/{task_id}/open-path"), json!({ "absPath": "/" })).await;
    assert_eq!(st, 500, "{data}");
    let (st, _) = call(&state, "POST", &format!("/api/tasks/{task_id}/open-path"), json!({ "absPath": "" })).await;
    assert_eq!(st, 500);
    #[cfg(unix)]
    {
        let link = tasks_dir.join(&task_id).join("escape");
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        let (st, data) = call(
            &state,
            "POST",
            &format!("/api/tasks/{task_id}/open-path"),
            json!({ "absPath": link.join("hosts").to_string_lossy() }),
        )
        .await;
        assert_eq!(st, 500, "symlink escape must be rejected: {data}");
    }
    let (st, _) = call(&state, "DELETE", &format!("/api/tasks/{task_id}"), json!({})).await;
    assert_eq!(st, 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bugfix_trace_patch_and_be_issue_routes() {
    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q", "-b", "master"]);
    git(&repo, &["config", "user.email", "t@kounter.local"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("src/app.ts"), "export const app = 1;\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let state = Arc::new(AppState::new(tasks_dir.clone(), repo.clone(), 0));

    let (st, data) = call(&state, "POST", "/api/tasks", json!({ "title": "Bugfix Trace" })).await;
    assert_eq!(st, 201);
    let task_id = data["task"]["id"].as_str().unwrap().to_string();

    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/bugs"),
        json!({ "ht": "Luu bi loi 500", "mm": "Luu thanh cong", "title": "Loi API 500" }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    let bug_id = data["addedIds"][0].as_str().unwrap().to_string();

    // PATCH networkSnippet
    let snippet = "{\"status\":500,\"message\":\"Internal Error\"}";
    let (st, data) = call(
        &state,
        "PATCH",
        &format!("/api/tasks/{task_id}/bugfix/bugs/{bug_id}"),
        json!({ "networkSnippet": snippet }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["workspace"]["bugs"][0]["networkSnippet"], snippet);

    // POST status be_issue
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/bugs/{bug_id}/status"),
        json!({ "status": "be_issue" }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["workspace"]["bugs"][0]["status"], "be_issue");

    // Seed a trace and verify clearTrace: true clears it
    let mut ws = figma_agy_studio_lib::bugfix::load_workspace(&tasks_dir, &task_id).unwrap();
    ws.bugs[0].trace = Some(figma_agy_studio_lib::bugfix::BugTraceResult {
        verdict: "be".into(),
        verdict_headline: "BE loi".into(),
        ui_location: String::new(),
        code_path: String::new(),
        code_file: None,
        code_line: None,
        api_endpoint: String::new(),
        api_fields: String::new(),
        explanation: vec![],
        handoff_message: String::new(),
        network_needed_hint: None,
        traced_at: "2026-01-01T00:00:00Z".into(),
    });
    figma_agy_studio_lib::bugfix::save_workspace(&tasks_dir, &task_id, &ws).unwrap();

    let (st, data) = call(
        &state,
        "PATCH",
        &format!("/api/tasks/{task_id}/bugfix/bugs/{bug_id}"),
        json!({ "clearTrace": true }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert!(data["workspace"]["bugs"][0]["trace"].is_null());

    // POST trace fails cleanly when start_agy_run errors synchronously and restores prev_status (not stuck in "tracing")
    {
        let mut runs = state.active_runs.lock().unwrap();
        runs.insert(
            task_id.clone(),
            figma_agy_studio_lib::state::RunHandle {
                run_id: "run-existing".into(),
                pid: None,
                kill_tx: None,
            },
        );
    }
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/bugs/{bug_id}/trace"),
        json!({}),
    )
    .await;
    assert_eq!(st, 500, "{data}");
    let ws_after = figma_agy_studio_lib::bugfix::load_workspace(&tasks_dir, &task_id).unwrap();
    assert_eq!(ws_after.bugs[0].status, "be_issue");

    // Seed warm session state, then verify POST /bugfix/session/reset clears it cleanly
    figma_agy_studio_lib::bugfix::record_warm_session_turn(&tasks_dir, &task_id, "conv-warm-1", true).unwrap();
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/session/reset"),
        json!({}),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["ok"], true);
    assert!(data["workspace"]["warmConversationId"].is_null());
    assert_eq!(data["workspace"]["warmSessionTurns"], 0);

    // Seed invariant and verify DELETE /bugfix/invariants/:invId removes it cleanly
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/invariants"),
        json!({ "bugId": bug_id, "rule": "Khong reset pageIndex khi dong modal" }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    let inv_id = data["workspace"]["invariants"][0]["id"].as_str().unwrap().to_string();
    let (st, data) = call(
        &state,
        "DELETE",
        &format!("/api/tasks/{task_id}/bugfix/invariants/{inv_id}"),
        json!({}),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["workspace"]["invariants"].as_array().unwrap().len(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bizflow_handbook_routes_and_gap_resolution() {
    use figma_agy_studio_lib::bizflow::{
        BusinessHandbook, HandbookAction, HandbookGap, HandbookScreen, SCHEMA_VERSION,
    };

    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src/app/features/orders")).unwrap();
    std::fs::write(
        repo.join("src/app/features/orders/orders.component.ts"),
        "export class OrdersComponent {}\n",
    )
    .unwrap();

    let state = Arc::new(AppState::new(tasks_dir.clone(), repo.clone(), 0));

    let (st, data) = call(&state, "POST", "/api/tasks", json!({ "title": "Bizflow Handbook" })).await;
    assert_eq!(st, 201, "{data}");
    let task_id = data["task"]["id"].as_str().unwrap().to_string();

    // 1. Legacy bizflow/bizflow.json only (no handbook.json) -> GET /bizflow returns 200, exists: false, handbook: null
    let legacy_dir = tasks_dir.join(&task_id).join("bizflow");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    std::fs::write(
        legacy_dir.join("bizflow.json"),
        r#"{"featureName":"Legacy","nodes":[],"edges":[]}"#,
    )
    .unwrap();

    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/bizflow"), json!({})).await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["ok"], true);
    assert_eq!(data["exists"], false);
    assert!(data["handbook"].is_null(), "{data}");
    assert_eq!(data["tlnvFiles"], json!([]));

    // 2. POST /bizflow/summarize when tlnvFiles is empty -> 500 with Vietnamese TLNV error
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bizflow/summarize"),
        json!({}),
    )
    .await;
    assert_eq!(st, 500, "{data}");
    assert_eq!(data["ok"], false);
    let err_msg = data["error"].as_str().unwrap_or("");
    assert!(
        err_msg.to_lowercase().contains("tlnv"),
        "expected Vietnamese TLNV error, got: {err_msg}"
    );

    // 3. POST /bizflow/map-code when neither handbook.json nor tlnvFiles exists -> 500 cleanly
    let (st, data) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bizflow/map-code"),
        json!({}),
    )
    .await;
    assert_eq!(st, 500, "{data}");
    assert_eq!(data["ok"], false);
    assert!(!data["error"].as_str().unwrap_or("").is_empty(), "{data}");

    // Unknown gapId before handbook exists -> 404
    let (st, data) = call(
        &state,
        "PUT",
        &format!("/api/tasks/{task_id}/bizflow/gaps/gap-1"),
        json!({ "resolved": true, "resolutionNote": "note" }),
    )
    .await;
    assert_eq!(st, 404, "{data}");

    // 4. Write sample BusinessHandbook (handbook.json with screens & gaps) -> GET /bizflow, PUT gap-1, persist & 404 on unknown gapId
    let sample = BusinessHandbook {
        schema_version: SCHEMA_VERSION,
        feature_name: "Quản lý đơn hàng".into(),
        summary: "Luồng tạo và xác nhận đơn hàng.".into(),
        feature_scope: "src/app/features/orders".into(),
        screens: vec![HandbookScreen {
            id: "scr-1".into(),
            name: "Danh sách đơn hàng".into(),
            summary: "Hiển thị và xác nhận đơn.".into(),
            actions: vec![HandbookAction {
                id: "act-1".into(),
                name: "Xác nhận đơn".into(),
                trigger: "Bấm nút Xác nhận".into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        gaps: vec![HandbookGap {
            id: "gap-1".into(),
            severity: "high".into(),
            category: "missing_rule".into(),
            title: "Thiếu mã lỗi khi đơn đã duyệt".into(),
            detail: "TLNV chưa nêu mã lỗi BE trả về khi đơn đã được duyệt trước đó.".into(),
            screen_id: Some("scr-1".into()),
            action_id: Some("act-1".into()),
            question_for_team: "BE trả mã lỗi nào nếu đơn đã duyệt?".into(),
            source: "tlnv".into(),
            resolved: false,
            resolution_note: String::new(),
        }],
        ..Default::default()
    };
    figma_agy_studio_lib::bizflow::save(&tasks_dir, &task_id, &sample).unwrap();

    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/bizflow"), json!({})).await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["exists"], true);
    assert_eq!(data["handbook"]["screens"][0]["id"], "scr-1");
    assert_eq!(data["handbook"]["gaps"][0]["id"], "gap-1");
    assert_eq!(data["handbook"]["gaps"][0]["resolved"], false);

    let note = "BE đã xác nhận trả ERR_09";
    let (st, data) = call(
        &state,
        "PUT",
        &format!("/api/tasks/{task_id}/bizflow/gaps/gap-1"),
        json!({ "resolved": true, "resolutionNote": note }),
    )
    .await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["ok"], true);
    assert_eq!(data["handbook"]["gaps"][0]["resolved"], true);
    assert_eq!(data["handbook"]["gaps"][0]["resolutionNote"], note);

    // Subsequent GET /bizflow persists both fields
    let (st, data) = call(&state, "GET", &format!("/api/tasks/{task_id}/bizflow"), json!({})).await;
    assert_eq!(st, 200, "{data}");
    assert_eq!(data["exists"], true);
    assert_eq!(data["handbook"]["gaps"][0]["resolved"], true);
    assert_eq!(data["handbook"]["gaps"][0]["resolutionNote"], note);

    // Unknown gapId -> 404
    let (st, data) = call(
        &state,
        "PUT",
        &format!("/api/tasks/{task_id}/bizflow/gaps/unknown-gap"),
        json!({ "resolved": true, "resolutionNote": "x" }),
    )
    .await;
    assert_eq!(st, 404, "{data}");
    assert_eq!(data["ok"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vdi_per_branch_checkpoint_isolated_between_branches() {
    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src/app/features/a")).unwrap();
    git(&repo, &["init", "-q", "-b", "master"]);
    git(&repo, &["config", "user.email", "t@kounter.local"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("README.md"), "# Base\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init master"]);

    // Branch feat/a with 1 commit
    git(&repo, &["checkout", "-q", "-b", "feat/a"]);
    std::fs::write(repo.join("src/app/features/a/a.ts"), "export const A = 1;\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "feat: a"]);
    let sha_a = String::from_utf8_lossy(
        &std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();

    // Branch feat/b off master with 1 commit
    git(&repo, &["checkout", "-q", "-b", "feat/b", "master"]);
    std::fs::create_dir_all(repo.join("src/app/features/a")).unwrap();
    std::fs::write(repo.join("src/app/features/a/b.ts"), "export const B = 1;\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "feat: b"]);

    // Switch back to feat/a and pack it via router
    git(&repo, &["checkout", "-q", "feat/a"]);
    let state = Arc::new(AppState::new(tasks_dir, repo.clone(), 0));
    let (st, created) = call(&state, "POST", "/api/tasks", json!({ "title": "VDI Branch Test" })).await;
    assert_eq!(st, 201, "{created}");
    let task_id = created["task"]["id"].as_str().unwrap().to_string();

    let (st, packed) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/vdi-pack"),
        json!({
            "scope": "commits",
            "selectedCommits": [sha_a],
            "includeWorkingTree": false,
            "includePng": true,
            "excludeDocs": true
        }),
    )
    .await;
    assert_eq!(st, 200, "{packed}");
    assert_eq!(packed["ok"], true);

    // 1. On feat/a: GET /vdi-git-graph reports sha_a as lastPackedSha and non-empty lastPackedAt
    let (st, g_a) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-git-graph"), json!({})).await;
    assert_eq!(st, 200, "{g_a}");
    assert_eq!(g_a["currentBranch"], "feat/a");
    assert_eq!(g_a["lastPackedSha"], sha_a);
    assert!(!g_a["lastPackedAt"].as_str().unwrap_or("").is_empty());

    // 2. Switch to feat/b: fresh branch has NO checkpoint yet (empty lastPackedSha)
    git(&repo, &["checkout", "-q", "feat/b"]);
    let (st, g_b) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-git-graph"), json!({})).await;
    assert_eq!(st, 200, "{g_b}");
    assert_eq!(g_b["currentBranch"], "feat/b");
    assert_eq!(g_b["lastPackedSha"], "");
    assert_eq!(g_b["lastPackedAt"], "");

    // 3. Switch back to feat/a: still remembers sha_a!
    git(&repo, &["checkout", "-q", "feat/a"]);
    let (st, g_a2) = call(&state, "GET", &format!("/api/tasks/{task_id}/vdi-git-graph"), json!({})).await;
    assert_eq!(st, 200, "{g_a2}");
    assert_eq!(g_a2["lastPackedSha"], sha_a);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ide_checkpoint_and_bugfix_record_fix_flow() {
    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q", "-b", "master"]);
    git(&repo, &["config", "user.email", "t@kounter.local"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("src/app.ts"), "export const x = 1;\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);

    let state = Arc::new(AppState::new(tasks_dir, repo.clone(), 0));
    let (st, created) = call(&state, "POST", "/api/tasks", json!({ "title": "IDE Merge Test" })).await;
    assert_eq!(st, 201, "{created}");
    let task_id = created["task"]["id"].as_str().unwrap().to_string();

    // Create BUG-01
    let (st, bug_res) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/bugs"),
        json!({ "title": "Fix export value", "ht": "x = 1", "mm": "x = 2", "category": "logic" }),
    )
    .await;
    assert_eq!(st, 200, "{bug_res}");
    let bug_id = bug_res["addedIds"][0].as_str().unwrap().to_string();

    // 1. Capture pre-edit checkpoint from IDE
    let (st, cap) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/checkpoints/capture"),
        json!({ "label": "Fix BUG-01 from IDE", "mode": "fix" }),
    )
    .await;
    assert_eq!(st, 200, "{cap}");
    let run_id = cap["runId"].as_str().unwrap().to_string();
    let pre_tree = cap["checkpoint"]["preTree"].as_str().unwrap().to_string();
    assert!(run_id.starts_with("ide-"), "unexpected runId: {run_id}");
    assert!(pre_tree.len() >= 40, "unexpected preTree: {pre_tree}");

    // Verify task runs recorded it
    let (st, fetched) = call(&state, "GET", &format!("/api/tasks/{task_id}"), json!({})).await;
    assert_eq!(st, 200, "{fetched}");
    let runs = fetched["task"]["runs"].as_array().unwrap();
    assert!(runs.iter().any(|r| r["runId"] == run_id.as_str()));

    // 2. Edit repo file and call record-fix
    std::fs::write(repo.join("src/app.ts"), "export const x = 2;\n").unwrap();
    let (st, rec) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bugfix/bugs/{bug_id}/record-fix"),
        json!({
            "runId": run_id,
            "rootCause": "Constant x was hardcoded to 1",
            "whatChanged": ["Updated src/app.ts x from 1 to 2"],
            "localTestSteps": ["Verify exported x equals 2"],
            "testerReply": "Đã sửa x = 2, nhờ tester kiểm tra lại.",
            "runTypeCheck": false
        }),
    )
    .await;
    assert_eq!(st, 200, "{rec}");
    assert_eq!(rec["ok"], true);
    assert_eq!(rec["bug"]["status"], "ready_to_test");
    assert_eq!(rec["changedFiles"], json!(["src/app.ts"]));
    assert_eq!(rec["bug"]["fixBrief"]["whatChanged"], json!(["Updated src/app.ts x from 1 to 2"]));
    assert_eq!(rec["bug"]["attempts"].as_array().unwrap().len(), 1);
    assert!(rec["checkpoint"]["postTree"].as_str().unwrap_or("").len() >= 40);

    // 3. Test standalone capture + finalize checkpoint flow
    let (st, cap2) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/checkpoints/capture"),
        json!({ "label": "Second IDE edit" }),
    )
    .await;
    assert_eq!(st, 200, "{cap2}");
    let run_id2 = cap2["runId"].as_str().unwrap().to_string();
    std::fs::write(repo.join("src/app.ts"), "export const x = 3;\n").unwrap();

    let (st, fin2) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/checkpoints/finalize"),
        json!({ "runId": run_id2, "summary": "Bumped x to 3" }),
    )
    .await;
    assert_eq!(st, 200, "{fin2}");
    assert_eq!(fin2["ok"], true);
    assert!(fin2["checkpoint"]["postTree"].as_str().unwrap_or("").len() >= 40);
    assert_eq!(fin2["checkpoint"]["changedFiles"], json!(["src/app.ts"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commercial_routes_stack_profile_vdi_dry_run_bizflow_bridge_and_tlgp_info() {
    use figma_agy_studio_lib::bizflow::{BusinessHandbook, HandbookAction, HandbookScreen, SCHEMA_VERSION};

    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src/features/checkout")).unwrap();
    git(&repo, &["init", "-q", "-b", "master"]);
    git(&repo, &["config", "user.email", "t@kounter.local"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(
        repo.join("package.json"),
        r#"{"name":"next-demo","dependencies":{"next":"15.0.0","react":"19.0.0"}}"#,
    )
    .unwrap();
    std::fs::write(
        repo.join("src/features/checkout/page.tsx"),
        "export default function Checkout() { return null; }\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init master"]);

    // Feature branch with a clean change
    git(&repo, &["checkout", "-q", "-b", "feat/checkout"]);
    std::fs::write(
        repo.join("src/features/checkout/page.tsx"),
        "export default function Checkout() { return <div>Pay</div>; }\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "feat: checkout button"]);
    let head_sha = String::from_utf8_lossy(
        &std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();

    let state = Arc::new(AppState::new(tasks_dir.clone(), repo.clone(), 0));

    // 1. GET /api/env-check detects Next.js stack profile & native Rust TLGP
    let (st, env) = call(&state, "GET", "/api/env-check", json!({})).await;
    assert_eq!(st, 200, "{env}");
    assert_eq!(env["stackProfile"]["id"], "nextjs");
    assert_eq!(env["stackProfile"]["label"], "Next.js");

    let (st, created) = call(&state, "POST", "/api/tasks", json!({ "title": "Commercial Smoke" })).await;
    assert_eq!(st, 201, "{created}");
    let task_id = created["task"]["id"].as_str().unwrap().to_string();

    // 2. GET /tlgp-info exposes nativeRustEngine & discovers _verify_grid.png
    let grid_dir = tasks_dir.join(&task_id).join("tlgp/screen-a");
    std::fs::create_dir_all(&grid_dir).unwrap();
    std::fs::write(grid_dir.join("_verify_grid.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    let (st, tlgp_info) = call(&state, "GET", &format!("/api/tasks/{task_id}/tlgp-info"), json!({})).await;
    assert_eq!(st, 200, "{tlgp_info}");
    assert_eq!(tlgp_info["status"]["nativeRustEngine"], true);
    assert_eq!(tlgp_info["verifyGridRelPath"], "tlgp/screen-a/_verify_grid.png");

    // 3. POST /vdi-pack + POST /vdi-dry-run on master passes Pass 1 & Pass 2 idempotency
    let (st, packed) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/vdi-pack"),
        json!({
            "scope": "commits",
            "selectedCommits": [head_sha],
            "includeWorkingTree": false,
            "includePng": true,
            "excludeDocs": true
        }),
    )
    .await;
    assert_eq!(st, 200, "{packed}");
    assert_eq!(packed["ok"], true);

    let (st, dry) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/vdi-dry-run"),
        json!({ "targetRef": "master", "fileNames": ["vdi-apply.ps1"] }),
    )
    .await;
    assert_eq!(st, 200, "{dry}");
    assert_eq!(dry["ok"], true);
    assert_eq!(dry["pass1Ok"], true, "{dry}");
    assert_eq!(dry["pass2Idempotent"], true, "{dry}");

    // 4. BizFlow granular drift detection + BizFlow -> TLGP draft bridge
    let hb = BusinessHandbook {
        schema_version: SCHEMA_VERSION,
        feature_name: "Thanh toán".into(),
        summary: "Luồng thanh toán nhanh".into(),
        mapped_at: Some("2026-12-08T00:00:00Z".into()),
        repo_head: Some(head_sha.chars().take(7).collect()),
        screens: vec![HandbookScreen {
            id: "scr-checkout".into(),
            name: "Checkout".into(),
            component_file: Some("src/features/checkout/page.tsx".into()),
            actions: vec![HandbookAction {
                id: "act-pay".into(),
                name: "Bấm Pay".into(),
                code_ref: Some("src/features/checkout/page.tsx:1".into()),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    figma_agy_studio_lib::bizflow::save(&tasks_dir, &task_id, &hb).unwrap();

    // Uncommitted edit triggers granular per-screen & per-action drift
    std::fs::write(
        repo.join("src/features/checkout/page.tsx"),
        "export default function Checkout() { return <div>Pay Now</div>; }\n",
    )
    .unwrap();
    let (st, bf) = call(&state, "GET", &format!("/api/tasks/{task_id}/bizflow"), json!({})).await;
    assert_eq!(st, 200, "{bf}");
    assert_eq!(bf["isStale"], true);
    assert_eq!(bf["drift"]["staleScreenIds"], json!(["scr-checkout"]));
    assert_eq!(bf["drift"]["staleActionIds"], json!(["scr-checkout::act-pay"]));

    let (st, exported) = call(
        &state,
        "POST",
        &format!("/api/tasks/{task_id}/bizflow/export-tlgp"),
        json!({}),
    )
    .await;
    assert_eq!(st, 200, "{exported}");
    assert_eq!(exported["ok"], true);
    assert_eq!(exported["screenCount"], 1);
    assert_eq!(exported["actionCount"], 1);
    assert!(std::path::Path::new(exported["draftMdPath"].as_str().unwrap()).is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untitled_feature_is_named_after_current_branch_until_user_renames() {
    let tmp = tempfile::tempdir().unwrap();
    let tasks_dir = tmp.path().join("tasks");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "feat/orders"]);
    git(&repo, &["config", "user.email", "t@kounter.local"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("app.ts"), "export const a = 1;\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let state = Arc::new(AppState::new(tasks_dir.clone(), repo.clone(), 0));

    let (st, data) = call(&state, "POST", "/api/tasks", json!({})).await;
    assert_eq!(st, 201);
    assert_eq!(data["task"]["title"], "feat/orders");
    assert_eq!(data["task"]["gitBranch"], "feat/orders");
    assert_eq!(data["task"]["titleAuto"], true);
    let task_id = data["task"]["id"].as_str().unwrap().to_string();

    let (st, data) = call(&state, "PATCH", &format!("/api/tasks/{task_id}"), json!({ "title": "Đơn hàng" })).await;
    assert_eq!(st, 200);
    assert_eq!(data["task"]["title"], "Đơn hàng");
    assert!(data["task"].get("titleAuto").is_none(), "user rename must drop the auto-title flag");

    // An explicit title is never marked as auto-generated.
    let (_, data) = call(&state, "POST", "/api/tasks", json!({ "title": "Smoke" })).await;
    assert!(data["task"].get("titleAuto").is_none());
}
