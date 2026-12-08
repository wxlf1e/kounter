//! TLGP Annotator launcher (ports of `resolveAnnotatorBin`, `isAnnotatorHealthy`, `launchAnnotatorFast`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

use crate::state::{AnnotatorHandle, AppState};
use crate::tasks::{obj_mut, read_task, screen_dir, task_id_of, write_task};
use crate::util::{js, path_str};

static RE_PORT: Lazy<Regex> = Lazy::new(|| Regex::new(r"PORT=(\d+)").unwrap());

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

/// Port of `resolveAnnotatorBin`: `$TLGP_ANNOTATOR_BIN` or `~/tlgp-tools/.venv/bin/annotator` ("" if none).
pub fn resolve_annotator_bin() -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(v) = std::env::var("TLGP_ANNOTATOR_BIN") {
        if !v.is_empty() {
            candidates.push(PathBuf::from(v));
        }
    }
    candidates.push(home().join("tlgp-tools").join(".venv").join("bin").join("annotator"));
    candidates
        .into_iter()
        .find(|c| c.exists())
        .map(|c| path_str(&c))
        .unwrap_or_default()
}

/// Port of `isAnnotatorHealthy(url)`: `GET <url>/health` with an 800ms timeout.
pub async fn is_annotator_healthy(url: &str) -> bool {
    let client = match reqwest::Client::builder().timeout(Duration::from_millis(800)).build() {
        Ok(c) => c,
        Err(_) => return false,
    };
    match client.get(format!("{url}/health")).send().await {
        Ok(res) => res.status().is_success(),
        Err(_) => false,
    }
}

fn tail_chars(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

fn kill_term(pid: Option<u32>) {
    if let Some(pid) = pid {
        #[cfg(unix)]
        {
            let _ = std::process::Command::new("kill").arg("-TERM").arg(pid.to_string()).status();
        }
        #[cfg(windows)]
        {
            let mut cmd = std::process::Command::new("taskkill");
            crate::util::no_window(&mut cmd);
            let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).status();
        }
    }
}

/// Stop (SIGTERM) the annotator of a task, if any. Returns whether one was active.
/// Call before deleting a task so no orphan annotator keeps running or writing back.
pub fn stop_annotator(state: &AppState, task_id: &str) -> bool {
    let handle = state
        .active_annotators
        .lock()
        .ok()
        .and_then(|mut m| m.remove(task_id));
    match handle {
        Some(mut h) => {
            if let Some(tx) = h.kill_tx.take() {
                let _ = tx.send(());
            }
            kill_term(h.pid);
            true
        }
        None => false,
    }
}

type PortSender = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<u16, String>>>>>;

fn send_port(tx: &PortSender, v: Result<u16, String>) {
    if let Some(s) = tx.lock().ok().and_then(|mut g| g.take()) {
        let _ = s.send(v);
    }
}

/// Port of `launchAnnotatorFast(task, {screenId, imagePath})` → `{ url, alreadyRunning, task }`.
pub async fn launch_annotator_fast(state: Arc<AppState>, task: Value, options: &Value) -> Result<Value> {
    let tasks_dir = state.tasks_dir.clone();
    let task_id = task_id_of(&task);
    let screens: Vec<Value> = task.get("screens").and_then(Value::as_array).cloned().unwrap_or_default();
    let screen_id = if js::truthy(options.get("screenId")) {
        options.get("screenId").cloned()
    } else {
        screens.first().and_then(|s| s.get("id")).cloned()
    };
    let screen = screens
        .iter()
        .find(|s| s.get("id").is_some() && s.get("id") == screen_id.as_ref())
        .or_else(|| screens.first())
        .cloned();
    let opt_img = js::trim_str(options.get("imagePath"));
    let target_img = if !opt_img.is_empty() {
        opt_img
    } else if let Some(s) = &screen {
        path_str(&screen_dir(&tasks_dir, &task_id, &js::tpl(s.get("id")))?.join("reference.png"))
    } else {
        String::new()
    };
    if !target_img.is_empty() && !std::path::Path::new(&target_img).exists() {
        bail!("Không tìm thấy ảnh: {target_img}");
    }

    // Reuse a healthy annotator already opened on the same image.
    let existing = state
        .active_annotators
        .lock()
        .ok()
        .and_then(|m| m.get(&task_id).map(|a| (a.url.clone(), a.image_path.clone())));
    if let Some((url, img)) = &existing {
        if *img == target_img && is_annotator_healthy(url).await {
            return Ok(json!({ "url": url, "alreadyRunning": true, "task": task }));
        }
    }
    if existing.is_some() {
        if let Some(mut old) = state.active_annotators.lock().ok().and_then(|mut m| m.remove(&task_id)) {
            if let Some(tx) = old.kill_tx.take() {
                let _ = tx.send(());
            } else {
                kill_term(old.pid);
            }
        }
    }

    let annotator_bin = resolve_annotator_bin();
    if annotator_bin.is_empty() {
        bail!("Không tìm thấy ~/tlgp-tools/.venv/bin/annotator");
    }
    let cwd = home().join("tlgp-tools").join("apps").join("annotator");
    let mut cmd = tokio::process::Command::new(&annotator_bin);
    if !target_img.is_empty() {
        cmd.arg(&target_img);
    }
    cmd.current_dir(if cwd.exists() { cwd } else { home() })
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| anyhow!("spawn {annotator_bin}: {e}"))?;
    let pid = child.id();

    let (port_tx, port_rx) = tokio::sync::oneshot::channel::<Result<u16, String>>();
    let port_tx: PortSender = Arc::new(Mutex::new(Some(port_tx)));
    let err_buf = Arc::new(Mutex::new(String::new()));
    let registered_url: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let exited = Arc::new(AtomicBool::new(false));
    let (kill_tx, kill_rx) = tokio::sync::oneshot::channel::<()>();

    // stdout: look for `PORT=<n>`, then keep draining.
    if let Some(mut out) = child.stdout.take() {
        let port_tx = port_tx.clone();
        tokio::spawn(async move {
            let mut acc = String::new();
            let mut found = false;
            let mut buf = vec![0u8; 8192];
            loop {
                match out.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if found {
                            continue;
                        }
                        acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if let Some(c) = RE_PORT.captures(&acc) {
                            if let Ok(p) = c[1].parse::<u16>() {
                                found = true;
                                send_port(&port_tx, Ok(p));
                            }
                        }
                    }
                }
            }
        });
    }
    if let Some(mut err) = child.stderr.take() {
        let err_buf = err_buf.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            loop {
                match err.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut g) = err_buf.lock() {
                            g.push_str(&String::from_utf8_lossy(&buf[..n]));
                            if g.len() > 64 * 1024 {
                                *g = tail_chars(&g, 4096);
                            }
                        }
                    }
                }
            }
        });
    }

    // Exit watcher: owns the child, handles kill requests and post-exit cleanup.
    {
        let state = state.clone();
        let port_tx = port_tx.clone();
        let err_buf = err_buf.clone();
        let registered_url = registered_url.clone();
        let exited = exited.clone();
        let task_id = task_id.clone();
        tokio::spawn(async move {
            let status = tokio::select! {
                s = child.wait() => s.ok(),
                _ = kill_rx => {
                    kill_term(pid);
                    match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
                        Ok(s) => s.ok(),
                        Err(_) => {
                            let _ = child.start_kill();
                            child.wait().await.ok()
                        }
                    }
                }
            };
            exited.store(true, Ordering::SeqCst);
            let code = status
                .and_then(|s| s.code())
                .map(|c| c.to_string())
                .unwrap_or_else(|| "null".into());
            let tail = err_buf.lock().map(|g| tail_chars(&g, 300)).unwrap_or_default();
            send_port(&port_tx, Err(format!("Annotator đã thoát sớm (mã {code}): {tail}")));

            let url = registered_url.lock().ok().and_then(|g| g.clone());
            let Some(url) = url else { return };
            if let Ok(mut m) = state.active_annotators.lock() {
                if m.get(&task_id).map(|a| a.pid == pid).unwrap_or(false) {
                    m.remove(&task_id);
                }
            }
            let task_mu = state.task_lock_for(&task_id);
            let _guard = task_mu.lock().await;
            if let Ok(Some(mut latest)) = read_task(&state.tasks_dir, &task_id) {
                if latest.get("tlgpAnnotatorUrl").and_then(Value::as_str) == Some(url.as_str()) {
                    obj_mut(&mut latest).insert("tlgpAnnotatorUrl".into(), json!(""));
                    if write_task(&state.tasks_dir, &mut latest).is_ok() {
                        state.broadcast("task-updated", latest);
                    }
                }
            }
        });
    }

    let port = match tokio::time::timeout(Duration::from_secs(8), port_rx).await {
        Ok(Ok(Ok(p))) => p,
        Ok(Ok(Err(msg))) => bail!(msg),
        Ok(Err(_)) => bail!("Annotator đã thoát sớm"),
        Err(_) => {
            kill_term(pid);
            let tail = err_buf.lock().map(|g| tail_chars(&g, 300)).unwrap_or_default();
            bail!("Khởi động Annotator quá thời gian chờ. {tail}");
        }
    };

    let url = format!("http://127.0.0.1:{port}");
    for _ in 0..60 {
        if is_annotator_healthy(&url).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    if let Ok(mut g) = registered_url.lock() {
        *g = Some(url.clone());
    }
    if let Ok(mut m) = state.active_annotators.lock() {
        m.insert(
            task_id.clone(),
            AnnotatorHandle { url: url.clone(), image_path: target_img.clone(), pid, kill_tx: Some(kill_tx) },
        );
    }
    if exited.load(Ordering::SeqCst) {
        if let Ok(mut m) = state.active_annotators.lock() {
            if m.get(&task_id).map(|a| a.pid == pid).unwrap_or(false) {
                m.remove(&task_id);
            }
        }
        let tail = err_buf.lock().map(|g| tail_chars(&g, 300)).unwrap_or_default();
        bail!("Annotator đã thoát sớm: {tail}");
    }

    let task_mu = state.task_lock_for(&task_id);
    let _guard = task_mu.lock().await;
    let mut saved = read_task(&tasks_dir, &task_id)?.unwrap_or(task);
    obj_mut(&mut saved).insert("tlgpAnnotatorUrl".into(), json!(url));
    write_task(&tasks_dir, &mut saved)?;
    state.broadcast("task-updated", saved.clone());
    Ok(json!({ "url": url, "alreadyRunning": false, "task": saved }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unhealthy_when_nothing_listens() {
        // Port 9 (discard) is essentially never served locally.
        assert!(!is_annotator_healthy("http://127.0.0.1:9").await);
    }

    #[test]
    fn tail_is_char_safe() {
        assert_eq!(tail_chars("ábcdé", 2), "dé");
        assert_eq!(tail_chars("ab", 5), "ab");
    }
}
