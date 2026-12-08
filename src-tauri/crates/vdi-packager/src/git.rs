//! Thin wrapper around the `git` CLI (port of `gitRun` / `refExists` / `shortSha`).

use anyhow::{bail, Result};
use std::path::Path;
use std::process::{Command, Stdio};

/// `gitRun(repo, args)` -> raw stdout bytes; errors like the JS version.
pub fn run(repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .arg("-C")
        .arg(repo)
        .arg("-c")
        .arg("core.quotepath=false")
        .arg("--literal-pathspecs")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => bail!("git {} failed: {}", args.join(" "), e),
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if stderr.is_empty() {
            format!("Lệnh git thất bại: git -C {} {}", repo.display(), args.join(" "))
        } else {
            stderr
        };
        bail!("git {} failed: {}", args.join(" "), msg);
    }
    Ok(out.stdout)
}

/// `gitRun(..., { allowFail: true })` with buffer encoding.
pub fn try_run(repo: &Path, args: &[&str]) -> Option<Vec<u8>> {
    run(repo, args).ok()
}

/// `gitRun(..., { encoding: 'utf8' })`.
pub fn run_str(repo: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&run(repo, args)?).into_owned())
}

/// `gitRun(..., { encoding: 'utf8', allowFail: true })`.
pub fn try_str(repo: &Path, args: &[&str]) -> Option<String> {
    try_run(repo, args).map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn ref_exists(repo: &Path, r: &str) -> bool {
    try_str(repo, &["rev-parse", "--verify", "--quiet", r])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

pub fn short_sha(repo: &Path, r: &str) -> String {
    try_str(repo, &["rev-parse", "--short", r])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| r.to_string())
}

/// `readGitBlob(repo, ref, relPath)`.
pub fn read_blob(repo: &Path, r: &str, rel: &str) -> Option<Vec<u8>> {
    let spec = format!("{r}:{rel}");
    try_run(repo, &["show", &spec])
}
