//! Antigravity CLI (`agy`) runner — port of `startAgyRun` + stop handling.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Result};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::state::{AppState, RunHandle};
use crate::tasks::{obj_mut, read_task, task_dir, task_id_of, write_task};
use crate::util::{self, js};

/// Hook executed when the run finishes, before the task is saved (JS `options.onClose`).
/// Receives `(task, runRecord, state, runId)`; an error is appended to the run response.
pub type OnClose = Box<dyn FnOnce(&mut Value, &mut Value, &AppState, &str) -> Result<()> + Send>;

/// Options of `startAgyRun` (built from the request body like the JS `options` object).
pub struct RunOptions {
    /// `options.mode` (used with `||` semantics).
    pub mode: Option<Value>,
    /// `options.model` (`undefined` → task value).
    pub model: Option<Value>,
    pub effort: Option<Value>,
    pub auto_approve: Option<Value>,
    pub reset_conversation: bool,
    /// Whether this run should persist its `conversationId` back onto `task.conversationId`.
    /// Auxiliary runs (`audit-tlnv`, `git-review`, `tlgp-run`) set this to `false` so they do
    /// not clobber the main feature coding conversation.
    pub persist_conversation: bool,
    /// Dedicated override session ID (used by Bugfix warm session so it stays isolated from `task.conversationId`).
    pub override_conversation_id: Option<String>,
    /// Keep the ACP session warm in memory across turns even when `persist_conversation` is `false`.
    pub keep_session_warm: bool,
    /// When `true` and `followup_prompt` is non-empty on a fresh session, send a concise
    /// direct-chat prompt instead of compiling the full Figma-to-Code + TLNV mega-prompt.
    pub direct_chat: bool,
    pub custom_prompt: Option<String>,
    pub followup_prompt: String,
    pub screen_ids: Option<Value>,
    pub extra_add_dirs: Vec<String>,
    /// Optional multimodal images (`[{ mimeType, base64 }]`) sent natively via ACP `session/prompt`.
    pub images: Vec<crate::acp::PromptImage>,
    pub on_close: Option<OnClose>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            mode: None,
            model: None,
            effort: None,
            auto_approve: None,
            reset_conversation: false,
            persist_conversation: true,
            override_conversation_id: None,
            keep_session_warm: false,
            direct_chat: false,
            custom_prompt: None,
            followup_prompt: String::new(),
            screen_ids: None,
            extra_add_dirs: Vec::new(),
            images: Vec::new(),
            on_close: None,
        }
    }
}

impl RunOptions {
    /// Build options from a JSON object (request body merged with route overrides).
    pub fn from_value(v: &Value) -> Self {
        let custom = v.get("customPrompt");
        let persist_conversation = v
            .get("persistConversation")
            .map(|x| js::truthy(Some(x)))
            .unwrap_or(true);
        let images = v
            .get("images")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let base64 = item
                            .get("base64")
                            .or_else(|| item.get("data"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        if base64.is_empty() {
                            return None;
                        }
                        let mime = item
                            .get("mimeType")
                            .or_else(|| item.get("mime"))
                            .and_then(Value::as_str)
                            .unwrap_or("image/png")
                            .trim();
                        Some(crate::acp::PromptImage {
                            mime_type: if mime.is_empty() { "image/png".into() } else { mime.into() },
                            base64_data: base64.into(),
                        })
                    })
                    .take(8)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        RunOptions {
            mode: v.get("mode").cloned(),
            model: v.get("model").cloned(),
            effort: v.get("effort").cloned(),
            auto_approve: v.get("autoApprove").cloned(),
            reset_conversation: js::truthy(v.get("resetConversation")),
            persist_conversation,
            override_conversation_id: v
                .get("overrideConversationId")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            keep_session_warm: js::truthy(v.get("keepSessionWarm")),
            direct_chat: js::truthy(v.get("directChat")),
            custom_prompt: if js::truthy(custom) { custom.map(js::to_string) } else { None },
            followup_prompt: js::or_str(v.get("followupPrompt"), ""),
            screen_ids: v.get("screenIds").cloned(),
            extra_add_dirs: v
                .get("extraAddDirs")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter(|x| js::truthy(Some(x))).map(js::to_string).collect())
                .unwrap_or_default(),
            images,
            on_close: None,
        }
    }
}

/// `obj[key] = value` where `None` means JS `undefined` (key dropped by JSON.stringify).
fn set_or_remove(task: &mut Value, key: &str, value: Option<Value>) {
    match value {
        Some(v) => {
            obj_mut(task).insert(key.into(), v);
        }
        None => {
            obj_mut(task).shift_remove(key);
        }
    }
}

/// Build the exact `agy` argument list used by the legacy app.
#[allow(clippy::too_many_arguments)]
pub fn build_agy_args(
    repo_path: &str,
    task_dir: &str,
    extra_dirs: &[String],
    mode: &str,
    model: Option<&Value>,
    effort: Option<&Value>,
    conversation_id: Option<&Value>,
    auto_approve: Option<&Value>,
    prompt: &str,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--output-format".into(),
        "stream-json".into(),
        "--project".into(),
        repo_path.into(),
        "--add-dir".into(),
        task_dir.into(),
    ];
    for d in extra_dirs {
        if !d.is_empty() && Path::new(d).exists() {
            args.push("--add-dir".into());
            args.push(d.clone());
        }
    }
    args.push("--mode".into());
    args.push(mode.into());
    if js::truthy(model) {
        args.push("--model".into());
        args.push(js::to_string(model.unwrap_or(&Value::Null)));
    }
    if js::truthy(effort) {
        args.push("--effort".into());
        args.push(js::to_string(effort.unwrap_or(&Value::Null)));
    }
    if js::truthy(conversation_id) {
        args.push("--conversation".into());
        args.push(js::to_string(conversation_id.unwrap_or(&Value::Null)));
    }
    if js::truthy(auto_approve) {
        args.push("--dangerously-skip-permissions".into());
    }
    args.push("-p".into());
    args.push(prompt.into());
    args
}

/// Split a shell-like argument template (`"..."` / `'...'` quoting) and substitute placeholders:
/// `{prompt}`, `{repo}`, `{taskDir}`, `{mode}`.
pub fn parse_custom_args_template(
    tpl: &str,
    repo_path: &str,
    task_dir: &str,
    mode: &str,
    prompt: &str,
) -> Vec<String> {
    let trimmed = tpl.trim();
    if trimmed.is_empty() {
        return vec!["-p".into(), prompt.into()];
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    let mut chars = trimmed.chars().peekable();
    while let Some(c) = chars.next() {
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                cur.push(c);
            }
        } else if in_double {
            if c == '"' {
                in_double = false;
            } else if c == '\\' {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            } else {
                cur.push(c);
            }
        } else {
            match c {
                '\'' => {
                    in_single = true;
                    has_token = true;
                }
                '"' => {
                    in_double = true;
                    has_token = true;
                }
                ch if ch.is_whitespace() => {
                    if has_token {
                        tokens.push(std::mem::take(&mut cur));
                        has_token = false;
                    }
                }
                _ => {
                    cur.push(c);
                    has_token = true;
                }
            }
        }
    }
    if has_token {
        tokens.push(cur);
    }

    let mut used_prompt = false;
    let mut out: Vec<String> = Vec::with_capacity(tokens.len() + 1);
    for tok in tokens {
        if tok.contains("{prompt}") {
            used_prompt = true;
        }
        let replaced = tok
            .replace("{prompt}", prompt)
            .replace("{repo}", repo_path)
            .replace("{taskDir}", task_dir)
            .replace("{mode}", mode);
        out.push(replaced);
    }
    if !used_prompt {
        out.push(prompt.into());
    }
    out
}

/// Build CLI arguments tailored for any supported coding agent provider:
/// `agy` (Antigravity), `claude` (Claude Code), `codex` (OpenAI Codex), `gemini` (Gemini CLI), `custom`.
#[allow(clippy::too_many_arguments)]
pub fn build_provider_args(
    provider: &str,
    repo_path: &str,
    task_dir: &str,
    extra_dirs: &[String],
    mode: &str,
    model: Option<&Value>,
    effort: Option<&Value>,
    conversation_id: Option<&Value>,
    auto_approve: Option<&Value>,
    custom_args_tpl: &str,
    prompt: &str,
) -> Vec<String> {
    let model_str = if js::truthy(model) {
        js::to_string(model.unwrap_or(&Value::Null)).trim().to_string()
    } else {
        String::new()
    };
    let effort_str = if js::truthy(effort) {
        js::to_string(effort.unwrap_or(&Value::Null)).trim().to_ascii_lowercase()
    } else {
        String::new()
    };
    let cid_str = if js::truthy(conversation_id) {
        js::to_string(conversation_id.unwrap_or(&Value::Null)).trim().to_string()
    } else {
        String::new()
    };
    let approve = js::truthy(auto_approve);

    match provider {
        "claude" => {
            let mut args: Vec<String> = vec![
                "-p".into(),
                prompt.into(),
                "--output-format".into(),
                "stream-json".into(),
                "--verbose".into(),
                "--include-partial-messages".into(),
            ];
            if !task_dir.is_empty() && Path::new(task_dir).exists() {
                args.push("--add-dir".into());
                args.push(task_dir.into());
            }
            for d in extra_dirs {
                if !d.is_empty() && Path::new(d).exists() {
                    args.push("--add-dir".into());
                    args.push(d.clone());
                }
            }
            if mode == "plan" {
                args.push("--permission-mode".into());
                args.push("plan".into());
            } else if approve {
                args.push("--dangerously-skip-permissions".into());
            }
            let ml = model_str.to_ascii_lowercase();
            if !ml.is_empty()
                && (ml.contains("claude") || ml.contains("sonnet") || ml.contains("opus") || ml.contains("haiku"))
            {
                args.push("--model".into());
                args.push(model_str);
            }
            if matches!(effort_str.as_str(), "low" | "medium" | "high" | "xhigh" | "max") {
                args.push("--effort".into());
                args.push(effort_str);
            }
            if !cid_str.is_empty() {
                args.push("--resume".into());
                args.push(cid_str);
            }
            args
        }
        "codex" => {
            let mut args: Vec<String> = vec![
                "exec".into(),
                "--json".into(),
                "-C".into(),
                repo_path.into(),
            ];
            if !task_dir.is_empty() && Path::new(task_dir).exists() {
                args.push("--add-dir".into());
                args.push(task_dir.into());
            }
            for d in extra_dirs {
                if !d.is_empty() && Path::new(d).exists() {
                    args.push("--add-dir".into());
                    args.push(d.clone());
                }
            }
            if mode == "plan" {
                args.push("--sandbox".into());
                args.push("read-only".into());
            } else if approve {
                args.push("--full-auto".into());
            }
            let ml = model_str.to_ascii_lowercase();
            if !ml.is_empty()
                && (ml.contains("gpt") || ml.contains("codex") || ml.starts_with("o1") || ml.starts_with("o3") || ml.starts_with("o4"))
            {
                args.push("--model".into());
                args.push(model_str);
            }
            args.push(prompt.into());
            args
        }
        "gemini" => {
            let mut args: Vec<String> = vec![
                "--output-format".into(),
                "stream-json".into(),
            ];
            if mode == "plan" {
                args.push("--approval-mode".into());
                args.push("plan".into());
            } else if approve {
                args.push("--yolo".into());
            }
            let ml = model_str.to_ascii_lowercase();
            if !ml.is_empty() && ml.contains("gemini") {
                args.push("--model".into());
                args.push(model_str);
            }
            args.push("-p".into());
            args.push(prompt.into());
            args
        }
        "custom" => parse_custom_args_template(custom_args_tpl, repo_path, task_dir, mode, prompt),
        _ => build_agy_args(
            repo_path,
            task_dir,
            extra_dirs,
            mode,
            model,
            effort,
            conversation_id,
            auto_approve,
            prompt,
        ),
    }
}

fn signal_name(sig: i32) -> String {
    match sig {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        10 => "SIGBUS",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return format!("SIG{sig}"),
    }
    .to_string()
}

fn kill_process_group(pid: Option<u32>, sig: &str) {
    if let Some(pid) = pid {
        #[cfg(unix)]
        {
            // Send signal to the whole process group (-pid) first so child build tools are cleaned up too.
            let pg_ok = std::process::Command::new("kill")
                .arg(sig)
                .arg(format!("-{pid}"))
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !pg_ok {
                let _ = std::process::Command::new("kill")
                    .arg(sig)
                    .arg(pid.to_string())
                    .status();
            }
        }
        #[cfg(windows)]
        {
            let _ = sig;
            let mut cmd = std::process::Command::new("taskkill");
            util::no_window(&mut cmd);
            let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).status();
        }
    }
}

fn kill_term(pid: Option<u32>) {
    kill_process_group(pid, "-TERM");
}

fn kill_force(pid: Option<u32>) {
    kill_process_group(pid, "-KILL");
}

/// Collect unique existing parent directories of linked TLNV/API files outside repo & taskDir
/// so headless `agy` has read permission via `--add-dir`.
fn collect_linked_doc_dirs(task: &Value, repo_path: &str, task_dir: &str, existing: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for d in existing {
        if !d.is_empty() && seen.insert(d.clone()) {
            out.push(d.clone());
        }
    }
    let repo_p = Path::new(repo_path);
    let task_p = Path::new(task_dir);
    for key in ["tlnvFiles", "apiFiles"] {
        let Some(arr) = task.get(key).and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            let abs = js::trim_str(item.get("absPath"));
            if abs.is_empty() {
                continue;
            }
            let p = Path::new(&abs);
            let Some(parent) = p.parent() else { continue };
            if !parent.is_dir() || parent.starts_with(task_p) || (!repo_path.is_empty() && parent.starts_with(repo_p)) {
                continue;
            }
            let ps = util::path_str(parent);
            if seen.insert(ps.clone()) {
                out.push(ps);
            }
        }
    }
    out
}

enum Msg {
    Line(String),
    Stderr(String),
}

/// Mutable state of one run (the JS `runRecord` + captured conversation id).
struct RunCtx {
    state: Arc<AppState>,
    task_id: String,
    run_id: String,
    provider: String,
    run: Value,
    conversation_id: Value,
    persist_conversation: bool,
    stderr_buf: String,
}

impl RunCtx {
    fn run_obj(&mut self) -> &mut Map<String, Value> {
        obj_mut(&mut self.run)
    }

    fn push_event(&mut self, payload: Value, cap: bool) {
        let evt = json!({ "ts": js::now_ms(), "payload": payload });
        if let Some(Value::Array(events)) = self.run_obj().get_mut("events") {
            events.push(evt);
            if cap && events.len() > 300 {
                events.remove(0);
            }
        }
    }

    fn append_response(&mut self, text: &str) {
        let cur = js::or_str(self.run.get("responseText"), "");
        self.run_obj().insert("responseText".into(), json!(format!("{cur}{text}")));
    }

    fn broadcast_event(&self, payload: Value) {
        self.state.broadcast(
            "agy-event",
            json!({ "taskId": self.task_id, "runId": self.run_id, "payload": payload }),
        );
    }

    fn emit_delta(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.append_response(text);
        let evt = json!({ "event": "step_update", "step_update": { "text_delta": text } });
        self.push_event(evt.clone(), true);
        self.broadcast_event(evt);
    }

    fn emit_tool(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        let evt = json!({ "event": "step_update", "step_update": { "step_type": "tool", "tool_name": name } });
        self.push_event(evt.clone(), true);
        self.broadcast_event(evt);
    }

    fn handle_claude_line(&mut self, line: &str) {
        let Ok(parsed) = serde_json::from_str::<Value>(line) else {
            self.emit_delta(&format!("{line}\n"));
            return;
        };
        if let Some(sid) = parsed.get("session_id").filter(|v| js::truthy(Some(v))).cloned() {
            self.conversation_id = sid.clone();
            self.run_obj().insert("conversationId".into(), sid);
        }
        let kind = parsed.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "stream_event" => {
                let ev = parsed.get("event").unwrap_or(&Value::Null);
                let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
                if ev_type == "content_block_delta" {
                    let delta = ev.get("delta").unwrap_or(&Value::Null);
                    if delta.get("type").and_then(Value::as_str) == Some("text_delta") {
                        if let Some(t) = delta.get("text").and_then(Value::as_str) {
                            self.emit_delta(t);
                        }
                    }
                } else if ev_type == "content_block_start" {
                    let cb = ev.get("content_block").unwrap_or(&Value::Null);
                    if cb.get("type").and_then(Value::as_str) == Some("tool_use") {
                        if let Some(name) = cb.get("name").and_then(Value::as_str) {
                            self.emit_tool(name);
                        }
                    }
                }
            }
            "assistant" => {
                if let Some(blocks) = parsed.pointer("/message/content").and_then(Value::as_array) {
                    for blk in blocks {
                        if blk.get("type").and_then(Value::as_str) == Some("tool_use") {
                            if let Some(name) = blk.get("name").and_then(Value::as_str) {
                                self.emit_tool(name);
                            }
                        }
                    }
                }
            }
            "result" => {
                if let Some(res_text) = parsed.get("result").and_then(Value::as_str) {
                    if !res_text.is_empty() && js::trim_str(self.run.get("responseText")).is_empty() {
                        self.emit_delta(res_text);
                    }
                }
                if let Some(ms) = parsed.get("duration_ms").and_then(Value::as_f64) {
                    self.run_obj().insert("durationSeconds".into(), json!((ms / 1000.0 * 100.0).round() / 100.0));
                }
                if let Some(usage) = parsed.get("usage") {
                    self.run_obj().insert("usage".into(), usage.clone());
                }
                let is_err = parsed.get("is_error").and_then(Value::as_bool).unwrap_or(false)
                    || parsed
                        .get("subtype")
                        .and_then(Value::as_str)
                        .map(|s| s.starts_with("error"))
                        .unwrap_or(false);
                let final_status = if is_err {
                    let err_msg = parsed
                        .get("result")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .or_else(|| {
                            parsed
                                .get("errors")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().map(js::to_string).collect::<Vec<_>>().join("; "))
                                .filter(|s| !s.is_empty())
                        })
                        .unwrap_or_else(|| "Claude Code báo lỗi khi thực thi.".into());
                    self.run_obj().insert("error".into(), json!(err_msg));
                    "FAILED"
                } else {
                    "SUCCESS"
                };
                self.run_obj().insert("status".into(), json!(final_status));
                let norm = json!({
                    "event": "result",
                    "result": { "status": final_status, "duration_seconds": self.run.get("durationSeconds").cloned().unwrap_or(Value::Null) }
                });
                self.push_event(norm.clone(), true);
                self.broadcast_event(norm);
            }
            _ => {}
        }
    }

    fn handle_codex_line(&mut self, line: &str) {
        let Ok(parsed) = serde_json::from_str::<Value>(line) else {
            self.emit_delta(&format!("{line}\n"));
            return;
        };
        let kind = parsed.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "thread.started" => {
                if let Some(tid) = parsed.get("thread_id").filter(|v| js::truthy(Some(v))).cloned() {
                    self.conversation_id = tid.clone();
                    self.run_obj().insert("conversationId".into(), tid);
                }
            }
            "item.started" | "item.updated" => {
                let item = parsed.get("item").unwrap_or(&Value::Null);
                let itype = item.get("type").and_then(Value::as_str).unwrap_or("");
                if matches!(itype, "command_execution" | "mcp_tool_call" | "file_change") {
                    let label = item
                        .get("command")
                        .or_else(|| item.get("tool"))
                        .and_then(Value::as_str)
                        .unwrap_or(itype);
                    self.emit_tool(&js::slice_utf16(label, 64));
                }
            }
            "item.completed" => {
                let item = parsed.get("item").unwrap_or(&Value::Null);
                let itype = item.get("type").and_then(Value::as_str).unwrap_or("");
                if itype == "agent_message" {
                    let txt = item
                        .get("text")
                        .and_then(Value::as_str)
                        .map(String::from)
                        .or_else(|| {
                            item.get("content")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                })
                        })
                        .unwrap_or_default();
                    if !txt.is_empty() {
                        let sep = if js::trim_str(self.run.get("responseText")).is_empty() { "" } else { "\n\n" };
                        self.emit_delta(&format!("{sep}{txt}"));
                    }
                } else if matches!(itype, "command_execution" | "mcp_tool_call" | "file_change") {
                    self.emit_tool(itype);
                }
            }
            "turn.completed" => {
                if let Some(u) = parsed.get("usage") {
                    self.run_obj().insert("usage".into(), u.clone());
                }
                self.run_obj().insert("status".into(), json!("SUCCESS"));
                let norm = json!({ "event": "result", "result": { "status": "SUCCESS" } });
                self.push_event(norm.clone(), true);
                self.broadcast_event(norm);
            }
            "turn.failed" | "error" => {
                let msg = parsed
                    .pointer("/error/message")
                    .or_else(|| parsed.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Codex CLI báo lỗi khi thực thi.");
                self.run_obj().insert("error".into(), json!(msg));
                self.run_obj().insert("status".into(), json!("FAILED"));
                let norm = json!({ "event": "result", "result": { "status": "FAILED", "error": msg } });
                self.push_event(norm.clone(), true);
                self.broadcast_event(norm);
            }
            _ => {}
        }
    }

    fn handle_gemini_line(&mut self, line: &str) {
        let Ok(parsed) = serde_json::from_str::<Value>(line) else {
            self.emit_delta(&format!("{line}\n"));
            return;
        };
        if let Some(sid) = parsed.get("session_id").filter(|v| js::truthy(Some(v))).cloned() {
            self.conversation_id = sid.clone();
            self.run_obj().insert("conversationId".into(), sid);
        }
        let kind = parsed.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "message" => {
                if parsed.get("role").and_then(Value::as_str) == Some("assistant") {
                    if let Some(c) = parsed.get("content").and_then(Value::as_str) {
                        self.emit_delta(c);
                    }
                }
            }
            "tool_use" => {
                let name = parsed
                    .get("tool_name")
                    .or_else(|| parsed.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                self.emit_tool(name);
            }
            "result" => {
                if let Some(u) = parsed.get("stats").or_else(|| parsed.get("usage")) {
                    self.run_obj().insert("usage".into(), u.clone());
                }
                let st = parsed.get("status").and_then(Value::as_str).unwrap_or("success");
                let is_err = st.eq_ignore_ascii_case("error") || st.eq_ignore_ascii_case("failed");
                if is_err {
                    let msg = parsed
                        .pointer("/error/message")
                        .or_else(|| parsed.get("error"))
                        .map(js::to_string)
                        .unwrap_or_else(|| "Gemini CLI báo lỗi khi thực thi.".into());
                    self.run_obj().insert("error".into(), json!(msg));
                    self.run_obj().insert("status".into(), json!("FAILED"));
                } else {
                    self.run_obj().insert("status".into(), json!("SUCCESS"));
                }
                let norm = json!({ "event": "result", "result": { "status": self.run["status"] } });
                self.push_event(norm.clone(), true);
                self.broadcast_event(norm);
            }
            _ => {}
        }
    }

    /// Port of the JS `handleLine`, hardened for denied_actions, nested conversation_id & Multi-Agent streaming.
    fn handle_line(&mut self, raw: &str) {
        let line = raw.trim();
        if line.is_empty() {
            return;
        }
        match self.provider.as_str() {
            "claude" => {
                self.handle_claude_line(line);
                return;
            }
            "codex" => {
                self.handle_codex_line(line);
                return;
            }
            "gemini" => {
                self.handle_gemini_line(line);
                return;
            }
            "custom" => {
                self.emit_delta(&format!("{line}\n"));
                return;
            }
            _ => {}
        }
        let parsed: Value = serde_json::from_str(line).unwrap_or_else(|_| json!({ "event": "raw", "text": line }));

        let found_cid = parsed
            .get("conversation_id")
            .filter(|v| js::truthy(Some(v)))
            .or_else(|| parsed.pointer("/step_update/conversation_id").filter(|v| js::truthy(Some(v))))
            .or_else(|| parsed.pointer("/result/conversation_id").filter(|v| js::truthy(Some(v))));
        if let Some(cid) = found_cid.cloned() {
            self.conversation_id = cid.clone();
            self.run_obj().insert("conversationId".into(), cid);
        }
        let event = parsed.get("event").and_then(Value::as_str);
        if event == Some("step_update") {
            let delta = parsed.get("step_update").and_then(|s| s.get("text_delta"));
            if js::truthy(delta) {
                let d = js::to_string(delta.unwrap_or(&Value::Null));
                self.append_response(&d);
            }
        }
        if event == Some("result") && js::truthy(parsed.get("result")) {
            let result = parsed["result"].clone();
            if js::truthy(result.get("response")) && !js::truthy(self.run.get("responseText")) {
                self.run_obj().insert("responseText".into(), json!(js::to_string(&result["response"])));
            }
            if let Some(v) = result.get("duration_seconds") {
                self.run_obj().insert("durationSeconds".into(), v.clone());
            }
            if let Some(v) = result.get("usage") {
                self.run_obj().insert("usage".into(), v.clone());
            }
            let denied = result
                .get("denied_actions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !denied.is_empty() {
                self.run_obj().insert("deniedActions".into(), Value::Array(denied.clone()));
            }
            let result_err = result
                .get("error")
                .filter(|v| js::truthy(Some(v)))
                .map(js::to_string);
            if let Some(ref e) = result_err {
                self.run_obj().insert("error".into(), json!(e));
            }
            let has_response = !js::trim_str(self.run.get("responseText")).is_empty();
            let raw_status = if js::truthy(result.get("status")) {
                js::to_string(&result["status"])
            } else {
                "SUCCESS".to_string()
            };
            let final_status = if result_err.is_some() {
                "FAILED".to_string()
            } else if !denied.is_empty() && !has_response {
                if !js::truthy(self.run.get("error")) {
                    self.run_obj().insert(
                        "error".into(),
                        json!(format!(
                            "Antigravity bị chặn quyền thực thi ({} hành động bị từ chối). Hãy bật Auto-approve rồi chạy lại.",
                            denied.len()
                        )),
                    );
                }
                "PERMISSION_DENIED".to_string()
            } else {
                raw_status
            };
            self.run_obj().insert("status".into(), json!(final_status));
        }

        self.push_event(parsed.clone(), true);
        self.broadcast_event(parsed);
    }

    fn handle_stderr(&mut self, chunk: &str) {
        let text = chunk.trim();
        if text.is_empty() {
            return;
        }
        if self.stderr_buf.len() < 8192 {
            if !self.stderr_buf.is_empty() {
                self.stderr_buf.push('\n');
            }
            let remaining = 8192 - self.stderr_buf.len();
            if text.len() <= remaining {
                self.stderr_buf.push_str(text);
            } else {
                let mut end = remaining;
                while end > 0 && !text.is_char_boundary(end) {
                    end -= 1;
                }
                self.stderr_buf.push_str(&text[..end]);
            }
        }
        let evt = json!({ "event": "stderr", "text": text });
        self.push_event(evt.clone(), true);
        self.broadcast_event(evt);
    }

    /// Port of the JS `proc.on('close')` handler (merges into the latest task on disk so edits
    /// made during the run are not lost).
    async fn finish(
        mut self,
        code: Option<i32>,
        signal: Option<String>,
        cancelled: bool,
        fallback_task: Value,
        on_close: Option<OnClose>,
    ) {
        if let Ok(mut runs) = self.state.active_runs.lock() {
            if runs.get(&self.task_id).map(|h| h.run_id == self.run_id).unwrap_or(false) {
                runs.remove(&self.task_id);
            }
        }
        let now = util::now_iso();
        self.run_obj().insert("finishedAt".into(), json!(now));
        self.run_obj().insert("exitCode".into(), code.map(|c| json!(c)).unwrap_or(Value::Null));
        self.run_obj().insert("signal".into(), signal.clone().map(Value::String).unwrap_or(Value::Null));
        if !self.stderr_buf.is_empty() {
            let err_text = self.stderr_buf.clone();
            self.run_obj().insert("stderr".into(), json!(err_text));
        }
        if self.run.get("status").and_then(Value::as_str) == Some("running") {
            let st = if cancelled {
                "CANCELLED"
            } else if code == Some(0) {
                "SUCCESS"
            } else {
                "FAILED"
            };
            self.run_obj().insert("status".into(), json!(st));
        } else if cancelled {
            self.run_obj().insert("status".into(), json!("CANCELLED"));
        }
        let success = self.run.get("status").and_then(Value::as_str) == Some("SUCCESS");

        let run_id_for_ckpt = self.run_id.clone();
        let pre_tree_opt = self
            .run
            .pointer("/checkpoint/preTree")
            .and_then(Value::as_str)
            .map(str::to_string);
        let rp_for_ckpt = js::trim_str(fallback_task.get("repoPath"));
        if let Some(pre_tree) = pre_tree_opt {
            if !rp_for_ckpt.is_empty() && Path::new(&rp_for_ckpt).is_dir() {
                let tid_c = self.task_id.clone();
                if let Ok(Ok(post_val)) = tokio::task::spawn_blocking(move || {
                    crate::checkpoint::capture_post_prompt_checkpoint(
                        Path::new(&rp_for_ckpt),
                        &tid_c,
                        &run_id_for_ckpt,
                        &pre_tree,
                    )
                })
                .await
                {
                    if let (Some(dst), Some(src)) = (
                        self.run.get_mut("checkpoint").and_then(Value::as_object_mut),
                        post_val.as_object(),
                    ) {
                        for (k, v) in src {
                            dst.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }

        let state = self.state.clone();
        let task_mu = state.task_lock_for(&self.task_id);
        let guard = task_mu.lock().await;
        let mut task = match read_task(&state.tasks_dir, &self.task_id) {
            Ok(Some(t)) => t,
            // Task deleted during the run: nothing to persist.
            Ok(None) => {
                drop(guard);
                state.broadcast(
                    "agy-done",
                    json!({
                        "taskId": self.task_id,
                        "runId": self.run_id,
                        "code": code,
                        "signal": signal,
                        "status": self.run["status"],
                        "error": self.run.get("error").cloned().unwrap_or(Value::Null),
                    }),
                );
                return;
            }
            Err(_) => fallback_task,
        };
        if self.persist_conversation && js::truthy(Some(&self.conversation_id)) {
            obj_mut(&mut task).insert("conversationId".into(), self.conversation_id.clone());
        }
        obj_mut(&mut task).insert("status".into(), json!(if success { "done" } else { "error" }));

        if let Some(hook) = on_close {
            let run_id = self.run_id.clone();
            if let Err(err) = hook(&mut task, &mut self.run, &state, &run_id) {
                let msg = format!("\n[Studio] Post-step error: {err}\n");
                self.append_response(&msg);
                self.broadcast_event(json!({ "event": "stderr", "text": msg }));
            }
        }

        let run = self.run.clone();
        let mut runs: Vec<Value> = task.get("runs").and_then(Value::as_array).cloned().unwrap_or_default();
        match runs.iter().position(|r| r.get("runId").and_then(Value::as_str) == Some(self.run_id.as_str())) {
            Some(i) => runs[i] = run,
            None => runs.push(run),
        }
        obj_mut(&mut task).insert("runs".into(), Value::Array(runs));
        if let Err(e) = write_task(&state.tasks_dir, &mut task) {
            eprintln!("[agy] cannot save task {}: {e}", self.task_id);
        }
        drop(guard);
        state.broadcast("task-updated", task);
        state.broadcast(
            "agy-done",
            json!({
                "taskId": self.task_id,
                "runId": self.run_id,
                "code": code,
                "signal": signal,
                "status": self.run["status"],
                "error": self.run.get("error").cloned().unwrap_or(Value::Null),
            }),
        );
    }
}

/// Lightweight prompt for direct chat & cross-feature Q&A turns on a fresh conversation,
/// avoiding dumping the full Figma-to-Code + TLNV spec when the user just wants to chat.
fn build_direct_chat_prompt(task: &Value, mode_s: &str, followup: &str) -> String {
    let title = js::or_str(task.get("title"), "Feature");
    let repo = js::trim_str(task.get("repoPath"));
    let is_plan = mode_s == "plan";
    let mode_reminder = if is_plan {
        "<mode_reminder mode=\"plan\">\nDo NOT edit any source file in this turn — analyze, explain, or propose a plan for user approval. Respond concisely in Vietnamese.\n</mode_reminder>"
    } else {
        "<mode_reminder mode=\"code\">\nInspect the relevant files in the workspace before editing. After any code edit, verify type-check/build when appropriate. Respond concisely in Vietnamese.\n</mode_reminder>"
    };
    let mut header = format!("<kounter_context feature=\"{title}\"");
    if !repo.is_empty() {
        header.push_str(&format!(" repo=\"{repo}\""));
    }
    header.push_str(" />");
    [header.as_str(), "", followup.trim(), "", mode_reminder].join("\n")
}

/// Port of `startAgyRun(task, options)`. Mutates + saves `task`, spawns `agy` and returns `{ runId }`.
/// Caller should hold `state.task_lock`.
pub fn start_agy_run(state: &Arc<AppState>, task: &mut Value, opts: RunOptions) -> Result<Value> {
    let task_id = task_id_of(task);
    if state.active_runs.lock().map(|r| r.contains_key(&task_id)).unwrap_or(false) {
        bail!("Feature này đang có một phiên AI đang chạy. Hãy đợi xong hoặc bấm Dừng trước.");
    }
    let repo_path = js::trim_str(task.get("repoPath"));
    if repo_path.is_empty() {
        bail!("Chưa cấu hình thư mục Repo đích cho Feature này. Hãy chọn Repo trong Cài đặt.");
    }
    if !Path::new(&repo_path).is_dir() {
        bail!("Thư mục Repo đích không tồn tại: {repo_path}");
    }
    if let Some(other_id) = state.has_active_run_on_repo(&repo_path) {
        bail!("Repo này đang có phiên Antigravity khác đang chạy ({other_id}). Hãy dừng Agent đó trước.");
    }

    let tasks_dir = state.tasks_dir.clone();

    let mode = if js::truthy(opts.mode.as_ref()) {
        opts.mode.clone().unwrap_or(Value::Null)
    } else if js::truthy(task.get("mode")) {
        task["mode"].clone()
    } else {
        json!("plan")
    };
    let model = if opts.model.is_some() { opts.model.clone() } else { task.get("model").cloned() };
    let effort = if opts.effort.is_some() { opts.effort.clone() } else { task.get("effort").cloned() };
    let auto_approve = if opts.auto_approve.is_some() {
        opts.auto_approve.clone()
    } else {
        task.get("autoApprove").cloned()
    };
    let reset = opts.reset_conversation;
    let conversation_id: Option<Value> = if reset {
        Some(Value::Null)
    } else if let Some(ref cid) = opts.override_conversation_id {
        let trimmed = cid.trim();
        if trimmed.is_empty() {
            Some(Value::Null)
        } else {
            Some(json!(trimmed))
        }
    } else {
        task.get("conversationId").cloned()
    };

    let mode_s = js::to_string(&mode);
    let effective_auto_approve = js::truthy(auto_approve.as_ref()) || mode_s.eq_ignore_ascii_case("auto");
    let effective_auto_val = if effective_auto_approve {
        Some(json!(true))
    } else {
        auto_approve.clone()
    };

    if opts.persist_conversation {
        obj_mut(task).insert("mode".into(), mode.clone());
    }
    set_or_remove(task, "model", model.clone());
    set_or_remove(task, "effort", effort.clone());
    set_or_remove(task, "autoApprove", auto_approve.clone());
    if reset && opts.persist_conversation {
        obj_mut(task).insert("conversationId".into(), Value::Null);
    }

    let prompt = match &opts.custom_prompt {
        Some(p) => p.clone(),
        None if opts.direct_chat && !opts.followup_prompt.trim().is_empty() => {
            if !reset && js::truthy(task.get("conversationId")) {
                let mut prompt_task = task.clone();
                obj_mut(&mut prompt_task).insert("mode".into(), mode.clone());
                crate::prompts::build_agent_prompt(&tasks_dir, &prompt_task, &opts.followup_prompt, opts.screen_ids.as_ref())?
            } else {
                build_direct_chat_prompt(task, &js::to_string(&mode), &opts.followup_prompt)
            }
        }
        None => {
            // Pass effective mode in a lightweight overlay if task.mode wasn't overwritten.
            let mut prompt_task = task.clone();
            obj_mut(&mut prompt_task).insert("mode".into(), mode.clone());
            if reset {
                obj_mut(&mut prompt_task).insert("conversationId".into(), Value::Null);
            }
            crate::prompts::build_agent_prompt(&tasks_dir, &prompt_task, &opts.followup_prompt, opts.screen_ids.as_ref())?
        }
    };
    let tdir = util::path_str(&task_dir(&tasks_dir, &task_id)?);
    let extra_dirs = collect_linked_doc_dirs(task, &repo_path, &tdir, &opts.extra_add_dirs);

    let settings = state.current_settings();
    let eff_model = if js::truthy(model.as_ref()) {
        model.clone()
    } else if !settings.default_model.trim().is_empty() {
        Some(json!(settings.default_model.trim()))
    } else {
        None
    };
    let eff_effort = if js::truthy(effort.as_ref()) {
        effort.clone()
    } else if !settings.default_effort.trim().is_empty() {
        Some(json!(settings.default_effort.trim()))
    } else {
        None
    };
    let (provider, agent_bin) = util::resolve_active_agent(&settings.agent_provider, &settings.agy_bin)
        .map(|(p, b)| (p, util::path_str(&b)))
        .unwrap_or_else(|| {
            let fp = match settings.agent_provider.trim().to_ascii_lowercase().as_str() {
                "claude" | "codex" | "gemini" | "custom" => settings.agent_provider.trim().to_ascii_lowercase(),
                _ => "agy".to_string(),
            };
            let fb = if !settings.agy_bin.trim().is_empty() {
                settings.agy_bin.trim().to_string()
            } else {
                fp.clone()
            };
            (fp, fb)
        });

    let use_acp = provider == "agy" && crate::acp::effective_agy_transport(&settings.agy_transport) == "acp";

    let mut args = if use_acp {
        Vec::new()
    } else {
        build_provider_args(
            &provider,
            &repo_path,
            &tdir,
            &extra_dirs,
            &mode_s,
            eff_model.as_ref(),
            eff_effort.as_ref(),
            conversation_id.as_ref(),
            effective_auto_val.as_ref(),
            &settings.custom_agent_args,
            &prompt,
        )
    };
    if !use_acp && provider == "agy" && settings.agy_sandbox {
        args.push("--sandbox".into());
    }
    if !use_acp && provider == "agy" && !settings.agy_agent.trim().is_empty() {
        args.push("--agent".into());
        args.push(settings.agy_agent.trim().to_string());
    }

    let run_id = format!("run-{}", js::base36(js::now_ms()));
    let user_message = if !opts.followup_prompt.trim().is_empty() {
        opts.followup_prompt.trim().to_string()
    } else if opts.custom_prompt.is_some() {
        let low = prompt.to_lowercase();
        if low.contains("tlgp") || low.contains("tai lieu giai phap") {
            "Tạo & cập nhật Tài liệu Giải pháp (TLGP)".to_string()
        } else if low.contains("visual parity") || low.contains("pixel-perfect") || low.contains("doi chieu giao dien") {
            "Đối chiếu Visual Parity & sửa sai lệch giao diện so với Figma".to_string()
        } else if low.contains("doi chieu tlnv") || low.contains("audit") {
            "Đối chiếu code với tài liệu nghiệp vụ".to_string()
        } else {
            js::slice_utf16(prompt.lines().next().unwrap_or(&prompt), 220)
        }
    } else if mode_s == "plan" {
        format!("Lập Plan chi tiết cho Feature \"{}\"", js::or_str(task.get("title"), "Feature"))
    } else {
        format!("Dựng giao diện & code chuẩn 100% Figma cho Feature \"{}\"", js::or_str(task.get("title"), "Feature"))
    };
    let transport_label = if use_acp { "acp" } else { "headless" };
    let pre_checkpoint = crate::checkpoint::capture_pre_prompt_checkpoint(
        Path::new(&repo_path),
        &task_id,
        &run_id,
    )
    .unwrap_or(Value::Null);
    let run_record = json!({
        "runId": run_id,
        "agentProvider": provider,
        "transport": transport_label,
        "mode": mode,
        "startedAt": util::now_iso(),
        "status": "running",
        "conversationId": conversation_id.clone().unwrap_or(Value::Null),
        "userMessage": user_message,
        "promptPreview": js::slice_utf16(&prompt, 800),
        "responseText": "",
        "events": [],
        "checkpoint": pre_checkpoint,
    });

    obj_mut(task).insert("status".into(), json!("running"));
    let mut runs: Vec<Value> = task.get("runs").and_then(Value::as_array).cloned().unwrap_or_default();
    if runs.len() > 9 {
        let drained = runs.len() - 9;
        runs.drain(..drained);
        if let Some(start_idx) = task.get("chatSessionStartIdx").and_then(Value::as_u64) {
            let next_idx = (start_idx as usize).saturating_sub(drained);
            obj_mut(task).insert("chatSessionStartIdx".into(), json!(next_idx));
        }
    }
    if reset && opts.persist_conversation {
        obj_mut(task).insert("chatSessionStartIdx".into(), json!(runs.len()));
    }
    runs.push(run_record.clone());
    obj_mut(task).insert("runs".into(), Value::Array(runs));
    write_task(&tasks_dir, task)?;
    state.broadcast("task-updated", task.clone());

    if use_acp {
        let mut add_dirs = vec![tdir.clone()];
        add_dirs.extend(extra_dirs);
        let saved_cid = conversation_id
            .as_ref()
            .filter(|v| js::truthy(Some(v)))
            .map(js::to_string);
        let model_opt = eff_model.as_ref().filter(|v| js::truthy(Some(v))).map(js::to_string);
        let effort_opt = eff_effort.as_ref().filter(|v| js::truthy(Some(v))).map(js::to_string);
        let acp_req = crate::acp::AcpTurnRequest {
            state: state.clone(),
            task_id: task_id.clone(),
            run_id: run_id.clone(),
            repo_path: repo_path.clone(),
            mode: mode_s,
            model: model_opt,
            effort: effort_opt,
            auto_approve: effective_auto_approve,
            reset_conversation: reset,
            saved_conversation_id: saved_cid,
            persist_conversation: opts.persist_conversation,
            keep_session_warm: opts.keep_session_warm,
            prompt,
            images: opts.images,
            run_record,
            fallback_task: task.clone(),
            on_close: opts.on_close,
        };
        state.acp_manager.dispatch_turn(
            &agent_bin,
            add_dirs,
            effective_auto_approve,
            settings.agy_sandbox,
            settings.agy_agent.clone(),
            acp_req,
        )?;
        return Ok(json!({ "runId": run_id, "agentProvider": provider, "transport": "acp" }));
    }

    let mut ctx = RunCtx {
        state: state.clone(),
        task_id: task_id.clone(),
        run_id: run_id.clone(),
        provider: provider.clone(),
        run: run_record,
        conversation_id: if opts.persist_conversation {
            task.get("conversationId").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
        persist_conversation: opts.persist_conversation,
        stderr_buf: String::new(),
    };
    let snapshot = task.clone();

    let mut cmd = tokio::process::Command::new(&agent_bin);
    util::no_window_tokio(&mut cmd);
    cmd.args(&args)
        .current_dir(&repo_path)
        .env("PATH", util::augmented_path_env())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let msg = if err.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "Khong tim thay Agent CLI `{agent_bin}` (provider: {provider}). Hay mo Settings (⌘,) de chon Agent co san tren may (agy / claude / codex / gemini) hoac dung nut 'Copy Prompt cho Agent ngoai'."
                )
            } else {
                format!("Không thể khởi chạy Agent `{agent_bin}`: {err}")
            };
            ctx.run_obj().insert("status".into(), json!("FAILED"));
            ctx.run_obj().insert("error".into(), json!(msg));
            ctx.broadcast_event(json!({ "event": "stderr", "text": msg }));
            let code = -(err.raw_os_error().unwrap_or(1));
            let on_close = opts.on_close;
            tokio::spawn(async move {
                ctx.finish(Some(code), None, false, snapshot, on_close).await;
            });
            return Ok(json!({ "runId": run_id, "agentProvider": provider }));
        }
    };
    let pid = child.id();
    let (kill_tx, mut kill_rx) = tokio::sync::oneshot::channel::<()>();
    if let Ok(mut runs) = state.active_runs.lock() {
        runs.insert(task_id.clone(), RunHandle { run_id: run_id.clone(), pid, kill_tx: Some(kill_tx) });
    }

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Msg>();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(out);
            let mut buf: Vec<u8> = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let _ = tx.send(Msg::Line(String::from_utf8_lossy(&buf).to_string()));
                    }
                }
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(err);
            let mut buf: Vec<u8> = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let _ = tx.send(Msg::Stderr(String::from_utf8_lossy(&buf).to_string()));
                    }
                }
            }
        });
    }
    drop(tx);

    let on_close = opts.on_close;
    tokio::spawn(async move {
        let mut kill_requested = false;
        let kill_timer = tokio::time::sleep(Duration::from_secs(4));
        tokio::pin!(kill_timer);
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Line(l)) => ctx.handle_line(&l),
                    Some(Msg::Stderr(s)) => ctx.handle_stderr(&s),
                    None => break,
                },
                _ = &mut kill_rx, if !kill_requested => {
                    kill_requested = true;
                    kill_term(pid);
                    kill_timer.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(4));
                },
                _ = &mut kill_timer, if kill_requested => {
                    kill_force(pid);
                    let _ = child.start_kill();
                    break;
                }
            }
        }
        let status = if kill_requested {
            match tokio::time::timeout(Duration::from_secs(3), child.wait()).await {
                Ok(s) => s.ok(),
                Err(_) => {
                    kill_force(pid);
                    let _ = child.start_kill();
                    tokio::time::timeout(Duration::from_secs(2), child.wait()).await.ok().and_then(|r| r.ok())
                }
            }
        } else {
            child.wait().await.ok()
        };
        let code = status.and_then(|s| s.code());
        #[cfg(unix)]
        let signal = status.and_then(|s| {
            use std::os::unix::process::ExitStatusExt;
            s.signal().map(signal_name)
        });
        #[cfg(not(unix))]
        let signal: Option<String> = None;
        ctx.finish(code, signal, kill_requested, snapshot, on_close).await;
    });

    Ok(json!({ "runId": run_id, "agentProvider": provider }))
}

/// Stop (SIGTERM) the active run of a task, if any. Returns whether a run was active.
pub fn stop_run(state: &AppState, task_id: &str) -> bool {
    let mut guard = match state.active_runs.lock() {
        Ok(g) => g,
        Err(_) => return false,
    };
    let Some(h) = guard.get_mut(task_id) else {
        return false;
    };
    if let Some(tx) = h.kill_tx.take() {
        if tx.send(()).is_ok() {
            // Keep `active_runs` occupied until finalize/cleanup finishes; a second Stop click force-kills.
            return true;
        }
    }
    let pid = h.pid;
    guard.remove(task_id);
    drop(guard);
    kill_term(pid);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_identical_args() {
        let args = build_agy_args(
            "/repo",
            "/tasks/feat-1",
            &["/definitely/missing".into(), "/".into()],
            "plan",
            Some(&json!("gemini-x")),
            Some(&json!("high")),
            Some(&json!("conv-1")),
            Some(&json!(true)),
            "do it",
        );
        assert_eq!(
            args,
            vec![
                "--output-format", "stream-json", "--project", "/repo", "--add-dir", "/tasks/feat-1",
                "--add-dir", "/", "--mode", "plan", "--model", "gemini-x", "--effort", "high",
                "--conversation", "conv-1", "--dangerously-skip-permissions", "-p", "do it"
            ]
        );
        let args = build_agy_args("/r", "/t", &[], "accept-edits", Some(&json!("")), None, Some(&Value::Null), Some(&json!(false)), "p");
        assert_eq!(args, vec!["--output-format", "stream-json", "--project", "/r", "--add-dir", "/t", "--mode", "accept-edits", "-p", "p"]);
    }

    #[test]
    fn run_options_from_body() {
        let o = RunOptions::from_value(&json!({"mode": "code", "model": null, "resetConversation": 1, "screenIds": ["a"], "extraAddDirs": ["/x", ""]}));
        assert_eq!(o.mode, Some(json!("code")));
        assert_eq!(o.model, Some(Value::Null));
        assert!(o.effort.is_none());
        assert!(o.reset_conversation);
        assert_eq!(o.extra_add_dirs, vec!["/x".to_string()]);
        assert!(o.custom_prompt.is_none());
    }

    #[test]
    fn handles_stream_json_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let state = Arc::new(AppState::new(tmp.path().to_path_buf(), "/repo".into(), 0));
        let mut rx = state.events.subscribe();
        let mut ctx = RunCtx {
            state: state.clone(),
            task_id: "feat-1".into(),
            run_id: "run-1".into(),
            provider: "agy".into(),
            run: json!({"runId": "run-1", "status": "running", "conversationId": null, "responseText": "", "events": []}),
            conversation_id: Value::Null,
            persist_conversation: true,
            stderr_buf: String::new(),
        };
        ctx.handle_line("{\"event\":\"init\",\"conversation_id\":\"c-9\"}\r");
        ctx.handle_line("{\"event\":\"step_update\",\"step_update\":{\"text_delta\":\"Hel\"}}");
        ctx.handle_line("{\"event\":\"step_update\",\"step_update\":{\"text_delta\":\"lo\"}}");
        ctx.handle_line("not json");
        ctx.handle_line("   ");
        ctx.handle_line("{\"event\":\"result\",\"result\":{\"response\":\"ignored\",\"duration_seconds\":3.5,\"usage\":{\"in\":1},\"status\":\"SUCCESS\"}}");
        ctx.handle_stderr("  warn  \n");
        assert_eq!(ctx.conversation_id, "c-9");
        assert_eq!(ctx.run["conversationId"], "c-9");
        assert_eq!(ctx.run["responseText"], "Hello");
        assert_eq!(ctx.run["durationSeconds"], 3.5);
        assert_eq!(ctx.run["usage"], json!({"in": 1}));
        assert_eq!(ctx.run["status"], "SUCCESS");
        assert_eq!(ctx.stderr_buf, "warn");
        let events = ctx.run["events"].as_array().unwrap();
        assert_eq!(events.len(), 6);
        assert_eq!(events[3]["payload"], json!({"event": "raw", "text": "not json"}));
        assert_eq!(events[5]["payload"], json!({"event": "stderr", "text": "warn"}));
        let (name, data) = rx.try_recv().unwrap();
        assert_eq!(name, "agy-event");
        assert_eq!(data["taskId"], "feat-1");
        assert_eq!(data["runId"], "run-1");
    }

    #[test]
    fn marks_permission_denied_when_actions_denied_and_empty_response() {
        let tmp = tempfile::tempdir().unwrap();
        let state = Arc::new(AppState::new(tmp.path().to_path_buf(), "/repo".into(), 0));
        let mut ctx = RunCtx {
            state,
            task_id: "feat-1".into(),
            run_id: "run-2".into(),
            provider: "agy".into(),
            run: json!({"runId": "run-2", "status": "running", "conversationId": null, "responseText": "", "events": []}),
            conversation_id: Value::Null,
            persist_conversation: true,
            stderr_buf: String::new(),
        };
        ctx.handle_line(r#"{"event":"result","result":{"status":"SUCCESS","denied_actions":[{"tool":"write_file"}]}}"#);
        assert_eq!(ctx.run["status"], "PERMISSION_DENIED");
        assert_eq!(ctx.run["deniedActions"].as_array().unwrap().len(), 1);
        assert!(ctx.run["error"].as_str().unwrap().contains("Auto-approve"));
    }

    #[test]
    fn builds_multi_provider_args() {
        // Claude: filters out Gemini model, includes --permission-mode plan, --resume, --effort
        let claude_plan = build_provider_args(
            "claude",
            "/repo",
            "/",
            &[],
            "plan",
            Some(&json!("gemini-2.5-pro")),
            Some(&json!("high")),
            Some(&json!("sess-42")),
            Some(&json!(true)),
            "",
            "hello",
        );
        assert!(claude_plan.contains(&"-p".to_string()));
        assert!(claude_plan.contains(&"stream-json".to_string()));
        assert!(claude_plan.contains(&"--include-partial-messages".to_string()));
        assert!(claude_plan.contains(&"--permission-mode".to_string()));
        assert!(!claude_plan.contains(&"--dangerously-skip-permissions".to_string()));
        assert!(!claude_plan.contains(&"gemini-2.5-pro".to_string()));
        assert!(claude_plan.contains(&"--resume".to_string()));
        assert!(claude_plan.contains(&"sess-42".to_string()));

        // Claude accept-edits + autoApprove + claude model
        let claude_exec = build_provider_args(
            "claude",
            "/repo",
            "/",
            &[],
            "accept-edits",
            Some(&json!("claude-sonnet-4-6")),
            None,
            None,
            Some(&json!(true)),
            "",
            "code it",
        );
        assert!(claude_exec.contains(&"--dangerously-skip-permissions".to_string()));
        assert!(claude_exec.contains(&"claude-sonnet-4-6".to_string()));

        // Codex
        let codex = build_provider_args(
            "codex",
            "/repo",
            "/",
            &[],
            "accept-edits",
            Some(&json!("gpt-5-codex")),
            None,
            None,
            Some(&json!(true)),
            "",
            "ship it",
        );
        assert_eq!(codex[0], "exec");
        assert!(codex.contains(&"--json".to_string()));
        assert!(codex.contains(&"--full-auto".to_string()));
        assert!(codex.contains(&"gpt-5-codex".to_string()));
        assert_eq!(codex.last().unwrap(), "ship it");

        // Gemini
        let gemini = build_provider_args(
            "gemini",
            "/repo",
            "/",
            &[],
            "accept-edits",
            Some(&json!("gemini-2.5-pro")),
            None,
            None,
            Some(&json!(true)),
            "",
            "gen it",
        );
        assert!(gemini.contains(&"--yolo".to_string()));
        assert!(gemini.contains(&"gemini-2.5-pro".to_string()));
        assert_eq!(gemini[gemini.len() - 2..], ["-p", "gen it"]);

        // Custom template with placeholders
        let custom = build_provider_args(
            "custom",
            "/my/repo",
            "/my/task",
            &[],
            "accept-edits",
            None,
            None,
            None,
            None,
            "--cwd \"{repo}\" --mode {mode} --prompt {prompt}",
            "build TLGP",
        );
        assert_eq!(custom, vec!["--cwd", "/my/repo", "--mode", "accept-edits", "--prompt", "build TLGP"]);
    }

    #[test]
    fn normalizes_claude_and_codex_stream_json() {
        let tmp = tempfile::tempdir().unwrap();
        let state = Arc::new(AppState::new(tmp.path().to_path_buf(), "/repo".into(), 0));
        let mut c_ctx = RunCtx {
            state: state.clone(),
            task_id: "feat-c".into(),
            run_id: "run-c".into(),
            provider: "claude".into(),
            run: json!({"runId": "run-c", "status": "running", "conversationId": null, "responseText": "", "events": []}),
            conversation_id: Value::Null,
            persist_conversation: true,
            stderr_buf: String::new(),
        };
        c_ctx.handle_line(r#"{"type":"system","subtype":"init","session_id":"cl-77"}"#);
        c_ctx.handle_line(r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","name":"Bash"}}}"#);
        c_ctx.handle_line(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Xin "}}}"#);
        c_ctx.handle_line(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"chào"}}}"#);
        c_ctx.handle_line(r#"{"type":"result","subtype":"success","is_error":false,"duration_ms":2450,"result":"Xin chào","session_id":"cl-77"}"#);
        assert_eq!(c_ctx.conversation_id, "cl-77");
        assert_eq!(c_ctx.run["responseText"], "Xin chào");
        assert_eq!(c_ctx.run["status"], "SUCCESS");
        assert_eq!(c_ctx.run["durationSeconds"], 2.45);

        let mut x_ctx = RunCtx {
            state,
            task_id: "feat-x".into(),
            run_id: "run-x".into(),
            provider: "codex".into(),
            run: json!({"runId": "run-x", "status": "running", "conversationId": null, "responseText": "", "events": []}),
            conversation_id: Value::Null,
            persist_conversation: true,
            stderr_buf: String::new(),
        };
        x_ctx.handle_line(r#"{"type":"thread.started","thread_id":"th-1"}"#);
        x_ctx.handle_line(r#"{"type":"item.completed","item":{"type":"agent_message","text":"Done TLGP"}}"#);
        x_ctx.handle_line(r#"{"type":"turn.completed","usage":{"input_tokens":10}}"#);
        assert_eq!(x_ctx.conversation_id, "th-1");
        assert_eq!(x_ctx.run["responseText"], "Done TLGP");
        assert_eq!(x_ctx.run["status"], "SUCCESS");
    }

    #[test]
    fn signal_names() {
        assert_eq!(signal_name(15), "SIGTERM");
        assert_eq!(signal_name(9), "SIGKILL");
    }

    #[test]
    fn direct_chat_options_and_prompt() {
        let opts = RunOptions::from_value(&json!({
            "mode": "plan",
            "followupPrompt": "Giải thích luồng diff git",
            "directChat": true,
            "resetConversation": true
        }));
        assert!(opts.direct_chat);
        assert!(opts.reset_conversation);
        let task = json!({ "title": "VDI Pack", "repoPath": "/tmp/demo-repo" });
        let plan_prompt = build_direct_chat_prompt(&task, "plan", "Giải thích luồng diff git");
        assert!(plan_prompt.contains("VDI Pack"));
        assert!(plan_prompt.contains("Giải thích luồng diff git"));
        assert!(plan_prompt.contains("mode=\"plan\""));
        assert!(!plan_prompt.contains("THIET KE FIGMA"));

        let code_prompt = build_direct_chat_prompt(&task, "accept-edits", "Sửa bug nút lưu");
        assert!(code_prompt.contains("mode=\"code\""));
        assert!(code_prompt.contains("Sửa bug nút lưu"));
    }
}
