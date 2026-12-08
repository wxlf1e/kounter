//! Kounter Agentic Workbench backend:
//! - Safe repo file-tree browsing, reading, and saving for the embedded CodeMirror 6 Quick Editor
//! - Safe per-file `git restore` / untracked-file revert for Diff Review
//! - Cross-platform real PTY terminal manager (`portable-pty`) streaming over `studio-event`.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Value};

use crate::state::AppState;
use crate::util;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "dist",
    "target",
    ".angular",
    ".next",
    ".cache",
    "coverage",
    ".turbo",
    ".nuxt",
    "out",
    "__pycache__",
];

const MAX_READ_BYTES: u64 = 2 * 1024 * 1024;
const RING_BUF_CAP: usize = 48 * 1024;

/// Resolves a repo-relative path safely, blocking path traversal (`..`) and `.git` internals.
pub fn resolve_repo_rel_path(repo_root: &Path, rel: &str) -> Result<(PathBuf, String)> {
    let cleaned = rel.trim().replace('\\', "/");
    let trimmed = cleaned.trim_start_matches('/');
    if trimmed.is_empty() {
        bail!("Đường dẫn file không được để trống.");
    }
    let rel_path = Path::new(trimmed);
    let mut parts: Vec<String> = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(s) => {
                let st = s.to_string_lossy().to_string();
                if st == ".git" {
                    bail!("Không cho phép truy cập thư mục .git nội bộ.");
                }
                parts.push(st);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Đường dẫn file không hợp lệ (chứa ký tự thoát thư mục repo).");
            }
        }
    }
    if parts.is_empty() {
        bail!("Đường dẫn file không hợp lệ.");
    }
    let normalized_rel = parts.join("/");
    let base = util::resolve_abs(&util::path_str(repo_root));
    let full = base.join(&normalized_rel);
    if !full.starts_with(&base) {
        bail!("Đường dẫn file nằm ngoài thư mục repo.");
    }
    // Verify canonicalized target (or nearest existing ancestor) cannot escape via symlinks.
    if let Ok(canon_base) = std::fs::canonicalize(&base) {
        let mut probe = full.as_path();
        while !probe.exists() {
            match probe.parent() {
                Some(p) => probe = p,
                None => break,
            }
        }
        if let Ok(canon_probe) = std::fs::canonicalize(probe) {
            if !canon_probe.starts_with(&canon_base) {
                bail!("Đường dẫn symlink nằm ngoài thư mục repo.");
            }
        }
    }
    Ok((full, normalized_rel))
}

/// Lists immediate children (folders first, then files) of a repo directory for lazy File Tree expansion.
/// Accepts a pre-cached `git_map` snapshot so expanding folders never spawns `git status` repeatedly.
pub fn list_repo_tree(repo_root: &Path, rel_dir: &str, git_map: &HashMap<String, String>) -> Result<Value> {
    if !repo_root.is_dir() {
        bail!("Thư mục repo không tồn tại.");
    }
    let (target_dir, norm_dir) = if rel_dir.trim().is_empty() || rel_dir.trim() == "." || rel_dir.trim() == "/" {
        (util::resolve_abs(&util::path_str(repo_root)), String::new())
    } else {
        resolve_repo_rel_path(repo_root, rel_dir)?
    };
    if !target_dir.is_dir() {
        bail!("Không tìm thấy thư mục: {norm_dir}");
    }

    let mut entries: Vec<(bool, String, Value)> = Vec::new();

    for entry in std::fs::read_dir(&target_dir)? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().to_string();
        if name.is_empty() {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        let is_dir = ft.is_dir();
        if is_dir && SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        let rel_path = if norm_dir.is_empty() {
            name.clone()
        } else {
            format!("{norm_dir}/{name}")
        };
        let git_status = if is_dir {
            let prefix = format!("{rel_path}/");
            if git_map.keys().any(|k| k.starts_with(&prefix)) {
                Some("modified".to_string())
            } else {
                None
            }
        } else {
            git_map.get(&rel_path).cloned()
        };
        let size_bytes = if is_dir {
            0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };
        entries.push((
            !is_dir, // false (dir) sorts before true (file)
            name.to_ascii_lowercase(),
            json!({
                "name": name,
                "relPath": rel_path,
                "isDir": is_dir,
                "sizeBytes": size_bytes,
                "gitStatus": git_status,
            }),
        ));
    }

    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let items: Vec<Value> = entries.into_iter().map(|(_, _, v)| v).collect();

    Ok(json!({
        "ok": true,
        "dir": norm_dir,
        "entries": items,
    }))
}

fn detect_language(rel: &str) -> &'static str {
    let ext = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "html" | "htm" | "svelte" | "vue" | "svg" | "xml" => "html",
        "css" | "scss" | "sass" | "less" => "css",
        "json" | "jsonc" => "json",
        "rs" => "rust",
        "md" | "markdown" => "markdown",
        _ => "text",
    }
}

pub fn read_repo_file(repo_root: &Path, rel: &str) -> Result<Value> {
    let empty = HashMap::new();
    read_repo_file_with_base(repo_root, rel, &empty)
}

/// Reads a file from `repo_root` along with its `Git HEAD` baseline (`headContent`) so
/// CodeMirror 6 can render live line-by-line Git diff gutters & instant inline diffs.
/// Zero extra `git` subprocesses for unmodified or untracked files!
pub fn read_repo_file_with_base(
    repo_root: &Path,
    rel: &str,
    git_map: &HashMap<String, String>,
) -> Result<Value> {
    let (full, norm_rel) = resolve_repo_rel_path(repo_root, rel)?;
    if !full.is_file() {
        bail!("Không tìm thấy file: {norm_rel}");
    }
    let meta = std::fs::metadata(&full)?;
    if meta.len() > MAX_READ_BYTES {
        bail!("File quá lớn (> 2MB) để mở trong Quick Editor. Hãy mở bằng IDE ngoài.");
    }
    let bytes = std::fs::read(&full)?;
    let is_git_repo = repo_root.join(".git").exists();
    let git_status = git_map.get(&norm_rel).cloned();
    let mtime_ms: Option<u64> = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);

    // Reject binary files cleanly (null byte in first 4KB)
    let probe_len = bytes.len().min(4096);
    if bytes[..probe_len].contains(&0) {
        return Ok(json!({
            "ok": true,
            "relPath": norm_rel,
            "binary": true,
            "sizeBytes": bytes.len(),
            "mtimeMs": mtime_ms,
            "content": "",
            "headContent": Value::Null,
            "gitStatus": git_status,
            "isGitRepo": is_git_repo,
            "lineCount": 0,
            "language": "binary",
        }));
    }
    let content = String::from_utf8_lossy(&bytes).to_string();
    let line_count = content.lines().count().max(1);

    let head_content: Option<String> = if !is_git_repo {
        None
    } else {
        match git_status.as_deref() {
            // Unmodified file: HEAD equals disk content with zero subprocess overhead
            None => Some(content.clone()),
            // Newly added / untracked file: HEAD is empty
            Some("untracked") | Some("added") => Some(String::new()),
            // Modified / renamed tracked file: fetch HEAD blob once (~5ms)
            Some(_) => {
                let spec = format!("HEAD:{norm_rel}");
                let mut cmd = Command::new("git");
                util::no_window(&mut cmd);
                match cmd
                    .args(["-c", "core.quotepath=false", "--literal-pathspecs", "show", &spec])
                    .current_dir(repo_root)
                    .env("PATH", util::augmented_path_env())
                    .output()
                {
                    Ok(o) if o.status.success() => Some(String::from_utf8_lossy(&o.stdout).to_string()),
                    _ => Some(String::new()),
                }
            }
        }
    };

    Ok(json!({
        "ok": true,
        "relPath": norm_rel,
        "binary": false,
        "sizeBytes": bytes.len(),
        "mtimeMs": mtime_ms,
        "content": content,
        "headContent": head_content,
        "gitStatus": git_status,
        "isGitRepo": is_git_repo,
        "lineCount": line_count,
        "language": detect_language(&norm_rel),
    }))
}

pub fn write_repo_file(repo_root: &Path, rel: &str, content: &str) -> Result<Value> {
    write_repo_file_checked(repo_root, rel, content, None, true)
}

pub fn write_repo_file_checked(
    repo_root: &Path,
    rel: &str,
    content: &str,
    expected_mtime_ms: Option<u64>,
    force: bool,
) -> Result<Value> {
    let (full, norm_rel) = resolve_repo_rel_path(repo_root, rel)?;
    if !force {
        if let Some(exp_ms) = expected_mtime_ms {
            if let Ok(meta) = std::fs::metadata(&full) {
                if let Ok(Ok(dur)) = meta.modified().map(|t| t.duration_since(std::time::UNIX_EPOCH)) {
                    let cur_ms = dur.as_millis() as u64;
                    if cur_ms != exp_ms {
                        bail!(
                            "CONFLICT: File `{norm_rel}` đã bị thay đổi bên ngoài (Agent/IDE). Hãy tải lại hoặc xác nhận Ghi đè."
                        );
                    }
                }
            }
        }
    }
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)?;
    }
    util::atomic_write_bytes(&full, content.as_bytes())?;
    let next_mtime_ms: Option<u64> = std::fs::metadata(&full)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    Ok(json!({
        "ok": true,
        "relPath": norm_rel,
        "sizeBytes": content.len(),
        "mtimeMs": next_mtime_ms,
        "lineCount": content.lines().count().max(1),
    }))
}

/// Safely reverts a single file in `repo_root` (`git restore --staged --worktree` for tracked, delete for untracked).
pub fn revert_repo_file(repo_root: &Path, rel: &str) -> Result<Value> {
    let (full, norm_rel) = resolve_repo_rel_path(repo_root, rel)?;

    let mut check_cmd = Command::new("git");
    util::no_window(&mut check_cmd);
    let tracked = check_cmd
        .args(["-c", "core.quotepath=false", "--literal-pathspecs", "ls-files", "--error-unmatch", "--", &norm_rel])
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if tracked {
        let mut unstage = Command::new("git");
        util::no_window(&mut unstage);
        let _ = unstage
            .args(["-c", "core.quotepath=false", "--literal-pathspecs", "reset", "HEAD", "--", &norm_rel])
            .current_dir(repo_root)
            .env("PATH", util::augmented_path_env())
            .output();

        let mut checkout = Command::new("git");
        util::no_window(&mut checkout);
        let out = checkout
            .args(["-c", "core.quotepath=false", "--literal-pathspecs", "checkout", "HEAD", "--", &norm_rel])
            .current_dir(repo_root)
            .env("PATH", util::augmented_path_env())
            .output()?;
        if !out.status.success() {
            bail!(
                "Không thể revert file `{norm_rel}`: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(json!({ "ok": true, "relPath": norm_rel, "action": "restored" }))
    } else if full.is_file() {
        std::fs::remove_file(&full)?;
        Ok(json!({ "ok": true, "relPath": norm_rel, "action": "deleted_untracked" }))
    } else {
        bail!("File `{norm_rel}` không còn tồn tại hoặc không thuộc Git.");
    }
}

/// Safely commits ONLY the explicitly selected repo-relative `paths` using `git commit --only`
/// so unselected dirty/staged files are never accidentally swept into the commit.
pub fn git_quick_commit(repo_root: &Path, paths: &[String], message: &str) -> Result<Value> {
    let msg = message.trim();
    if msg.is_empty() {
        bail!("Vui lòng nhập nội dung commit message.");
    }
    if paths.is_empty() {
        bail!("Chưa chọn file nào để commit.");
    }
    if !repo_root.join(".git").exists() {
        bail!("Thư mục hiện tại không phải Git repository.");
    }

    let mut clean_paths: Vec<String> = Vec::with_capacity(paths.len());
    for raw in paths {
        let (_, norm) = resolve_repo_rel_path(repo_root, raw)?;
        if !clean_paths.contains(&norm) {
            clean_paths.push(norm);
        }
    }

    // Stage the exact selected files (including deletions & untracked files)
    let mut add_cmd = Command::new("git");
    util::no_window(&mut add_cmd);
    let add_out = add_cmd
        .args(["-c", "core.quotepath=false", "--literal-pathspecs", "add", "-A", "--"])
        .args(&clean_paths)
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()?;
    if !add_out.status.success() {
        bail!(
            "Không thể stage file: {}",
            String::from_utf8_lossy(&add_out.stderr).trim()
        );
    }

    // Commit strictly `--only` the selected paths
    let mut commit_cmd = Command::new("git");
    util::no_window(&mut commit_cmd);
    let commit_out = commit_cmd
        .args(["-c", "core.quotepath=false", "--literal-pathspecs", "commit", "--only", "-m", msg, "--"])
        .args(&clean_paths)
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()?;
    if !commit_out.status.success() {
        let err = String::from_utf8_lossy(&commit_out.stderr).trim().to_string();
        let out_s = String::from_utf8_lossy(&commit_out.stdout).trim().to_string();
        bail!(
            "Commit thất bại: {}",
            if err.is_empty() { out_s } else { err }
        );
    }

    let mut rev_cmd = Command::new("git");
    util::no_window(&mut rev_cmd);
    let short_hash = rev_cmd
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    Ok(json!({
        "ok": true,
        "commitHash": short_hash,
        "committedCount": clean_paths.len(),
        "files": clean_paths,
        "message": msg,
    }))
}

// ============================================================================
// Cross-Platform Real PTY Terminal Manager (`portable-pty`)
// ============================================================================

struct TerminalSession {
    term_id: String,
    cwd: String,
    shell_name: String,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    child: Arc<Mutex<Box<dyn portable_pty::Child + Send + Sync>>>,
    scrollback: Arc<Mutex<VecDeque<u8>>>,
    alive: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
pub struct TerminalManager {
    sessions: Mutex<HashMap<String, TerminalSession>>,
}

impl TerminalManager {
    pub fn list(&self) -> Vec<Value> {
        let Ok(map) = self.sessions.lock() else {
            return Vec::new();
        };
        let mut items: Vec<Value> = map
            .values()
            .map(|s| {
                json!({
                    "termId": s.term_id,
                    "cwd": s.cwd,
                    "shell": s.shell_name,
                    "alive": s.alive.load(std::sync::atomic::Ordering::Relaxed),
                })
            })
            .collect();
        items.sort_by(|a, b| a["termId"].as_str().cmp(&b["termId"].as_str()));
        items
    }

    pub fn open_or_attach(
        &self,
        state: &Arc<AppState>,
        term_id: &str,
        cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> Result<Value> {
        let safe_id = term_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect::<String>();
        let tid = if safe_id.is_empty() { "term-1".to_string() } else { safe_id };

        // Reuse existing alive session & return scrollback snapshot
        {
            let map = self.sessions.lock().map_err(|_| anyhow!("Terminal lock poisoned"))?;
            if let Some(existing) = map.get(&tid) {
                if existing.alive.load(std::sync::atomic::Ordering::Relaxed) {
                    let hist: Vec<u8> = existing
                        .scrollback
                        .lock()
                        .map(|q| q.iter().copied().collect())
                        .unwrap_or_default();
                    let hist_b64 = base64::engine::general_purpose::STANDARD.encode(hist);
                    return Ok(json!({
                        "ok": true,
                        "termId": tid,
                        "cwd": existing.cwd,
                        "shell": existing.shell_name,
                        "reused": true,
                        "scrollbackB64": hist_b64,
                    }));
                }
            }
        }

        let pty_system = native_pty_system();
        let pair = pty_system.openpty(PtySize {
            rows: rows.clamp(6, 120),
            cols: cols.clamp(20, 320),
            pixel_width: 0,
            pixel_height: 0,
        })?;

        #[cfg(unix)]
        let (shell_bin, shell_args): (String, Vec<&str>) = {
            let sh = std::env::var("SHELL")
                .ok()
                .filter(|s| !s.trim().is_empty() && Path::new(s).exists())
                .unwrap_or_else(|| "/bin/zsh".to_string());
            (sh, vec!["-l"])
        };
        #[cfg(windows)]
        let (shell_bin, shell_args): (String, Vec<&str>) = ("powershell.exe".to_string(), vec![]);

        let shell_name = Path::new(&shell_bin)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| shell_bin.clone());

        let mut cmd = CommandBuilder::new(&shell_bin);
        for a in shell_args {
            cmd.arg(a);
        }
        let eff_cwd = if cwd.is_dir() {
            cwd.to_path_buf()
        } else {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
        };
        cmd.cwd(&eff_cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("PATH", util::augmented_path_env());

        let child = pair.slave.spawn_command(cmd)?;
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;

        let scrollback = Arc::new(Mutex::new(VecDeque::<u8>::with_capacity(RING_BUF_CAP)));
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));

        let read_state = state.clone();
        let read_tid = tid.clone();
        let read_buf = scrollback.clone();
        let read_alive = alive.clone();

        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            let mut pending: Vec<u8> = Vec::with_capacity(16 * 1024);
            let mut last_flush = std::time::Instant::now();
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let slice = &chunk[..n];
                        if let Ok(mut q) = read_buf.lock() {
                            for &b in slice {
                                if q.len() >= RING_BUF_CAP {
                                    q.pop_front();
                                }
                                q.push_back(b);
                            }
                        }
                        pending.extend_from_slice(slice);
                        // Coalesce bursty output up to 16KB or flush immediately for interactive keystrokes (>= 10ms or small read)
                        if n < chunk.len() || pending.len() >= 16 * 1024 || last_flush.elapsed() >= std::time::Duration::from_millis(10) {
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&pending);
                            pending.clear();
                            last_flush = std::time::Instant::now();
                            read_state.broadcast_terminal(
                                "terminal-data",
                                json!({
                                    "termId": read_tid,
                                    "dataB64": b64,
                                }),
                            );
                        }
                    }
                }
            }
            if !pending.is_empty() {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&pending);
                read_state.broadcast_terminal(
                    "terminal-data",
                    json!({
                        "termId": read_tid,
                        "dataB64": b64,
                    }),
                );
            }
            read_alive.store(false, std::sync::atomic::Ordering::Relaxed);
            read_state.broadcast_terminal("terminal-exit", json!({ "termId": read_tid }));
        });

        let cwd_str = util::path_str(&eff_cwd);
        let session = TerminalSession {
            term_id: tid.clone(),
            cwd: cwd_str.clone(),
            shell_name: shell_name.clone(),
            writer: Arc::new(Mutex::new(writer)),
            master: Arc::new(Mutex::new(pair.master)),
            child: Arc::new(Mutex::new(child)),
            scrollback,
            alive,
        };

        if let Ok(mut map) = self.sessions.lock() {
            map.insert(tid.clone(), session);
        }

        Ok(json!({
            "ok": true,
            "termId": tid,
            "cwd": cwd_str,
            "shell": shell_name,
            "reused": false,
            "scrollbackB64": "",
        }))
    }

    pub fn write(&self, term_id: &str, data: &str) -> Result<bool> {
        let writer_arc = {
            let map = self.sessions.lock().map_err(|_| anyhow!("Terminal lock poisoned"))?;
            map.get(term_id).map(|s| s.writer.clone())
        };
        let Some(w_arc) = writer_arc else {
            return Ok(false);
        };
        let mut w = w_arc.lock().map_err(|_| anyhow!("Terminal writer poisoned"))?;
        w.write_all(data.as_bytes())?;
        w.flush()?;
        Ok(true)
    }

    pub fn resize(&self, term_id: &str, cols: u16, rows: u16) -> Result<bool> {
        let master_arc = {
            let map = self.sessions.lock().map_err(|_| anyhow!("Terminal lock poisoned"))?;
            map.get(term_id).map(|s| s.master.clone())
        };
        let Some(m_arc) = master_arc else {
            return Ok(false);
        };
        let m = m_arc.lock().map_err(|_| anyhow!("Terminal master poisoned"))?;
        m.resize(PtySize {
            rows: rows.clamp(6, 120),
            cols: cols.clamp(20, 320),
            pixel_width: 0,
            pixel_height: 0,
        })?;
        Ok(true)
    }

    pub fn kill(&self, term_id: &str) -> bool {
        let removed = self.sessions.lock().ok().and_then(|mut m| m.remove(term_id));
        if let Some(s) = removed {
            s.alive.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Ok(mut c) = s.child.lock() {
                if let Some(pid) = c.process_id() {
                    terminate_pty_process_group(pid);
                }
                let _ = c.kill();
            }
            return true;
        }
        false
    }

    pub fn shutdown_all(&self) {
        if let Ok(mut map) = self.sessions.lock() {
            for (_, s) in map.drain() {
                s.alive.store(false, std::sync::atomic::Ordering::Relaxed);
                if let Ok(mut c) = s.child.lock() {
                    if let Some(pid) = c.process_id() {
                        terminate_pty_process_group(pid);
                    }
                    let _ = c.kill();
                }
            }
        }
    }
}

fn terminate_pty_process_group(pid: u32) {
    #[cfg(unix)]
    {
        let pgid = format!("-{pid}");
        let _ = std::process::Command::new("kill").args(["-TERM", &pgid]).status();
        let _ = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).status();
    }
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("taskkill");
        util::no_window(&mut cmd);
        let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_file_crud_blocks_traversal_and_reverts_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();

        // Reject traversal & .git
        assert!(resolve_repo_rel_path(repo, "../secret.txt").is_err());
        assert!(resolve_repo_rel_path(repo, ".git/config").is_err());

        // Write & read file
        write_repo_file(repo, "src/demo.ts", "export const x = 1;\n").unwrap();
        let read = read_repo_file(repo, "src/demo.ts").unwrap();
        assert_eq!(read["content"], "export const x = 1;\n");
        assert_eq!(read["language"], "typescript");

        // List tree
        let empty_git = HashMap::new();
        let root_tree = list_repo_tree(repo, "", &empty_git).unwrap();
        let entries = root_tree["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["name"], "src");
        assert_eq!(entries[0]["isDir"], true);

        // Init git, commit, modify, revert
        Command::new("git").args(["init"]).current_dir(repo).output().unwrap();
        Command::new("git").args(["config", "user.email", "t@k.dev"]).current_dir(repo).output().unwrap();
        Command::new("git").args(["config", "user.name", "K"]).current_dir(repo).output().unwrap();
        Command::new("git").args(["config", "core.autocrlf", "false"]).current_dir(repo).output().unwrap();
        Command::new("git").args(["add", "."]).current_dir(repo).output().unwrap();
        Command::new("git").args(["commit", "-m", "init"]).current_dir(repo).output().unwrap();

        write_repo_file(repo, "src/demo.ts", "export const x = 999;\n").unwrap();
        let mut st_map = HashMap::new();
        st_map.insert("src/demo.ts".to_string(), "modified".to_string());
        let with_head = read_repo_file_with_base(repo, "src/demo.ts", &st_map).unwrap();
        assert_eq!(with_head["headContent"], "export const x = 1;\n");
        assert_eq!(with_head["content"], "export const x = 999;\n");

        // Selective quick commit only commits chosen file, leaving sibling dirty
        write_repo_file(repo, "src/other.ts", "export const y = 2;\n").unwrap();
        let cmt = git_quick_commit(repo, &["src/demo.ts".to_string()], "feat: update x").unwrap();
        assert_eq!(cmt["committedCount"], 1);
        assert!(!cmt["commitHash"].as_str().unwrap().is_empty());
        // `src/other.ts` must still be untracked, NOT swept into commit
        let after_st = crate::repo_index::compute_git_status_map(repo);
        assert_eq!(after_st.get("src/other.ts").map(String::as_str), Some("untracked"));
        assert!(!after_st.contains_key("src/demo.ts"));

        // Modify again & revert
        write_repo_file(repo, "src/demo.ts", "export const x = 777;\n").unwrap();
        let rev = revert_repo_file(repo, "src/demo.ts").unwrap();
        assert_eq!(rev["action"], "restored");
        let after = read_repo_file(repo, "src/demo.ts").unwrap();
        assert_eq!(after["content"], "export const x = 999;\n");
    }
}
