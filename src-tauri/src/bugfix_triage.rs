//! Developer-grade Fix Bug utilities:
//! 1. Per-bug inline unified Git diff (`build_bug_diff`)
//! 2. Safe per-bug Git revert with cross-bug file overlap protection (`revert_single_bug`)

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::bugfix::{list_git_dirty_files, load_workspace, save_workspace, sync_task_bugfix_summary};
use crate::tasks::task_id_of;
use crate::util;
use crate::workbench::{resolve_repo_rel_path, revert_repo_file};

static RE_HUNK_HDR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^@@\s+-(\d+)(?:,\d+)?\s+\+(\d+)(?:,\d+)?\s+@@").unwrap());

const MAX_TRACKED_DIFF_LINES: usize = 220;
const MAX_UNTRACKED_LINES: usize = 180;

fn run_git_diff_cmd(repo_root: &Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new("git");
    util::no_window(&mut cmd);
    cmd.args(args)
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()
}

fn is_tracked_file(repo_root: &Path, norm_rel: &str) -> bool {
    run_git_diff_cmd(repo_root, &["ls-files", "--error-unmatch", "--", norm_rel])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Computes per-file unified Git diff against `HEAD` (or added contents for untracked files)
/// for a bug's changed files so developers can review edits inline inside BugfixView.
pub fn build_bug_diff(repo_root: &Path, files: &[String]) -> Result<Value> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut file_entries: Vec<Value> = Vec::new();
    let mut total_additions: usize = 0;
    let mut total_deletions: usize = 0;
    let mut dirty_count: usize = 0;

    for raw in files {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok((full, norm_rel)) = resolve_repo_rel_path(repo_root, trimmed) else {
            file_entries.push(json!({
                "relPath": trimmed.replace('\\', "/"),
                "status": "missing",
                "additions": 0,
                "deletions": 0,
                "truncated": false,
                "lines": [],
            }));
            continue;
        };
        if !seen.insert(norm_rel.clone()) {
            continue;
        }

        if is_tracked_file(repo_root, &norm_rel) {
            let out = run_git_diff_cmd(repo_root, &["diff", "--no-color", "-U3", "HEAD", "--", &norm_rel])?;
            let raw_diff = String::from_utf8_lossy(&out.stdout).to_string();
            let mut lines: Vec<Value> = Vec::new();
            let mut additions: usize = 0;
            let mut deletions: usize = 0;
            let mut truncated = false;
            let mut old_line: usize = 0;
            let mut new_line: usize = 0;
            let mut in_hunk = false;

            for line in raw_diff.lines() {
                if line.starts_with("diff --git ")
                    || line.starts_with("index ")
                    || line.starts_with("--- ")
                    || line.starts_with("+++ ")
                    || line.starts_with("\\ No newline")
                {
                    continue;
                }
                if let Some(caps) = RE_HUNK_HDR.captures(line) {
                    in_hunk = true;
                    old_line = caps.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
                    new_line = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
                    if lines.len() < MAX_TRACKED_DIFF_LINES {
                        lines.push(json!({
                            "kind": "hunk",
                            "text": line,
                            "oldLine": Value::Null,
                            "newLine": Value::Null,
                        }));
                    } else {
                        truncated = true;
                    }
                    continue;
                }
                if !in_hunk {
                    continue;
                }
                if let Some(rest) = line.strip_prefix('+') {
                    additions += 1;
                    if lines.len() < MAX_TRACKED_DIFF_LINES {
                        lines.push(json!({
                            "kind": "add",
                            "text": rest,
                            "oldLine": Value::Null,
                            "newLine": new_line,
                        }));
                    } else {
                        truncated = true;
                    }
                    new_line += 1;
                } else if let Some(rest) = line.strip_prefix('-') {
                    deletions += 1;
                    if lines.len() < MAX_TRACKED_DIFF_LINES {
                        lines.push(json!({
                            "kind": "del",
                            "text": rest,
                            "oldLine": old_line,
                            "newLine": Value::Null,
                        }));
                    } else {
                        truncated = true;
                    }
                    old_line += 1;
                } else {
                    let rest = line.strip_prefix(' ').unwrap_or(line);
                    if lines.len() < MAX_TRACKED_DIFF_LINES {
                        lines.push(json!({
                            "kind": "ctx",
                            "text": rest,
                            "oldLine": old_line,
                            "newLine": new_line,
                        }));
                    } else {
                        truncated = true;
                    }
                    old_line += 1;
                    new_line += 1;
                }
            }

            let status = if !lines.is_empty() || additions > 0 || deletions > 0 {
                dirty_count += 1;
                "modified"
            } else if full.exists() {
                "clean"
            } else {
                dirty_count += 1;
                "deleted"
            };
            total_additions += additions;
            total_deletions += deletions;

            file_entries.push(json!({
                "relPath": norm_rel,
                "status": status,
                "additions": additions,
                "deletions": deletions,
                "truncated": truncated,
                "lines": lines,
            }));
        } else if full.is_file() {
            let content = String::from_utf8_lossy(&std::fs::read(&full)?).to_string();
            let raw_lines: Vec<&str> = content.lines().collect();
            let additions = raw_lines.len();
            let truncated = additions > MAX_UNTRACKED_LINES;
            let lines: Vec<Value> = raw_lines
                .into_iter()
                .take(MAX_UNTRACKED_LINES)
                .enumerate()
                .map(|(i, l)| {
                    json!({
                        "kind": "add",
                        "text": l,
                        "oldLine": Value::Null,
                        "newLine": i + 1,
                    })
                })
                .collect();
            dirty_count += 1;
            total_additions += additions;
            file_entries.push(json!({
                "relPath": norm_rel,
                "status": "added",
                "additions": additions,
                "deletions": 0,
                "truncated": truncated,
                "lines": lines,
            }));
        } else {
            file_entries.push(json!({
                "relPath": norm_rel,
                "status": "missing",
                "additions": 0,
                "deletions": 0,
                "truncated": false,
                "lines": [],
            }));
        }
    }

    Ok(json!({
        "ok": true,
        "totalAdditions": total_additions,
        "totalDeletions": total_deletions,
        "dirtyCount": dirty_count,
        "files": file_entries,
    }))
}

/// Safely reverts a single bug's modified files while checking if another open/done/failed bug
/// shares any of those files. When overlaps exist and `mode` is empty, returns `needsConfirm: true`
/// without touching Git so the caller can choose `unique_only` or `all`.
pub fn revert_single_bug(
    tasks_dir: &Path,
    task: &mut Value,
    repo_root: &Path,
    bug_id: &str,
    mode: &str,
) -> Result<Value> {
    let tid = task_id_of(task);
    let mut ws = load_workspace(tasks_dir, &tid)?;
    let Some(target_idx) = ws.bugs.iter().position(|b| b.id == bug_id) else {
        bail!("Không tìm thấy bug `{bug_id}`.");
    };
    if ws.bugs[target_idx].status == "committed" {
        bail!("Bug `{bug_id}` đã commit vào Git — không thể hoàn tác tại đây.");
    }

    let mut file_owners: HashMap<String, Vec<String>> = HashMap::new();
    for b in &ws.bugs {
        if b.id == bug_id || b.status == "committed" {
            continue;
        }
        for f in &b.changed_files {
            let norm = f.trim().replace('\\', "/");
            if !norm.is_empty() {
                file_owners.entry(norm).or_default().push(b.id.clone());
            }
        }
    }

    let target_files: Vec<String> = ws.bugs[target_idx]
        .changed_files
        .iter()
        .map(|f| f.trim().replace('\\', "/"))
        .filter(|f| !f.is_empty())
        .collect();

    let mut unique_files: Vec<String> = Vec::new();
    let mut shared_files_meta: Vec<Value> = Vec::new();
    let mut shared_names: Vec<String> = Vec::new();

    for f in &target_files {
        if let Some(others) = file_owners.get(f) {
            shared_names.push(f.clone());
            shared_files_meta.push(json!({
                "file": f,
                "otherBugIds": others,
            }));
        } else {
            unique_files.push(f.clone());
        }
    }

    let clean_mode = mode.trim();
    if !shared_files_meta.is_empty() && clean_mode != "unique_only" && clean_mode != "all" {
        return Ok(json!({
            "ok": true,
            "needsConfirm": true,
            "uniqueFiles": unique_files,
            "sharedFiles": shared_files_meta,
            "revertedFiles": [],
            "skippedSharedFiles": [],
        }));
    }

    let (to_revert, skipped_shared) = if clean_mode == "all" {
        (target_files.clone(), Vec::new())
    } else {
        (unique_files.clone(), shared_names.clone())
    };

    let mut reverted_files: Vec<String> = Vec::new();
    let mut reverted_set: HashSet<String> = HashSet::new();
    for rel in &to_revert {
        match revert_repo_file(repo_root, rel) {
            Ok(_) => {
                reverted_files.push(rel.clone());
                reverted_set.insert(rel.clone());
            }
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("không còn tồn tại") {
                    reverted_files.push(rel.clone());
                    reverted_set.insert(rel.clone());
                } else {
                    return Err(err);
                }
            }
        }
    }

    let bug = &mut ws.bugs[target_idx];
    bug.changed_files
        .retain(|f| !reverted_set.contains(&f.trim().replace('\\', "/")));
    if bug.changed_files.is_empty() {
        bug.status = "open".into();
        bug.root_cause = None;
        bug.self_test_hint = None;
    }
    bug.updated_at = util::now_iso();

    save_workspace(tasks_dir, &tid, &ws)?;
    sync_task_bugfix_summary(task, &ws);

    Ok(json!({
        "ok": true,
        "needsConfirm": false,
        "revertedFiles": reverted_files,
        "skippedSharedFiles": skipped_shared,
        "uniqueFiles": unique_files,
        "sharedFiles": shared_files_meta,
        "workspace": ws,
        "dirtyFiles": list_git_dirty_files(repo_root),
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bugfix::{save_workspace, BugItem, BugfixWorkspace};

    fn run_git(repo: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn make_dummy_bug(id: &str, changed_files: Vec<String>, status: &str) -> BugItem {
        BugItem {
            id: id.into(),
            title: format!("Bug {id}"),
            ht: "HT".into(),
            mm: "MM".into(),
            category: "logic".into(),
            status: status.into(),
            extra_context: String::new(),
            linked_screen_id: None,
            attachments: Vec::new(),
            candidates: Vec::new(),
            matched_node_ids: Vec::new(),
            blast_radius_node_ids: Vec::new(),
            matched_i18n_keys: Vec::new(),
            attempts: Vec::new(),
            changed_files,
            root_cause: Some("cause".into()),
            self_test_hint: Some("hint".into()),
            latest_fail_note: None,
            fail_attachments: Vec::new(),
            commit_hash: None,
            commit_message: None,
            created_at: "2026-12-06T00:00:00Z".into(),
            updated_at: "2026-12-06T00:00:00Z".into(),
            network_snippet: String::new(),
            trace: None,
            fix_brief: None,
            type_check: None,
        }
    }

    #[test]
    fn builds_inline_diff_and_reverts_with_overlap_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let tasks_dir = tmp.path().join("tasks");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::create_dir_all(tasks_dir.join("feat-1")).unwrap();

        run_git(&repo, &["init"]);
        std::fs::write(repo.join("src/a.ts"), "export const a = 1;\nexport const b = 2;\n").unwrap();
        std::fs::write(repo.join("src/shared.ts"), "export const s = 1;\n").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-m", "init"]);

        // Mutate tracked + add untracked
        std::fs::write(repo.join("src/a.ts"), "export const a = 99;\nexport const b = 2;\nexport const c = 3;\n").unwrap();
        std::fs::write(repo.join("src/shared.ts"), "export const s = 2;\n").unwrap();
        std::fs::write(repo.join("src/new.ts"), "export const fresh = true;\n").unwrap();

        let diff = build_bug_diff(&repo, &["src/a.ts".into(), "src/new.ts".into()]).unwrap();
        assert_eq!(diff["totalAdditions"], json!(3));
        assert_eq!(diff["totalDeletions"], json!(1));
        let files = diff["files"].as_array().unwrap();
        assert_eq!(files[0]["status"], json!("modified"));
        assert_eq!(files[1]["status"], json!("added"));

        let mut task = json!({ "id": "feat-1" });
        let ws = BugfixWorkspace {
            scope_dir: "src".into(),
            strategy: "fast".into(),
            next_seq: 3,
            bugs: vec![
                make_dummy_bug("BUG-1", vec!["src/a.ts".into(), "src/shared.ts".into()], "ready_to_test"),
                make_dummy_bug("BUG-2", vec!["src/shared.ts".into()], "failed"),
            ],
            invariants: Vec::new(),
            last_run_id: None,
            warm_conversation_id: None,
            warm_session_turns: 0,
        };
        save_workspace(&tasks_dir, "feat-1", &ws).unwrap();

        // Omitting mode asks for confirm when shared file exists
        let ask = revert_single_bug(&tasks_dir, &mut task, &repo, "BUG-1", "").unwrap();
        assert_eq!(ask["needsConfirm"], json!(true));
        assert_eq!(ask["uniqueFiles"], json!(["src/a.ts"]));

        // unique_only reverts a.ts and keeps shared.ts dirty for BUG-2
        let rev = revert_single_bug(&tasks_dir, &mut task, &repo, "BUG-1", "unique_only").unwrap();
        assert_eq!(rev["needsConfirm"], json!(false));
        assert_eq!(rev["revertedFiles"], json!(["src/a.ts"]));
        assert_eq!(rev["skippedSharedFiles"], json!(["src/shared.ts"]));
        assert!(std::fs::read_to_string(repo.join("src/a.ts")).unwrap().contains("a = 1"));
        assert!(std::fs::read_to_string(repo.join("src/shared.ts")).unwrap().contains("s = 2"));

        // Removing remaining file resets BUG-2 back to open
        let rev2 = revert_single_bug(&tasks_dir, &mut task, &repo, "BUG-2", "all").unwrap();
        assert_eq!(rev2["workspace"]["bugs"][1]["status"], json!("open"));
        assert!(std::fs::read_to_string(repo.join("src/shared.ts")).unwrap().contains("s = 1"));
    }
}
