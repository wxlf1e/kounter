//! Official Antigravity Agent Client Protocol (`agy acp --stdio`) persistent client
//! and unmodified `agy` CLI introspection (`agy models`, `agy usage`, `agy --version`).
//!
//! Strictly drives the unmodified `agy` harness via its officially supported interfaces
//! (ACP JSON-RPC v1 over stdio and standard CLI subcommands) — never extracts or proxies
//! credentials or modifies the Antigravity runtime.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::agy::OnClose;
use crate::state::{AppState, RunHandle};
use crate::tasks::{obj_mut, read_task, write_task};
use crate::util::{self, js};

static RE_ANSI: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\x07]*\x07").unwrap());
static RE_MODEL_LINE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([a-zA-Z0-9][a-zA-Z0-9._-]+)(?:\t+|\s{2,})(.+)$").unwrap());
static RE_USAGE_LINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(.+?)(?:\t+|\s{2,})(.+?Limit Remaining)(?:\t+|\s+)(\d+)%(?:\t+|\s*)(.*)$").unwrap()
});
static RE_EFFORT_SUFFIX: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(.*?)-(low|medium|high|xhigh|max)$").unwrap());

#[derive(Debug, Clone)]
pub struct PromptImage {
    pub mime_type: String,
    pub base64_data: String,
}

pub struct AcpTurnRequest {
    pub state: Arc<AppState>,
    pub task_id: String,
    pub run_id: String,
    pub repo_path: String,
    pub mode: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub auto_approve: bool,
    pub reset_conversation: bool,
    pub saved_conversation_id: Option<String>,
    pub persist_conversation: bool,
    pub keep_session_warm: bool,
    pub prompt: String,
    pub images: Vec<PromptImage>,
    pub run_record: Value,
    pub fallback_task: Value,
    pub on_close: Option<OnClose>,
}

enum AcpCmd {
    StartTurn(Box<AcpTurnRequest>),
    RespondPermission {
        request_id: String,
        option_id: Option<String>,
        cancelled: bool,
        enable_auto_approve: bool,
    },
    SetAutoApprove(bool),
    CancelTurn,
    CloseSession,
    SetConfig {
        config_id: String,
        value: String,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkerSpec {
    agent_bin: String,
    repo_path: String,
    add_dirs: Vec<String>,
    auto_approve: bool,
    sandbox: bool,
    agent_name: String,
}

struct WorkerEntry {
    spec: WorkerSpec,
    cmd_tx: mpsc::UnboundedSender<AcpCmd>,
    pid: Arc<Mutex<Option<u32>>>,
    session_meta: Arc<Mutex<Value>>,
}

/// Manages persistent warm `agy acp --stdio` workers (at most one per task)
/// and caches CLI capabilities (`agy --version`, `agy models`, `agy usage`).
pub struct AcpManager {
    workers: Mutex<HashMap<String, WorkerEntry>>,
    caps_cache: Mutex<Option<(String, Instant, Value)>>,
}

impl Default for AcpManager {
    fn default() -> Self {
        Self {
            workers: Mutex::new(HashMap::new()),
            caps_cache: Mutex::new(None),
        }
    }
}

impl AcpManager {
    pub fn invalidate_caps_cache(&self) {
        if let Ok(mut g) = self.caps_cache.lock() {
            *g = None;
        }
    }

    pub fn get_cached_caps(&self, bin_key: &str) -> Option<Value> {
        let g = self.caps_cache.lock().ok()?;
        let (k, ts, val) = g.as_ref()?;
        if k == bin_key && ts.elapsed() < Duration::from_secs(180) {
            Some(val.clone())
        } else {
            None
        }
    }

    pub fn set_cached_caps(&self, bin_key: String, val: Value) {
        if let Ok(mut g) = self.caps_cache.lock() {
            *g = Some((bin_key, Instant::now(), val));
        }
    }

    /// Returns cached warm session metadata (models, modes, commands, tier, usage) for a task if alive.
    pub fn session_snapshot(&self, task_id: &str) -> Option<Value> {
        let workers = self.workers.lock().ok()?;
        let entry = workers.get(task_id)?;
        if entry.cmd_tx.is_closed() {
            return None;
        }
        entry.session_meta.lock().ok().map(|v| v.clone())
    }

    /// Dispatches a turn onto a persistent warm `agy acp --stdio` worker for `req.task_id`.
    pub fn dispatch_turn(
        &self,
        agent_bin: &str,
        add_dirs: Vec<String>,
        auto_approve: bool,
        sandbox: bool,
        agent_name: String,
        req: AcpTurnRequest,
    ) -> Result<()> {
        let task_id = req.task_id.clone();
        let run_id = req.run_id.clone();
        let state = req.state.clone();
        let mut sorted_dirs = add_dirs;
        sorted_dirs.sort();
        sorted_dirs.dedup();
        let spec = WorkerSpec {
            agent_bin: agent_bin.to_string(),
            repo_path: req.repo_path.clone(),
            add_dirs: sorted_dirs,
            auto_approve,
            sandbox,
            agent_name: agent_name.trim().to_string(),
        };

        let spawn_worker = |state: &Arc<AppState>, task_id: &str, spec: WorkerSpec| -> Result<(mpsc::UnboundedSender<AcpCmd>, Arc<Mutex<Option<u32>>>)> {
            let mut map = self.workers.lock().map_err(|_| anyhow!("ACP worker lock poisoned"))?;
            let reuse = map
                .get(task_id)
                .map(|e| e.spec == spec && !e.cmd_tx.is_closed())
                .unwrap_or(false);
            if reuse {
                let e = map.get(task_id).unwrap();
                return Ok((e.cmd_tx.clone(), e.pid.clone()));
            }
            if let Some(old) = map.remove(task_id) {
                let _ = old.cmd_tx.send(AcpCmd::Shutdown);
            }
            let (tx, rx) = mpsc::unbounded_channel::<AcpCmd>();
            let pid_arc = Arc::new(Mutex::new(None));
            let meta_arc = Arc::new(Mutex::new(json!({ "connected": false })));
            let spawn_spec = spec.clone();
            let spawn_pid = pid_arc.clone();
            let spawn_meta = meta_arc.clone();
            let spawn_tid = task_id.to_string();
            let spawn_state = state.clone();
            tokio::spawn(async move {
                run_acp_worker(spawn_state, spawn_tid, spawn_spec, rx, spawn_pid, spawn_meta).await;
            });
            map.insert(
                task_id.to_string(),
                WorkerEntry {
                    spec,
                    cmd_tx: tx.clone(),
                    pid: pid_arc.clone(),
                    session_meta: meta_arc,
                },
            );
            Ok((tx, pid_arc))
        };

        let (mut cmd_tx, mut pid_arc) = spawn_worker(&state, &task_id, spec.clone())?;

        let register_active = |cmd_tx: &mpsc::UnboundedSender<AcpCmd>, pid_arc: &Arc<Mutex<Option<u32>>>| {
            let (kill_tx, kill_rx) = tokio::sync::oneshot::channel::<()>();
            let cancel_tx = cmd_tx.clone();
            tokio::spawn(async move {
                if kill_rx.await.is_ok() {
                    let _ = cancel_tx.send(AcpCmd::CancelTurn);
                }
            });
            let cur_pid = pid_arc.lock().ok().and_then(|g| *g);
            if let Ok(mut runs) = state.active_runs.lock() {
                runs.insert(
                    task_id.clone(),
                    RunHandle {
                        run_id: run_id.clone(),
                        pid: cur_pid,
                        kill_tx: Some(kill_tx),
                    },
                );
            }
        };

        register_active(&cmd_tx, &pid_arc);

        if let Err(tokio::sync::mpsc::error::SendError(AcpCmd::StartTurn(returned_req))) =
            cmd_tx.send(AcpCmd::StartTurn(Box::new(req)))
        {
            if let Ok(mut map) = self.workers.lock() {
                map.remove(&task_id);
            }
            match spawn_worker(&state, &task_id, spec) {
                Ok((new_tx, new_pid)) => {
                    cmd_tx = new_tx;
                    pid_arc = new_pid;
                    register_active(&cmd_tx, &pid_arc);
                    if cmd_tx.send(AcpCmd::StartTurn(returned_req)).is_err() {
                        if let Ok(mut runs) = state.active_runs.lock() {
                            runs.remove(&task_id);
                        }
                        bail!("ACP worker channel closed before turn start");
                    }
                }
                Err(e) => {
                    if let Ok(mut runs) = state.active_runs.lock() {
                        runs.remove(&task_id);
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub fn respond_permission(
        &self,
        task_id: &str,
        request_id: String,
        option_id: Option<String>,
        cancelled: bool,
        enable_auto_approve: bool,
    ) -> Result<bool> {
        let map = self.workers.lock().map_err(|_| anyhow!("ACP worker lock poisoned"))?;
        let Some(entry) = map.get(task_id) else {
            return Ok(false);
        };
        Ok(entry
            .cmd_tx
            .send(AcpCmd::RespondPermission {
                request_id,
                option_id,
                cancelled,
                enable_auto_approve,
            })
            .is_ok())
    }

    pub fn set_auto_approve(&self, task_id: &str, enabled: bool) -> bool {
        let Ok(map) = self.workers.lock() else {
            return false;
        };
        if let Some(entry) = map.get(task_id) {
            return entry.cmd_tx.send(AcpCmd::SetAutoApprove(enabled)).is_ok();
        }
        false
    }

    pub fn close_session(&self, task_id: &str) -> bool {
        let Ok(map) = self.workers.lock() else {
            return false;
        };
        if let Some(entry) = map.get(task_id) {
            return entry.cmd_tx.send(AcpCmd::CloseSession).is_ok();
        }
        false
    }

    pub fn set_config(&self, task_id: &str, config_id: String, value: String) -> bool {
        let Ok(map) = self.workers.lock() else {
            return false;
        };
        if let Some(entry) = map.get(task_id) {
            return entry.cmd_tx.send(AcpCmd::SetConfig { config_id, value }).is_ok();
        }
        false
    }

    pub fn shutdown_task(&self, task_id: &str) {
        if let Ok(mut map) = self.workers.lock() {
            if let Some(entry) = map.remove(task_id) {
                let _ = entry.cmd_tx.send(AcpCmd::Shutdown);
            }
        }
    }

    pub fn shutdown_idle(&self, busy_task_ids: &[String]) {
        if let Ok(mut map) = self.workers.lock() {
            let idle_keys: Vec<String> = map
                .keys()
                .filter(|k| !busy_task_ids.iter().any(|b| b == *k))
                .cloned()
                .collect();
            for k in idle_keys {
                if let Some(entry) = map.remove(&k) {
                    let _ = entry.cmd_tx.send(AcpCmd::Shutdown);
                }
            }
        }
    }

    pub fn shutdown_all(&self) {
        if let Ok(mut map) = self.workers.lock() {
            for (_, entry) in map.drain() {
                let _ = entry.cmd_tx.send(AcpCmd::Shutdown);
                if let Ok(pid_g) = entry.pid.lock() {
                    if let Some(pid) = *pid_g {
                        terminate_pid_best_effort(pid);
                    }
                }
            }
        }
    }
}

fn terminate_pid_best_effort(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill").args(["-TERM", &format!("-{pid}")]).status();
        let _ = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).status();
    }
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("taskkill");
        util::no_window(&mut cmd);
        let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).status();
    }
}

fn strip_ansi_and_spinners(raw: &str) -> String {
    let cleaned = RE_ANSI.replace_all(raw, "");
    let mut out_lines: Vec<String> = Vec::new();
    for line in cleaned.split('\n') {
        // Spinner lines use `\r` to overwrite themselves; keep the final segment after the last `\r`.
        let last_seg = line.rsplit('\r').next().unwrap_or(line).trim();
        if !last_seg.is_empty() {
            out_lines.push(last_seg.to_string());
        }
    }
    out_lines.join("\n")
}

/// Parses `agy models` stdout into structured model options + unique base model families.
pub fn parse_agy_models_output(raw: &str) -> (Vec<Value>, Vec<Value>) {
    let clean = strip_ansi_and_spinners(raw);
    let mut models: Vec<Value> = Vec::new();
    let mut base_order: Vec<String> = Vec::new();
    let mut base_names: HashMap<String, String> = HashMap::new();
    let mut base_efforts: HashMap<String, Vec<String>> = HashMap::new();

    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("Fetching")
            || trimmed.starts_with("Available")
            || trimmed.starts_with("MODEL")
        {
            continue;
        }
        let Some(cap) = RE_MODEL_LINE.captures(trimmed) else {
            continue;
        };
        let id = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let name = cap.get(2).map(|m| m.as_str().trim()).unwrap_or("");
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let (base_model, effort) = match RE_EFFORT_SUFFIX.captures(id) {
            Some(ec) => (
                ec.get(1).map(|m| m.as_str().to_string()).unwrap_or_else(|| id.to_string()),
                ec.get(2).map(|m| m.as_str().to_string()).unwrap_or_default(),
            ),
            None => (id.to_string(), String::new()),
        };

        let base_display = name
            .rsplit_once(" (")
            .filter(|(_, tail)| {
                let low = tail.trim_end_matches(')').to_ascii_lowercase();
                matches!(low.as_str(), "low" | "medium" | "high" | "xhigh" | "extra" | "max")
            })
            .map(|(head, _)| head.trim().to_string())
            .unwrap_or_else(|| name.to_string());

        if !base_names.contains_key(&base_model) {
            base_order.push(base_model.clone());
            base_names.insert(base_model.clone(), base_display);
        }
        if !effort.is_empty() {
            let list = base_efforts.entry(base_model.clone()).or_default();
            if !list.iter().any(|x| x == &effort) {
                list.push(effort.clone());
            }
        }

        models.push(json!({
            "id": id,
            "name": name,
            "baseModel": base_model,
            "effort": if effort.is_empty() { Value::Null } else { json!(effort) },
        }));
    }

    let base_models: Vec<Value> = base_order
        .into_iter()
        .map(|bm| {
            let label = base_names.get(&bm).cloned().unwrap_or_else(|| bm.clone());
            let efforts = base_efforts.remove(&bm).unwrap_or_default();
            json!({
                "id": bm,
                "name": label,
                "efforts": efforts,
            })
        })
        .collect();

    (models, base_models)
}

/// Parses `agy usage` stdout into structured account quota rows.
pub fn parse_agy_usage_output(raw: &str) -> Vec<Value> {
    let clean = strip_ansi_and_spinners(raw);
    let mut rows: Vec<Value> = Vec::new();
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("quota:") || trimmed.starts_with("Fetching") {
            continue;
        }
        let Some(cap) = RE_USAGE_LINE.captures(trimmed) else {
            continue;
        };
        let group = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let window_label = cap.get(2).map(|m| m.as_str().trim()).unwrap_or("");
        let pct = cap
            .get(3)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        let reset_at = cap.get(4).map(|m| m.as_str().trim()).unwrap_or("");
        let low = window_label.to_ascii_lowercase();
        let window = if low.contains("five hour") || low.contains("5") {
            "5h"
        } else if low.contains("weekly") || low.contains("week") {
            "weekly"
        } else {
            "other"
        };
        rows.push(json!({
            "group": group,
            "window": window,
            "windowLabel": window_label,
            "remainingPct": pct,
            "resetAt": reset_at,
        }));
    }
    rows
}

fn run_cli_quick(bin: &Path, args: &[&str], timeout_secs: u64) -> Option<(bool, String, String)> {
    let mut cmd = std::process::Command::new(bin);
    util::no_window(&mut cmd);
    cmd.args(args)
        .env("PATH", util::augmented_path_env())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let mut out = String::new();
            let mut err = String::new();
            if let Some(mut s) = child.stdout.take() {
                let _ = std::io::Read::read_to_string(&mut s, &mut out);
            }
            if let Some(mut s) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut s, &mut err);
            }
            return Some((status.success(), out, err));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Inspects the installed unmodified `agy` CLI using only supported subcommands:
/// `agy --version`, `agy acp --help`, `agy models`, `agy usage`.
pub fn inspect_agy_capabilities(state: &AppState, force_refresh: bool) -> Value {
    let settings = state.current_settings();
    let Some(bin) = util::discover_agy_bin(&settings.agy_bin) else {
        return json!({
            "ok": true,
            "installed": false,
            "acpSupported": false,
            "version": "",
            "bin": "",
            "transport": effective_agy_transport(&settings.agy_transport),
            "sandbox": settings.agy_sandbox,
            "models": [],
            "baseModels": [],
            "quota": [],
            "modes": default_acp_modes(),
        });
    };

    let bin_str = util::path_str(&bin);
    if !force_refresh {
        if let Some(mut cached) = state.acp_manager.get_cached_caps(&bin_str) {
            if let Some(obj) = cached.as_object_mut() {
                obj.insert("transport".into(), json!(effective_agy_transport(&settings.agy_transport)));
                obj.insert("sandbox".into(), json!(settings.agy_sandbox));
            }
            return cached;
        }
    }

    let version = run_cli_quick(&bin, &["--version"], 4)
        .and_then(|(ok, out, err)| {
            if ok {
                let v = out.trim();
                Some(if v.is_empty() { err.trim().to_string() } else { v.to_string() })
            } else {
                None
            }
        })
        .unwrap_or_default();

    let acp_supported = run_cli_quick(&bin, &["acp", "--help"], 4)
        .map(|(ok, out, err)| {
            let combined = format!("{out}\n{err}").to_ascii_lowercase();
            ok && combined.contains("agent client protocol")
        })
        .unwrap_or(false);

    let (models, base_models) = run_cli_quick(&bin, &["models"], 10)
        .map(|(_, out, err)| parse_agy_models_output(if out.trim().is_empty() { &err } else { &out }))
        .unwrap_or_default();

    let quota = run_cli_quick(&bin, &["usage"], 10)
        .map(|(_, out, err)| parse_agy_usage_output(if out.trim().is_empty() { &err } else { &out }))
        .unwrap_or_default();

    let result = json!({
        "ok": true,
        "installed": true,
        "acpSupported": acp_supported,
        "version": version,
        "bin": bin_str,
        "transport": effective_agy_transport(&settings.agy_transport),
        "sandbox": settings.agy_sandbox,
        "models": models,
        "baseModels": base_models,
        "quota": quota,
        "modes": default_acp_modes(),
        "fetchedAt": util::now_iso(),
    });

    state.acp_manager.set_cached_caps(bin_str, result.clone());
    result
}

pub fn effective_agy_transport(raw: &str) -> &'static str {
    if raw.trim().eq_ignore_ascii_case("headless") {
        "headless"
    } else {
        "acp"
    }
}

fn default_acp_modes() -> Value {
    json!([
        { "id": "plan", "name": "Plan", "description": "Lập kế hoạch chi tiết trước khi sửa code." },
        { "id": "accept-edits", "name": "Accept edits", "description": "Tự duyệt sửa file trong workspace, hỏi khi chạy lệnh ngoài." },
        { "id": "auto", "name": "Auto", "description": "Tự duyệt sửa file & lệnh an toàn; hỏi trước thao tác rủi ro." },
        { "id": "default", "name": "Default (Hỏi quyền)", "description": "Hỏi duyệt trực tiếp trong Kounter trước khi sửa file / chạy lệnh." }
    ])
}

pub fn normalize_acp_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "plan" => "plan".into(),
        "auto" => "auto".into(),
        "default" | "ask" => "default".into(),
        "code" | "accept-edits" | "edit" | "" => "accept-edits".into(),
        other => other.to_string(),
    }
}

/// Picks the best non-reject allow option ID for auto-approving `session/request_permission`.
/// Preference: `allow_always` -> `allow_once` -> first non-reject option.
pub fn pick_auto_approve_option_id(options: &[Value]) -> Option<String> {
    let opt_id_of = |v: &Value| -> Option<String> {
        v.get("optionId")
            .or_else(|| v.get("id"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let kind_of = |v: &Value| -> String {
        v.get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    };
    if let Some(id) = options
        .iter()
        .find(|v| kind_of(v) == "allow_always")
        .and_then(opt_id_of)
    {
        return Some(id);
    }
    if let Some(id) = options
        .iter()
        .find(|v| kind_of(v) == "allow_once")
        .and_then(opt_id_of)
    {
        return Some(id);
    }
    options
        .iter()
        .find(|v| !kind_of(v).starts_with("reject"))
        .and_then(opt_id_of)
}

/// Resolves the effective ACP `mode` sent to `session/set_config_option`.
/// When `auto_approve` is enabled (outside read-only `plan` mode), upgrades to `"auto"`
/// if advertised by ACP `configOptions` so shell/MCP tools are never downgraded to manual prompts.
pub fn resolve_effective_acp_mode(
    requested_mode: &str,
    auto_approve: bool,
    available_config_options: &Value,
) -> String {
    let norm = normalize_acp_mode(requested_mode);
    if !auto_approve || norm == "plan" {
        return norm;
    }
    let has_auto = available_config_options
        .as_array()
        .into_iter()
        .flatten()
        .filter(|opt| opt.get("id").and_then(Value::as_str) == Some("mode"))
        .flat_map(|opt| opt.get("options").and_then(Value::as_array).into_iter().flatten())
        .any(|ch| ch.get("value").and_then(Value::as_str) == Some("auto"));
    if has_auto {
        "auto".into()
    } else {
        norm
    }
}

/// Maps a user-supplied model string (which may be a full `agy models` slug like `gemini-4-neon-high`
/// or a base ACP model id like `gemini-4-neon`) + optional effort string into `(acp_model, acp_thought_level)`.
pub fn resolve_acp_model_and_effort(
    raw_model: Option<&str>,
    raw_effort: Option<&str>,
    available_config_options: &Value,
) -> (Option<String>, Option<String>) {
    let mut allowed_models: HashSet<String> = HashSet::new();
    let mut allowed_efforts: HashSet<String> = HashSet::new();
    if let Some(arr) = available_config_options.as_array() {
        for opt in arr {
            let cid = opt.get("id").and_then(Value::as_str).unwrap_or("");
            if let Some(choices) = opt.get("options").and_then(Value::as_array) {
                for ch in choices {
                    if let Some(v) = ch.get("value").and_then(Value::as_str) {
                        if cid == "model" {
                            allowed_models.insert(v.to_string());
                        } else if cid == "thought_level" {
                            allowed_efforts.insert(v.to_string());
                        }
                    }
                }
            }
        }
    }

    let model_trim = raw_model.unwrap_or("").trim();
    let effort_trim = raw_effort.unwrap_or("").trim().to_ascii_lowercase();

    let mut chosen_model: Option<String> = None;
    let mut inferred_effort: Option<String> = None;

    if !model_trim.is_empty() {
        if allowed_models.is_empty() || allowed_models.contains(model_trim) {
            chosen_model = Some(model_trim.to_string());
        } else if let Some(cap) = RE_EFFORT_SUFFIX.captures(model_trim) {
            let base = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let suf = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            if allowed_models.contains(base) {
                chosen_model = Some(base.to_string());
                inferred_effort = Some(suf.to_string());
            } else {
                chosen_model = Some(model_trim.to_string());
            }
        } else {
            chosen_model = Some(model_trim.to_string());
        }
    }

    let mut chosen_effort = if !effort_trim.is_empty() {
        Some(effort_trim)
    } else {
        inferred_effort
    };

    if let Some(ref eff) = chosen_effort {
        if !allowed_efforts.is_empty() && !allowed_efforts.contains(eff.as_str()) {
            // Map `max` -> `xhigh` when ACP session exposes up to `xhigh`
            if eff == "max" && allowed_efforts.contains("xhigh") {
                chosen_effort = Some("xhigh".to_string());
            } else if !allowed_efforts.contains(eff.as_str()) {
                chosen_effort = None;
            }
        }
    }

    (chosen_model, chosen_effort)
}

pub fn build_acp_prompt_blocks(prompt: &str, images: &[PromptImage]) -> Vec<Value> {
    let mut blocks: Vec<Value> = Vec::with_capacity(1 + images.len());
    for img in images {
        if !img.base64_data.trim().is_empty() {
            blocks.push(json!({
                "type": "image",
                "mimeType": if img.mime_type.trim().is_empty() { "image/png" } else { img.mime_type.trim() },
                "data": img.base64_data.trim(),
            }));
        }
    }
    blocks.push(json!({
        "type": "text",
        "text": prompt,
    }));
    blocks
}

fn summarize_tool_input(raw: Option<&Value>) -> String {
    let Some(v) = raw else {
        return String::new();
    };
    if let Some(obj) = v.as_object() {
        for key in ["CommandLine", "command", "Path", "path", "TargetFile", "query", "pattern", "url"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str) {
                let t = s.trim();
                if !t.is_empty() {
                    return js::slice_utf16(t, 140);
                }
            }
        }
    }
    let s = serde_json::to_string(v).unwrap_or_default();
    if s == "{}" || s == "null" {
        String::new()
    } else {
        js::slice_utf16(&s, 140)
    }
}

fn extract_tool_output_preview(update: &Value) -> String {
    if let Some(content) = update.get("content").and_then(Value::as_array) {
        let mut parts: Vec<String> = Vec::new();
        for item in content {
            if let Some(txt) = item.pointer("/content/text").and_then(Value::as_str) {
                let t = txt.trim();
                if !t.is_empty() {
                    parts.push(js::slice_utf16(t, 280));
                }
            } else if let Some(path) = item.get("path").and_then(Value::as_str) {
                parts.push(path.to_string());
            }
        }
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    if let Some(raw_out) = update.get("rawOutput") {
        if let Some(s) = raw_out.as_str() {
            return js::slice_utf16(s.trim(), 280);
        }
        if let Some(obj) = raw_out.as_object() {
            for k in ["output", "stdout", "stderr", "error", "message"] {
                if let Some(s) = obj.get(k).and_then(Value::as_str) {
                    if !s.trim().is_empty() {
                        return js::slice_utf16(s.trim(), 280);
                    }
                }
            }
        }
    }
    String::new()
}

fn extract_locations(v: Option<&Value>) -> Vec<String> {
    let Some(arr) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let p = item.get("path").and_then(Value::as_str)?.trim();
            if p.is_empty() {
                return None;
            }
            match item.get("line").and_then(Value::as_u64) {
                Some(ln) => Some(format!("{p}:{ln}")),
                None => Some(p.to_string()),
            }
        })
        .take(6)
        .collect()
}

async fn write_jsonrpc(stdin: &mut tokio::process::ChildStdin, payload: &Value) -> Result<()> {
    let mut line = serde_json::to_string(payload)?;
    line.push('\n');
    stdin.write_all(line.as_bytes()).await?;
    stdin.flush().await?;
    Ok(())
}

/// Persistent Tokio actor owning one `agy acp --stdio` child process for a task.
async fn run_acp_worker(
    state: Arc<AppState>,
    task_id: String,
    spec: WorkerSpec,
    mut cmd_rx: mpsc::UnboundedReceiver<AcpCmd>,
    pid_arc: Arc<Mutex<Option<u32>>>,
    session_meta: Arc<Mutex<Value>>,
) {
    let mut args: Vec<String> = vec!["acp".into(), "--stdio".into()];
    for d in &spec.add_dirs {
        if !d.is_empty() && Path::new(d).exists() {
            args.push("--add-dir".into());
            args.push(d.clone());
        }
    }
    if spec.auto_approve {
        args.push("--dangerously-skip-permissions".into());
    }
    if spec.sandbox {
        args.push("--sandbox".into());
    }
    if !spec.agent_name.is_empty() {
        args.push("--agent".into());
        args.push(spec.agent_name.clone());
    }

    let mut cmd = tokio::process::Command::new(&spec.agent_bin);
    util::no_window_tokio(&mut cmd);
    cmd.args(&args)
        .current_dir(&spec.repo_path)
        .env("PATH", util::augmented_path_env())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let msg = format!("Không khởi chạy được `agy acp` ({}): {err}", spec.agent_bin);
            // Fail any queued turn immediately so UI doesn't stay stuck in `running`.
            while let Ok(c) = cmd_rx.try_recv() {
                if let AcpCmd::StartTurn(req) = c {
                    fail_turn_immediately(*req, msg.clone()).await;
                }
            }
            return;
        }
    };

    let pid = child.id();
    if let Ok(mut g) = pid_arc.lock() {
        *g = pid;
    }

    let Some(mut stdin) = child.stdin.take() else {
        return;
    };
    let Some(stdout) = child.stdout.take() else {
        return;
    };
    let Some(stderr) = child.stderr.take() else {
        return;
    };

    let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(bool, String)>();
    {
        let tx = line_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf: Vec<u8> = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let _ = tx.send((true, String::from_utf8_lossy(&buf).to_string()));
                    }
                }
            }
        });
    }
    {
        let tx = line_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut buf: Vec<u8> = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let _ = tx.send((false, String::from_utf8_lossy(&buf).to_string()));
                    }
                }
            }
        });
    }
    drop(line_tx);

    let mut next_id: u64 = 1;
    let mut alloc_id = || {
        let id = next_id;
        next_id += 1;
        id
    };

    // 1. Official ACP `initialize` handshake
    let init_id = alloc_id();
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": init_id,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false
            },
            "clientInfo": {
                "name": "Kounter",
                "version": env!("CARGO_PKG_VERSION")
            }
        }
    });
    if let Err(err) = write_jsonrpc(&mut stdin, &init_req).await {
        let msg = format!("ACP initialize ghi lỗi: {err}");
        while let Ok(c) = cmd_rx.try_recv() {
            if let AcpCmd::StartTurn(req) = c {
                fail_turn_immediately(*req, msg.clone()).await;
            }
        }
        return;
    }

    let mut pending_cmds: VecDeque<AcpCmd> = VecDeque::new();
    let agent_info = match wait_rpc_response_ctrl(
        &mut line_rx,
        &mut cmd_rx,
        &mut pending_cmds,
        init_id,
        Duration::from_secs(15),
    )
    .await
    {
        RpcWaitControl::Response(Ok(res)) => res
            .get("agentInfo")
            .cloned()
            .unwrap_or_else(|| json!({ "name": "Antigravity ACP" })),
        RpcWaitControl::Cancelled => {
            while let Some(c) = pending_cmds.pop_front().or_else(|| cmd_rx.try_recv().ok()) {
                if let AcpCmd::StartTurn(req) = c {
                    let r = *req;
                    finalize_acp_turn(
                        &state,
                        &task_id,
                        &r.run_id,
                        r.run_record,
                        Value::Null,
                        r.persist_conversation,
                        "CANCELLED",
                        None,
                        r.fallback_task,
                        r.on_close,
                    )
                    .await;
                }
            }
            if let Some(p) = pid {
                terminate_pid_best_effort(p);
            }
            let _ = child.start_kill();
            return;
        }
        RpcWaitControl::Response(Err(err)) => {
            let msg = format!("ACP initialize thất bại: {err}");
            while let Some(c) = pending_cmds.pop_front().or_else(|| cmd_rx.try_recv().ok()) {
                if let AcpCmd::StartTurn(req) = c {
                    fail_turn_immediately(*req, msg.clone()).await;
                }
            }
            let _ = child.start_kill();
            return;
        }
    };

    if let Ok(mut m) = session_meta.lock() {
        *m = json!({
            "connected": true,
            "agentInfo": agent_info,
        });
    }

    let mut active_session_id: Option<String> = None;
    let mut active_session_persistent = false;
    let mut active_config_options: Value = json!([]);
    let mut active_commands: Value = json!([]);
    let mut active_tier: Value = Value::Null;
    let mut active_usage: Value = Value::Null;

    // 2. Persistent idle/active command loop
    loop {
        let Some(cmd) = (match pending_cmds.pop_front() {
            Some(c) => Some(c),
            None => cmd_rx.recv().await,
        }) else {
            break;
        };

        match cmd {
            AcpCmd::Shutdown => break,
            AcpCmd::SetAutoApprove(enabled) => {
                if let Some(ref sid) = active_session_id {
                    let _ = write_jsonrpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": alloc_id(),
                            "method": "session/set_config_option",
                            "params": {
                                "sessionId": sid,
                                "configId": "mode",
                                "value": if enabled { "auto" } else { "default" },
                            }
                        }),
                    )
                    .await;
                }
                // Respawn cleanly without `--dangerously-skip-permissions` when Auto-Approve is turned OFF.
                if !enabled && spec.auto_approve {
                    break;
                }
            }
            AcpCmd::CancelTurn | AcpCmd::RespondPermission { .. } => {
                // No turn running right now; ignore stale cancel/permission replies.
            }
            AcpCmd::CloseSession => {
                if let Some(sid) = active_session_id.take() {
                    active_session_persistent = false;
                    let close_id = alloc_id();
                    let _ = write_jsonrpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": close_id,
                            "method": "session/close",
                            "params": { "sessionId": sid }
                        }),
                    )
                    .await;
                    let _ = wait_rpc_response(&mut line_rx, close_id, Duration::from_secs(3)).await;
                }
                active_usage = Value::Null;
                update_session_meta(
                    &session_meta,
                    &agent_info,
                    active_session_id.as_deref(),
                    &active_config_options,
                    &active_commands,
                    &active_tier,
                    &active_usage,
                );
            }
            AcpCmd::SetConfig { config_id, value } => {
                if let Some(ref sid) = active_session_id {
                    let cid = alloc_id();
                    let _ = write_jsonrpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": cid,
                            "method": "session/set_config_option",
                            "params": {
                                "sessionId": sid,
                                "configId": config_id,
                                "value": value,
                            }
                        }),
                    )
                    .await;
                    if let Ok(res) = wait_rpc_response(&mut line_rx, cid, Duration::from_secs(6)).await {
                        if let Some(co) = res.get("configOptions") {
                            active_config_options = co.clone();
                            update_session_meta(
                                &session_meta,
                                &agent_info,
                                active_session_id.as_deref(),
                                &active_config_options,
                                &active_commands,
                                &active_tier,
                                &active_usage,
                            );
                        }
                    }
                }
            }
            AcpCmd::StartTurn(req) => {
                let turn_started = Instant::now();
                let mut req = *req;
                let mut session_auto_approve =
                    req.auto_approve || req.mode.eq_ignore_ascii_case("auto");
                let mut run = req.run_record.clone();
                let mut stderr_buf = String::new();
                let mut response_text = String::new();
                let mut thinking_text = String::new();
                let mut tool_records: Vec<Value> = Vec::new();
                let mut plan_entries: Value = json!([]);

                // Update stored active_runs pid if newly spawned
                if let Ok(mut runs) = state.active_runs.lock() {
                    if let Some(h) = runs.get_mut(&task_id) {
                        if h.run_id == req.run_id {
                            h.pid = pid;
                        }
                    }
                }

                // A. Ensure session (reuse warm, resume persisted, or create new)
                let keep_alive = req.persist_conversation || req.keep_session_warm;
                let saved_trimmed = req
                    .saved_conversation_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                if req.reset_conversation {
                    let should_close_active = active_session_id.as_deref().is_some_and(|cur| {
                        if req.persist_conversation {
                            active_session_persistent || saved_trimmed == Some(cur)
                        } else if req.keep_session_warm {
                            !active_session_persistent || saved_trimmed == Some(cur)
                        } else {
                            false
                        }
                    });
                    if should_close_active {
                        if let Some(old_sid) = active_session_id.take() {
                            active_session_persistent = false;
                            let cid = alloc_id();
                            let _ = write_jsonrpc(
                                &mut stdin,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "id": cid,
                                    "method": "session/close",
                                    "params": { "sessionId": old_sid }
                                }),
                            )
                            .await;
                            let _ = wait_rpc_response(&mut line_rx, cid, Duration::from_secs(3)).await;
                        }
                    }
                }

                let can_reuse_active = !req.reset_conversation
                    && keep_alive
                    && active_session_id.is_some()
                    && match saved_trimmed {
                        Some(sc) => active_session_id.as_deref() == Some(sc),
                        None => req.persist_conversation && active_session_persistent,
                    };

                let mut turn_session_id: Option<String> = if can_reuse_active {
                    active_session_id.clone()
                } else {
                    None
                };

                // Try `session/resume` if we have a saved conversationId from a prior app session or switched stream
                if turn_session_id.is_none() && !req.reset_conversation && keep_alive {
                    if let Some(s) = saved_trimmed {
                        let rid = alloc_id();
                        let resume_req = json!({
                            "jsonrpc": "2.0",
                            "id": rid,
                            "method": "session/resume",
                            "params": {
                                "sessionId": s,
                                "cwd": req.repo_path,
                                "mcpServers": []
                            }
                        });
                        if write_jsonrpc(&mut stdin, &resume_req).await.is_ok() {
                            match wait_rpc_response_ctrl(
                                &mut line_rx,
                                &mut cmd_rx,
                                &mut pending_cmds,
                                rid,
                                Duration::from_secs(12),
                            )
                            .await
                            {
                                RpcWaitControl::Response(Ok(res)) => {
                                    let sid = res
                                        .get("sessionId")
                                        .and_then(Value::as_str)
                                        .unwrap_or(s)
                                        .to_string();
                                    if let Some(co) = res.get("configOptions") {
                                        active_config_options = co.clone();
                                    }
                                    if let Some(t) = res.pointer("/_meta/antigravity/tier") {
                                        active_tier = t.clone();
                                    }
                                    turn_session_id = Some(sid);
                                }
                                RpcWaitControl::Cancelled => {
                                    if let Some(p) = pid {
                                        terminate_pid_best_effort(p);
                                    }
                                    let _ = child.start_kill();
                                    finalize_acp_turn(
                                        &state,
                                        &task_id,
                                        &req.run_id,
                                        run,
                                        Value::Null,
                                        req.persist_conversation,
                                        "CANCELLED",
                                        None,
                                        req.fallback_task,
                                        req.on_close.take(),
                                    )
                                    .await;
                                    break;
                                }
                                RpcWaitControl::Response(Err(_)) => {}
                            }
                        }
                    }
                }

                // Fallback / fresh `session/new`
                let mut ephemeral_session = false;
                if turn_session_id.is_none() {
                    let nid = alloc_id();
                    let new_req = json!({
                        "jsonrpc": "2.0",
                        "id": nid,
                        "method": "session/new",
                        "params": {
                            "cwd": req.repo_path,
                            "mcpServers": []
                        }
                    });
                    if let Err(err) = write_jsonrpc(&mut stdin, &new_req).await {
                        finalize_acp_turn(
                            &state,
                            &task_id,
                            &req.run_id,
                            run,
                            Value::Null,
                            req.persist_conversation,
                            "FAILED",
                            Some(format!("Không gửi được session/new tới agy acp: {err}")),
                            req.fallback_task,
                            req.on_close.take(),
                        )
                        .await;
                        break;
                    }
                    match wait_rpc_response_ctrl(
                        &mut line_rx,
                        &mut cmd_rx,
                        &mut pending_cmds,
                        nid,
                        Duration::from_secs(20),
                    )
                    .await
                    {
                        RpcWaitControl::Response(Ok(res)) => {
                            let sid = res
                                .get("sessionId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if sid.is_empty() {
                                finalize_acp_turn(
                                    &state,
                                    &task_id,
                                    &req.run_id,
                                    run,
                                    Value::Null,
                                    req.persist_conversation,
                                    "FAILED",
                                    Some("agy acp không trả về sessionId.".into()),
                                    req.fallback_task,
                                    req.on_close.take(),
                                )
                                .await;
                                continue;
                            }
                            if let Some(co) = res.get("configOptions") {
                                active_config_options = co.clone();
                            }
                            if let Some(t) = res.pointer("/_meta/antigravity/tier") {
                                active_tier = t.clone();
                            }
                            turn_session_id = Some(sid);
                            if !keep_alive {
                                ephemeral_session = true;
                            }
                        }
                        RpcWaitControl::Cancelled => {
                            if let Some(p) = pid {
                                terminate_pid_best_effort(p);
                            }
                            let _ = child.start_kill();
                            finalize_acp_turn(
                                &state,
                                &task_id,
                                &req.run_id,
                                run,
                                Value::Null,
                                req.persist_conversation,
                                "CANCELLED",
                                None,
                                req.fallback_task,
                                req.on_close.take(),
                            )
                            .await;
                            break;
                        }
                        RpcWaitControl::Response(Err(err)) => {
                            finalize_acp_turn(
                                &state,
                                &task_id,
                                &req.run_id,
                                run,
                                Value::Null,
                                req.persist_conversation,
                                "FAILED",
                                Some(format!("Tạo phiên Antigravity ACP thất bại: {err}")),
                                req.fallback_task,
                                req.on_close.take(),
                            )
                            .await;
                            continue;
                        }
                    }
                }

                let sid = turn_session_id.unwrap();
                if keep_alive {
                    active_session_id = Some(sid.clone());
                    active_session_persistent = req.persist_conversation;
                }
                obj_mut(&mut run).insert("conversationId".into(), json!(sid));
                obj_mut(&mut run).insert("transport".into(), json!("acp"));

                // B. Apply live config options (`mode`, `model`, `thought_level`)
                let norm_mode = resolve_effective_acp_mode(
                    &req.mode,
                    session_auto_approve,
                    &active_config_options,
                );
                let (acp_model, acp_effort) = resolve_acp_model_and_effort(
                    req.model.as_deref(),
                    req.effort.as_deref(),
                    &active_config_options,
                );

                let mut cfg_calls: Vec<(&str, String)> = vec![("mode", norm_mode.clone())];
                if let Some(m) = acp_model {
                    cfg_calls.push(("model", m));
                }
                if let Some(e) = acp_effort {
                    cfg_calls.push(("thought_level", e));
                }
                let mut cfg_cancelled = false;
                for (cfg_id, cfg_val) in cfg_calls {
                    let set_id = alloc_id();
                    let set_req = json!({
                        "jsonrpc": "2.0",
                        "id": set_id,
                        "method": "session/set_config_option",
                        "params": {
                            "sessionId": sid,
                            "configId": cfg_id,
                            "value": cfg_val,
                        }
                    });
                    if write_jsonrpc(&mut stdin, &set_req).await.is_ok() {
                        match wait_rpc_response_ctrl(
                            &mut line_rx,
                            &mut cmd_rx,
                            &mut pending_cmds,
                            set_id,
                            Duration::from_secs(8),
                        )
                        .await
                        {
                            RpcWaitControl::Response(Ok(res)) => {
                                if let Some(co) = res.get("configOptions") {
                                    active_config_options = co.clone();
                                }
                            }
                            RpcWaitControl::Cancelled => {
                                cfg_cancelled = true;
                                break;
                            }
                            RpcWaitControl::Response(Err(_)) => {}
                        }
                    }
                }
                if cfg_cancelled {
                    if let Some(p) = pid {
                        terminate_pid_best_effort(p);
                    }
                    let _ = child.start_kill();
                    finalize_acp_turn(
                        &state,
                        &task_id,
                        &req.run_id,
                        run,
                        json!(sid),
                        req.persist_conversation,
                        "CANCELLED",
                        None,
                        req.fallback_task,
                        req.on_close.take(),
                    )
                    .await;
                    break;
                }

                update_session_meta(
                    &session_meta,
                    &agent_info,
                    Some(&sid),
                    &active_config_options,
                    &active_commands,
                    &active_tier,
                    &active_usage,
                );
                broadcast_agy_event(
                    &state,
                    &task_id,
                    &req.run_id,
                    json!({
                        "event": "acp_session",
                        "sessionId": sid,
                        "transport": "acp",
                        "agentInfo": agent_info,
                        "tier": active_tier,
                        "configOptions": active_config_options,
                        "commands": active_commands,
                    }),
                );

                // C. Send `session/prompt` (multimodal text + images)
                let prompt_id = alloc_id();
                let blocks = build_acp_prompt_blocks(&req.prompt, &req.images);
                let prompt_req = json!({
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "method": "session/prompt",
                    "params": {
                        "sessionId": sid,
                        "prompt": blocks,
                    }
                });
                if let Err(err) = write_jsonrpc(&mut stdin, &prompt_req).await {
                    finalize_acp_turn(
                        &state,
                        &task_id,
                        &req.run_id,
                        run,
                        json!(sid),
                        req.persist_conversation,
                        "FAILED",
                        Some(format!("Không gửi được prompt tới agy acp: {err}")),
                        req.fallback_task,
                        req.on_close.take(),
                    )
                    .await;
                    break;
                }

                // D. Multiplex stdout updates + interactive permission responses + cancellation
                let mut pending_perms: Vec<(String, Value, Vec<Value>)> = Vec::new(); // FIFO queue: (requestId, jsonrpc_id, options)
                let mut cancel_requested = false;
                let mut shutdown_after = false;
                let mut final_status = "SUCCESS".to_string();
                let mut final_error: Option<String> = None;
                let cancel_deadline = tokio::time::sleep(Duration::from_secs(6));
                tokio::pin!(cancel_deadline);

                loop {
                    tokio::select! {
                        maybe_line = line_rx.recv() => {
                            let Some((is_stdout, raw_line)) = maybe_line else {
                                final_status = if cancel_requested { "CANCELLED".into() } else { "FAILED".into() };
                                if !cancel_requested {
                                    final_error = Some("Tiến trình `agy acp` đã đóng đột ngột trong lúc chạy.".into());
                                }
                                shutdown_after = true;
                                break;
                            };
                            if !is_stdout {
                                let t = raw_line.trim();
                                if !t.is_empty() {
                                    append_capped(&mut stderr_buf, t, 8192);
                                    broadcast_agy_event(&state, &task_id, &req.run_id, json!({ "event": "stderr", "text": t }));
                                }
                                continue;
                            }
                            let trimmed = raw_line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                                continue;
                            };

                            // 1) Response to our active `session/prompt`
                            if msg.get("id").and_then(Value::as_u64) == Some(prompt_id)
                                && (msg.get("result").is_some() || msg.get("error").is_some())
                            {
                                if let Some(err) = msg.get("error") {
                                    let emsg = err
                                        .get("message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("Lỗi ACP khi thực thi prompt");
                                    let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
                                    final_status = if cancel_requested { "CANCELLED".into() } else { "FAILED".into() };
                                    final_error = Some(if code == -32000 {
                                        "Chưa đăng nhập Antigravity CLI. Hãy chạy `agy` trong terminal để đăng nhập Google rồi thử lại.".into()
                                    } else {
                                        emsg.to_string()
                                    });
                                } else if let Some(res) = msg.get("result") {
                                    let stop_reason = res.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn");
                                    if stop_reason == "cancelled" || cancel_requested {
                                        final_status = "CANCELLED".into();
                                    } else {
                                        final_status = "SUCCESS".into();
                                    }
                                    if let Some(u) = res.get("usage") {
                                        obj_mut(&mut run).insert("usage".into(), u.clone());
                                    }
                                }
                                break;
                            }

                            // 2) Server -> Client interactive permission request!
                            if msg.get("method").and_then(Value::as_str) == Some("session/request_permission")
                                && msg.get("id").is_some()
                            {
                                let rpc_id = msg["id"].clone();
                                let params = msg.get("params").unwrap_or(&Value::Null);
                                let tc = params.get("toolCall").unwrap_or(&Value::Null);
                                let req_id = format!("perm-{}", js::to_string(&rpc_id));
                                let title = tc
                                    .get("title")
                                    .and_then(Value::as_str)
                                    .unwrap_or("Thao tác cần xác nhận");
                                let kind = tc.get("kind").and_then(Value::as_str).unwrap_or("other");
                                let input_preview = summarize_tool_input(tc.get("rawInput"));
                                let locations = extract_locations(tc.get("locations"));
                                let options = params
                                    .get("options")
                                    .and_then(Value::as_array)
                                    .cloned()
                                    .unwrap_or_default();

                                if cancel_requested {
                                    let _ = write_jsonrpc(
                                        &mut stdin,
                                        &json!({
                                            "jsonrpc": "2.0",
                                            "id": rpc_id,
                                            "result": { "outcome": { "outcome": "cancelled" } }
                                        }),
                                    )
                                    .await;
                                } else if session_auto_approve || req.mode.eq_ignore_ascii_case("auto") {
                                    if let Some(opt_id) = pick_auto_approve_option_id(&options) {
                                        let _ = write_jsonrpc(
                                            &mut stdin,
                                            &json!({
                                                "jsonrpc": "2.0",
                                                "id": rpc_id,
                                                "result": { "outcome": { "outcome": "selected", "optionId": opt_id } }
                                            }),
                                        )
                                        .await;
                                    } else {
                                        pending_perms.push((req_id.clone(), rpc_id, options.clone()));
                                        state.broadcast(
                                            "agy-permission",
                                            json!({
                                                "taskId": task_id,
                                                "runId": req.run_id,
                                                "requestId": req_id,
                                                "toolTitle": title,
                                                "toolKind": kind,
                                                "inputPreview": input_preview,
                                                "locations": locations,
                                                "options": options,
                                            }),
                                        );
                                    }
                                } else {
                                    pending_perms.push((req_id.clone(), rpc_id, options.clone()));
                                    state.broadcast(
                                        "agy-permission",
                                        json!({
                                            "taskId": task_id,
                                            "runId": req.run_id,
                                            "requestId": req_id,
                                            "toolTitle": title,
                                            "toolKind": kind,
                                            "inputPreview": input_preview,
                                            "locations": locations,
                                            "options": options,
                                        }),
                                    );
                                }
                                continue;
                            }

                            // 3) Streaming `session/update` notifications
                            if msg.get("method").and_then(Value::as_str) == Some("session/update") {
                                let update = msg.pointer("/params/update").unwrap_or(&Value::Null);
                                let utype = update.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
                                match utype {
                                    "agent_message_chunk" => {
                                        if let Some(txt) = update.pointer("/content/text").and_then(Value::as_str) {
                                            if !txt.is_empty() {
                                                response_text.push_str(txt);
                                                broadcast_agy_event(
                                                    &state,
                                                    &task_id,
                                                    &req.run_id,
                                                    json!({
                                                        "event": "step_update",
                                                        "step_update": { "text_delta": txt }
                                                    }),
                                                );
                                            }
                                        }
                                    }
                                    "agent_thought_chunk" => {
                                        if let Some(txt) = update.pointer("/content/text").and_then(Value::as_str) {
                                            if !txt.is_empty() {
                                                thinking_text.push_str(txt);
                                                broadcast_agy_event(
                                                    &state,
                                                    &task_id,
                                                    &req.run_id,
                                                    json!({
                                                        "event": "acp_thought",
                                                        "text_delta": txt,
                                                    }),
                                                );
                                            }
                                        }
                                    }
                                    "tool_call" | "tool_call_update" => {
                                        let tc_id = update
                                            .get("toolCallId")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let title = update
                                            .get("title")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let kind = update
                                            .get("kind")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let status = update
                                            .get("status")
                                            .and_then(Value::as_str)
                                            .unwrap_or(if utype == "tool_call" { "in_progress" } else { "" })
                                            .to_string();
                                        let input_preview = summarize_tool_input(update.get("rawInput"));
                                        let output_preview = extract_tool_output_preview(update);
                                        let locations = extract_locations(update.get("locations"));

                                        let tool_obj = upsert_tool_record(
                                            &mut tool_records,
                                            &tc_id,
                                            &title,
                                            &kind,
                                            &status,
                                            &input_preview,
                                            &output_preview,
                                            &locations,
                                        );
                                        broadcast_agy_event(
                                            &state,
                                            &task_id,
                                            &req.run_id,
                                            json!({
                                                "event": "acp_tool",
                                                "tool": tool_obj,
                                            }),
                                        );
                                    }
                                    "plan" => {
                                        if let Some(entries) = update.get("entries") {
                                            plan_entries = entries.clone();
                                            broadcast_agy_event(
                                                &state,
                                                &task_id,
                                                &req.run_id,
                                                json!({
                                                    "event": "acp_plan",
                                                    "entries": entries,
                                                }),
                                            );
                                        }
                                    }
                                    "usage_update" => {
                                        let used = update.get("used").and_then(Value::as_u64).unwrap_or(0);
                                        let size = update.get("size").and_then(Value::as_u64).unwrap_or(0);
                                        active_usage = json!({ "used": used, "size": size });
                                        update_session_meta(
                                            &session_meta,
                                            &agent_info,
                                            Some(&sid),
                                            &active_config_options,
                                            &active_commands,
                                            &active_tier,
                                            &active_usage,
                                        );
                                        broadcast_agy_event(
                                            &state,
                                            &task_id,
                                            &req.run_id,
                                            json!({
                                                "event": "acp_usage",
                                                "used": used,
                                                "size": size,
                                            }),
                                        );
                                    }
                                    "available_commands_update" => {
                                        if let Some(cmds) = update.get("availableCommands") {
                                            active_commands = cmds.clone();
                                            update_session_meta(
                                                &session_meta,
                                                &agent_info,
                                                Some(&sid),
                                                &active_config_options,
                                                &active_commands,
                                                &active_tier,
                                                &active_usage,
                                            );
                                            broadcast_agy_event(
                                                &state,
                                                &task_id,
                                                &req.run_id,
                                                json!({
                                                    "event": "acp_commands",
                                                    "commands": cmds,
                                                }),
                                            );
                                        }
                                    }
                                    "config_option_update" => {
                                        if let Some(co) = update.get("configOptions") {
                                            active_config_options = co.clone();
                                            update_session_meta(
                                                &session_meta,
                                                &agent_info,
                                                Some(&sid),
                                                &active_config_options,
                                                &active_commands,
                                                &active_tier,
                                                &active_usage,
                                            );
                                            broadcast_agy_event(
                                                &state,
                                                &task_id,
                                                &req.run_id,
                                                json!({
                                                    "event": "acp_session",
                                                    "sessionId": sid,
                                                    "configOptions": co,
                                                }),
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        maybe_cmd = cmd_rx.recv() => {
                            match maybe_cmd {
                                Some(AcpCmd::RespondPermission {
                                    request_id,
                                    option_id,
                                    cancelled,
                                    enable_auto_approve,
                                }) => {
                                    if enable_auto_approve && !cancelled {
                                        session_auto_approve = true;
                                    }
                                    if let Some(pos) = pending_perms.iter().position(|(cur_id, _, _)| cur_id == &request_id) {
                                        let (_, rpc_id, opts) = pending_perms.remove(pos);
                                        let resolved_opt_id = option_id
                                            .map(|s| s.trim().to_string())
                                            .filter(|s| !s.is_empty())
                                            .or_else(|| {
                                                if !cancelled && enable_auto_approve {
                                                    pick_auto_approve_option_id(&opts)
                                                } else {
                                                    None
                                                }
                                            });
                                        let outcome = if cancelled || resolved_opt_id.is_none() {
                                            json!({ "outcome": "cancelled" })
                                        } else {
                                            json!({
                                                "outcome": "selected",
                                                "optionId": resolved_opt_id.unwrap_or_default(),
                                            })
                                        };
                                        let _ = write_jsonrpc(
                                            &mut stdin,
                                            &json!({
                                                "jsonrpc": "2.0",
                                                "id": rpc_id,
                                                "result": { "outcome": outcome }
                                            }),
                                        )
                                        .await;
                                        state.broadcast(
                                            "agy-permission-resolved",
                                            json!({ "taskId": task_id, "requestId": request_id }),
                                        );
                                    }
                                    if enable_auto_approve && !pending_perms.is_empty() {
                                        let mut kept = Vec::new();
                                        for (req_id, rpc_id, opts) in pending_perms.drain(..) {
                                            if let Some(opt_id) = pick_auto_approve_option_id(&opts) {
                                                let _ = write_jsonrpc(
                                                    &mut stdin,
                                                    &json!({
                                                        "jsonrpc": "2.0",
                                                        "id": rpc_id,
                                                        "result": { "outcome": { "outcome": "selected", "optionId": opt_id } }
                                                    }),
                                                )
                                                .await;
                                                state.broadcast(
                                                    "agy-permission-resolved",
                                                    json!({ "taskId": task_id, "requestId": req_id }),
                                                );
                                            } else {
                                                kept.push((req_id, rpc_id, opts));
                                            }
                                        }
                                        pending_perms = kept;
                                    }
                                }
                                Some(AcpCmd::SetAutoApprove(enabled)) => {
                                    session_auto_approve = enabled;
                                    let _ = write_jsonrpc(
                                        &mut stdin,
                                        &json!({
                                            "jsonrpc": "2.0",
                                            "id": alloc_id(),
                                            "method": "session/set_config_option",
                                            "params": {
                                                "sessionId": sid,
                                                "configId": "mode",
                                                "value": if enabled { "auto" } else { "default" },
                                            }
                                        }),
                                    )
                                    .await;
                                    if !enabled && spec.auto_approve {
                                        shutdown_after = true;
                                    }
                                    if enabled && !pending_perms.is_empty() {
                                        let mut kept = Vec::new();
                                        for (req_id, rpc_id, opts) in pending_perms.drain(..) {
                                            if let Some(opt_id) = pick_auto_approve_option_id(&opts) {
                                                let _ = write_jsonrpc(
                                                    &mut stdin,
                                                    &json!({
                                                        "jsonrpc": "2.0",
                                                        "id": rpc_id,
                                                        "result": { "outcome": { "outcome": "selected", "optionId": opt_id } }
                                                    }),
                                                )
                                                .await;
                                                state.broadcast(
                                                    "agy-permission-resolved",
                                                    json!({ "taskId": task_id, "requestId": req_id }),
                                                );
                                            } else {
                                                kept.push((req_id, rpc_id, opts));
                                            }
                                        }
                                        pending_perms = kept;
                                    }
                                }
                                Some(AcpCmd::CancelTurn) => {
                                    if !cancel_requested {
                                        cancel_requested = true;
                                        for (req_id, rpc_id, _) in pending_perms.drain(..) {
                                            let _ = write_jsonrpc(
                                                &mut stdin,
                                                &json!({
                                                    "jsonrpc": "2.0",
                                                    "id": rpc_id,
                                                    "result": { "outcome": { "outcome": "cancelled" } }
                                                }),
                                            )
                                            .await;
                                            state.broadcast(
                                                "agy-permission-resolved",
                                                json!({ "taskId": task_id, "requestId": req_id }),
                                            );
                                        }
                                        let _ = write_jsonrpc(
                                            &mut stdin,
                                            &json!({
                                                "jsonrpc": "2.0",
                                                "method": "session/cancel",
                                                "params": { "sessionId": sid }
                                            }),
                                        )
                                        .await;
                                        cancel_deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(6));
                                    }
                                }
                                Some(AcpCmd::Shutdown) | None => {
                                    shutdown_after = true;
                                    final_status = "CANCELLED".into();
                                    break;
                                }
                                _ => {}
                            }
                        }
                        _ = &mut cancel_deadline, if cancel_requested => {
                            final_status = "CANCELLED".into();
                            shutdown_after = true;
                            break;
                        }
                    }
                }

                // Clear any dangling permission cards on UI
                for (req_id, _, _) in pending_perms.drain(..) {
                    state.broadcast(
                        "agy-permission-resolved",
                        json!({ "taskId": task_id, "requestId": req_id }),
                    );
                }

                // Kill hung cancelled child BEFORE `finalize_acp_turn` runs `on_close` / removes `active_runs`.
                if shutdown_after && cancel_requested {
                    if let Some(p) = pid {
                        terminate_pid_best_effort(p);
                    }
                    let _ = child.start_kill();
                    let _ = tokio::time::timeout(Duration::from_millis(800), child.wait()).await;
                }

                // Close ephemeral auxiliary sessions (`audit-tlnv`, `tlgp-run`, etc.) cleanly
                if ephemeral_session && !shutdown_after {
                    let cid = alloc_id();
                    let _ = write_jsonrpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": cid,
                            "method": "session/close",
                            "params": { "sessionId": sid }
                        }),
                    )
                    .await;
                    let _ = wait_rpc_response(&mut line_rx, cid, Duration::from_secs(2)).await;
                }

                let dur_secs = ((turn_started.elapsed().as_secs_f64() * 100.0).round()) / 100.0;
                obj_mut(&mut run).insert("responseText".into(), json!(response_text));
                obj_mut(&mut run).insert("durationSeconds".into(), json!(dur_secs));
                if !thinking_text.is_empty() {
                    obj_mut(&mut run).insert("thinkingText".into(), json!(thinking_text));
                }
                if !tool_records.is_empty() {
                    obj_mut(&mut run).insert("toolCalls".into(), Value::Array(tool_records));
                }
                if plan_entries.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                    obj_mut(&mut run).insert("planEntries".into(), plan_entries);
                }
                if !stderr_buf.is_empty() {
                    obj_mut(&mut run).insert("stderr".into(), json!(stderr_buf));
                }

                finalize_acp_turn(
                    &state,
                    &task_id,
                    &req.run_id,
                    run,
                    json!(sid),
                    req.persist_conversation,
                    &final_status,
                    final_error,
                    req.fallback_task,
                    req.on_close.take(),
                )
                .await;

                if shutdown_after {
                    break;
                }
            }
        }
    }

    // Graceful cleanup of child process
    if let Some(sid) = active_session_id.take() {
        let _ = write_jsonrpc(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": alloc_id(),
                "method": "session/close",
                "params": { "sessionId": sid }
            }),
        )
        .await;
    }
    drop(stdin);
    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        if let Some(p) = pid {
            terminate_pid_best_effort(p);
        }
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
    }
    if let Ok(mut g) = pid_arc.lock() {
        *g = None;
    }
    if let Ok(mut m) = session_meta.lock() {
        *m = json!({ "connected": false });
    }
}

enum RpcWaitControl {
    Response(Result<Value>),
    Cancelled,
}

async fn wait_rpc_response_ctrl(
    line_rx: &mut mpsc::UnboundedReceiver<(bool, String)>,
    cmd_rx: &mut mpsc::UnboundedReceiver<AcpCmd>,
    deferred: &mut VecDeque<AcpCmd>,
    target_id: u64,
    timeout: Duration,
) -> RpcWaitControl {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            return RpcWaitControl::Response(Err(anyhow!("Quá thời gian chờ phản hồi từ agy acp")));
        }
        tokio::select! {
            maybe_cmd = cmd_rx.recv() => {
                match maybe_cmd {
                    Some(AcpCmd::CancelTurn) | Some(AcpCmd::Shutdown) | None => {
                        return RpcWaitControl::Cancelled;
                    }
                    Some(other) => {
                        // Never drop queued commands (especially the initial StartTurn sent right
                        // after spawning the worker while `initialize` is still in flight!).
                        deferred.push_back(other);
                    }
                }
            }
            msg = tokio::time::timeout(rem, line_rx.recv()) => {
                let Ok(Some((is_stdout, line))) = msg else {
                    return RpcWaitControl::Response(Err(anyhow!("Luồng `agy acp` đã đóng trước khi phản hồi")));
                };
                if !is_stdout {
                    continue;
                }
                let Ok(parsed) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                if parsed.get("id").and_then(Value::as_u64) == Some(target_id)
                    && (parsed.get("result").is_some() || parsed.get("error").is_some())
                {
                    if let Some(err) = parsed.get("error") {
                        let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
                        let emsg = err.get("message").and_then(Value::as_str).unwrap_or("ACP error");
                        if code == -32000 {
                            return RpcWaitControl::Response(Err(anyhow!("Chưa đăng nhập Antigravity CLI. Hãy chạy `agy` trong terminal để đăng nhập Google rồi thử lại.")));
                        }
                        return RpcWaitControl::Response(Err(anyhow!("{emsg}")));
                    }
                    return RpcWaitControl::Response(Ok(parsed.get("result").cloned().unwrap_or(Value::Null)));
                }
            }
        }
    }
}

async fn wait_rpc_response(
    line_rx: &mut mpsc::UnboundedReceiver<(bool, String)>,
    target_id: u64,
    timeout: Duration,
) -> Result<Value> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            bail!("Quá thời gian chờ phản hồi từ agy acp");
        }
        let msg = tokio::time::timeout(rem, line_rx.recv()).await;
        let Ok(Some((is_stdout, line))) = msg else {
            bail!("Luồng `agy acp` đã đóng trước khi phản hồi");
        };
        if !is_stdout {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if parsed.get("id").and_then(Value::as_u64) == Some(target_id)
            && (parsed.get("result").is_some() || parsed.get("error").is_some())
        {
            if let Some(err) = parsed.get("error") {
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
                let emsg = err.get("message").and_then(Value::as_str).unwrap_or("ACP error");
                if code == -32000 {
                    bail!("Chưa đăng nhập Antigravity CLI. Hãy chạy `agy` trong terminal để đăng nhập Google rồi thử lại.");
                }
                bail!("{emsg}");
            }
            return Ok(parsed.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

fn update_session_meta(
    target: &Mutex<Value>,
    agent_info: &Value,
    session_id: Option<&str>,
    config_options: &Value,
    commands: &Value,
    tier: &Value,
    usage: &Value,
) {
    if let Ok(mut m) = target.lock() {
        *m = json!({
            "connected": true,
            "agentInfo": agent_info,
            "sessionId": session_id,
            "configOptions": config_options,
            "commands": commands,
            "tier": tier,
            "usage": usage,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn upsert_tool_record(
    list: &mut Vec<Value>,
    id: &str,
    title: &str,
    kind: &str,
    status: &str,
    input_preview: &str,
    output_preview: &str,
    locations: &[String],
) -> Value {
    let key = if id.is_empty() {
        format!("tool-{}", list.len() + 1)
    } else {
        id.to_string()
    };
    if let Some(existing) = list.iter_mut().find(|v| v.get("id").and_then(Value::as_str) == Some(key.as_str())) {
        let obj = obj_mut(existing);
        if !title.is_empty() {
            obj.insert("title".into(), json!(title));
        }
        if !kind.is_empty() {
            obj.insert("kind".into(), json!(kind));
        }
        if !status.is_empty() {
            obj.insert("status".into(), json!(status));
        }
        if !input_preview.is_empty() {
            obj.insert("inputPreview".into(), json!(input_preview));
        }
        if !output_preview.is_empty() {
            obj.insert("outputPreview".into(), json!(output_preview));
        }
        if !locations.is_empty() {
            obj.insert("locations".into(), json!(locations));
        }
        return existing.clone();
    }
    let item = json!({
        "id": key,
        "title": if title.is_empty() { if kind.is_empty() { "Tool" } else { kind } } else { title },
        "kind": kind,
        "status": if status.is_empty() { "in_progress" } else { status },
        "inputPreview": input_preview,
        "outputPreview": output_preview,
        "locations": locations,
    });
    list.push(item.clone());
    if list.len() > 60 {
        list.remove(0);
    }
    item
}

fn append_capped(buf: &mut String, line: &str, max_bytes: usize) {
    if buf.len() >= max_bytes {
        return;
    }
    if !buf.is_empty() {
        buf.push('\n');
    }
    let rem = max_bytes - buf.len();
    if line.len() <= rem {
        buf.push_str(line);
    } else {
        let mut end = rem;
        while end > 0 && !line.is_char_boundary(end) {
            end -= 1;
        }
        buf.push_str(&line[..end]);
    }
}

fn broadcast_agy_event(state: &AppState, task_id: &str, run_id: &str, payload: Value) {
    state.broadcast(
        "agy-event",
        json!({ "taskId": task_id, "runId": run_id, "payload": payload }),
    );
}

async fn fail_turn_immediately(mut req: AcpTurnRequest, error_msg: String) {
    finalize_acp_turn(
        &req.state,
        &req.task_id,
        &req.run_id,
        req.run_record,
        Value::Null,
        req.persist_conversation,
        "FAILED",
        Some(error_msg),
        req.fallback_task,
        req.on_close.take(),
    )
    .await;
}

#[allow(clippy::too_many_arguments)]
async fn finalize_acp_turn(
    state: &Arc<AppState>,
    task_id: &str,
    run_id: &str,
    mut run: Value,
    conversation_id: Value,
    persist_conversation: bool,
    status: &str,
    error: Option<String>,
    fallback_task: Value,
    on_close: Option<OnClose>,
) {
    if let Ok(mut runs) = state.active_runs.lock() {
        if runs.get(task_id).map(|h| h.run_id == run_id).unwrap_or(false) {
            runs.remove(task_id);
        }
    }

    let now = util::now_iso();
    {
        let r = obj_mut(&mut run);
        r.insert("finishedAt".into(), json!(now));
        r.insert("status".into(), json!(status));
        if let Some(ref e) = error {
            r.insert("error".into(), json!(e));
        }
    }
    let success = status == "SUCCESS";

    if let Some(pre_tree) = run
        .pointer("/checkpoint/preTree")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        let rp = js::trim_str(fallback_task.get("repoPath"));
        if !rp.is_empty() && Path::new(&rp).is_dir() {
            let tid_c = task_id.to_string();
            let rid_c = run_id.to_string();
            if let Ok(Ok(post_val)) = tokio::task::spawn_blocking(move || {
                crate::checkpoint::capture_post_prompt_checkpoint(Path::new(&rp), &tid_c, &rid_c, &pre_tree)
            })
            .await
            {
                if let (Some(dst), Some(src)) = (
                    run.get_mut("checkpoint").and_then(Value::as_object_mut),
                    post_val.as_object(),
                ) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }

    let task_mu = state.task_lock_for(task_id);
    let guard = task_mu.lock().await;
    let mut task = match read_task(&state.tasks_dir, task_id) {
        Ok(Some(t)) => t,
        Ok(None) => {
            drop(guard);
            state.broadcast(
                "agy-done",
                json!({
                    "taskId": task_id,
                    "runId": run_id,
                    "code": if success { 0 } else { 1 },
                    "status": status,
                    "error": error,
                }),
            );
            return;
        }
        Err(_) => fallback_task,
    };

    if persist_conversation && js::truthy(Some(&conversation_id)) {
        obj_mut(&mut task).insert("conversationId".into(), conversation_id);
    }
    obj_mut(&mut task).insert("status".into(), json!(if success { "done" } else { "error" }));

    if let Some(hook) = on_close {
        if let Err(err) = hook(&mut task, &mut run, state, run_id) {
            let msg = format!("\n[Studio] Post-step error: {err}\n");
            let cur = js::or_str(run.get("responseText"), "");
            obj_mut(&mut run).insert("responseText".into(), json!(format!("{cur}{msg}")));
            broadcast_agy_event(state, task_id, run_id, json!({ "event": "stderr", "text": msg }));
        }
    }

    let mut runs: Vec<Value> = task
        .get("runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    match runs
        .iter()
        .position(|r| r.get("runId").and_then(Value::as_str) == Some(run_id))
    {
        Some(i) => runs[i] = run.clone(),
        None => runs.push(run.clone()),
    }
    obj_mut(&mut task).insert("runs".into(), Value::Array(runs));
    if let Err(e) = write_task(&state.tasks_dir, &mut task) {
        eprintln!("[acp] cannot save task {task_id}: {e}");
    }
    drop(guard);

    state.broadcast("task-updated", task);
    state.broadcast(
        "agy-done",
        json!({
            "taskId": task_id,
            "runId": run_id,
            "code": if success { 0 } else { 1 },
            "status": status,
            "error": error,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_models_with_ansi_spinner() {
        let sample = "\r⠋ Fetching available models...\rgemini-4-neon-high             Gemini 4 Neon (High)\ngemini-4-neon-low              Gemini 4 Neon (Low)\nclaude-opus-5-5-medium         Claude Opus 5.5 (Medium)\ngemini-pro-orchestrator-neon   Orchestrator (Neon)\n";
        let (models, bases) = parse_agy_models_output(sample);
        assert_eq!(models.len(), 4);
        assert_eq!(models[0]["id"], "gemini-4-neon-high");
        assert_eq!(models[0]["baseModel"], "gemini-4-neon");
        assert_eq!(models[0]["effort"], "high");
        assert_eq!(bases.len(), 3);
        assert_eq!(bases[0]["id"], "gemini-4-neon");
        assert_eq!(bases[0]["name"], "Gemini 4 Neon");
        assert_eq!(bases[0]["efforts"], json!(["high", "low"]));
        assert_eq!(bases[1]["id"], "claude-opus-5-5");
    }

    #[test]
    fn parses_agy_usage_quota_table() {
        let sample = "\r⠙ Fetching usage...\rQuota:\nGemini Models          Weekly Limit Remaining     2%    2026-12-08 13:37 +07\nGemini Models          Five Hour Limit Remaining  94%   2026-12-06 05:07 +07\nClaude and GPT models  Weekly Limit Remaining     66%   2026-12-12 17:13 +07\nClaude and GPT models  Five Hour Limit Remaining  100%  2026-12-06 03:26 +07\n";
        let rows = parse_agy_usage_output(sample);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0]["group"], "Gemini Models");
        assert_eq!(rows[0]["window"], "weekly");
        assert_eq!(rows[0]["remainingPct"], 2);
        assert_eq!(rows[1]["window"], "5h");
        assert_eq!(rows[1]["remainingPct"], 94);
        assert_eq!(rows[3]["group"], "Claude and GPT models");
        assert_eq!(rows[3]["remainingPct"], 100);
    }

    #[test]
    fn resolves_acp_model_and_effort_gracefully() {
        let cfg = json!([
            {
                "id": "model",
                "options": [
                    { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                    { "value": "claude-opus-5-5", "name": "Claude Opus 5.5" }
                ]
            },
            {
                "id": "thought_level",
                "options": [
                    { "value": "low" },
                    { "value": "medium" },
                    { "value": "high" },
                    { "value": "xhigh" }
                ]
            }
        ]);
        // Full slug from `agy models` splits into base ACP model + inferred effort
        let (m, e) = resolve_acp_model_and_effort(Some("gemini-4-neon-high"), None, &cfg);
        assert_eq!(m.as_deref(), Some("gemini-4-neon"));
        assert_eq!(e.as_deref(), Some("high"));

        // Explicit effort overrides slug suffix, and `max` degrades cleanly to `xhigh`
        let (m2, e2) = resolve_acp_model_and_effort(Some("claude-opus-5-5-low"), Some("max"), &cfg);
        assert_eq!(m2.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(e2.as_deref(), Some("xhigh"));
    }

    #[test]
    fn parses_agy_models_and_usage_in_piped_tsv_format() {
        let models_tsv = "gemini-4-neon-high\tGemini 4 Neon (High)\nclaude-opus-5-5-medium\tClaude Opus 5.5 (Medium)\n";
        let (models, bases) = parse_agy_models_output(models_tsv);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0]["id"], "gemini-4-neon-high");
        assert_eq!(models[0]["name"], "Gemini 4 Neon (High)");
        assert_eq!(bases.len(), 2);
        assert_eq!(bases[1]["id"], "claude-opus-5-5");

        let usage_tsv = "Gemini Models\tWeekly Limit Remaining\t2%\t2026-12-08T06:37:15Z\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t2026-12-05T20:26:55Z\n";
        let rows = parse_agy_usage_output(usage_tsv);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["remainingPct"], 2);
        assert_eq!(rows[1]["window"], "5h");
        assert_eq!(rows[1]["remainingPct"], 100);
    }

    #[test]
    fn builds_multimodal_prompt_blocks() {
        let blocks = build_acp_prompt_blocks(
            "Fix padding",
            &[PromptImage {
                mime_type: "image/png".into(),
                base64_data: "AAAA".into(),
            }],
        );
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "image");
        assert_eq!(blocks[0]["mimeType"], "image/png");
        assert_eq!(blocks[1]["type"], "text");
        assert_eq!(blocks[1]["text"], "Fix padding");
    }

    #[test]
    fn pick_auto_approve_option_id_prefers_allow_always_then_allow_once_and_skips_reject() {
        let all_opts = vec![
            json!({ "optionId": "rej-1", "kind": "reject_once" }),
            json!({ "optionId": "once-1", "kind": "allow_once" }),
            json!({ "optionId": "always-1", "kind": "allow_always" }),
        ];
        assert_eq!(pick_auto_approve_option_id(&all_opts).as_deref(), Some("always-1"));

        let once_only = vec![
            json!({ "optionId": "rej-1", "kind": "reject_always" }),
            json!({ "optionId": "once-1", "kind": "allow_once" }),
        ];
        assert_eq!(pick_auto_approve_option_id(&once_only).as_deref(), Some("once-1"));

        let only_once_mcp = vec![
            json!({ "optionId": "once", "kind": "allow_once" }),
            json!({ "optionId": "rej", "kind": "reject_once" }),
        ];
        assert_eq!(pick_auto_approve_option_id(&only_once_mcp).as_deref(), Some("once"));

        let reject_only = vec![
            json!({ "optionId": "rej-1", "kind": "reject_once" }),
        ];
        assert_eq!(pick_auto_approve_option_id(&reject_only), None);
    }

    #[test]
    fn resolve_effective_acp_mode_upgrades_to_auto_when_auto_approve_enabled_except_plan() {
        let cfg = json!([
            {
                "id": "mode",
                "options": [
                    { "value": "plan" },
                    { "value": "accept-edits" },
                    { "value": "auto" }
                ]
            }
        ]);
        assert_eq!(resolve_effective_acp_mode("accept-edits", true, &cfg), "auto");
        assert_eq!(resolve_effective_acp_mode("code", true, &cfg), "auto");
        assert_eq!(resolve_effective_acp_mode("plan", true, &cfg), "plan");
        assert_eq!(resolve_effective_acp_mode("accept-edits", false, &cfg), "accept-edits");

        let cfg_without_auto = json!([{ "id": "mode", "options": [{ "value": "accept-edits" }] }]);
        assert_eq!(resolve_effective_acp_mode("accept-edits", true, &cfg_without_auto), "accept-edits");
    }

    #[tokio::test]
    async fn wait_rpc_response_ctrl_preserves_queued_commands_during_initialize() {
        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(bool, String)>();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<AcpCmd>();
        let mut deferred: VecDeque<AcpCmd> = VecDeque::new();

        // Simulate dispatch_turn queuing a command BEFORE `agy acp` replies to `initialize`.
        cmd_tx
            .send(AcpCmd::SetConfig {
                config_id: "mode".into(),
                value: "auto".into(),
            })
            .unwrap();

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            let _ = line_tx.send((
                true,
                json!({ "jsonrpc": "2.0", "id": 1, "result": { "agentInfo": { "name": "Test" } } })
                    .to_string(),
            ));
        });

        let res = wait_rpc_response_ctrl(
            &mut line_rx,
            &mut cmd_rx,
            &mut deferred,
            1,
            Duration::from_secs(2),
        )
        .await;
        match res {
            RpcWaitControl::Response(Ok(val)) => {
                assert_eq!(val["agentInfo"]["name"], "Test");
            }
            _ => panic!("expected initialize response"),
        }
        assert_eq!(deferred.len(), 1, "queued command must not be dropped during initialize");
    }
}
