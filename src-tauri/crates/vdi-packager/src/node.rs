//! Running the embedded VDI engine with the system Node.js binary
//! (replacement for the legacy in-process `vm.runInNewContext` sandbox).

use anyhow::{anyhow, bail, Context, Result};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Self-deleting temporary directory (equivalent of `fs.mkdtempSync` + `fs.rmSync`).
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        for _ in 0..100 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("{prefix}{}-{nanos:x}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(TempDir(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).with_context(|| format!("mkdtemp {}", dir.display())),
            }
        }
        bail!("Cannot create temporary directory with prefix {prefix}")
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn is_executable_file(p: &Path) -> bool {
    p.is_file()
}

fn node_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["node.exe", "node"]
    } else {
        &["node"]
    }
}

/// Locate the `node` binary: `$VDI_NODE_BIN`, then `$PATH`, then common install
/// locations (GUI apps on macOS often get a minimal `PATH`).
pub fn find_node() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VDI_NODE_BIN") {
        let p = PathBuf::from(p);
        if is_executable_file(&p) {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in node_names() {
                let cand = dir.join(name);
                if is_executable_file(&cand) {
                    return Some(cand);
                }
            }
        }
    }
    let mut cands: Vec<PathBuf> = vec![
        PathBuf::from("/opt/homebrew/bin/node"),
        PathBuf::from("/usr/local/bin/node"),
        PathBuf::from("/usr/bin/node"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        cands.push(home.join(".volta/bin/node"));
        let nvm = home.join(".nvm/versions/node");
        if let Ok(rd) = std::fs::read_dir(nvm) {
            let mut versions: Vec<(Vec<u64>, PathBuf)> = rd
                .flatten()
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let ver = name
                        .trim_start_matches('v')
                        .split('.')
                        .map(|x| x.parse::<u64>().unwrap_or(0))
                        .collect::<Vec<_>>();
                    (ver, e.path().join("bin/node"))
                })
                .collect();
            versions.sort();
            cands.extend(versions.into_iter().rev().map(|(_, p)| p));
        }
    }
    cands.into_iter().find(|p| is_executable_file(p))
}

fn payload_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)\$payloadB64 = @'\r?\n(.*?)\r?\n'@").expect("regex"))
}

fn engine_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)\$engineJs = @'\r?\n(.*?)\r?\n'@").expect("regex"))
}

/// Port of `runEngineInSandbox(psText, sandboxDir)`: extracts the payload and the
/// engine from a generated PS1 and runs it with Node.js (cwd = `sandbox_dir`,
/// `VDI_SKIP_PREFLIGHT=1`). Returns the combined console output.
pub fn run_engine_in_sandbox(ps_text: &str, sandbox_dir: &Path) -> Result<String> {
    let b64 = payload_re().captures(ps_text).and_then(|c| c.get(1));
    let eng = engine_re().captures(ps_text).and_then(|c| c.get(1));
    let (Some(b64), Some(eng)) = (b64, eng) else {
        bail!("Cannot parse payloadB64 or engineJs from generated PS1.");
    };
    let node = find_node().ok_or_else(|| {
        anyhow!(
            "Khong tim thay Node.js (`node`). VDI self-test can Node.js de chay engine: hay cai Node.js \
             (https://nodejs.org) va dam bao lenh `node` co trong PATH, hoac dat bien moi truong VDI_NODE_BIN."
        )
    })?;
    let work = TempDir::new("vdi-sim-")?;
    let b64_path = work.path().join("payload.b64");
    let eng_path = work.path().join("engine.cjs");
    std::fs::write(&b64_path, b64.as_str().as_bytes())?;
    std::fs::write(&eng_path, eng.as_str().as_bytes())?;
    let mut cmd = Command::new(&node);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .arg(&eng_path)
        .arg(&b64_path)
        .current_dir(sandbox_dir)
        .env("VDI_SKIP_PREFLIGHT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .with_context(|| format!("Không chạy được Node.js ({})", node.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        // Surface the thrown engine error message (e.g. "[SAFETY ABORT] ...").
        let thrown = stderr
            .lines()
            .find_map(|l| l.trim().strip_prefix("Error: ").map(str::to_string));
        if let Some(msg) = thrown {
            bail!("{msg}");
        }
        let code = out
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".into());
        bail!("Engine exited with code {code}\n{}{}", stdout, stderr.trim());
    }
    let mut logs = stdout.trim_end_matches('\n').to_string();
    let err = stderr.trim_end_matches('\n');
    if !err.is_empty() {
        if !logs.is_empty() {
            logs.push('\n');
        }
        logs.push_str(err);
    }
    Ok(logs)
}
