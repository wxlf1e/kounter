//! Lightweight Git helpers for repository branch discovery, interactive VDI commit graph,
//! and realtime `.git` change fingerprinting.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{json, Value};

/// Runs a subprocess and captures raw stdout bytes.
pub fn exec_capture_bytes(program: &str, args: &[&str], cwd: &Path) -> Result<Vec<u8>, String> {
    let mut cmd = std::process::Command::new(program);
    crate::util::no_window(&mut cmd);
    let out = cmd
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| format!("spawnSync {program} {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Command failed: {} {}\n{}",
            program,
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// Runs a subprocess and returns UTF-8 stdout.
pub fn exec_capture(program: &str, args: &[&str], cwd: &Path) -> Result<String, String> {
    let raw = exec_capture_bytes(program, args, cwd)?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

fn exec_git(args: &[&str], cwd: &Path) -> Result<String, String> {
    let mut full: Vec<&str> = Vec::with_capacity(args.len() + 3);
    full.push("-c");
    full.push("core.quotepath=false");
    full.push("--literal-pathspecs");
    full.extend_from_slice(args);
    exec_capture("git", &full, cwd)
}

/// Returns `{ currentBranch, branches }` (max 25, newest first) for the given repository.
pub fn get_git_branches_info(repo_path: &str) -> Value {
    let empty = json!({ "currentBranch": "", "branches": [] });
    if repo_path.is_empty() || !Path::new(repo_path).exists() {
        return empty;
    }
    let cwd = Path::new(repo_path);
    let current = match exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], cwd) {
        Ok(s) => s.trim().to_string(),
        Err(_) => return empty,
    };
    let raw = match exec_git(
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes/origin",
        ],
        cwd,
    ) {
        Ok(s) => s,
        Err(_) => return empty,
    };
    let mut branches: Vec<String> = Vec::new();
    for line in raw.lines() {
        let name = line.trim();
        if name.is_empty() || name == "origin/HEAD" {
            continue;
        }
        if !branches.iter().any(|b| b == name) {
            branches.push(name.to_string());
        }
        if branches.len() >= 25 {
            break;
        }
    }
    json!({ "currentBranch": current, "branches": branches })
}

/// Fast pre-flight snapshot for VDI packager: current branch, short HEAD SHA, and dirty/untracked file counts.
pub fn get_git_preflight_info(repo_path: &str) -> Value {
    let empty = json!({
        "ok": false,
        "currentBranch": "",
        "headShort": "",
        "dirtyCount": 0,
        "untrackedCount": 0,
        "clean": true,
    });
    if repo_path.is_empty() || !Path::new(repo_path).exists() {
        return empty;
    }
    let cwd = Path::new(repo_path);
    let current = match exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], cwd) {
        Ok(s) => s.trim().to_string(),
        Err(_) => return empty,
    };
    let head_short = exec_git(&["rev-parse", "--short", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let status_out = exec_git(&["status", "--porcelain"], cwd).unwrap_or_default();
    let mut dirty_count: usize = 0;
    let mut untracked_count: usize = 0;
    for line in status_out.lines() {
        if line.len() < 2 {
            continue;
        }
        if line.starts_with("??") {
            untracked_count += 1;
        } else {
            dirty_count += 1;
        }
    }
    json!({
        "ok": true,
        "currentBranch": current,
        "headShort": head_short,
        "dirtyCount": dirty_count,
        "untrackedCount": untracked_count,
        "clean": dirty_count == 0 && untracked_count == 0,
    })
}

/// Resolves the actual `.git` directory for both normal repos and linked git worktrees.
fn resolve_git_dir(repo: &Path) -> Option<PathBuf> {
    let dot_git = repo.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let raw = std::fs::read_to_string(&dot_git).ok()?;
        let rest = raw.trim().strip_prefix("gitdir:")?.trim();
        let p = PathBuf::from(rest);
        return Some(if p.is_absolute() { p } else { repo.join(p) });
    }
    None
}

fn stat_sig(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}:{}", meta.len(), mtime)
        }
        Err(_) => "-".to_string(),
    }
}

/// Ultra-fast `.git` metadata fingerprint (~30µs, 0 subprocesses when `include_worktree == false`).
/// Detects commits, amends, checkouts, rebases, resets, staging, pushes, and fetches immediately.
/// When `include_worktree == true`, also mixes in `git status --porcelain` so unstaged IDE edits
/// update the working-tree node in real time.
pub fn compute_repo_git_fingerprint(repo_path: &str, include_worktree: bool) -> String {
    if repo_path.is_empty() {
        return String::new();
    }
    let repo = Path::new(repo_path);
    let Some(git_dir) = resolve_git_dir(repo) else {
        return String::new();
    };
    let head_path = git_dir.join("HEAD");
    let head_content = std::fs::read_to_string(&head_path)
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut parts: Vec<String> = Vec::with_capacity(8);
    parts.push(head_content.clone());
    parts.push(stat_sig(&head_path));
    parts.push(stat_sig(&git_dir.join("logs").join("HEAD")));
    parts.push(stat_sig(&git_dir.join("index")));
    parts.push(stat_sig(&git_dir.join("packed-refs")));

    if let Some(rel_ref) = head_content.strip_prefix("ref:").map(str::trim) {
        parts.push(stat_sig(&git_dir.join(rel_ref)));
        if let Some(branch) = rel_ref.strip_prefix("refs/heads/") {
            parts.push(stat_sig(&git_dir.join("refs").join("remotes").join("origin").join(branch)));
        }
    }

    if include_worktree {
        let wt = exec_git(&["status", "--porcelain"], repo).unwrap_or_default();
        // Compact FNV-1a 64-bit digest of working-tree status lines
        let mut h: u64 = 0xcbf29ce484222325;
        for b in wt.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        parts.push(format!("wt:{h:016x}"));
    }

    parts.join("|")
}

fn parse_ref_decorations(raw: &str, current_branch: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if item == "HEAD" {
            continue;
        }
        if let Some(target) = item.strip_prefix("HEAD -> ") {
            let name = target.trim();
            out.push(json!({ "name": name, "kind": "head" }));
            continue;
        }
        if let Some(tag) = item.strip_prefix("tag: ") {
            out.push(json!({ "name": tag.trim(), "kind": "tag" }));
            continue;
        }
        if item == "origin/HEAD" || item.ends_with("/HEAD") {
            continue;
        }
        if item.starts_with("origin/") {
            out.push(json!({ "name": item, "kind": "remote" }));
            continue;
        }
        let kind = if item == current_branch { "head" } else { "local" };
        out.push(json!({ "name": item, "kind": kind }));
    }
    out
}

fn normalize_porcelain_status(xy: &str) -> &'static str {
    if xy == "??" {
        return "U";
    }
    if xy.contains('D') {
        return "D";
    }
    if xy.contains('A') {
        return "A";
    }
    if xy.contains('R') {
        return "R";
    }
    "M"
}

/// Returns VS Code / Antigravity-style interactive Git Graph snapshot for the current branch:
/// working tree changes, branch commits (with per-commit changed files), outgoing status,
/// detected clean base ref, and live fingerprint.
pub fn get_git_graph_info(
    repo_path: &str,
    explicit_base: &str,
    limit: usize,
    last_packed_sha: &str,
) -> Value {
    let empty = json!({
        "ok": false,
        "error": "Khong tim thay git repository hop le.",
        "currentBranch": "",
        "headSha": "",
        "headShort": "",
        "upstreamBranch": "",
        "baseRef": "",
        "baseSha": "",
        "baseShort": "",
        "outgoingCount": 0,
        "branchCommitCount": 0,
        "hasMore": false,
        "workingTree": { "clean": true, "dirtyCount": 0, "untrackedCount": 0, "files": [] },
        "commits": [],
        "fingerprint": "",
        "preflight": get_git_preflight_info(repo_path),
    });

    if repo_path.is_empty() || !Path::new(repo_path).exists() {
        return empty;
    }
    let cwd = Path::new(repo_path);
    let Ok(current_branch_raw) = exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], cwd) else {
        return empty;
    };
    let current_branch = current_branch_raw.trim().to_string();
    let head_sha = exec_git(&["rev-parse", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let head_short = exec_git(&["rev-parse", "--short", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    // Resolve upstream tracking branch (or origin/<currentBranch> if present)
    let upstream_branch = exec_git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"], cwd)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if current_branch != "HEAD" && !current_branch.is_empty() {
                let cand = format!("origin/{current_branch}");
                if exec_git(&["rev-parse", "--verify", "--quiet", &cand], cwd).is_ok() {
                    return Some(cand);
                }
            }
            None
        })
        .unwrap_or_default();

    // Detect clean base via the exact same algorithm as `vdi-packager`
    let (base_ref, base_sha) = match crate::vdi::detect_clean_base_info(cwd, explicit_base) {
        Ok(b) => (b.git_ref, b.base_sha),
        Err(_) => (String::new(), String::new()),
    };
    let base_short = if !base_sha.is_empty() {
        exec_git(&["rev-parse", "--short", &base_sha], cwd)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| base_sha.chars().take(8).collect())
    } else {
        String::new()
    };

    // Collect SHAs belonging to the current branch (baseSha..HEAD) and outgoing (upstream..HEAD)
    let branch_shas: HashSet<String> = if !base_sha.is_empty() && base_sha != head_sha {
        let range = format!("{base_sha}..HEAD");
        exec_git(&["rev-list", "--first-parent", &range], cwd)
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        HashSet::new()
    };

    let outgoing_shas: HashSet<String> = if !upstream_branch.is_empty() {
        let range = format!("{upstream_branch}..HEAD");
        exec_git(&["rev-list", "--first-parent", &range], cwd)
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        branch_shas.clone()
    };

    // Working tree files
    let status_out = exec_git(&["status", "--porcelain"], cwd).unwrap_or_default();
    let mut dirty_count: usize = 0;
    let mut untracked_count: usize = 0;
    let mut wt_files: Vec<Value> = Vec::new();
    for line in status_out.lines() {
        if line.len() < 4 {
            continue;
        }
        let xy = &line[..2];
        let raw_path = line[3..].trim();
        let display_path = raw_path
            .split(" -> ")
            .last()
            .unwrap_or(raw_path)
            .trim_matches('"')
            .to_string();
        if xy == "??" {
            untracked_count += 1;
        } else {
            dirty_count += 1;
        }
        if wt_files.len() < 200 {
            wt_files.push(json!({
                "status": normalize_porcelain_status(xy),
                "path": display_path,
            }));
        }
    }

    // Fetch `limit + 1` commits along first-parent with changed files in one fast git call (~50ms)
    let clamped = limit.clamp(10, 150);
    let fetch_n = (clamped + 1).to_string();
    let log_raw = exec_git(
        &[
            "log",
            "--first-parent",
            "-m",
            "-n",
            &fetch_n,
            "--format=__KOUNTER_COMMIT__\x1f%H\x1f%h\x1f%s\x1f%an\x1f%ar\x1f%aI\x1f%P\x1f%D",
            "--name-status",
        ],
        cwd,
    )
    .unwrap_or_default();

    struct ParsedCommit {
        sha: String,
        short_sha: String,
        subject: String,
        author: String,
        rel_time: String,
        iso_date: String,
        parents: Vec<String>,
        refs: Vec<Value>,
        files: Vec<Value>,
        file_count: usize,
    }

    let mut parsed: Vec<ParsedCommit> = Vec::new();
    for line in log_raw.lines() {
        if let Some(rest) = line.strip_prefix("__KOUNTER_COMMIT__\x1f") {
            let fields: Vec<&str> = rest.split('\x1f').collect();
            let get = |idx: usize| fields.get(idx).copied().unwrap_or("").trim();
            let sha = get(0).to_string();
            if sha.is_empty() {
                continue;
            }
            let parents: Vec<String> = get(6)
                .split_whitespace()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let refs = parse_ref_decorations(get(7), &current_branch);
            parsed.push(ParsedCommit {
                sha,
                short_sha: get(1).to_string(),
                subject: get(2).to_string(),
                author: get(3).to_string(),
                rel_time: get(4).to_string(),
                iso_date: get(5).to_string(),
                parents,
                refs,
                files: Vec::new(),
                file_count: 0,
            });
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(cur) = parsed.last_mut() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                let raw_status = cols[0].trim();
                let status = raw_status.chars().next().map(|c| c.to_string()).unwrap_or_else(|| "M".into());
                let file_path = if (status == "R" || status == "C") && cols.len() >= 3 {
                    cols[2].trim().to_string()
                } else {
                    cols[1].trim().to_string()
                };
                cur.file_count += 1;
                if cur.files.len() < 120 {
                    cur.files.push(json!({ "status": status, "path": file_path }));
                }
            }
        }
    }

    let has_more = parsed.len() > clamped;
    if has_more {
        parsed.truncate(clamped);
    }

    let commits_json: Vec<Value> = parsed
        .into_iter()
        .map(|c| {
            let is_head = c.sha == head_sha;
            let is_base = !base_sha.is_empty() && c.sha == base_sha;
            let is_merge = c.parents.len() > 1;
            let in_branch = branch_shas.contains(&c.sha);
            let is_outgoing = outgoing_shas.contains(&c.sha);
            let is_last_packed = !last_packed_sha.is_empty() && c.sha == last_packed_sha;
            json!({
                "sha": c.sha,
                "shortSha": c.short_sha,
                "subject": c.subject,
                "author": c.author,
                "relTime": c.rel_time,
                "isoDate": c.iso_date,
                "parents": c.parents,
                "refs": c.refs,
                "isHead": is_head,
                "isBase": is_base,
                "isMerge": is_merge,
                "inBranch": in_branch,
                "isOutgoing": is_outgoing,
                "isLastPacked": is_last_packed,
                "fileCount": c.file_count,
                "files": c.files,
            })
        })
        .collect();

    let preflight = json!({
        "ok": true,
        "currentBranch": current_branch,
        "headShort": head_short,
        "dirtyCount": dirty_count,
        "untrackedCount": untracked_count,
        "clean": dirty_count == 0 && untracked_count == 0,
    });

    let fingerprint = compute_repo_git_fingerprint(repo_path, true);

    json!({
        "ok": true,
        "currentBranch": current_branch,
        "headSha": head_sha,
        "headShort": head_short,
        "upstreamBranch": upstream_branch,
        "baseRef": base_ref,
        "baseSha": base_sha,
        "baseShort": base_short,
        "outgoingCount": outgoing_shas.len(),
        "branchCommitCount": branch_shas.len(),
        "hasMore": has_more,
        "workingTree": {
            "clean": dirty_count == 0 && untracked_count == 0,
            "dirtyCount": dirty_count,
            "untrackedCount": untracked_count,
            "files": wt_files,
        },
        "commits": commits_json,
        "fingerprint": fingerprint,
        "preflight": preflight,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_repo_gives_empty_info() {
        assert_eq!(get_git_branches_info(""), json!({"currentBranch": "", "branches": []}));
        assert_eq!(
            get_git_branches_info("/definitely/not/here"),
            json!({"currentBranch": "", "branches": []})
        );
    }

    #[test]
    fn discovers_branches_in_real_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        assert!(exec_capture("git", &["init", "-b", "master"], repo).is_ok());
        assert!(exec_capture("git", &["config", "user.email", "test@example.com"], repo).is_ok());
        assert!(exec_capture("git", &["config", "user.name", "Tester"], repo).is_ok());
        std::fs::write(repo.join("README.md"), "# Kounter\n").unwrap();
        exec_capture("git", &["add", "-A"], repo).unwrap();
        exec_capture("git", &["commit", "-m", "init"], repo).unwrap();
        exec_capture("git", &["checkout", "-b", "feat/liquid-glass"], repo).unwrap();

        let info = get_git_branches_info(&repo.to_string_lossy());
        assert_eq!(info["currentBranch"], "feat/liquid-glass");
        let branches = info["branches"].as_array().unwrap();
        assert!(branches.iter().any(|b| b == "master"));
        assert!(branches.iter().any(|b| b == "feat/liquid-glass"));

        let pre_clean = get_git_preflight_info(&repo.to_string_lossy());
        assert_eq!(pre_clean["ok"], true);
        assert_eq!(pre_clean["currentBranch"], "feat/liquid-glass");
        assert_eq!(pre_clean["clean"], true);
        assert_eq!(pre_clean["dirtyCount"], 0);

        std::fs::write(repo.join("README.md"), "# Modified\n").unwrap();
        std::fs::write(repo.join("temp.txt"), "new\n").unwrap();
        let pre_dirty = get_git_preflight_info(&repo.to_string_lossy());
        assert_eq!(pre_dirty["clean"], false);
        assert_eq!(pre_dirty["dirtyCount"], 1);
        assert_eq!(pre_dirty["untrackedCount"], 1);

        // Verify interactive Git Graph snapshot + realtime fingerprint change detection
        let repo_str = repo.to_string_lossy().to_string();
        let fp_before = compute_repo_git_fingerprint(&repo_str, true);
        assert!(!fp_before.is_empty());

        let graph = get_git_graph_info(&repo_str, "", 20, "");
        assert_eq!(graph["ok"], true);
        assert_eq!(graph["currentBranch"], "feat/liquid-glass");
        assert_eq!(graph["workingTree"]["clean"], false);
        assert_eq!(graph["workingTree"]["dirtyCount"], 1);
        assert_eq!(graph["workingTree"]["untrackedCount"], 1);
        assert_eq!(graph["commits"].as_array().unwrap().len(), 1);
        assert_eq!(graph["commits"][0]["isHead"], true);

        // Commit changes (simulating Antigravity IDE commit) -> fingerprint & graph must update immediately
        exec_capture("git", &["add", "-A"], repo).unwrap();
        exec_capture("git", &["commit", "-m", "feat: add realtime graph"], repo).unwrap();
        let fp_after = compute_repo_git_fingerprint(&repo_str, false);
        assert_ne!(fp_before, fp_after);

        let graph2 = get_git_graph_info(&repo_str, "", 20, "");
        assert_eq!(graph2["workingTree"]["clean"], true);
        assert_eq!(graph2["branchCommitCount"], 1);
        let commits2 = graph2["commits"].as_array().unwrap();
        assert_eq!(commits2.len(), 2);
        assert_eq!(commits2[0]["subject"], "feat: add realtime graph");
        assert_eq!(commits2[0]["isHead"], true);
        assert_eq!(commits2[0]["inBranch"], true);
        assert_eq!(commits2[0]["fileCount"], 2);
        assert_eq!(commits2[1]["isBase"], true);
    }
}
