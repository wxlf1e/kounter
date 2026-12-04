//! Shared application state & persisted user settings.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

/// Persisted per-user settings stored in `~/Library/Application Support/figma-agy-studio/settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub default_repo_path: String,
    #[serde(default)]
    pub python_bin: String,
    #[serde(default)]
    pub agy_bin: String,
    /// Agent provider: `"auto"` (default) | `"agy"` | `"claude"` | `"codex"` | `"gemini"` | `"custom"`.
    #[serde(default)]
    pub agent_provider: String,
    /// Optional custom CLI argument template when `agent_provider == "custom"`,
    /// supporting `{prompt}`, `{repo}`, `{taskDir}`, `{mode}` placeholders.
    #[serde(default)]
    pub custom_agent_args: String,
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Handle to a running `agy` process (one per task).
pub struct RunHandle {
    pub run_id: String,
    pub pid: Option<u32>,
    /// Send `()` to request the run to be killed.
    pub kill_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

/// Handle to a running TLGP Annotator process (one per task).
/// The child itself is owned by a watcher task (see `annotator.rs`).
pub struct AnnotatorHandle {
    pub url: String,
    pub image_path: String,
    pub pid: Option<u32>,
    /// Send `()` to request the annotator to be terminated.
    pub kill_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

pub struct AppState {
    pub tasks_dir: PathBuf,
    pub settings_path: PathBuf,
    pub default_repo: PathBuf,
    pub settings: RwLock<AppSettings>,
    pub bridge_port: u16,
    pub bridge_online: AtomicBool,
    pub bridge_error: Mutex<String>,
    /// (event name, payload) — forwarded to the webview as `studio-event`.
    pub events: broadcast::Sender<(String, Value)>,
    pub active_runs: Mutex<HashMap<String, RunHandle>>,
    pub active_annotators: Mutex<HashMap<String, AnnotatorHandle>>,
    /// Active repositories monitored by the realtime `.git` watcher (`taskId -> repoPath`).
    pub watched_repos: Mutex<HashMap<String, String>>,
    /// Serialises read-modify-write cycles of task.json files.
    pub task_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    pub fn new(tasks_dir: PathBuf, default_repo: PathBuf, bridge_port: u16) -> Self {
        let _ = std::fs::create_dir_all(&tasks_dir);
        let settings_path = tasks_dir
            .parent()
            .map(|p| p.join("settings.json"))
            .unwrap_or_else(|| tasks_dir.join("settings.json"));
        let settings = AppSettings::load(&settings_path);
        let (tx, _) = broadcast::channel(4096);
        Self {
            tasks_dir,
            settings_path,
            default_repo,
            settings: RwLock::new(settings),
            bridge_port,
            bridge_online: AtomicBool::new(false),
            bridge_error: Mutex::new(String::new()),
            events: tx,
            active_runs: Mutex::new(HashMap::new()),
            active_annotators: Mutex::new(HashMap::new()),
            watched_repos: Mutex::new(HashMap::new()),
            task_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Registers a task's repository path for realtime `.git` change notifications.
    pub fn watch_repo(&self, task_id: &str, repo_path: &str) {
        let trimmed = repo_path.trim();
        if task_id.is_empty() || trimmed.is_empty() {
            return;
        }
        if let Ok(mut map) = self.watched_repos.lock() {
            map.insert(task_id.to_string(), trimmed.to_string());
        }
    }

    /// Returns unique repository paths currently watched (including effective default repo).
    pub fn watched_repo_paths(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Ok(map) = self.watched_repos.lock() {
            for p in map.values() {
                if !p.is_empty() && !out.iter().any(|x| x == p) {
                    out.push(p.clone());
                }
            }
        }
        let def = self.effective_default_repo();
        let def_str = def.to_string_lossy().trim().to_string();
        if !def_str.is_empty() && !out.iter().any(|x| x == &def_str) {
            out.push(def_str);
        }
        out
    }

    /// Returns persisted `settings.defaultRepoPath` when set, falling back to detected `default_repo`.
    pub fn effective_default_repo(&self) -> PathBuf {
        if let Ok(s) = self.settings.read() {
            let trimmed = s.default_repo_path.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        self.default_repo.clone()
    }

    pub fn current_settings(&self) -> AppSettings {
        self.settings.read().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn update_settings(&self, next: AppSettings) -> anyhow::Result<AppSettings> {
        next.save(&self.settings_path)?;
        if let Ok(mut guard) = self.settings.write() {
            *guard = next.clone();
        }
        Ok(next)
    }

    pub fn bridge_error_string(&self) -> String {
        self.bridge_error.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_bridge_error(&self, msg: String) {
        if let Ok(mut g) = self.bridge_error.lock() {
            *g = msg;
        }
    }

    /// Broadcast an event to every listener (webview, SSE...).
    pub fn broadcast(&self, event: &str, data: Value) {
        let _ = self.events.send((event.to_string(), data));
    }

    /// Kill every child process group (agy runs + annotators) on shutdown.
    pub fn shutdown(&self) {
        fn terminate_pid(pid: u32) {
            #[cfg(unix)]
            {
                let pgid = format!("-{pid}");
                let _ = std::process::Command::new("kill").args(["-TERM", &pgid]).status();
                let _ = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).status();
            }
            #[cfg(windows)]
            {
                let mut cmd = std::process::Command::new("taskkill");
                crate::util::no_window(&mut cmd);
                let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).status();
            }
        }

        if let Ok(mut runs) = self.active_runs.lock() {
            for (_, mut h) in runs.drain() {
                if let Some(tx) = h.kill_tx.take() {
                    let _ = tx.send(());
                }
                if let Some(pid) = h.pid {
                    terminate_pid(pid);
                }
            }
        }
        if let Ok(mut anns) = self.active_annotators.lock() {
            for (_, mut a) in anns.drain() {
                if let Some(tx) = a.kill_tx.take() {
                    let _ = tx.send(());
                }
                if let Some(pid) = a.pid {
                    terminate_pid(pid);
                }
            }
        }
    }
}
