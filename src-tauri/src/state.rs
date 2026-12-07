//! Shared application state & persisted user settings.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

fn default_true() -> bool {
    true
}

/// Persisted per-user settings stored in `~/Library/Application Support/figma-agy-studio/settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// Antigravity transport mode: `"acp"` (default, persistent official `agy acp --stdio`) or `"headless"` (`agy -p`).
    #[serde(default)]
    pub agy_transport: String,
    /// When true, passes `--sandbox` to the unmodified `agy` harness.
    #[serde(default)]
    pub agy_sandbox: bool,
    /// Optional custom agent name passed via `--agent <name>` to `agy acp` / `agy`.
    #[serde(default)]
    pub agy_agent: String,
    /// Global default tool execution policy for new Features (`true` = Always Proceed).
    #[serde(default = "default_true")]
    pub default_auto_approve: bool,
    /// Optional global default model slug/id used when a Feature does not override `task.model`.
    #[serde(default)]
    pub default_model: String,
    /// Optional global default effort (`low`, `medium`, `high`, `xhigh`, `max`).
    #[serde(default)]
    pub default_effort: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_repo_path: String::new(),
            python_bin: String::new(),
            agy_bin: String::new(),
            agent_provider: String::new(),
            custom_agent_args: String::new(),
            agy_transport: String::new(),
            agy_sandbox: false,
            agy_agent: String::new(),
            default_auto_approve: true,
            default_model: String::new(),
            default_effort: String::new(),
        }
    }
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let body = serde_json::to_string_pretty(self)?;
        crate::util::atomic_write_bytes(path, body.as_bytes())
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
    /// Control-plane events (task-updated, agy-done, agy-permission, git-updated, branch-switched...).
    pub events: broadcast::Sender<(String, Value)>,
    /// Dedicated high-throughput channel for PTY terminal chunks so noisy builds never lag control-plane events.
    pub terminal_events: broadcast::Sender<(String, Value)>,
    pub active_runs: Mutex<HashMap<String, RunHandle>>,
    pub active_annotators: Mutex<HashMap<String, AnnotatorHandle>>,
    /// Official persistent `agy acp --stdio` session manager & CLI capabilities cache.
    pub acp_manager: crate::acp::AcpManager,
    /// Cached per-task Feature Knowledge Graph (`taskId -> Arc<FeatureCodeGraph>` for zero-copy reads).
    pub bugfix_graphs: Mutex<HashMap<String, Arc<crate::bugfix_graph::FeatureCodeGraph>>>,
    /// Real cross-platform PTY terminal sessions (`portable-pty`).
    pub terminal_manager: crate::workbench::TerminalManager,
    /// Arke-inspired cached in-memory repository file index & git status snapshots.
    pub repo_index: crate::repo_index::RepoIndexCache,
    /// Lock-free hot cache (`taskId -> repoPath`) so `/repo-files`, `/repo-tree`, `/repo-file`,
    /// and `/changed-files-diff` never lock `task_lock` or parse multi-MB `task.json` files.
    pub task_repo_cache: RwLock<HashMap<String, String>>,
    /// Active repositories monitored by the realtime `.git` watcher (`taskId -> repoPath`).
    pub watched_repos: Mutex<HashMap<String, String>>,
    /// Striped per-task locks so slow operations on Task A never stall Task B.
    pub task_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Striped per-task locks for TLGP export/history serialization without blocking `task_locks`.
    pub tlgp_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Last known `(head_ref, head_sha)` per normalized repo path to deduplicate `branch-switched`.
    pub last_head_refs: Mutex<HashMap<String, (String, String)>>,
    /// Global lock reserved for multi-task mutations (create/delete-all/figma-bundle).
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
        let (term_tx, _) = broadcast::channel(1024);
        Self {
            tasks_dir,
            settings_path,
            default_repo,
            settings: RwLock::new(settings),
            bridge_port,
            bridge_online: AtomicBool::new(false),
            bridge_error: Mutex::new(String::new()),
            events: tx,
            terminal_events: term_tx,
            active_runs: Mutex::new(HashMap::new()),
            active_annotators: Mutex::new(HashMap::new()),
            acp_manager: crate::acp::AcpManager::default(),
            bugfix_graphs: Mutex::new(HashMap::new()),
            terminal_manager: crate::workbench::TerminalManager::default(),
            repo_index: crate::repo_index::RepoIndexCache::default(),
            task_repo_cache: RwLock::new(HashMap::new()),
            watched_repos: Mutex::new(HashMap::new()),
            task_locks: Mutex::new(HashMap::new()),
            tlgp_locks: Mutex::new(HashMap::new()),
            last_head_refs: Mutex::new(HashMap::new()),
            task_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Returns a per-task async mutex so operations on distinct tasks execute concurrently.
    pub fn task_lock_for(&self, task_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        if let Ok(mut map) = self.task_locks.lock() {
            return map
                .entry(task_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone();
        }
        Arc::new(tokio::sync::Mutex::new(()))
    }

    /// Returns a per-task async mutex for TLGP export/push/history writes.
    pub fn tlgp_lock_for(&self, task_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        if let Ok(mut map) = self.tlgp_locks.lock() {
            return map
                .entry(task_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone();
        }
        Arc::new(tokio::sync::Mutex::new(()))
    }

    /// Releases all in-memory caches associated with a deleted task.
    pub fn cleanup_task_caches(&self, task_id: &str) {
        self.set_task_repo_cache(task_id, None);
        if let Ok(mut gmap) = self.bugfix_graphs.lock() {
            gmap.remove(task_id);
        }
        if let Ok(mut wmap) = self.watched_repos.lock() {
            wmap.remove(task_id);
        }
        if let Ok(mut lmap) = self.task_locks.lock() {
            lmap.remove(task_id);
        }
        if let Ok(mut tmap) = self.tlgp_locks.lock() {
            tmap.remove(task_id);
        }
    }

    /// Closes warm ACP sessions for every task pointing at `repo_path` (e.g. after switching Git branches).
    pub fn close_acp_sessions_for_repo(&self, repo_path: &str) {
        let target = crate::util::path_str(&crate::util::resolve_abs(repo_path));
        if target.is_empty() {
            return;
        }
        let mut ids: Vec<String> = Vec::new();
        if let Ok(map) = self.task_repo_cache.read() {
            for (tid, rp) in map.iter() {
                if !rp.is_empty() && crate::util::path_str(&crate::util::resolve_abs(rp)) == target {
                    ids.push(tid.clone());
                }
            }
        }
        if let Ok(map) = self.watched_repos.lock() {
            for (tid, rp) in map.iter() {
                if !rp.is_empty()
                    && crate::util::path_str(&crate::util::resolve_abs(rp)) == target
                    && !ids.iter().any(|x| x == tid)
                {
                    ids.push(tid.clone());
                }
            }
        }
        for tid in ids {
            self.acp_manager.close_session(&tid);
        }
    }

    /// Updates the hot `taskId -> repoPath` lookup table (and clears on delete when `None`).
    pub fn set_task_repo_cache(&self, task_id: &str, repo_path: Option<&str>) {
        if task_id.is_empty() {
            return;
        }
        if let Ok(mut map) = self.task_repo_cache.write() {
            match repo_path {
                Some(rp) => {
                    map.insert(task_id.to_string(), rp.trim().to_string());
                }
                None => {
                    map.remove(task_id);
                }
            }
        }
    }

    /// Returns an active running `task_id` on the same repository (if any).
    pub fn has_active_run_on_repo(&self, repo_path: &str) -> Option<String> {
        let target = crate::util::path_str(&crate::util::resolve_abs(repo_path));
        if target.is_empty() {
            return None;
        }
        let running_ids: Vec<String> = self
            .active_runs
            .lock()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        for tid in running_ids {
            if let Ok(Some(rp)) = self.resolve_task_repo_fast(&tid) {
                if !rp.is_empty() && crate::util::path_str(&crate::util::resolve_abs(&rp)) == target {
                    return Some(tid);
                }
            }
        }
        None
    }

    /// Returns task IDs currently executing an Agent run.
    pub fn active_run_task_ids(&self) -> Vec<String> {
        self.active_runs
            .lock()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Records the known Git branch for `repo_path` so UI branch switches don't emit duplicate `branch-switched` events.
    pub fn set_last_head_ref(&self, repo_path: &str, branch: &str) {
        let key = crate::util::path_str(&crate::util::resolve_abs(repo_path));
        let clean = branch.trim();
        if key.is_empty() || clean.is_empty() {
            return;
        }
        if let Ok(mut map) = self.last_head_refs.lock() {
            map.insert(key, (clean.to_string(), String::new()));
        }
    }

    /// Compares `cur_branch` against recorded branch for `repo_path`, updating it and returning `Some(prev_branch)` on change.
    pub fn check_and_update_head_ref(&self, repo_path: &str, cur_branch: &str) -> Option<String> {
        let key = crate::util::path_str(&crate::util::resolve_abs(repo_path));
        let clean = cur_branch.trim();
        if key.is_empty() || clean.is_empty() {
            return None;
        }
        let mut map = self.last_head_refs.lock().ok()?;
        match map.get(&key) {
            Some((prev, _)) if prev != clean => {
                let prev_owned = prev.clone();
                map.insert(key, (clean.to_string(), String::new()));
                Some(prev_owned)
            }
            None => {
                map.insert(key, (clean.to_string(), String::new()));
                None
            }
            _ => None,
        }
    }

    /// Resolves a task's `repoPath` in ~20ns from memory, reading `task.json` at most once on cold miss.
    pub fn resolve_task_repo_fast(&self, task_id: &str) -> anyhow::Result<Option<String>> {
        if let Ok(map) = self.task_repo_cache.read() {
            if let Some(rp) = map.get(task_id) {
                return Ok(Some(rp.clone()));
            }
        }
        let Some(task) = crate::tasks::read_task(&self.tasks_dir, task_id)? else {
            return Ok(None);
        };
        let rp = crate::util::js::or_str(task.get("repoPath"), "");
        self.set_task_repo_cache(task_id, Some(&rp));
        Ok(Some(rp))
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
        let rp = PathBuf::from(trimmed);
        if rp.is_dir() {
            self.repo_index.prewarm(rp);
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

    /// Broadcast PTY terminal output/exit on its dedicated channel so heavy output cannot drop control events.
    pub fn broadcast_terminal(&self, event: &str, data: Value) {
        let _ = self.terminal_events.send((event.to_string(), data));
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

        self.acp_manager.shutdown_all();
        self.terminal_manager.shutdown_all();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_settings_json_defaults_auto_approve_to_true() {
        let legacy: AppSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.default_auto_approve);
        assert!(AppSettings::default().default_auto_approve);
        assert_eq!(legacy.default_model, "");
        assert_eq!(legacy.default_effort, "");
    }
}
