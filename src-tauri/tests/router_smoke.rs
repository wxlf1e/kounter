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
    assert_eq!(data, json!({"ok": false, "error": "Ten file .ps1 khong hop le"}));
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
    assert_eq!(data["error"], "Duong dan khong hop le hoac khong ton tai");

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
    assert!(data["error"].as_str().unwrap_or("").contains("Thu muc Repo dich khong ton tai"), "{data}");
    let (st, _) = call(&state, "POST", &format!("/api/tasks/{task_id}/stop"), json!({})).await;
    assert_eq!(st, 200);
    let _ = events;

    // Unknown task / route
    let (st, data) = call(&state, "GET", "/api/tasks/feat-nope/tlgp-info", json!({})).await;
    assert_eq!(st, 404);
    assert_eq!(data, json!({"ok": false, "error": "Feature khong ton tai"}));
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
