//! Task storage: `task.json` CRUD, legacy migration, docs management and safe file resolution.
//!
//! Tasks are kept as raw `serde_json::Value` objects (with `preserve_order`) so that every field
//! written by the legacy Node app — including unknown ones — round-trips unchanged.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Map, Value};

use crate::state::AppState;
use crate::util::{self, js};

/// Keep only `[a-zA-Z0-9_-]` (JS `String(id).replace(/[^a-zA-Z0-9_-]/g, '')`).
fn safe_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect()
}

/// Port of `taskDir(taskId)`.
pub fn task_dir(tasks_dir: &Path, task_id: &str) -> Result<PathBuf> {
    let safe = safe_id(task_id);
    if safe.is_empty() {
        bail!("Mã Feature không hợp lệ");
    }
    Ok(tasks_dir.join(safe))
}

/// Port of `screenDir(taskId, screenId)`.
pub fn screen_dir(tasks_dir: &Path, task_id: &str, screen_id: &str) -> Result<PathBuf> {
    let safe = safe_id(screen_id);
    if safe.is_empty() {
        bail!("Mã màn hình không hợp lệ");
    }
    Ok(task_dir(tasks_dir, task_id)?.join("screens").join(safe))
}

/// `String(task.id)`.
pub fn task_id_of(task: &Value) -> String {
    js::tpl(task.get("id"))
}

/// Mutable object access (tasks are always JSON objects).
pub fn obj_mut(v: &mut Value) -> &mut Map<String, Value> {
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    v.as_object_mut().expect("object")
}

/// Port of `migrateLegacyTaskIfNeeded`.
pub fn migrate_legacy_task_if_needed(tasks_dir: &Path, task: &mut Value) -> Result<()> {
    if task.get("screens").map(Value::is_array).unwrap_or(false) {
        return Ok(());
    }
    obj_mut(task).insert("screens".into(), json!([]));
    if !js::truthy(task.get("figma")) {
        return Ok(());
    }
    let id = task_id_of(task);
    let figma = task.get("figma").cloned().unwrap_or(Value::Null);
    let node_name = figma.pointer("/meta/nodeName");
    let scr_id = format!(
        "scr-{}",
        util::sanitize_slug(&js::or_str(node_name, ""), "main")
    );
    let legacy_dir = task_dir(tasks_dir, &id)?.join("figma");
    let target_dir = screen_dir(tasks_dir, &id, &scr_id)?;
    if legacy_dir.exists() && !target_dir.exists() {
        if let Some(parent) = target_dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&legacy_dir, &target_dir)?;
    }
    let name = if js::truthy(node_name) {
        node_name.cloned().unwrap_or(Value::Null)
    } else if js::truthy(task.get("title")) {
        task["title"].clone()
    } else {
        json!("Screen 1")
    };
    let mut screen = Map::new();
    screen.insert("id".into(), json!(scr_id));
    screen.insert("name".into(), name);
    screen.insert("routeHint".into(), json!(""));
    screen.insert("notes".into(), json!(""));
    screen.insert("included".into(), json!(true));
    if let Value::Object(f) = &figma {
        for (k, v) in f {
            screen.insert(k.clone(), v.clone());
        }
    }
    let o = obj_mut(task);
    if let Some(Value::Array(arr)) = o.get_mut("screens") {
        arr.push(Value::Object(screen));
    }
    o.shift_remove("figma");
    write_task(tasks_dir, task)?;
    Ok(())
}

/// Port of `readTask` (returns `None` when task.json does not exist).
pub fn read_task(tasks_dir: &Path, task_id: &str) -> Result<Option<Value>> {
    let p = task_dir(tasks_dir, task_id)?.join("task.json");
    if !p.exists() {
        return Ok(None);
    }
    let raw = std::fs::read(&p)?;
    let mut task: Value = serde_json::from_slice(&raw)
        .map_err(|e| anyhow!("Cannot parse {}: {e}", p.display()))?;
    migrate_legacy_task_if_needed(tasks_dir, &mut task)?;
    Ok(Some(task))
}

/// Port of `writeTask`: bumps `updatedAt` and writes pretty JSON (2 spaces, like JS).
pub fn write_task(tasks_dir: &Path, task: &mut Value) -> Result<()> {
    let dir = task_dir(tasks_dir, &task_id_of(task))?;
    obj_mut(task).insert("updatedAt".into(), json!(util::now_iso()));
    let body = serde_json::to_string_pretty(task)?;
    util::atomic_write_bytes(&dir.join("task.json"), body.as_bytes())?;
    Ok(())
}

/// Port of `createEmptyTask(title)`.
pub fn create_empty_task(tasks_dir: &Path, default_repo: &Path, title: Value) -> Result<Value> {
    let rand_hex = hex::encode(rand::random::<[u8; 2]>());
    let id = format!("feat-{}-{}", js::base36(js::now_ms()), rand_hex);
    let dir = task_dir(tasks_dir, &id)?;
    std::fs::create_dir_all(dir.join("screens"))?;
    std::fs::create_dir_all(dir.join("docs").join("tlnv"))?;
    std::fs::create_dir_all(dir.join("docs").join("api"))?;
    let now = util::now_iso();
    let mut task = json!({
        "id": id,
        "title": title,
        "repoPath": util::path_str(default_repo),
        "mode": "plan",
        "model": "",
        "effort": "high",
        "autoApprove": true,
        "conversationId": null,
        "status": "idle",
        "screens": [],
        "tlnvFiles": [],
        "apiFiles": [],
        "tlnvNote": "",
        "tlnvScope": "",
        "apiNote": "",
        "extraPrompt": "",
        "tlgpConfig": {
            "tlgpMode": "full",
            "diffBase": "master",
            "diffScope": "",
            "imagePath": "",
            "branches": "",
            "sectionTitle": "",
            "moduleTitle": "",
            "prevDocRef": "",
            "targetDocUrl": "",
            "targetTabId": "",
            "gdocsInsertMode": "upsert_module",
            "gdocsCreateBackup": false,
            "numberHeadings": false,
            "sectionPrefix": "1.4",
            "outputPath": "",
            "extraNote": "",
        },
        "tlgpSkillConfig": {
            "branches": "",
            "sectionRoot": "1.4",
            "outputName": "",
            "prevDocRef": "",
            "imagePaths": "",
            "includeFigmaScreens": true,
            "extraNote": "",
        },
        "runs": [],
        "createdAt": now,
        "updatedAt": now,
    });
    write_task(tasks_dir, &mut task)?;
    Ok(task)
}

/// Port of `listTasks` (sorted by `updatedAt` desc). Corrupt task.json files are skipped.
pub fn list_tasks(tasks_dir: &Path) -> Result<Vec<Value>> {
    let mut tasks = Vec::new();
    for entry in std::fs::read_dir(tasks_dir)? {
        let entry = entry?;
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        match read_task(tasks_dir, &name) {
            Ok(Some(t)) => tasks.push(t),
            Ok(None) => {}
            Err(e) => eprintln!("[tasks] skip {name}: {e}"),
        }
    }
    let key = |t: &Value| t.get("updatedAt").and_then(Value::as_str).unwrap_or("").to_string();
    tasks.sort_by_key(|t| std::cmp::Reverse(key(t)));
    Ok(tasks)
}

/// Port of `resolveTaskFilePath`: the resolved path must stay inside the task dir and exist.
pub fn resolve_task_file_path(state: &AppState, task_id: &str, rel: &str) -> Option<PathBuf> {
    resolve_task_file_path_in(&state.tasks_dir, task_id, rel)
}

pub fn resolve_task_file_path_in(tasks_dir: &Path, task_id: &str, rel: &str) -> Option<PathBuf> {
    let dir = task_dir(tasks_dir, task_id).ok()?;
    let base = util::resolve_path(&dir, "");
    let full = util::resolve_path(&base, rel);
    if !full.starts_with(&base) || full == base || !full.exists() {
        return None;
    }
    Some(full)
}

/// Port of `POST /api/tasks/:id/docs` (mutates `task`, does not write it).
pub fn add_docs(tasks_dir: &Path, task: &mut Value, body: &Value) -> Result<()> {
    let id = task_id_of(task);
    let category = if body.get("category").and_then(Value::as_str) == Some("api") {
        "api"
    } else {
        "tlnv"
    };
    let list_key = if category == "api" { "apiFiles" } else { "tlnvFiles" };
    let docs_dir = task_dir(tasks_dir, &id)?.join("docs").join(category);
    std::fs::create_dir_all(&docs_dir)?;

    let mut added: Vec<Value> = Vec::new();
    if let Some(Value::Array(files)) = body.get("files") {
        for item in files {
            if js::truthy(item.get("localPath")) {
                let abs = util::resolve_abs(&js::to_string(&item["localPath"]));
                if !abs.exists() {
                    bail!("Không tìm thấy file: {}", abs.display());
                }
                let meta = std::fs::metadata(&abs)?;
                added.push(json!({
                    "name": abs.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                    "absPath": util::path_str(&abs),
                    "sizeBytes": meta.len(),
                    "linked": true,
                }));
            } else if js::truthy(item.get("base64")) && js::truthy(item.get("name")) {
                let safe = util::sanitize_file_name(&js::to_string(&item["name"]), "doc.txt");
                let dest = docs_dir.join(&safe);
                let buf = js::decode_base64(&js::to_string(&item["base64"]));
                std::fs::write(&dest, &buf)?;
                added.push(json!({
                    "name": safe,
                    "absPath": util::path_str(&dest),
                    "sizeBytes": buf.len(),
                    "linked": false,
                }));
            }
        }
    }

    let mut list: Vec<Value> = task
        .get(list_key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for f in added {
        let pos = list.iter().position(|x| x.get("absPath") == f.get("absPath"));
        match pos {
            Some(i) => list[i] = f,
            None => list.push(f),
        }
    }
    obj_mut(task).insert(list_key.into(), Value::Array(list));
    if category == "tlnv" {
        crate::prompts::compile_tlnv_digest(tasks_dir, task)?;
    }
    Ok(())
}

/// Port of `DELETE /api/tasks/:id/docs` (mutates `task`, does not write it).
pub fn remove_docs(tasks_dir: &Path, task: &mut Value, body: &Value) -> Result<()> {
    let is_api = body.get("category").and_then(Value::as_str) == Some("api");
    let list_key = if is_api { "apiFiles" } else { "tlnvFiles" };
    let target = body.get("absPath").and_then(Value::as_str).unwrap_or("");
    let tid = task_id_of(task);
    let docs_sub = task_dir(tasks_dir, &tid)?
        .join("docs")
        .join(if is_api { "api" } else { "tlnv" });

    let mut removed_linked = false;
    let list: Vec<Value> = task
        .get(list_key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| {
            let abs = f.get("absPath").and_then(Value::as_str).unwrap_or("");
            if abs == target {
                removed_linked = f.get("linked").and_then(Value::as_bool).unwrap_or(false);
                false
            } else {
                true
            }
        })
        .collect();
    if !target.is_empty() && !removed_linked {
        let p = Path::new(target);
        if p.starts_with(&docs_sub) && p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
    obj_mut(task).insert(list_key.into(), Value::Array(list));
    if !is_api {
        crate::prompts::compile_tlnv_digest(tasks_dir, task)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_patch_roundtrip_preserves_unknown_fields() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = create_empty_task(dir, Path::new("/repo"), json!("Demo")).unwrap();
        let id = task_id_of(&task);
        assert!(id.starts_with("feat-"));
        assert_eq!(task["tlgpConfig"]["sectionPrefix"], "1.4");
        assert_eq!(task["tlgpSkillConfig"]["includeFigmaScreens"], true);
        assert!(dir.join(&id).join("docs/tlnv").is_dir());
        assert!(dir.join(&id).join("docs/api").is_dir());

        // Inject unknown fields like a future/legacy version could have written.
        let p = dir.join(&id).join("task.json");
        let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        raw["customUnknown"] = json!({"nested": [1, 2.5, "x"], "flag": null});
        raw["screens"] = json!([{"id": "scr-a", "name": "A", "extraScreenField": 42}]);
        std::fs::write(&p, serde_json::to_string_pretty(&raw).unwrap()).unwrap();

        let mut loaded = read_task(dir, &id).unwrap().unwrap();
        loaded["title"] = json!("Patched");
        write_task(dir, &mut loaded).unwrap();
        let again = read_task(dir, &id).unwrap().unwrap();
        assert_eq!(again["title"], "Patched");
        assert_eq!(again["customUnknown"], json!({"nested": [1, 2.5, "x"], "flag": null}));
        assert_eq!(again["screens"][0]["extraScreenField"], 42);
        // Key order preserved: id first, customUnknown last.
        let keys: Vec<&String> = again.as_object().unwrap().keys().collect();
        assert_eq!(keys.first().unwrap().as_str(), "id");
        assert_eq!(keys.last().unwrap().as_str(), "customUnknown");

        let listed = list_tasks(dir).unwrap();
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn migrates_legacy_figma_field() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let id = "feat-legacy";
        std::fs::create_dir_all(dir.join(id).join("figma")).unwrap();
        std::fs::write(dir.join(id).join("figma/reference.png"), b"png").unwrap();
        let legacy = json!({
            "id": id, "title": "Old", "figma": {"meta": {"nodeName": "Màn hình chính", "nodeId": "1:2"}, "hasReferencePng": true}
        });
        std::fs::write(dir.join(id).join("task.json"), legacy.to_string()).unwrap();
        let t = read_task(dir, id).unwrap().unwrap();
        assert!(t.get("figma").is_none());
        assert_eq!(t["screens"][0]["id"], "scr-man-hinh-chinh");
        assert_eq!(t["screens"][0]["name"], "Màn hình chính");
        assert_eq!(t["screens"][0]["hasReferencePng"], true);
        assert!(dir.join(id).join("screens/scr-man-hinh-chinh/reference.png").exists());
    }

    #[test]
    fn resolve_task_file_path_rejects_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("feat-x/screens/s1")).unwrap();
        std::fs::write(dir.join("feat-x/screens/s1/reference.png"), b"x").unwrap();
        std::fs::write(dir.join("secret.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("feat-x-other")).unwrap();
        std::fs::write(dir.join("feat-x-other/a.txt"), b"x").unwrap();
        assert!(resolve_task_file_path_in(dir, "feat-x", "screens/s1/reference.png").is_some());
        assert!(resolve_task_file_path_in(dir, "feat-x", "../secret.txt").is_none());
        assert!(resolve_task_file_path_in(dir, "feat-x", "screens/../../secret.txt").is_none());
        assert!(resolve_task_file_path_in(dir, "feat-x", "../feat-x-other/a.txt").is_none());
        assert!(resolve_task_file_path_in(dir, "feat-x", "/etc/hosts").is_none());
        assert!(resolve_task_file_path_in(dir, "feat-x", "missing.png").is_none());
        assert!(resolve_task_file_path_in(dir, "..", "secret.txt").is_none());
    }

    #[test]
    fn task_dir_sanitizes() {
        let d = Path::new("/t");
        assert_eq!(task_dir(d, "../a b").unwrap(), PathBuf::from("/t/ab"));
        assert!(task_dir(d, "../").is_err());
        assert!(screen_dir(d, "a", "//").is_err());
    }
}
