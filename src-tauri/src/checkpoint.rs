//! Non-destructive Prompt Checkpoints & Time-Travel Revert engine (Antigravity-style).
//!
//! Captures exact pre-prompt & post-prompt workspace snapshots using a temporary shadow
//! `GIT_INDEX_FILE` + `git write-tree` + internal hidden refs (`refs/kounter/checkpoints/...`):
//! - Zero pollution of `git log`, `git branch`, `git tag`, or `git stash list`
//! - Never pushed by `git push`
//! - Respects `.gitignore` 100% (`node_modules/`, `dist/`, `.angular/`, `.env` are untouched)
//! - Always saves a `last-pre-revert` safety backup before reverting so accidental reverts
//!   can be undone in 1 click.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use crate::util;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempIndexGuard(PathBuf);

impl Drop for TempIndexGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}.lock", self.0.display()));
    }
}

fn sanitize_ref_seg(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

fn run_git_env(
    repo_root: &Path,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> Result<String> {
    let mut cmd = Command::new("git");
    util::no_window(&mut cmd);
    cmd.current_dir(repo_root)
        .args(["-c", "core.quotepath=false", "--literal-pathspecs"])
        .args(args);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|e| anyhow!("Không thể chạy git: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("git {} thất bại: {}", args.join(" "), stderr);
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn has_git_repo(repo_root: &Path) -> bool {
    repo_root.is_dir() && run_git_env(repo_root, &["rev-parse", "--git-dir"], &[]).is_ok()
}

fn has_head_commit(repo_root: &Path) -> bool {
    run_git_env(repo_root, &["rev-parse", "--verify", "--quiet", "HEAD"], &[]).is_ok()
}

/// Captures a complete deduplicated Git tree SHA of the current working tree (tracked + untracked
/// non-ignored files) via a shadow index file, without modifying the real `.git/index` or working tree.
pub fn capture_workspace_tree(repo_root: &Path) -> Result<String> {
    if !has_git_repo(repo_root) {
        bail!("Thư mục không phải Git repository hợp lệ.");
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let idx_path = std::env::temp_dir().join(format!("kounter-ckpt-{pid}-{seq}.idx"));
    let _guard = TempIndexGuard(idx_path.clone());
    let idx_str = util::path_str(&idx_path);
    let env = [("GIT_INDEX_FILE", idx_str.as_str())];

    if has_head_commit(repo_root) {
        run_git_env(repo_root, &["read-tree", "HEAD"], &env)?;
    }
    run_git_env(repo_root, &["add", "-A"], &env)?;
    let tree_sha = run_git_env(repo_root, &["write-tree"], &env)?.trim().to_string();
    if tree_sha.len() < 40 {
        bail!("Không thể tạo Git tree snapshot hợp lệ.");
    }
    Ok(tree_sha)
}

fn pin_tree_ref(repo_root: &Path, ref_name: &str, tree_sha: &str, label: &str) -> Result<String> {
    let env = [
        ("GIT_AUTHOR_NAME", "Kounter Checkpoint"),
        ("GIT_AUTHOR_EMAIL", "checkpoint@kounter.local"),
        ("GIT_COMMITTER_NAME", "Kounter Checkpoint"),
        ("GIT_COMMITTER_EMAIL", "checkpoint@kounter.local"),
    ];
    let commit_sha = run_git_env(repo_root, &["commit-tree", tree_sha, "-m", label], &env)?
        .trim()
        .to_string();
    run_git_env(repo_root, &["update-ref", ref_name, &commit_sha], &[])?;
    Ok(commit_sha)
}

fn checkpoint_ref_name(task_id: &str, run_id: &str, slot: &str) -> String {
    format!(
        "refs/kounter/checkpoints/{}/{}/{}",
        sanitize_ref_seg(task_id),
        sanitize_ref_seg(run_id),
        sanitize_ref_seg(slot)
    )
}

/// Captures the pre-prompt checkpoint right before dispatching a turn to Antigravity.
pub fn capture_pre_prompt_checkpoint(repo_root: &Path, task_id: &str, run_id: &str) -> Result<Value> {
    if !has_git_repo(repo_root) {
        return Ok(Value::Null);
    }
    let tree_sha = capture_workspace_tree(repo_root)?;
    let ref_name = checkpoint_ref_name(task_id, run_id, "pre");
    let _ = pin_tree_ref(repo_root, &ref_name, &tree_sha, &format!("kounter pre {run_id}"))?;
    let branch = run_git_env(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"], &[])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let head_sha = run_git_env(repo_root, &["rev-parse", "--short", "HEAD"], &[])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    Ok(json!({
        "preTree": tree_sha,
        "branch": branch,
        "headSha": head_sha,
        "createdAt": util::now_iso(),
    }))
}

fn parse_numstat(raw: &str) -> HashMap<String, (usize, usize)> {
    let mut map = HashMap::new();
    for line in raw.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(a) = parts.next() else { continue };
        let Some(d) = parts.next() else { continue };
        let Some(p) = parts.next() else { continue };
        let add = a.trim().parse::<usize>().unwrap_or(0);
        let del = d.trim().parse::<usize>().unwrap_or(0);
        let clean = p.trim().trim_matches('"').to_string();
        if !clean.is_empty() {
            map.insert(clean, (add, del));
        }
    }
    map
}

/// Captures the post-prompt checkpoint after a turn finishes, computing exact per-turn stats,
/// and prunes old checkpoints beyond `max_keep` per task.
pub fn capture_post_prompt_checkpoint(
    repo_root: &Path,
    task_id: &str,
    run_id: &str,
    pre_tree: &str,
) -> Result<Value> {
    if !has_git_repo(repo_root) || pre_tree.trim().is_empty() {
        return Ok(Value::Null);
    }
    let post_tree = capture_workspace_tree(repo_root)?;
    let ref_name = checkpoint_ref_name(task_id, run_id, "post");
    let _ = pin_tree_ref(repo_root, &ref_name, &post_tree, &format!("kounter post {run_id}"))?;

    let ns_raw = run_git_env(repo_root, &["diff", "--numstat", pre_tree, &post_tree], &[]).unwrap_or_default();
    let ns_map = parse_numstat(&ns_raw);
    let mut additions: usize = 0;
    let mut deletions: usize = 0;
    let mut changed_files: Vec<String> = ns_map.keys().cloned().collect();
    changed_files.sort();
    for (a, d) in ns_map.values() {
        additions += *a;
        deletions += *d;
    }

    let _ = gc_old_checkpoints(repo_root, task_id, 30);

    Ok(json!({
        "postTree": post_tree,
        "filesChanged": changed_files.len(),
        "additions": additions,
        "deletions": deletions,
        "changedFiles": changed_files.into_iter().take(25).collect::<Vec<_>>(),
    }))
}

fn validate_tree_sha(repo_root: &Path, tree_sha: &str) -> Result<String> {
    let clean = tree_sha.trim();
    if clean.len() < 7 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("Mã checkpoint tree không hợp lệ.");
    }
    let resolved = run_git_env(repo_root, &["rev-parse", "--verify", &format!("{clean}^{{tree}}")], &[])?
        .trim()
        .to_string();
    Ok(resolved)
}

/// Computes an exact dry-run diff preview between the live working tree and `target_tree`.
pub fn preview_revert_to_tree(
    repo_root: &Path,
    target_tree: &str,
    checkpoint_branch: &str,
) -> Result<Value> {
    let valid_target = validate_tree_sha(repo_root, target_tree)?;
    let current_tree = capture_workspace_tree(repo_root)?;
    let current_branch = run_git_env(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"], &[])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let branch_mismatch = !checkpoint_branch.trim().is_empty()
        && !current_branch.is_empty()
        && checkpoint_branch.trim() != current_branch;

    let name_status = run_git_env(
        repo_root,
        &["diff", "--name-status", "--no-renames", &current_tree, &valid_target],
        &[],
    )?;
    let numstat = parse_numstat(
        &run_git_env(
            repo_root,
            &["diff", "--numstat", "--no-renames", &current_tree, &valid_target],
            &[],
        )
        .unwrap_or_default(),
    );

    let mut files: Vec<Value> = Vec::new();
    let mut restore_cnt = 0usize;
    let mut delete_cnt = 0usize;
    let mut recreate_cnt = 0usize;

    for line in name_status.lines() {
        let Some((st, raw_path)) = line.split_once('\t') else {
            continue;
        };
        let path = raw_path.trim().trim_matches('"').to_string();
        if path.is_empty() {
            continue;
        }
        let action = match st.trim() {
            "D" => {
                delete_cnt += 1;
                "delete"
            }
            "A" => {
                recreate_cnt += 1;
                "recreate"
            }
            _ => {
                restore_cnt += 1;
                "restore"
            }
        };
        let (add, del) = numstat.get(&path).copied().unwrap_or((0, 0));
        files.push(json!({
            "path": path,
            "action": action,
            "additions": add,
            "deletions": del,
        }));
    }

    Ok(json!({
        "ok": true,
        "currentBranch": current_branch,
        "checkpointBranch": checkpoint_branch,
        "branchMismatch": branch_mismatch,
        "totalChanges": files.len(),
        "restoreCount": restore_cnt,
        "deleteCount": delete_cnt,
        "recreateCount": recreate_cnt,
        "files": files,
    }))
}

/// Restores the live working tree to the exact state stored in `target_tree`, saving an automatic
/// `last-pre-revert` backup first so the user can always Undo Revert in 1 click.
pub fn revert_workspace_to_tree(
    repo_root: &Path,
    task_id: &str,
    target_tree: &str,
    save_backup: bool,
) -> Result<Value> {
    let valid_target = validate_tree_sha(repo_root, target_tree)?;
    let current_tree = capture_workspace_tree(repo_root)?;

    if save_backup {
        let backup_ref = checkpoint_ref_name(task_id, "last-pre-revert", "pre");
        let _ = pin_tree_ref(repo_root, &backup_ref, &current_tree, "kounter safety backup before revert")?;
    }

    let name_status = run_git_env(
        repo_root,
        &["diff", "--name-status", "--no-renames", &current_tree, &valid_target],
        &[],
    )?;

    let mut to_checkout: Vec<String> = Vec::new();
    let mut to_delete: Vec<String> = Vec::new();
    let mut restore_cnt = 0usize;
    let mut recreate_cnt = 0usize;

    for line in name_status.lines() {
        let Some((st, raw_path)) = line.split_once('\t') else {
            continue;
        };
        let path = raw_path.trim().trim_matches('"').to_string();
        if path.is_empty() {
            continue;
        }
        match st.trim() {
            "D" => to_delete.push(path),
            "A" => {
                recreate_cnt += 1;
                to_checkout.push(path);
            }
            _ => {
                restore_cnt += 1;
                to_checkout.push(path);
            }
        }
    }

    let base_abs = util::resolve_abs(&util::path_str(repo_root));

    // 1. Delete files created after the checkpoint (never touching `.gitignore`d paths)
    for rel in &to_delete {
        if let Ok((full, _)) = crate::workbench::resolve_repo_rel_path(repo_root, rel) {
            if full.is_file() || full.is_symlink() {
                let _ = std::fs::remove_file(&full);
            }
            // Prune empty intermediate directories safely inside `repo_root`
            let mut cur = full.parent();
            while let Some(dir) = cur {
                if dir == base_abs || !dir.starts_with(&base_abs) {
                    break;
                }
                if std::fs::remove_dir(dir).is_err() {
                    break;
                }
                cur = dir.parent();
            }
        }
    }
    if !to_delete.is_empty() {
        for chunk in to_delete.chunks(80) {
            let mut args: Vec<&str> = vec!["rm", "-f", "--cached", "--ignore-unmatch", "--"];
            for p in chunk {
                args.push(p.as_str());
            }
            let _ = run_git_env(repo_root, &args, &[]);
        }
        if has_head_commit(repo_root) {
            for chunk in to_delete.chunks(80) {
                let mut args: Vec<&str> = vec!["reset", "-q", "HEAD", "--"];
                for p in chunk {
                    args.push(p.as_str());
                }
                let _ = run_git_env(repo_root, &args, &[]);
            }
        }
    }

    // 2. Restore modified / recreated files from `valid_target` tree
    if !to_checkout.is_empty() {
        for chunk in to_checkout.chunks(80) {
            let mut args: Vec<&str> = vec!["checkout", &valid_target, "--"];
            for p in chunk {
                args.push(p.as_str());
            }
            run_git_env(repo_root, &args, &[])?;
        }
        // Keep index aligned with HEAD so restored files show normally as unstaged edits against HEAD
        if has_head_commit(repo_root) {
            for chunk in to_checkout.chunks(80) {
                let mut args: Vec<&str> = vec!["reset", "-q", "HEAD", "--"];
                for p in chunk {
                    args.push(p.as_str());
                }
                let _ = run_git_env(repo_root, &args, &[]);
            }
        }
    }

    Ok(json!({
        "ok": true,
        "restoredCount": restore_cnt,
        "recreatedCount": recreate_cnt,
        "deletedCount": to_delete.len(),
        "totalApplied": restore_cnt + recreate_cnt + to_delete.len(),
        "backupTree": current_tree,
        "canUndo": save_backup,
    }))
}

/// Undoes the most recent revert on `task_id` using the automatic `last-pre-revert` backup.
pub fn undo_last_revert(repo_root: &Path, task_id: &str) -> Result<Value> {
    if !has_git_repo(repo_root) {
        bail!("Thư mục không phải Git repository hợp lệ.");
    }
    let backup_ref = checkpoint_ref_name(task_id, "last-pre-revert", "pre");
    let backup_tree = run_git_env(
        repo_root,
        &["rev-parse", "--verify", "--quiet", &format!("{backup_ref}^{{tree}}")],
        &[],
    )
    .map_err(|_| anyhow!("Không tìm thấy bản sao lưu trước đó để hoàn tác Revert."))?
    .trim()
    .to_string();
    revert_workspace_to_tree(repo_root, task_id, &backup_tree, false)
}

/// Keeps at most `max_keep` checkpoint runs per task and deletes older internal refs.
pub fn gc_old_checkpoints(repo_root: &Path, task_id: &str, max_keep: usize) -> Result<usize> {
    if !has_git_repo(repo_root) {
        return Ok(0);
    }
    let prefix = format!("refs/kounter/checkpoints/{}/", sanitize_ref_seg(task_id));
    let raw = run_git_env(
        repo_root,
        &["for-each-ref", "--sort=-committerdate", "--format=%(refname)", &prefix],
        &[],
    )
    .unwrap_or_default();

    let mut run_order: Vec<String> = Vec::new();
    let mut refs_by_run: HashMap<String, Vec<String>> = HashMap::new();
    for line in raw.lines() {
        let r = line.trim();
        let Some(rest) = r.strip_prefix(&prefix) else {
            continue;
        };
        let run_seg = rest.split('/').next().unwrap_or("");
        if run_seg.is_empty() || run_seg == "last-pre-revert" {
            continue;
        }
        if !refs_by_run.contains_key(run_seg) {
            run_order.push(run_seg.to_string());
        }
        refs_by_run.entry(run_seg.to_string()).or_default().push(r.to_string());
    }

    let mut deleted = 0usize;
    for old_run in run_order.into_iter().skip(max_keep) {
        if let Some(refs) = refs_by_run.remove(&old_run) {
            for r in refs {
                if run_git_env(repo_root, &["update-ref", "-d", &r], &[]).is_ok() {
                    deleted += 1;
                }
            }
        }
    }
    Ok(deleted)
}

/// Removes all hidden checkpoint refs associated with a deleted Feature.
pub fn cleanup_task_checkpoints(repo_root: &Path, task_id: &str) {
    if !has_git_repo(repo_root) {
        return;
    }
    let prefix = format!("refs/kounter/checkpoints/{}/", sanitize_ref_seg(task_id));
    let Ok(raw) = run_git_env(repo_root, &["for-each-ref", "--format=%(refname)", &prefix], &[]) else {
        return;
    };
    for line in raw.lines() {
        let r = line.trim();
        if !r.is_empty() {
            let _ = run_git_env(repo_root, &["update-ref", "-d", r], &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_test_repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        run_git_env(p, &["init", "-b", "master"], &[]).unwrap();
        run_git_env(p, &["config", "user.email", "test@kounter.local"], &[]).unwrap();
        run_git_env(p, &["config", "user.name", "Tester"], &[]).unwrap();
        run_git_env(p, &["config", "core.autocrlf", "false"], &[]).unwrap();
        std::fs::write(p.join(".gitignore"), "node_modules/\n.env\n").unwrap();
        std::fs::write(p.join("app.ts"), "export const x = 1;\n").unwrap();
        std::fs::write(p.join("keep.ts"), "export const k = true;\n").unwrap();
        std::fs::create_dir_all(p.join("node_modules/pkg")).unwrap();
        std::fs::write(p.join("node_modules/pkg/index.js"), "module.exports = 1;").unwrap();
        std::fs::write(p.join(".env"), "SECRET=123\n").unwrap();
        run_git_env(p, &["add", "-A"], &[]).unwrap();
        run_git_env(p, &["commit", "-m", "initial"], &[]).unwrap();
        tmp
    }

    #[test]
    fn checkpoint_captures_single_space_edit_reverts_cleanly_and_supports_undo() {
        let tmp = init_test_repo();
        let p = tmp.path();

        // User already has an uncommitted manual edit before prompt runs!
        std::fs::write(p.join("app.ts"), "export const x = 2;\n").unwrap();

        let pre = capture_pre_prompt_checkpoint(p, "feat-1", "run-1").unwrap();
        let pre_tree = pre["preTree"].as_str().unwrap().to_string();
        assert_eq!(pre["branch"], "master");

        // Verify git log & git stash list remain 100% clean (zero pollution)
        let log_cnt = run_git_env(p, &["rev-list", "--count", "HEAD"], &[]).unwrap();
        assert_eq!(log_cnt.trim(), "1");
        let stash_list = run_git_env(p, &["stash", "list"], &[]).unwrap();
        assert!(stash_list.trim().is_empty());

        // Simulate AI prompt: edits app.ts, adds 1 trailing space to keep.ts, creates a new file, deletes nothing
        std::fs::write(p.join("app.ts"), "export const x = 999;\n").unwrap();
        std::fs::write(p.join("keep.ts"), "export const k = true; \n").unwrap();
        std::fs::create_dir_all(p.join("src/new")).unwrap();
        std::fs::write(p.join("src/new/created-by-ai.ts"), "export const ai = 1;\n").unwrap();

        let post = capture_post_prompt_checkpoint(p, "feat-1", "run-1", &pre_tree).unwrap();
        assert_eq!(post["filesChanged"], 3);

        // Preview diff before reverting
        let preview = preview_revert_to_tree(p, &pre_tree, "master").unwrap();
        assert_eq!(preview["branchMismatch"], false);
        assert_eq!(preview["restoreCount"], 2);
        assert_eq!(preview["deleteCount"], 1);

        // Revert back to pre-prompt state
        let rev = revert_workspace_to_tree(p, "feat-1", &pre_tree, true).unwrap();
        assert_eq!(rev["restoredCount"], 2);
        assert_eq!(rev["deletedCount"], 1);
        assert_eq!(rev["canUndo"], true);

        // User's pre-prompt manual edit (`x = 2`) is PRESERVED, single space on keep.ts is GONE, AI file deleted!
        assert_eq!(std::fs::read_to_string(p.join("app.ts")).unwrap(), "export const x = 2;\n");
        assert_eq!(std::fs::read_to_string(p.join("keep.ts")).unwrap(), "export const k = true;\n");
        assert!(!p.join("src/new/created-by-ai.ts").exists());
        // Ignored files MUST remain 100% untouched!
        assert_eq!(std::fs::read_to_string(p.join(".env")).unwrap(), "SECRET=123\n");
        assert!(p.join("node_modules/pkg/index.js").exists());

        // Undo Revert restores AI's edits cleanly!
        let undone = undo_last_revert(p, "feat-1").unwrap();
        assert_eq!(undone["totalApplied"], 3);
        assert_eq!(std::fs::read_to_string(p.join("app.ts")).unwrap(), "export const x = 999;\n");
        assert!(p.join("src/new/created-by-ai.ts").exists());

        // Cleanup removes hidden refs cleanly
        cleanup_task_checkpoints(p, "feat-1");
        let refs = run_git_env(p, &["for-each-ref", "refs/kounter/checkpoints/feat-1/"], &[]).unwrap();
        assert!(refs.trim().is_empty());
    }

    #[test]
    fn handles_vietnamese_filenames_deleted_files_and_non_git_dir() {
        let tmp = init_test_repo();
        let p = tmp.path();
        std::fs::write(p.join("báo cáo.txt"), "v1\n").unwrap();
        let pre = capture_pre_prompt_checkpoint(p, "feat-vn", "run-vn").unwrap();
        let pre_tree = pre["preTree"].as_str().unwrap().to_string();

        // AI deletes `báo cáo.txt` and `keep.ts`
        std::fs::remove_file(p.join("báo cáo.txt")).unwrap();
        std::fs::remove_file(p.join("keep.ts")).unwrap();

        let rev = revert_workspace_to_tree(p, "feat-vn", &pre_tree, true).unwrap();
        assert_eq!(rev["recreatedCount"], 2);
        assert_eq!(std::fs::read_to_string(p.join("báo cáo.txt")).unwrap(), "v1\n");
        assert_eq!(std::fs::read_to_string(p.join("keep.ts")).unwrap(), "export const k = true;\n");

        // Non-git folder returns graceful Null / Err without panicking
        let non_git = tempfile::tempdir().unwrap();
        assert_eq!(capture_pre_prompt_checkpoint(non_git.path(), "t", "r").unwrap(), Value::Null);
        assert!(capture_workspace_tree(non_git.path()).is_err());
    }
}
