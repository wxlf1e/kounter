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
            "Lệnh thất bại: {} {}\n{}",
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

/// `git stash` must NOT run with `--literal-pathspecs`: git then silently skips untracked files on
/// `stash push -u` (they would leak onto the target branch) and fails to restore them on `stash pop`.
fn exec_git_stash(args: &[&str], cwd: &Path) -> Result<String, String> {
    let mut full: Vec<&str> = Vec::with_capacity(args.len() + 3);
    full.push("-c");
    full.push("core.quotepath=false");
    full.push("stash");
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

/// Single-pass `.git` metadata & optional working-tree fingerprint so the watcher never stats `.git` twice.
pub fn compute_repo_git_fingerprints(repo_path: &str, include_worktree: bool) -> (String, String) {
    if repo_path.is_empty() {
        return (String::new(), String::new());
    }
    let repo = Path::new(repo_path);
    let Some(git_dir) = resolve_git_dir(repo) else {
        return (String::new(), String::new());
    };
    let head_path = git_dir.join("HEAD");
    let head_content = std::fs::read_to_string(&head_path)
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut parts: Vec<String> = Vec::with_capacity(9);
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

    let meta_fp = parts.join("|");
    if !include_worktree {
        return (meta_fp, String::new());
    }

    let wt = exec_git(&["status", "--porcelain"], repo).unwrap_or_default();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in wt.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let full_fp = format!("{meta_fp}|wt:{h:016x}");
    (meta_fp, full_fp)
}

/// Ultra-fast `.git` metadata fingerprint (~30µs, 0 subprocesses when `include_worktree == false`).
pub fn compute_repo_git_fingerprint(repo_path: &str, include_worktree: bool) -> String {
    let (meta_fp, full_fp) = compute_repo_git_fingerprints(repo_path, include_worktree);
    if include_worktree { full_fp } else { meta_fp }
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
const RASTER_IMAGE_EXTS: &[&str] = &[".png", ".jpg", ".jpeg", ".webp", ".gif", ".ico", ".bmp"];

fn is_raster_image_path(path: &str) -> bool {
    let lower = path.trim().to_ascii_lowercase();
    RASTER_IMAGE_EXTS.iter().any(|ext| lower.ends_with(ext))
}

fn raster_file_size_bytes(repo: &Path, status: &str, rel_path: &str) -> Option<u64> {
    if status.eq_ignore_ascii_case("D") || !is_raster_image_path(rel_path) {
        return None;
    }
    let clean = rel_path.trim_start_matches("./");
    if clean.is_empty() {
        return None;
    }
    std::fs::metadata(repo.join(clean)).ok().map(|m| m.len())
}

/// Returns the active branch name (`HEAD` if detached, or empty on invalid repos).
pub fn current_branch_name(repo_path: &str) -> String {
    if repo_path.is_empty() || !Path::new(repo_path).exists() {
        return String::new();
    }
    exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], Path::new(repo_path))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Returns true if `sha` is an existing commit reachable from current `HEAD`.
pub fn is_ancestor_of_head(repo_path: &str, sha: &str) -> bool {
    let clean_sha = sha.trim();
    if repo_path.is_empty() || clean_sha.is_empty() || !Path::new(repo_path).exists() {
        return false;
    }
    exec_git(&["merge-base", "--is-ancestor", clean_sha, "HEAD"], Path::new(repo_path)).is_ok()
}

/// Resolves the newest commit among `selected_commits` along `--first-parent HEAD`
/// so per-branch VDI checkpoints only advance to what was actually packed.
pub fn resolve_newest_selected_commit(
    repo_path: &str,
    selected_commits: &[String],
    include_working_tree: bool,
) -> String {
    if repo_path.is_empty() || !Path::new(repo_path).exists() {
        return String::new();
    }
    let cwd = Path::new(repo_path);
    let head = exec_git(&["rev-parse", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if head.is_empty() {
        return String::new();
    }
    if include_working_tree
        || selected_commits.is_empty()
        || selected_commits.iter().any(|s| s.trim() == head)
    {
        return head;
    }
    let picked: HashSet<&str> = selected_commits.iter().map(|s| s.trim()).collect();
    if let Ok(log_out) = exec_git(&["rev-list", "--first-parent", "-n", "150", "HEAD"], cwd) {
        for line in log_out.lines() {
            let sha = line.trim();
            if picked.contains(sha) {
                return sha.to_string();
            }
        }
    }
    selected_commits
        .first()
        .map(|s| s.trim().to_string())
        .unwrap_or(head)
}

/// Fast interactive Git graph snapshot for the VDI commit tree picker.
pub fn get_git_graph_info(
    repo_path: &str,
    explicit_base: &str,
    limit: usize,
    last_packed_sha: &str,
) -> Value {
    get_git_graph_info_with_meta(repo_path, explicit_base, limit, last_packed_sha, "")
}

/// Computes the next contiguous checkpoint `(head_sha, updated_packed_shas)` after a VDI pack.
/// - Packing Working Tree alone (`selected_commits.is_empty()`) NEVER advances `headSha`!
/// - Cherry-picking a newer commit while leaving older commits unpacked records the SHA in `packed_shas`
///   without advancing `headSha` past the unpacked commits.
pub fn resolve_contiguous_checkpoint(
    repo_path: &str,
    prev_head_sha: &str,
    explicit_base: &str,
    already_packed: &[String],
    selected_commits: &[String],
) -> (String, Vec<String>) {
    let mut packed_order: Vec<String> = Vec::new();
    let mut packed_set: HashSet<String> = HashSet::new();
    for s in already_packed.iter().chain(selected_commits.iter()) {
        let clean = s.trim();
        if !clean.is_empty() && packed_set.insert(clean.to_string()) {
            packed_order.push(clean.to_string());
        }
    }
    if packed_order.len() > 200 {
        let start = packed_order.len() - 200;
        packed_order = packed_order.split_off(start);
        packed_set = packed_order.iter().cloned().collect();
    }
    if repo_path.is_empty() || !Path::new(repo_path).exists() || selected_commits.is_empty() {
        return (prev_head_sha.to_string(), packed_order);
    }

    let cwd = Path::new(repo_path);
    let base_ref = if !prev_head_sha.trim().is_empty() && is_ancestor_of_head(repo_path, prev_head_sha.trim()) {
        prev_head_sha.trim().to_string()
    } else {
        match crate::vdi::detect_clean_base_info(cwd, explicit_base) {
            Ok(b) => b.base_sha,
            Err(_) => String::new(),
        }
    };

    let rev_range = if base_ref.is_empty() {
        "HEAD".to_string()
    } else {
        format!("{base_ref}..HEAD")
    };
    let mut next_head = prev_head_sha.to_string();
    if let Ok(log_out) = exec_git(&["rev-list", "--first-parent", "--reverse", "-n", "200", &rev_range], cwd) {
        for line in log_out.lines() {
            let sha = line.trim();
            if sha.is_empty() {
                continue;
            }
            if packed_set.contains(sha) {
                next_head = sha.to_string();
            } else {
                break;
            }
        }
    }
    (next_head, packed_order)
}

/// Interactive Git graph snapshot including per-branch checkpoint timestamp & raster image sizes.
pub fn get_git_graph_info_with_meta(
    repo_path: &str,
    explicit_base: &str,
    limit: usize,
    last_packed_sha: &str,
    last_packed_at: &str,
) -> Value {
    get_git_graph_info_with_checkpoint(repo_path, explicit_base, limit, last_packed_sha, last_packed_at, &[])
}

pub fn get_git_graph_info_with_checkpoint(
    repo_path: &str,
    explicit_base: &str,
    limit: usize,
    last_packed_sha: &str,
    last_packed_at: &str,
    packed_shas: &[String],
) -> Value {
    let empty = || {
        json!({
            "ok": false,
            "error": "Không tìm thấy git repository hợp lệ.",
            "currentBranch": "",
            "headSha": "",
            "headShort": "",
            "upstreamBranch": "",
            "baseRef": "",
            "baseSha": "",
            "baseShort": "",
            "lastPackedSha": "",
            "lastPackedAt": "",
            "outgoingCount": 0,
            "branchCommitCount": 0,
            "hasMore": false,
            "workingTree": { "clean": true, "dirtyCount": 0, "untrackedCount": 0, "files": [] },
            "commits": [],
            "fingerprint": "",
            "preflight": {
                "ok": false,
                "currentBranch": "",
                "headShort": "",
                "dirtyCount": 0,
                "untrackedCount": 0,
                "clean": true,
            },
        })
    };

    if repo_path.is_empty() || !Path::new(repo_path).exists() {
        return empty();
    }
    let cwd = Path::new(repo_path);
    let Ok(current_branch_raw) = exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], cwd) else {
        return empty();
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
            let norm_status = normalize_porcelain_status(xy);
            let mut file_obj = json!({
                "status": norm_status,
                "path": display_path,
            });
            if let Some(sz) = raster_file_size_bytes(cwd, &norm_status, &display_path) {
                file_obj["sizeBytes"] = json!(sz);
            }
            wt_files.push(file_obj);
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
                    let mut file_obj = json!({ "status": status, "path": file_path });
                    if let Some(sz) = raster_file_size_bytes(cwd, &status, &file_path) {
                        file_obj["sizeBytes"] = json!(sz);
                    }
                    cur.files.push(file_obj);
                }
            }
        }
    }

    let has_more = parsed.len() > clamped;
    if has_more {
        parsed.truncate(clamped);
    }

    let packed_set: HashSet<&str> = packed_shas.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    let commits_json: Vec<Value> = parsed
        .into_iter()
        .map(|c| {
            let is_head = c.sha == head_sha;
            let is_base = !base_sha.is_empty() && c.sha == base_sha;
            let is_merge = c.parents.len() > 1;
            let in_branch = branch_shas.contains(&c.sha);
            let is_outgoing = outgoing_shas.contains(&c.sha);
            let is_last_packed = !last_packed_sha.is_empty() && c.sha == last_packed_sha;
            let is_packed = packed_set.contains(c.sha.as_str());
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
                "isPacked": is_packed,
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

    let (meta_fp, _) = compute_repo_git_fingerprints(repo_path, false);
    let mut wt_hash: u64 = 0xcbf29ce484222325;
    for b in status_out.as_bytes() {
        wt_hash ^= *b as u64;
        wt_hash = wt_hash.wrapping_mul(0x100000001b3);
    }
    let fingerprint = if meta_fp.is_empty() {
        String::new()
    } else {
        format!("{meta_fp}|wt:{wt_hash:016x}")
    };

    json!({
        "ok": true,
        "currentBranch": current_branch,
        "headSha": head_sha,
        "headShort": head_short,
        "upstreamBranch": upstream_branch,
        "baseRef": base_ref,
        "baseSha": base_sha,
        "baseShort": base_short,
        "lastPackedSha": last_packed_sha,
        "lastPackedAt": last_packed_at,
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

/// Validates a git branch name safely in pure Rust, blocking flag injection (`-foo`) and illegal ref chars.
pub fn validate_branch_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Tên nhánh không được để trống.".to_string());
    }
    if name.len() > 180 {
        return Err("Tên nhánh quá dài (tối đa 180 ký tự).".to_string());
    }
    if name.starts_with('-') || name.starts_with('/') || name.ends_with('/') || name.ends_with('.') || name.ends_with(".lock") {
        return Err(format!("Tên nhánh không hợp lệ: {name}"));
    }
    if name.contains("..") || name.contains("@{") || name.contains("//") || name == "@" {
        return Err(format!("Tên nhánh không hợp lệ: {name}"));
    }
    for ch in name.chars() {
        if ch.is_control() || matches!(ch, ' ' | '\t' | '~' | '^' | ':' | '?' | '*' | '[' | '\\') {
            return Err(format!("Tên nhánh chứa ký tự không hợp lệ: {name}"));
        }
    }
    Ok(name.to_string())
}

fn parse_numstat_map(raw: &str) -> std::collections::HashMap<String, (usize, usize)> {
    let mut map = std::collections::HashMap::new();
    for line in raw.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(add_s) = parts.next() else { continue };
        let Some(del_s) = parts.next() else { continue };
        let Some(path_s) = parts.next() else { continue };
        let add = add_s.trim().parse::<usize>().unwrap_or(0);
        let del = del_s.trim().parse::<usize>().unwrap_or(0);
        let clean = path_s.trim().trim_matches('"').to_string();
        if !clean.is_empty() {
            map.insert(clean, (add, del));
        }
    }
    map
}

fn find_auto_stash_for_branch(cwd: &Path, branch: &str) -> Option<(String, String)> {
    if branch.is_empty() || branch == "(detached)" || branch == "HEAD" {
        return None;
    }
    let needle = format!("kounter:auto:{branch}");
    let suffix = format!(": {needle}");
    let raw = exec_git(&["stash", "list", "--format=%gd\x1f%gs"], cwd).ok()?;
    for line in raw.lines() {
        let Some((ref_name, msg)) = line.split_once('\x1f') else {
            continue;
        };
        let trimmed = msg.trim();
        if trimmed == needle || trimmed.ends_with(&suffix) {
            return Some((ref_name.trim().to_string(), trimmed.to_string()));
        }
    }
    None
}

/// Global always-on Git workspace status: current branch, ahead/behind, all modified/untracked files
/// (catching even a single space), `whitespaceOnly` detection via `diff` vs `diff -w`, branches list,
/// and any Kounter auto-stash waiting to be restored for the active branch.
pub fn get_git_workspace_status(repo_path: &str) -> Value {
    let empty = json!({
        "ok": true,
        "isGitRepo": false,
        "repoPath": repo_path,
        "currentBranch": "",
        "detached": false,
        "headShort": "",
        "upstream": "",
        "ahead": 0,
        "behind": 0,
        "clean": true,
        "dirtyCount": 0,
        "whitespaceOnlyCount": 0,
        "files": [],
        "branches": [],
        "autoStashForBranch": Value::Null,
    });
    if repo_path.trim().is_empty() || !Path::new(repo_path).is_dir() {
        return empty;
    }
    let cwd = Path::new(repo_path);
    let Ok(porcelain) = exec_git(&["status", "--porcelain=v2", "--branch"], cwd) else {
        return empty;
    };

    let mut current_branch = String::new();
    let mut head_short = String::new();
    let mut upstream = String::new();
    let mut ahead: usize = 0;
    let mut behind: usize = 0;
    let mut detached = false;

    #[derive(Clone)]
    struct FileEntry {
        path: String,
        status: String,
        staged: bool,
        unstaged: bool,
        untracked: bool,
    }
    let mut parsed_files: Vec<FileEntry> = Vec::new();
    let mut has_unstaged_tracked = false;
    let mut has_staged_tracked = false;

    for line in porcelain.lines() {
        if let Some(rest) = line.strip_prefix("# branch.oid ") {
            let oid = rest.trim();
            if oid != "(initial)" {
                head_short = oid.chars().take(7).collect();
            }
        } else if let Some(rest) = line.strip_prefix("# branch.head ") {
            let h = rest.trim();
            if h == "(detached)" {
                detached = true;
                current_branch = if head_short.is_empty() { "HEAD".into() } else { format!("detached@{head_short}") };
            } else {
                current_branch = h.to_string();
            }
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            upstream = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            for tok in rest.split_whitespace() {
                if let Some(a) = tok.strip_prefix('+') {
                    ahead = a.parse::<usize>().unwrap_or(0);
                } else if let Some(b) = tok.strip_prefix('-') {
                    behind = b.parse::<usize>().unwrap_or(0);
                }
            }
        } else if let Some(rest) = line.strip_prefix("1 ") {
            // Ordinary changed entry: `1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>`
            let parts: Vec<&str> = rest.splitn(8, ' ').collect();
            if parts.len() == 8 {
                let xy = parts[0];
                let x = xy.chars().next().unwrap_or('.');
                let y = xy.chars().nth(1).unwrap_or('.');
                let staged = x != '.';
                let unstaged = y != '.';
                if staged {
                    has_staged_tracked = true;
                }
                if unstaged {
                    has_unstaged_tracked = true;
                }
                let st = if x == 'D' || y == 'D' {
                    "D"
                } else if x == 'A' {
                    "A"
                } else {
                    "M"
                };
                parsed_files.push(FileEntry {
                    path: parts[7].trim().to_string(),
                    status: st.to_string(),
                    staged,
                    unstaged,
                    untracked: false,
                });
            }
        } else if let Some(rest) = line.strip_prefix("2 ") {
            // Renamed/copied entry: path is tab-separated `<new>\t<old>` at field 9
            let parts: Vec<&str> = rest.splitn(9, ' ').collect();
            if parts.len() == 9 {
                let xy = parts[0];
                let x = xy.chars().next().unwrap_or('.');
                let y = xy.chars().nth(1).unwrap_or('.');
                let new_path = parts[8].split('\t').next().unwrap_or(parts[8]).trim().to_string();
                let staged = x != '.';
                let unstaged = y != '.';
                if staged {
                    has_staged_tracked = true;
                }
                if unstaged {
                    has_unstaged_tracked = true;
                }
                parsed_files.push(FileEntry {
                    path: new_path,
                    status: "R".to_string(),
                    staged,
                    unstaged,
                    untracked: false,
                });
            }
        } else if let Some(rest) = line.strip_prefix("u ") {
            // Unmerged conflict entry
            let parts: Vec<&str> = rest.splitn(10, ' ').collect();
            if parts.len() == 10 {
                parsed_files.push(FileEntry {
                    path: parts[9].trim().to_string(),
                    status: "U".to_string(),
                    staged: false,
                    unstaged: true,
                    untracked: false,
                });
            }
        } else if let Some(rest) = line.strip_prefix("? ") {
            let p = rest.trim().to_string();
            if !p.is_empty() {
                parsed_files.push(FileEntry {
                    path: p,
                    status: "?".to_string(),
                    staged: false,
                    unstaged: false,
                    untracked: true,
                });
            }
        }
    }

    let unstaged_raw = if has_unstaged_tracked {
        parse_numstat_map(&exec_git(&["diff", "--numstat"], cwd).unwrap_or_default())
    } else {
        std::collections::HashMap::new()
    };
    let unstaged_nowsp = if has_unstaged_tracked {
        parse_numstat_map(&exec_git(&["diff", "-w", "--numstat"], cwd).unwrap_or_default())
    } else {
        std::collections::HashMap::new()
    };
    let staged_raw = if has_staged_tracked {
        parse_numstat_map(&exec_git(&["diff", "--cached", "--numstat"], cwd).unwrap_or_default())
    } else {
        std::collections::HashMap::new()
    };
    let staged_nowsp = if has_staged_tracked {
        parse_numstat_map(&exec_git(&["diff", "--cached", "-w", "--numstat"], cwd).unwrap_or_default())
    } else {
        std::collections::HashMap::new()
    };

    let mut whitespace_only_count: usize = 0;
    let files_json: Vec<Value> = parsed_files
        .iter()
        .take(250)
        .map(|f| {
            let (ua, ud) = unstaged_raw.get(&f.path).copied().unwrap_or((0, 0));
            let (sa, sd) = staged_raw.get(&f.path).copied().unwrap_or((0, 0));
            let (unwa, unwd) = unstaged_nowsp.get(&f.path).copied().unwrap_or((0, 0));
            let (snwa, snwd) = staged_nowsp.get(&f.path).copied().unwrap_or((0, 0));
            let total_add = ua + sa;
            let total_del = ud + sd;
            let total_nowsp = unwa + unwd + snwa + snwd;
            let ws_only = !f.untracked
                && f.status == "M"
                && (total_add + total_del) > 0
                && total_nowsp == 0;
            if ws_only {
                whitespace_only_count += 1;
            }
            json!({
                "path": f.path,
                "status": f.status,
                "staged": f.staged,
                "unstaged": f.unstaged,
                "untracked": f.untracked,
                "additions": total_add,
                "deletions": total_del,
                "whitespaceOnly": ws_only,
            })
        })
        .collect();

    // Branch list (local first, then remote origin branches, newest committerdate first)
    let mut branches_json: Vec<Value> = Vec::new();
    let mut seen_b: HashSet<String> = HashSet::new();
    if let Ok(raw_b) = exec_git(
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)\x1f%(refname)\x1f%(objectname:short)\x1f%(committerdate:relative)",
            "refs/heads",
            "refs/remotes/origin",
        ],
        cwd,
    ) {
        for line in raw_b.lines() {
            let parts: Vec<&str> = line.split('\x1f').collect();
            if parts.len() < 4 {
                continue;
            }
            let name = parts[0].trim();
            let full_ref = parts[1].trim();
            if name.is_empty() || name == "origin/HEAD" || name == "origin" {
                continue;
            }
            if !seen_b.insert(name.to_string()) {
                continue;
            }
            let is_remote = full_ref.starts_with("refs/remotes/");
            branches_json.push(json!({
                "name": name,
                "isRemote": is_remote,
                "isCurrent": !is_remote && name == current_branch,
                "headShort": parts[2].trim(),
                "relTime": parts[3].trim(),
            }));
            if branches_json.len() >= 60 {
                break;
            }
        }
    }

    let auto_stash = find_auto_stash_for_branch(cwd, &current_branch)
        .map(|(r, m)| json!({ "ref": r, "message": m }))
        .unwrap_or(Value::Null);

    json!({
        "ok": true,
        "isGitRepo": true,
        "repoPath": repo_path,
        "currentBranch": current_branch,
        "detached": detached,
        "headShort": head_short,
        "upstream": upstream,
        "ahead": ahead,
        "behind": behind,
        "clean": parsed_files.is_empty(),
        "dirtyCount": parsed_files.len(),
        "whitespaceOnlyCount": whitespace_only_count,
        "files": files_json,
        "branches": branches_json,
        "autoStashForBranch": auto_stash,
    })
}

/// Safely switches or creates a Git branch with explicit dirty-tree handling:
/// `dirty_strategy`: `"block"` (default), `"auto-stash"` (`kounter:auto:<from>`), or `"carry"`.
pub fn switch_git_branch(
    repo_path: &str,
    target_branch: &str,
    create_new: bool,
    base_ref: Option<&str>,
    dirty_strategy: &str,
) -> Result<Value, String> {
    if repo_path.trim().is_empty() || !Path::new(repo_path).is_dir() {
        return Err("Thư mục Repo không tồn tại.".to_string());
    }
    let clean_target = validate_branch_name(target_branch)?;
    let cwd = Path::new(repo_path);
    let from_branch = exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .map_err(|e| format!("Không thể đọc nhánh hiện tại: {e}"))?;

    if !create_new && clean_target == from_branch {
        let head_sha = exec_git(&["rev-parse", "--short", "HEAD"], cwd)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        return Ok(json!({
            "ok": true,
            "switched": false,
            "fromBranch": from_branch,
            "toBranch": clean_target,
            "headSha": head_sha,
            "stashedFrom": false,
            "hasAutoStash": false,
            "autoStashRef": Value::Null,
        }));
    }

    let status_out = exec_git(&["status", "--porcelain"], cwd).unwrap_or_default();
    let is_dirty = status_out.lines().any(|l| !l.trim().is_empty());
    let mut stashed_from = false;

    if is_dirty {
        match dirty_strategy {
            "auto-stash" => {
                let msg = format!("kounter:auto:{from_branch}");
                exec_git_stash(&["push", "-u", "-m", &msg], cwd)
                    .map_err(|e| format!("Không thể tự động stash thay đổi hiện tại: {e}"))?;
                stashed_from = true;
            }
            "carry" => {
                // Allow git checkout to carry compatible uncommitted changes
            }
            _ => {
                let dirty_cnt = status_out.lines().filter(|l| !l.trim().is_empty()).count();
                return Ok(json!({
                    "ok": true,
                    "switched": false,
                    "needsDirtyAction": true,
                    "dirtyCount": dirty_cnt,
                    "fromBranch": from_branch,
                    "targetBranch": clean_target,
                    "message": format!("Đang có {dirty_cnt} file thay đổi chưa commit trên nhánh {from_branch}. Hãy chọn Tự động Stash, Mang sang nhánh mới, hoặc Hủy."),
                }));
            }
        }
    }

    let checkout_res = if create_new {
        if let Some(base) = base_ref.map(str::trim).filter(|s| !s.is_empty()) {
            let valid_base = validate_branch_name(base)?;
            exec_git(&["checkout", "-b", &clean_target, &valid_base], cwd)
        } else {
            exec_git(&["checkout", "-b", &clean_target], cwd)
        }
    } else if let Some(local_name) = clean_target.strip_prefix("origin/") {
        let local_ref = format!("refs/heads/{local_name}");
        if exec_git(&["show-ref", "--verify", "--quiet", &local_ref], cwd).is_ok() {
            exec_git(&["checkout", local_name], cwd)
        } else {
            exec_git(&["checkout", "--track", &clean_target], cwd)
        }
    } else {
        exec_git(&["checkout", &clean_target], cwd)
    };

    if let Err(err) = checkout_res {
        // If we auto-stashed right before a failed checkout, pop the stash back so the user loses nothing!
        if stashed_from {
            if let Err(pop_err) = exec_git_stash(&["pop"], cwd) {
                return Err(format!(
                    "Không thể chuyển sang nhánh {clean_target}: {err}. Khôi phục stash tự động cũng gặp lỗi (thay đổi của bạn vẫn nằm trong git stash): {pop_err}"
                ));
            }
        }
        return Err(format!("Không thể chuyển sang nhánh {clean_target}: {err}"));
    }

    let to_branch = exec_git(&["rev-parse", "--abbrev-ref", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| clean_target.clone());
    let head_sha = exec_git(&["rev-parse", "--short", "HEAD"], cwd)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let auto_stash = find_auto_stash_for_branch(cwd, &to_branch);

    Ok(json!({
        "ok": true,
        "switched": true,
        "fromBranch": from_branch,
        "toBranch": to_branch,
        "headSha": head_sha,
        "stashedFrom": stashed_from,
        "hasAutoStash": auto_stash.is_some(),
        "autoStashRef": auto_stash.as_ref().map(|(r, _)| json!(r)).unwrap_or(Value::Null),
        "autoStashMessage": auto_stash.as_ref().map(|(_, m)| json!(m)).unwrap_or(Value::Null),
    }))
}

/// Pops a validated `stash@{N}` entry back onto the active branch.
pub fn pop_git_stash(repo_path: &str, stash_ref: &str) -> Result<Value, String> {
    if repo_path.trim().is_empty() || !Path::new(repo_path).is_dir() {
        return Err("Thư mục Repo không tồn tại.".to_string());
    }
    let trimmed = stash_ref.trim();
    let valid_ref = trimmed
        .strip_prefix("stash@{")
        .and_then(|s| s.strip_suffix('}'))
        .map(|num| !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false);
    if !valid_ref {
        return Err(format!("Tham chiếu stash không hợp lệ: {trimmed}"));
    }
    let cwd = Path::new(repo_path);
    exec_git_stash(&["pop", trimmed], cwd)
        .map_err(|e| format!("Không thể khôi phục {trimmed} (có thể bị xung đột): {e}"))?;
    Ok(json!({ "ok": true, "popped": trimmed }))
}

/// Discards all unstaged tracked files whose changes are purely whitespace (e.g. accidental space edits).
pub fn discard_whitespace_only_files(repo_path: &str) -> Result<Value, String> {
    if repo_path.trim().is_empty() || !Path::new(repo_path).is_dir() {
        return Err("Thư mục Repo không tồn tại.".to_string());
    }
    let cwd = Path::new(repo_path);
    let raw = parse_numstat_map(&exec_git(&["diff", "--numstat"], cwd).unwrap_or_default());
    let nowsp = parse_numstat_map(&exec_git(&["diff", "-w", "--numstat"], cwd).unwrap_or_default());
    let mut targets: Vec<String> = raw
        .iter()
        .filter_map(|(path, (a, d))| {
            if (*a + *d) == 0 {
                return None;
            }
            let (na, nd) = nowsp.get(path).copied().unwrap_or((0, 0));
            if na + nd == 0 {
                Some(path.clone())
            } else {
                None
            }
        })
        .collect();
    targets.sort();
    if targets.is_empty() {
        return Ok(json!({ "ok": true, "discarded": [], "count": 0 }));
    }
    let mut args: Vec<&str> = Vec::with_capacity(targets.len() + 2);
    args.push("checkout");
    args.push("--");
    for t in &targets {
        args.push(t.as_str());
    }
    exec_git(&args, cwd).map_err(|e| format!("Không thể hoàn tác file chỉ đổi khoảng trắng: {e}"))?;
    Ok(json!({ "ok": true, "discarded": targets, "count": targets.len() }))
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
        assert!(exec_capture("git", &["config", "core.autocrlf", "false"], repo).is_ok());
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

    fn init_guard_repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        exec_capture("git", &["init", "-b", "master"], repo).unwrap();
        exec_capture("git", &["config", "user.email", "test@example.com"], repo).unwrap();
        exec_capture("git", &["config", "user.name", "Tester"], repo).unwrap();
        exec_capture("git", &["config", "core.autocrlf", "false"], repo).unwrap();
        std::fs::write(repo.join("app.ts"), "export const a = 1;\nexport const b = 2;\n").unwrap();
        std::fs::write(repo.join("lib.ts"), "export const lib = true;\n").unwrap();
        exec_capture("git", &["add", "-A"], repo).unwrap();
        exec_capture("git", &["commit", "-m", "init"], repo).unwrap();
        tmp
    }

    #[test]
    fn validate_branch_name_accepts_valid_and_rejects_injection() {
        assert_eq!(validate_branch_name("  feat/oa/v2 ").unwrap(), "feat/oa/v2");
        assert!(validate_branch_name("release-1.2.3").is_ok());
        for bad in [
            "", "   ", "--force", "-b", "a..b", "a b", "x@{1}", "@", "feat/", "/feat", "a//b", "a.lock", "a.",
            "a~1", "a^", "a:b", "a?", "a*", "a[b", "a\\b", "a\tb",
        ] {
            assert!(validate_branch_name(bad).is_err(), "should reject {bad:?}");
        }
        assert!(validate_branch_name(&"x".repeat(181)).is_err());
    }

    #[test]
    fn workspace_status_flags_single_space_edit_as_whitespace_only() {
        let tmp = init_guard_repo();
        let repo = tmp.path().to_string_lossy().to_string();

        let clean = get_git_workspace_status(&repo);
        assert_eq!(clean["isGitRepo"], true);
        assert_eq!(clean["clean"], true);
        assert_eq!(clean["currentBranch"], "master");

        // Danger case: a single trailing space must NEVER be invisible
        std::fs::write(tmp.path().join("app.ts"), "export const a = 1; \nexport const b = 2;\n").unwrap();
        let ws = get_git_workspace_status(&repo);
        assert_eq!(ws["clean"], false);
        assert_eq!(ws["dirtyCount"], 1);
        assert_eq!(ws["whitespaceOnlyCount"], 1);
        assert_eq!(ws["files"][0]["path"], "app.ts");
        assert_eq!(ws["files"][0]["whitespaceOnly"], true);

        // Real code edit on another file is NOT whitespace-only
        std::fs::write(tmp.path().join("lib.ts"), "export const lib = false;\n").unwrap();
        let mixed = get_git_workspace_status(&repo);
        assert_eq!(mixed["dirtyCount"], 2);
        assert_eq!(mixed["whitespaceOnlyCount"], 1);
        let lib = mixed["files"].as_array().unwrap().iter().find(|f| f["path"] == "lib.ts").unwrap();
        assert_eq!(lib["whitespaceOnly"], false);

        // Discard only touches the whitespace-only file
        let res = discard_whitespace_only_files(&repo).unwrap();
        assert_eq!(res["count"], 1);
        assert_eq!(res["discarded"][0], "app.ts");
        let after = get_git_workspace_status(&repo);
        assert_eq!(after["dirtyCount"], 1);
        assert_eq!(after["files"][0]["path"], "lib.ts");
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("lib.ts")).unwrap(),
            "export const lib = false;\n"
        );

        // Nothing whitespace-only left -> no-op
        assert_eq!(discard_whitespace_only_files(&repo).unwrap()["count"], 0);
    }

    #[test]
    fn workspace_status_handles_missing_and_non_git_dirs() {
        assert_eq!(get_git_workspace_status("")["isGitRepo"], false);
        assert_eq!(get_git_workspace_status("/definitely/not/here")["isGitRepo"], false);
        let plain = tempfile::tempdir().unwrap();
        let st = get_git_workspace_status(&plain.path().to_string_lossy());
        assert_eq!(st["isGitRepo"], false);
        assert_eq!(st["clean"], true);
    }

    #[test]
    fn switch_branch_blocks_dirty_then_auto_stashes_and_restores() {
        let tmp = init_guard_repo();
        let repo = tmp.path().to_string_lossy().to_string();
        exec_capture("git", &["branch", "feat/x"], tmp.path()).unwrap();

        // Same branch -> no-op
        let same = switch_git_branch(&repo, "master", false, None, "block").unwrap();
        assert_eq!(same["switched"], false);

        // Invalid name -> rejected before touching git
        assert!(switch_git_branch(&repo, "--orphan", false, None, "block").is_err());
        // Missing repo
        assert!(switch_git_branch("", "feat/x", false, None, "block").is_err());

        // Dirty + block -> asks the user, does not switch
        std::fs::write(tmp.path().join("app.ts"), "export const a = 99;\n").unwrap();
        std::fs::write(tmp.path().join("new.ts"), "untracked\n").unwrap();
        let blocked = switch_git_branch(&repo, "feat/x", false, None, "block").unwrap();
        assert_eq!(blocked["needsDirtyAction"], true);
        assert_eq!(blocked["dirtyCount"], 2);
        assert_eq!(get_git_workspace_status(&repo)["currentBranch"], "master");

        // auto-stash -> clean switch, untracked files stashed too
        let sw = switch_git_branch(&repo, "feat/x", false, None, "auto-stash").unwrap();
        assert_eq!(sw["switched"], true);
        assert_eq!(sw["stashedFrom"], true);
        assert_eq!(sw["toBranch"], "feat/x");
        let on_x = get_git_workspace_status(&repo);
        assert_eq!(on_x["clean"], true, "unexpected dirty files: {}", on_x["files"]);
        assert!(!tmp.path().join("new.ts").exists());

        // Back to master -> auto-stash is offered for restore
        let back = switch_git_branch(&repo, "master", false, None, "block").unwrap();
        assert_eq!(back["hasAutoStash"], true);
        let stash_ref = back["autoStashRef"].as_str().unwrap().to_string();
        assert!(pop_git_stash(&repo, "stash@{abc}").is_err());
        assert!(pop_git_stash(&repo, "HEAD; rm -rf /").is_err());
        pop_git_stash(&repo, &stash_ref).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.path().join("app.ts")).unwrap(), "export const a = 99;\n");
        assert!(tmp.path().join("new.ts").exists());
        assert!(get_git_workspace_status(&repo)["autoStashForBranch"].is_null());
    }

    #[test]
    fn switch_branch_creates_new_and_rolls_back_on_failure() {
        let tmp = init_guard_repo();
        let repo = tmp.path().to_string_lossy().to_string();

        let created = switch_git_branch(&repo, "feat/new-ui", true, Some("master"), "block").unwrap();
        assert_eq!(created["switched"], true);
        assert_eq!(created["toBranch"], "feat/new-ui");

        // Checkout of a missing branch fails, and the auto-stash is restored so nothing is lost
        std::fs::write(tmp.path().join("lib.ts"), "export const lib = 'keep';\n").unwrap();
        let err = switch_git_branch(&repo, "does-not-exist", false, None, "auto-stash");
        assert!(err.is_err());
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("lib.ts")).unwrap(),
            "export const lib = 'keep';\n"
        );
        let st = get_git_workspace_status(&repo);
        assert_eq!(st["currentBranch"], "feat/new-ui");
        assert_eq!(st["dirtyCount"], 1);
    }

    #[test]
    fn graph_meta_includes_image_size_and_resolves_newest_selected_commit() {
        let tmp = init_guard_repo();
        let repo = tmp.path();
        let repo_str = repo.to_string_lossy().to_string();

        exec_capture("git", &["checkout", "-b", "feat/vdi-meta"], repo).unwrap();
        let c1_bytes = [0x89u8, 0x50, 0x4E, 0x47, 1, 2, 3, 4];
        std::fs::write(repo.join("hero.png"), c1_bytes).unwrap();
        exec_capture("git", &["add", "-A"], repo).unwrap();
        exec_capture("git", &["commit", "-m", "feat: add png"], repo).unwrap();
        let sha1 = exec_git(&["rev-parse", "HEAD"], repo).unwrap().trim().to_string();

        std::fs::write(repo.join("lib.ts"), "export const lib = 'v2';\n").unwrap();
        exec_capture("git", &["add", "-A"], repo).unwrap();
        exec_capture("git", &["commit", "-m", "chore: update lib"], repo).unwrap();
        let sha2 = exec_git(&["rev-parse", "HEAD"], repo).unwrap().trim().to_string();

        // When only older commit `sha1` is packed, resolve_newest_selected_commit returns `sha1`, NOT HEAD (`sha2`).
        assert_eq!(
            resolve_newest_selected_commit(&repo_str, std::slice::from_ref(&sha1), false),
            sha1
        );
        assert_eq!(
            resolve_newest_selected_commit(&repo_str, std::slice::from_ref(&sha1), true),
            sha2
        );

        let graph = get_git_graph_info_with_meta(&repo_str, "", 20, &sha1, "2026-12-06T10:00:00Z");
        assert_eq!(graph["lastPackedSha"], sha1);
        assert_eq!(graph["lastPackedAt"], "2026-12-06T10:00:00Z");
        let commits = graph["commits"].as_array().unwrap();
        let png_commit = commits.iter().find(|c| c["sha"] == sha1).unwrap();
        assert_eq!(png_commit["isLastPacked"], true);
        let png_file = png_commit["files"].as_array().unwrap().iter().find(|f| f["path"] == "hero.png").unwrap();
        assert_eq!(png_file["sizeBytes"], c1_bytes.len() as u64);
    }
}
