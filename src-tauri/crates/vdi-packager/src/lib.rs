//! VDI packager — 1:1 Rust port of
//! `figma-agy-studio/desktop/scripts/vdi-packager.mjs`.
//!
//! Generates `vdi-apply.ps1` (and `vdi-apply-assets-N.ps1` chunks when needed):
//! pure 7-bit ASCII PowerShell scripts embedding a gzip+base64 JSON manifest and
//! a Node.js engine that applies the change set non-destructively on the VDI
//! (tier 1A binaries, tier 1B module/new text files, tier 2 context-aware hunk
//! patches for shared files, tier 3 JSON additive deep-merge, deletions).

mod collate;
mod git;
mod jsjson;
mod node;

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use flate2::write::GzEncoder;
use flate2::Compression;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use collate::locale_compare;
#[doc(hidden)]
pub use node::run_engine_in_sandbox;

/// Raw engine source (real JavaScript, pure 7-bit ASCII, never contains `'@`).
const ENGINE_JS_RAW: &str = include_str!("engine.js");

const BINARY_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".avif", ".gif", ".ico", ".bmp", ".woff", ".woff2", ".ttf",
    ".eot", ".otf", ".pdf", ".zip", ".gz", ".tar", ".7z", ".rar", ".svgz", ".mp4", ".mp3", ".wav",
    ".xlsx", ".xls", ".docx", ".pptx", ".wasm",
];

fn is_binary_bytes(ext: &str, buf: &[u8]) -> bool {
    BINARY_EXTENSIONS.contains(&ext) || buf.contains(&0) || std::str::from_utf8(buf).is_err()
}

const RASTER_IMAGE_EXTENSIONS: &[&str] =
    &[".png", ".jpg", ".jpeg", ".webp", ".gif", ".ico", ".bmp"];

const SHARED_PATH_PATTERNS: &[&str] = &[
    r"^src/app/app\.routes\.ts$",
    r"^src/app/app\.config\.ts$",
    r"^src/app/layouts/",
    r"^src/app/shared/",
    r"^src/app/core/",
    r"^src/environments?/",
    r"^src/styles",
    r"permission\.(guard|constants)\.ts$",
    r"get-menus\.utils\.ts$",
    r"/index\.ts$",
    r"\.service\.ts$",
    r"^package\.json$",
    r"^angular\.json$",
];

const ALWAYS_SKIP_PREFIXES: &[&str] = &[
    ".git/",
    "node_modules/",
    "figma-agy-studio/",
    "figma-agy-studio-rs/",
    "agent-tmp/",
    ".angular/",
    "dist/",
];

const MAX_CLIPBOARD_PS1_BYTES: usize = 145 * 1024;

const DOC_EXTENSIONS: &[&str] = &[".md", ".pdf", ".docx", ".doc", ".pptx", ".xlsx"];

/// Well-known empty git tree hash used as base when packaging a root commit.
const EMPTY_TREE_SHA: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Public clean-base resolution metadata shared with the Git Graph visualizer.
#[derive(Debug, Clone)]
pub struct CleanBaseInfo {
    pub git_ref: String,
    pub base_sha: String,
}

/// Options of [`pack_vdi_scripts`] (mirror of the JS `options` object).
#[derive(Debug, Clone)]
pub struct VdiOptions {
    /// `branch` (default), `latest`, `custom`, or `commits`.
    pub scope: String,
    /// Optional explicit base ref override for `branch` scope (e.g. `origin/master`, `origin/develop`).
    pub base_ref: String,
    /// For `custom`: `a..b`, `a...b` or a single commit.
    pub custom_range: String,
    /// For `commits`: explicit commit SHAs picked from the interactive Git tree (any order).
    pub selected_commits: Vec<String>,
    /// For `commits`: whether to include uncommitted & untracked working tree changes.
    pub include_working_tree: bool,
    pub include_png: bool,
    pub exclude_docs: bool,
    /// Comma / newline separated path prefixes to exclude.
    pub extra_excludes: String,
    /// State file recording the last packed HEAD (used by `latest`).
    pub state_path: Option<PathBuf>,
}

impl Default for VdiOptions {
    fn default() -> Self {
        Self {
            scope: "branch".to_string(),
            base_ref: String::new(),
            custom_range: String::new(),
            selected_commits: Vec::new(),
            include_working_tree: false,
            include_png: false,
            exclude_docs: true,
            extra_excludes: String::new(),
            state_path: None,
        }
    }
}

// ---------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------

fn re(pat: &str) -> Regex {
    Regex::new(pat).expect("valid regex")
}

fn vdi_file_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?i)^vdi-apply.*\.ps1$"))
}

fn vdi_generated_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?i)^vdi-apply(-(part|assets)-\d+)?\.ps1$"))
}

fn shared_res() -> &'static [Regex] {
    static R: OnceLock<Vec<Regex>> = OnceLock::new();
    R.get_or_init(|| {
        SHARED_PATH_PATTERNS
            .iter()
            .map(|p| re(&format!("(?i){p}")))
            .collect()
    })
}

fn sha256_hex(buf: &[u8]) -> String {
    hex::encode(Sha256::digest(buf))
}

fn lossy(buf: &[u8]) -> String {
    String::from_utf8_lossy(buf).into_owned()
}

fn normalize_lf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// Node `path.posix.basename(p)`.
fn path_basename(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or("")
}

/// Node `path.posix.extname(p)`.
fn path_extname(p: &str) -> &str {
    let b = p.as_bytes();
    let mut start_dot: isize = -1;
    let mut start_part: isize = 0;
    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut pre_dot_state = 0;
    let mut i = b.len() as isize - 1;
    while i >= 0 {
        let code = b[i as usize];
        if code == b'/' {
            if !matched_slash {
                start_part = i + 1;
                break;
            }
            i -= 1;
            continue;
        }
        if end == -1 {
            matched_slash = false;
            end = i + 1;
        }
        if code == b'.' {
            if start_dot == -1 {
                start_dot = i;
            } else if pre_dot_state != 1 {
                pre_dot_state = 1;
            }
        } else if start_dot != -1 {
            pre_dot_state = -1;
        }
        i -= 1;
    }
    if start_dot == -1
        || end == -1
        || pre_dot_state == 0
        || (pre_dot_state == 1 && start_dot == end - 1 && start_dot == start_part + 1)
    {
        return "";
    }
    &p[start_dot as usize..end as usize]
}

fn ext_lower(p: &str) -> String {
    path_extname(p).to_lowercase()
}

/// JS `Array.prototype.slice(start, end)` with clamping to `[0, len]`.
fn js_slice(v: &[String], start: i64, end: i64) -> Vec<String> {
    let len = v.len() as i64;
    let s = start.clamp(0, len);
    let e = end.clamp(0, len);
    if s >= e {
        return Vec::new();
    }
    v[s as usize..e as usize].to_vec()
}

fn split_lines(s: &str) -> Vec<String> {
    s.split('\n').map(str::to_string).collect()
}

// ---------------------------------------------------------------------------
// scope resolution
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ScopeInfo {
    scope: String,
    base_ref: String,
    target_ref: String,
    include_working_tree: bool,
    clean_ref: Option<String>,
    label: String,
}

impl ScopeInfo {
    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("scope".into(), json!(self.scope));
        m.insert("baseRef".into(), json!(self.base_ref));
        m.insert("targetRef".into(), json!(self.target_ref));
        m.insert("includeWorkingTree".into(), json!(self.include_working_tree));
        if let Some(c) = &self.clean_ref {
            m.insert("cleanRef".into(), json!(c));
        }
        m.insert("label".into(), json!(self.label));
        Value::Object(m)
    }
}

struct CleanBase {
    git_ref: String,
    base_sha: String,
}

/// Public helper exposing the exact same clean-base resolution used by [`pack_vdi_scripts`].
pub fn detect_clean_base_info(repo: &Path, explicit_base: &str) -> Result<CleanBaseInfo> {
    let base = detect_clean_base(repo, explicit_base)?;
    Ok(CleanBaseInfo {
        git_ref: base.git_ref,
        base_sha: base.base_sha,
    })
}

/// One contiguous slice of commits (or working tree) produced by grouping picked commits.
#[derive(Debug, Clone)]
struct CommitSegment {
    scope: ScopeInfo,
    #[allow(dead_code)]
    commit_shas: Vec<String>,
}

fn first_parent_of(repo: &Path, sha: &str) -> Option<String> {
    let spec = format!("{sha}^");
    git::try_str(repo, &["rev-parse", "--verify", "--quiet", &spec])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn commit_timestamp(repo: &Path, sha: &str) -> i64 {
    git::try_str(repo, &["show", "-s", "--format=%ct", sha])
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

/// Groups arbitrary picked commit SHAs (+ optional working tree) into chronological
/// contiguous segments (oldest → newest).
fn build_commit_segments(
    repo: &Path,
    selected: &[String],
    include_working_tree: bool,
) -> Result<(ScopeInfo, Vec<CommitSegment>)> {
    if selected.is_empty() && !include_working_tree {
        bail!("Vui lòng chọn ít nhất 1 commit hoặc thay đổi chưa commit (Working Tree) trên cây Git để đóng gói.");
    }

    let head_sha = git::run_str(repo, &["rev-parse", "HEAD"])?.trim().to_string();

    if selected.is_empty() {
        let seg_scope = ScopeInfo {
            scope: "commits".into(),
            base_ref: head_sha.clone(),
            target_ref: "WORKTREE".into(),
            include_working_tree: true,
            clean_ref: None,
            label: "HEAD..WORKTREE (chua commit)".into(),
        };
        let seg = CommitSegment {
            scope: seg_scope.clone(),
            commit_shas: Vec::new(),
        };
        return Ok((seg_scope, vec![seg]));
    }

    // Resolve and deduplicate selected commit SHAs
    let mut resolved: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in selected {
        let valid = validate_git_ref(raw, "Commit SHA")?;
        let spec = format!("{valid}^{{commit}}");
        let full = git::run_str(repo, &["rev-parse", "--verify", &spec])
            .with_context(|| format!("Không tìm thấy commit \"{valid}\" trong repo."))?
            .trim()
            .to_string();
        if seen.insert(full.clone()) {
            resolved.push(full);
        }
    }

    // Order chronologically (oldest → newest) using first-parent history rank from HEAD,
    // with commit timestamp fallback for any commit outside first-parent line.
    let history_raw = git::try_str(repo, &["rev-list", "--first-parent", "--reverse", "-n", "500", "HEAD"])
        .unwrap_or_default();
    let rank_map: HashMap<String, usize> = history_raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(idx, sha)| (sha.to_string(), idx))
        .collect();

    resolved.sort_by(|a, b| {
        match (rank_map.get(a), rank_map.get(b)) {
            (Some(ra), Some(rb)) => ra.cmp(rb),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => commit_timestamp(repo, a).cmp(&commit_timestamp(repo, b)),
        }
    });

    // Partition into contiguous runs where prev == first_parent(curr)
    let mut runs: Vec<Vec<String>> = Vec::new();
    for sha in &resolved {
        let is_contiguous = runs
            .last()
            .and_then(|run| run.last())
            .map(|prev| first_parent_of(repo, sha).as_deref() == Some(prev.as_str()))
            .unwrap_or(false);
        if is_contiguous {
            if let Some(last_run) = runs.last_mut() {
                last_run.push(sha.clone());
            }
        } else {
            runs.push(vec![sha.clone()]);
        }
    }

    let mut segments: Vec<CommitSegment> = Vec::with_capacity(runs.len() + 1);
    for run in runs {
        let oldest = &run[0];
        let newest = &run[run.len() - 1];
        let base_ref = first_parent_of(repo, oldest).unwrap_or_else(|| EMPTY_TREE_SHA.to_string());
        let label = if run.len() == 1 {
            git::short_sha(repo, newest)
        } else {
            format!("{}..{}", git::short_sha(repo, oldest), git::short_sha(repo, newest))
        };
        segments.push(CommitSegment {
            scope: ScopeInfo {
                scope: "commits".into(),
                base_ref,
                target_ref: newest.clone(),
                include_working_tree: false,
                clean_ref: None,
                label,
            },
            commit_shas: run,
        });
    }

    if include_working_tree {
        let merges_into_last = segments
            .last()
            .map(|s| s.scope.target_ref == head_sha)
            .unwrap_or(false);
        if merges_into_last {
            if let Some(last) = segments.last_mut() {
                last.scope.include_working_tree = true;
                last.scope.target_ref = "WORKTREE".into();
            }
        } else {
            segments.push(CommitSegment {
                scope: ScopeInfo {
                    scope: "commits".into(),
                    base_ref: head_sha.clone(),
                    target_ref: "WORKTREE".into(),
                    include_working_tree: true,
                    clean_ref: None,
                    label: "HEAD..WORKTREE".into(),
                },
                commit_shas: Vec::new(),
            });
        }
    }

    let commit_count = resolved.len();
    let short_first = git::short_sha(repo, &resolved[0]);
    let short_last = git::short_sha(repo, &resolved[commit_count - 1]);
    let wt_suffix = if include_working_tree { " + WORKTREE" } else { "" };

    let overall_label = if segments.len() == 1 {
        if commit_count == 1 {
            format!("{short_last} (1 commit{wt_suffix})")
        } else {
            format!("{short_first}..{short_last} ({commit_count} commits{wt_suffix})")
        }
    } else {
        let previews: Vec<String> = resolved
            .iter()
            .rev()
            .take(3)
            .map(|s| git::short_sha(repo, s))
            .collect();
        let ellipsis = if commit_count > 3 { ", ..." } else { "" };
        format!(
            "{commit_count} commits (cherry-pick: {}{ellipsis}{wt_suffix})",
            previews.join(", ")
        )
    };

    let overall_scope = ScopeInfo {
        scope: "commits".into(),
        base_ref: segments[0].scope.base_ref.clone(),
        target_ref: segments[segments.len() - 1].scope.target_ref.clone(),
        include_working_tree,
        clean_ref: None,
        label: overall_label,
    };
    if segments.len() == 1 {
        segments[0].scope.label = overall_scope.label.clone();
    }

    Ok((overall_scope, segments))
}

fn validate_git_ref(r: &str, label: &str) -> Result<String> {
    let trimmed = r.trim();
    if trimmed.is_empty() {
        bail!("{label} không được để trống.");
    }
    if trimmed.starts_with('-') {
        bail!("{label} không hợp lệ (không được bắt đầu bằng dấu '-'): {trimmed}");
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        bail!("{label} chứa ký tự không hợp lệ: {trimmed}");
    }
    Ok(trimmed.to_string())
}

fn detect_clean_base(repo: &Path, explicit_base: &str) -> Result<CleanBase> {
    if !explicit_base.trim().is_empty() {
        let cand = validate_git_ref(explicit_base, "Nhanh nen (baseRef)")?;
        if !git::ref_exists(repo, &cand) {
            bail!("Không tìm thấy nhánh/ref gốc \"{cand}\" trong repo.");
        }
        let mb = git::run_str(repo, &["merge-base", "HEAD", &cand])?
            .trim()
            .to_string();
        return Ok(CleanBase {
            git_ref: cand,
            base_sha: mb,
        });
    }

    let primary_candidates = [
        "origin/master",
        "master",
        "origin/main",
        "main",
        "origin/develop",
        "develop",
    ];
    let integration_candidates = ["origin/features", "features"];

    let probe_group = |cands: &[&str]| -> Option<(CleanBase, usize)> {
        let mut best_nonzero: Option<(CleanBase, usize)> = None;
        let mut best_zero: Option<CleanBase> = None;
        for cand in cands {
            if !git::ref_exists(repo, cand) {
                continue;
            }
            let Some(mb_raw) = git::try_str(repo, &["merge-base", "HEAD", cand]) else {
                continue;
            };
            let mb = mb_raw.trim().to_string();
            let range = format!("{mb}..HEAD");
            let names = git::try_str(repo, &["diff", "--name-only", &range]).unwrap_or_default();
            let count = names
                .split('\n')
                .map(|l| l.strip_suffix('\r').unwrap_or(l))
                .filter(|l| !l.is_empty())
                .count();
            if count == 0 {
                if best_zero.is_none() {
                    best_zero = Some(CleanBase {
                        git_ref: (*cand).to_string(),
                        base_sha: mb,
                    });
                }
                continue;
            }
            let better = match &best_nonzero {
                None => true,
                Some((_, c)) => count < *c,
            };
            if better {
                best_nonzero = Some((
                    CleanBase {
                        git_ref: (*cand).to_string(),
                        base_sha: mb,
                    },
                    count,
                ));
            }
        }
        best_nonzero.or_else(|| best_zero.map(|b| (b, 0)))
    };

    let primary = probe_group(&primary_candidates);
    let integration = probe_group(&integration_candidates);

    match (primary, integration) {
        (Some((pb, pc)), Some((ib, ic))) => {
            // Never let `features` with 0 changed files (e.g. branch already merged into features)
            // hide real changes relative to `master`/`develop`!
            if pc == 0 && ic > 0 {
                return Ok(ib);
            }
            if ic == 0 {
                return Ok(pb);
            }
            // Only switch from master/develop to features when primary is heavily bloated by
            // cross-merged features history (> 30 files AND >= 3x larger than features diff).
            if pc > 30 && pc >= ic.saturating_mul(3) {
                return Ok(ib);
            }
            Ok(pb)
        }
        (Some((pb, _)), None) => Ok(pb),
        (None, Some((ib, _))) => Ok(ib),
        (None, None) => {
            let head = git::run_str(repo, &["rev-parse", "HEAD"])?.trim().to_string();
            Ok(CleanBase {
                git_ref: "HEAD".into(),
                base_sha: head,
            })
        }
    }
}

fn resolve_scope(repo: &Path, opts: &VdiOptions) -> Result<ScopeInfo> {
    let scope = if opts.scope.is_empty() {
        "branch"
    } else {
        opts.scope.as_str()
    };
    let custom = opts.custom_range.trim();

    if scope == "custom" {
        if custom.is_empty() {
            bail!("Vui lòng nhập dải commit tùy chỉnh (VD: abc1234..HEAD).");
        }
        if custom.contains("...") {
            let parts: Vec<&str> = custom.split("...").collect();
            let a = validate_git_ref(parts[0], "Ref bat dau")?;
            let b_raw = parts.get(1).copied().unwrap_or("HEAD").trim();
            let target = if b_raw.is_empty() {
                "HEAD".to_string()
            } else {
                validate_git_ref(b_raw, "Ref dich")?
            };
            let mb = git::run_str(repo, &["merge-base", &a, &target])?
                .trim()
                .to_string();
            return Ok(ScopeInfo {
                scope: scope.into(),
                base_ref: mb,
                target_ref: target.clone(),
                include_working_tree: false,
                clean_ref: None,
                label: format!("{a}...{target}"),
            });
        }
        if custom.contains("..") {
            let parts: Vec<&str> = custom.split("..").collect();
            let a = validate_git_ref(parts[0], "Ref bat dau")?;
            let b_raw = parts.get(1).copied().unwrap_or("HEAD").trim();
            let target = if b_raw.is_empty() {
                "HEAD".to_string()
            } else {
                validate_git_ref(b_raw, "Ref dich")?
            };
            if !git::ref_exists(repo, &a) {
                bail!("Không tìm thấy ref bắt đầu \"{a}\" trong repo.");
            }
            if !git::ref_exists(repo, &target) {
                bail!("Không tìm thấy ref đích \"{target}\" trong repo.");
            }
            return Ok(ScopeInfo {
                scope: scope.into(),
                base_ref: a.clone(),
                target_ref: target.clone(),
                include_working_tree: false,
                clean_ref: None,
                label: format!("{a}..{target}"),
            });
        }
        let single_ref = validate_git_ref(custom, "Commit ref")?;
        if !git::ref_exists(repo, &single_ref) {
            bail!("Không tìm thấy commit \"{single_ref}\" trong repo.");
        }
        return Ok(ScopeInfo {
            scope: scope.into(),
            base_ref: format!("{single_ref}^"),
            target_ref: single_ref.clone(),
            include_working_tree: false,
            clean_ref: None,
            label: single_ref,
        });
    }

    let clean = detect_clean_base(repo, &opts.base_ref)?;
    if scope == "latest" {
        let mut prev_sha = String::new();
        if let Some(sp) = opts.state_path.as_ref().filter(|p| !p.as_os_str().is_empty()) {
            if sp.exists() {
                let head_sha = fs::read(sp)
                    .ok()
                    .and_then(|b| serde_json::from_str::<Value>(&lossy(&b)).ok())
                    .and_then(|st| st.get("headSha").and_then(Value::as_str).map(str::to_string))
                    .filter(|s| !s.is_empty());
                if let Some(h) = head_sha {
                    if git::ref_exists(repo, &h)
                        && git::try_run(repo, &["merge-base", "--is-ancestor", &h, "HEAD"])
                            .is_some()
                    {
                        prev_sha = h;
                    }
                }
            }
        }
        if prev_sha.is_empty() {
            let head = git::run_str(repo, &["rev-parse", "HEAD"])?.trim().to_string();
            if head != clean.base_sha && git::ref_exists(repo, "HEAD~1") {
                prev_sha = git::run_str(repo, &["rev-parse", "HEAD~1"])?.trim().to_string();
            } else {
                prev_sha = head;
            }
        }
        let label = format!("{}..WORKTREE", git::short_sha(repo, &prev_sha));
        return Ok(ScopeInfo {
            scope: scope.into(),
            base_ref: prev_sha,
            target_ref: "WORKTREE".into(),
            include_working_tree: true,
            clean_ref: None,
            label,
        });
    }

    let label = format!(
        "{} ({})..WORKTREE",
        clean.git_ref,
        git::short_sha(repo, &clean.base_sha)
    );
    Ok(ScopeInfo {
        scope: "branch".into(),
        base_ref: clean.base_sha,
        target_ref: "WORKTREE".into(),
        include_working_tree: true,
        clean_ref: Some(clean.git_ref),
        label,
    })
}

// ---------------------------------------------------------------------------
// change collection
// ---------------------------------------------------------------------------

struct FilterOpts {
    exclude_docs: bool,
    extra_excludes: Vec<String>,
    include_png: bool,
}

fn should_skip_path(rel: &str, f: &FilterOpts) -> bool {
    let norm = rel.replace('\\', "/");
    let base = path_basename(&norm);
    if vdi_file_re().is_match(base) {
        return true;
    }
    if ["vdi-bundle.ps1", "changes.patch", "install-svgs.ps1", "pack-vdi.sh"].contains(&base) {
        return true;
    }
    for pfx in ALWAYS_SKIP_PREFIXES {
        if norm == pfx[..pfx.len() - 1] || norm.starts_with(pfx) {
            return true;
        }
    }
    let ext = ext_lower(&norm);
    if f.exclude_docs {
        if norm == "docs" || norm.starts_with("docs/") {
            return true;
        }
        if DOC_EXTENSIONS.contains(&ext.as_str()) {
            return true;
        }
    }
    for raw in &f.extra_excludes {
        let ex = raw.replace('\\', "/");
        let ex = ex.trim_matches('/');
        if ex.is_empty() {
            continue;
        }
        if norm == ex || norm.starts_with(&format!("{ex}/")) {
            return true;
        }
    }
    if !f.include_png && RASTER_IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return true;
    }
    false
}

#[derive(Debug, Clone)]
struct Entry {
    status: String,
    path: String,
}

fn collect_changed_entries(repo: &Path, scope: &ScopeInfo, f: &FilterOpts) -> Result<Vec<Entry>> {
    let mut entries: HashMap<String, Entry> = HashMap::new();
    let raw = if scope.include_working_tree {
        git::run(repo, &["diff", "--name-status", "-z", &scope.base_ref])?
    } else {
        git::run(
            repo,
            &["diff", "--name-status", "-z", &scope.base_ref, &scope.target_ref],
        )?
    };
    let text = lossy(&raw);
    let tokens: Vec<&str> = text.split('\0').collect();
    let mut i = 0;
    while i < tokens.len() {
        let code = tokens[i];
        i += 1;
        if code.is_empty() {
            continue;
        }
        let first_len = code.chars().next().map(char::len_utf8).unwrap_or(0);
        let status = &code[..first_len];
        if status == "R" || status == "C" {
            let old = tokens.get(i).copied().unwrap_or("");
            let new = tokens.get(i + 1).copied().unwrap_or("");
            i += 2;
            if status == "R" && !old.is_empty() && !should_skip_path(old, f) {
                entries.insert(
                    old.to_string(),
                    Entry {
                        status: "D".into(),
                        path: old.to_string(),
                    },
                );
            }
            if !new.is_empty() && !should_skip_path(new, f) {
                entries.insert(
                    new.to_string(),
                    Entry {
                        status: "A".into(),
                        path: new.to_string(),
                    },
                );
            }
        } else {
            let p = tokens.get(i).copied().unwrap_or("");
            i += 1;
            if !p.is_empty() && !should_skip_path(p, f) {
                entries.insert(
                    p.to_string(),
                    Entry {
                        status: status.to_string(),
                        path: p.to_string(),
                    },
                );
            }
        }
    }

    if scope.include_working_tree {
        let untracked = git::run(repo, &["ls-files", "--others", "--exclude-standard", "-z"])?;
        let ut = lossy(&untracked);
        for p in ut.split('\0') {
            if p.is_empty() || should_skip_path(p, f) {
                continue;
            }
            entries.entry(p.to_string()).or_insert_with(|| Entry {
                status: "A".into(),
                path: p.to_string(),
            });
        }
    }

    let mut out: Vec<Entry> = entries.into_values().collect();
    out.sort_by(|a, b| locale_compare(&a.path, &b.path));
    Ok(out)
}

fn read_target_buffer(repo: &Path, scope: &ScopeInfo, rel: &str) -> Result<Option<Vec<u8>>> {
    if scope.include_working_tree {
        let abs = repo.join(rel);
        if !abs.exists() {
            return Ok(None);
        }
        return Ok(Some(
            fs::read(&abs).with_context(|| format!("read {}", abs.display()))?,
        ));
    }
    Ok(git::read_blob(repo, &scope.target_ref, rel))
}

// ---------------------------------------------------------------------------
// hunk extraction
// ---------------------------------------------------------------------------

fn count_slice_matches(haystack: &[String], needle: &[String]) -> usize {
    if needle.is_empty() || needle.len() > haystack.len() {
        return 0;
    }
    haystack
        .windows(needle.len())
        .filter(|w| *w == needle)
        .count()
}

struct RawHunk {
    old_start: i64,
    old_count: i64,
    new_start: i64,
    new_count: i64,
    raw_lines: Vec<String>,
}

fn hunk_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@"))
}

fn concat3(a: &[String], b: &[String], c: &[String]) -> Vec<String> {
    a.iter().chain(b.iter()).chain(c.iter()).cloned().collect()
}

fn extract_unique_hunks(
    repo: &Path,
    scope: &ScopeInfo,
    rel: &str,
    base_text: &str,
    target_text: &str,
) -> Result<Vec<Value>> {
    let base_lines = split_lines(&normalize_lf(base_text));
    let target_lines = split_lines(&normalize_lf(target_text));

    let raw = if scope.include_working_tree {
        git::run_str(
            repo,
            &["diff", "--no-color", "--ignore-cr-at-eol", "-U1", &scope.base_ref, "--", rel],
        )?
    } else {
        git::run_str(
            repo,
            &[
                "diff",
                "--no-color",
                "--ignore-cr-at-eol",
                "-U1",
                &scope.base_ref,
                &scope.target_ref,
                "--",
                rel,
            ],
        )?
    };
    let raw_diff = normalize_lf(&raw);

    let mut hunks: Vec<RawHunk> = Vec::new();
    let mut cur: Option<RawHunk> = None;
    for line in raw_diff.split('\n') {
        if let Some(m) = hunk_re().captures(line) {
            if let Some(c) = cur.take() {
                hunks.push(c);
            }
            let num_or = |i: usize, def: i64| -> i64 {
                m.get(i)
                    .and_then(|x| x.as_str().parse::<i64>().ok())
                    .unwrap_or(def)
            };
            cur = Some(RawHunk {
                old_start: num_or(1, 0),
                old_count: num_or(2, 1),
                new_start: num_or(3, 0),
                new_count: num_or(4, 1),
                raw_lines: Vec::new(),
            });
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        if line.starts_with("\\ No newline at end of file") {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('-') || line.starts_with('+') {
            c.raw_lines.push(line.to_string());
        }
    }
    if let Some(c) = cur.take() {
        hunks.push(c);
    }

    // Trim leading/trailing pure context inside each coalesced @@ hunk,
    // then expand outer context lines until uniquely anchored in base & target.
    let base_len = base_lines.len() as i64;
    let effective_base_len = if base_lines.last().map(String::as_str) == Some("") {
        (base_len - 1).max(0)
    } else {
        base_len
    };
    let mut atomic: Vec<Value> = Vec::new();
    for h in &hunks {
        let body = &h.raw_lines;
        let mut lead = 0usize;
        while lead < body.len() && body[lead].starts_with(' ') {
            lead += 1;
        }
        let mut trail = body.len();
        while trail > lead && body[trail - 1].starts_with(' ') {
            trail -= 1;
        }
        if lead >= trail {
            continue;
        }

        let change_old_start = if h.old_count == 0 {
            h.old_start
        } else {
            (h.old_start - 1).max(0)
        } + lead as i64;
        let change_new_start = if h.new_count == 0 {
            h.new_start
        } else {
            (h.new_start - 1).max(0)
        } + lead as i64;
        let mut removed: Vec<String> = Vec::new();
        let mut added: Vec<String> = Vec::new();
        for line in &body[lead..trail] {
            let text = line[1..].to_string();
            match line.as_bytes()[0] {
                b' ' => {
                    removed.push(text.clone());
                    added.push(text);
                }
                b'-' => removed.push(text),
                b'+' => added.push(text),
                _ => {}
            }
        }
        let rem_len = removed.len() as i64;
        let add_len = added.len() as i64;
        let at_eof = removed.is_empty() && change_old_start >= effective_base_len;

        let mut pre_count: i64 = 3;
        let mut post_count: i64 = if at_eof { 0 } else { 3 };
        for _step in 0..12 {
            let pre = js_slice(
                &base_lines,
                (change_old_start - pre_count).max(0),
                change_old_start,
            );
            let post = if at_eof {
                Vec::new()
            } else {
                js_slice(
                    &base_lines,
                    change_old_start + rem_len,
                    change_old_start + rem_len + post_count,
                )
            };
            let hits = count_slice_matches(&base_lines, &concat3(&pre, &removed, &post));

            let after_pre = js_slice(
                &target_lines,
                (change_new_start - pre_count).max(0),
                change_new_start,
            );
            let after_post = if at_eof {
                Vec::new()
            } else {
                js_slice(
                    &target_lines,
                    change_new_start + add_len,
                    change_new_start + add_len + post_count,
                )
            };
            let after_hits =
                count_slice_matches(&target_lines, &concat3(&after_pre, &added, &after_post));

            if hits == 1 && after_hits == 1 {
                break;
            }
            if change_old_start - pre_count > 0 {
                pre_count += 2;
            }
            if !at_eof && change_old_start + rem_len + post_count < base_len {
                post_count += 2;
            }
        }

        let pre_context = js_slice(
            &base_lines,
            (change_old_start - pre_count).max(0),
            change_old_start,
        );
        let post_context = if at_eof {
            Vec::new()
        } else {
            js_slice(
                &base_lines,
                change_old_start + rem_len,
                change_old_start + rem_len + post_count,
            )
        };
        let mut m = Map::new();
        m.insert("preContext".into(), json!(pre_context));
        m.insert("removedLines".into(), json!(removed));
        m.insert("addedLines".into(), json!(added));
        m.insert("postContext".into(), json!(post_context));
        if at_eof {
            m.insert("atEof".into(), json!(true));
        }
        atomic.push(Value::Object(m));
    }
    Ok(atomic)
}

fn is_shared_file(rel: &str) -> bool {
    let norm = rel.replace('\\', "/");
    shared_res().iter().any(|r| r.is_match(&norm))
}

// ---------------------------------------------------------------------------
// PS1 rendering
// ---------------------------------------------------------------------------

/// `buildEngineJsSource()` — the embedded engine, lines joined with `\n`.
fn engine_js_source() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        ENGINE_JS_RAW
            .replace("\r\n", "\n")
            .trim_end_matches('\n')
            .to_string()
    })
}

fn wrap_base64(b64: &str, width: usize) -> String {
    b64.as_bytes()
        .chunks(width)
        .map(|c| std::str::from_utf8(c).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\r\n")
}

fn gzip9(data: &[u8]) -> Result<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::new(9));
    enc.write_all(data)?;
    Ok(enc.finish()?)
}

fn sanitize_ascii_label(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn render_ps1_script(manifest: &Value, label: &str) -> Result<String> {
    let engine_js = engine_js_source();
    if engine_js.contains("'@") {
        bail!("Internal error: engineJs must not contain raw here-string terminator.");
    }
    let json_text = jsjson::stringify(manifest, None);
    let gz = gzip9(json_text.as_bytes())?;
    let wrapped = wrap_base64(&B64.encode(gz), 76);
    let engine_crlf = engine_js.replace("\r\n", "\n").replace('\n', "\r\n");
    let safe_label = sanitize_ascii_label(label);

    let ps_lines: Vec<String> = vec![
        "$ErrorActionPreference = 'Stop'".into(),
        format!("# VDI Universal Non-Destructive Packager ({safe_label})"),
        "$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) (\"vdi_apply_\" + [guid]::NewGuid().ToString(\"N\"))".into(),
        "New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null".into(),
        "$b64File = Join-Path $tmpDir \"payload.b64\"".into(),
        "$engFile = Join-Path $tmpDir \"engine.cjs\"".into(),
        "$payloadB64 = @'".into(),
        wrapped,
        "'@".into(),
        "$engineJs = @'".into(),
        engine_crlf,
        "'@".into(),
        "try {".into(),
        "  [System.IO.File]::WriteAllText($b64File, $payloadB64, [System.Text.Encoding]::ASCII)".into(),
        "  [System.IO.File]::WriteAllText($engFile, $engineJs, [System.Text.Encoding]::ASCII)".into(),
        "  $prevEap = $ErrorActionPreference".into(),
        "  $ErrorActionPreference = 'Continue'".into(),
        "  & node $engFile $b64File".into(),
        "  $nodeExit = $LASTEXITCODE".into(),
        "  $ErrorActionPreference = $prevEap".into(),
        "  if ($nodeExit -ne 0) { exit $nodeExit }".into(),
        "} finally {".into(),
        "  Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue".into(),
        "}".into(),
    ];
    let ps_text = ps_lines.join("\r\n") + "\r\n";

    // Offsets / codes reported in UTF-16 units like the JS `charCodeAt` loop.
    let mut offset = 0usize;
    for c in ps_text.chars() {
        let cp = c as u32;
        if cp > 127 {
            let code = if cp > 0xFFFF {
                0xD800 + ((cp - 0x10000) >> 10)
            } else {
                cp
            };
            bail!("Non-ASCII character detected in generated PS1 at offset {offset} (code {code}).");
        }
        offset += c.len_utf16();
    }
    Ok(ps_text)
}

fn manifest(t1a: &[Value], t1b: &[Value], t2: &[Value], t3: &[Value], del: &[String]) -> Value {
    let mut m = Map::new();
    m.insert("tier1A".into(), Value::Array(t1a.to_vec()));
    m.insert("tier1B".into(), Value::Array(t1b.to_vec()));
    m.insert("tier2".into(), Value::Array(t2.to_vec()));
    m.insert("tier3".into(), Value::Array(t3.to_vec()));
    m.insert("deletes".into(), json!(del));
    Value::Object(m)
}

fn manifest_with_chunks(chunks: &[Value]) -> Value {
    let mut m = Map::new();
    m.insert("tier1A".into(), Value::Array(Vec::new()));
    m.insert("tier1AChunks".into(), Value::Array(chunks.to_vec()));
    m.insert("tier1B".into(), Value::Array(Vec::new()));
    m.insert("tier2".into(), Value::Array(Vec::new()));
    m.insert("tier3".into(), Value::Array(Vec::new()));
    m.insert("deletes".into(), json!([]));
    Value::Object(m)
}

// ---------------------------------------------------------------------------
// self-test
// ---------------------------------------------------------------------------

struct Script {
    file_name: String,
    content: String,
}

struct SelfTestPlan {
    tier1a_paths: HashSet<String>,
    tier1b_paths: HashSet<String>,
    tier2_paths: HashSet<String>,
    tier3_paths: HashSet<String>,
    delete_paths: HashSet<String>,
    /// Optional per-file base ref override (used when packaging non-contiguous cherry-picked commits).
    base_ref_overrides: HashMap<String, String>,
    /// Optional per-file target scope override (for disjoint cherry-picked files).
    target_scope_overrides: HashMap<String, ScopeInfo>,
    /// Files modified across >= 2 non-contiguous commit segments (verified by apply + sentinel + idempotency).
    multi_segment_files: HashSet<String>,
}

fn idempotent_res() -> &'static [Regex; 4] {
    static R: OnceLock<[Regex; 4]> = OnceLock::new();
    R.get_or_init(|| {
        [
            re(r"Created new files\s*:\s*0"),
            re(r"Updated files\s*:\s*0"),
            re(r"Surgically patched\s*:\s*0"),
            re(r"Deleted files\s*:\s*0"),
        ]
    })
}

fn is_zero_change(out: &str) -> bool {
    idempotent_res().iter().all(|r| r.is_match(out))
}

fn self_test_generated_ps1(
    repo: &Path,
    scope: &ScopeInfo,
    scripts: &[Script],
    entries: &[Entry],
    plan: &SelfTestPlan,
) -> Result<()> {
    let sim = node::TempDir::new("vdi-selftest-base-")?;
    let sim_base = sim.path();

    // Prepare Windows-CRLF base sandbox containing colleague sentinel lines on Tier 3 JSON files
    let mut sentinels: Vec<(String, &str)> = Vec::new();
    for e in entries {
        let target_abs = sim_base.join(&e.path);
        if let Some(parent) = target_abs.parent() {
            fs::create_dir_all(parent)?;
        }
        let base_ref = plan
            .base_ref_overrides
            .get(&e.path)
            .map(String::as_str)
            .unwrap_or(&scope.base_ref);
        let Some(base_buf) = git::read_blob(repo, base_ref, &e.path) else {
            continue;
        };
        let ext = ext_lower(&e.path);
        if plan.tier3_paths.contains(&e.path) {
            let mut txt = lossy(&base_buf);
            let parsed = jsjson::parse(strip_bom(&txt))
                .with_context(|| format!("JSON.parse failed for {} (self-test base)", e.path))?;
            if let Value::Object(mut obj) = parsed {
                obj.insert(
                    "__vdiColleagueSentinelKey".into(),
                    json!({ "keepMe": "vdi-colleague-value" }),
                );
                sentinels.push((e.path.clone(), "__vdiColleagueSentinelKey"));
                txt = jsjson::stringify(&Value::Object(obj), Some("  ")) + "\n";
            }
            fs::write(target_abs, txt.as_bytes())?; // keep LF for JSON files
        } else if !is_binary_bytes(&ext, &base_buf) {
            // Force Windows CRLF on sandbox base code files
            let base_text = normalize_lf(&lossy(&base_buf));
            fs::write(target_abs, base_text.replace('\n', "\r\n").as_bytes())?;
        } else {
            fs::write(target_abs, &base_buf)?;
        }
    }

    // Apply all generated scripts once onto simulated VDI base
    for s in scripts {
        node::run_engine_in_sandbox(&s.content, sim_base).map_err(|err| {
            if !plan.multi_segment_files.is_empty() {
                anyhow::anyhow!(
                    "Các commit chọn rời rạc có phụ thuộc ngữ cảnh vào commit trung gian chưa được chọn (hãy chọn thêm commit ở giữa hoặc chọn dải liên tiếp).\nChi tiết: {err}"
                )
            } else {
                err
            }
        })?;
    }

    // Verify JSON LF & colleague sentinel preserved
    for (rel, key) in &sentinels {
        let raw = lossy(&fs::read(sim_base.join(rel))?);
        if raw.contains("\r\n") {
            bail!("Lỗi kiểm thử xuống dòng (EOL): tệp {rel} bị đổi sang CRLF trong quá trình chạy thử.");
        }
        let parsed: Value = serde_json::from_str(&raw)
            .with_context(|| format!("Tệp JSON {rel} bị lỗi cú pháp sau khi chạy thử áp bản vá"))?;
        let keep = parsed
            .get(*key)
            .and_then(|v| v.get("keepMe"))
            .and_then(Value::as_str);
        if keep != Some("vdi-colleague-value") {
            bail!("Cảnh báo an toàn: khóa JSON của đồng nghiệp trong {rel} bị mất khi chạy thử.");
        }
    }

    // Verify Tier 1A / 1B / 2 outputs match expected target content & deletions actually happened
    for rel in &plan.delete_paths {
        if sim_base.join(rel).exists() {
            bail!("Kiểm thử xóa tệp thất bại: {rel} vẫn còn tồn tại sau khi áp dụng.");
        }
    }
    for rel in &plan.tier1a_paths {
        let target_scope = plan.target_scope_overrides.get(rel).unwrap_or(scope);
        let expected = read_target_buffer(repo, target_scope, rel)?
            .with_context(|| format!("Không tìm thấy tệp nhị phân đích {rel} khi kiểm thử"))?;
        let actual = fs::read(sim_base.join(rel))
            .with_context(|| format!("Không thấy tệp nhị phân {rel} sau khi chạy thử trong sandbox"))?;
        if actual != expected {
            bail!("Nội dung tệp nhị phân {rel} không khớp với bản gốc sau khi chạy thử đóng gói.");
        }
    }
    for rel in plan.tier1b_paths.iter().chain(plan.tier2_paths.iter()) {
        if plan.multi_segment_files.contains(rel) {
            continue;
        }
        let target_scope = plan.target_scope_overrides.get(rel).unwrap_or(scope);
        let expected = read_target_buffer(repo, target_scope, rel)?
            .with_context(|| format!("Không tìm thấy tệp đích {rel} khi kiểm thử"))?;
        let actual = fs::read(sim_base.join(rel))
            .with_context(|| format!("Không thấy tệp {rel} sau khi chạy thử trong sandbox"))?;
        if normalize_lf(strip_bom(&lossy(&actual))) != normalize_lf(strip_bom(&lossy(&expected))) {
            bail!("Nội dung tệp {rel} không khớp sau khi chạy thử áp bản vá (self-test). Có thể do hai đoạn thay đổi giống nhau gần nhau hoặc commit chọn chưa liền mạch.");
        }
    }

    // Second pass must be 100% ALREADY up-to-date
    for s in scripts {
        let out2 = node::run_engine_in_sandbox(&s.content, sim_base)?;
        if !is_zero_change(&out2) {
            bail!("Kiểm thử chạy lại lần 2 (idempotency) thất bại trên {}:\n{}", s.file_name, out2);
        }
    }

    // Test idempotency against an ISOLATED snapshot of the target state (NEVER mutate live `repo`)
    let sim_target_dir = node::TempDir::new("vdi-selftest-target-")?;
    let sim_target = sim_target_dir.path();
    for e in entries {
        if e.status == "D" || plan.delete_paths.contains(&e.path) {
            continue;
        }
        let dst = sim_target.join(&e.path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        if plan.multi_segment_files.contains(&e.path) {
            let applied_path = sim_base.join(&e.path);
            if applied_path.exists() {
                fs::copy(&applied_path, &dst)?;
            }
            continue;
        }
        let target_scope = plan.target_scope_overrides.get(&e.path).unwrap_or(scope);
        let Some(target_buf) = read_target_buffer(repo, target_scope, &e.path)? else {
            continue;
        };
        fs::write(dst, &target_buf)?;
    }
    for s in scripts {
        let out_cur = node::run_engine_in_sandbox(&s.content, sim_target)?;
        if !is_zero_change(&out_cur) {
            bail!(
                "Kiểm thử trạng thái đích thất bại trên {} (script vẫn sửa file dù mã nguồn đã mới nhất):\n{}",
                s.file_name,
                out_cur
            );
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn classify_entry_into_tiers(
    repo: &Path,
    scope: &ScopeInfo,
    entry: &Entry,
    tier1a: &mut Vec<Value>,
    tier1b: &mut Vec<Value>,
    tier2: &mut Vec<Value>,
    tier3: &mut Vec<Value>,
    deletes: &mut Vec<String>,
) -> Result<()> {
    let ext = ext_lower(&entry.path);
    if entry.status == "D" {
        if !is_shared_file(&entry.path) {
            deletes.push(entry.path.clone());
        }
        return Ok(());
    }

    let Some(target_buf) = read_target_buffer(repo, scope, &entry.path)? else {
        return Ok(());
    };

    if is_binary_bytes(&ext, &target_buf) {
        let mut m = Map::new();
        m.insert("path".into(), json!(entry.path));
        m.insert("b64".into(), json!(B64.encode(&target_buf)));
        m.insert("sha256".into(), json!(sha256_hex(&target_buf)));
        m.insert("bytes".into(), json!(target_buf.len()));
        tier1a.push(Value::Object(m));
        return Ok(());
    }

    let base_buf = if entry.status == "A" {
        None
    } else {
        git::read_blob(repo, &scope.base_ref, &entry.path)
    };
    let Some(base_buf) = base_buf else {
        let target_lf = normalize_lf(&lossy(&target_buf));
        let mut m = Map::new();
        m.insert("path".into(), json!(entry.path));
        m.insert("contentB64".into(), json!(B64.encode(target_lf.as_bytes())));
        m.insert("sha256".into(), json!(sha256_hex(target_lf.as_bytes())));
        tier1b.push(Value::Object(m));
        return Ok(());
    };

    let base_raw = lossy(&base_buf);
    let target_raw = lossy(&target_buf);
    if normalize_lf(&base_raw) == normalize_lf(&target_raw) {
        return Ok(());
    }

    if ext == ".json" {
        let b = jsjson::parse(strip_bom(&base_raw));
        let t = jsjson::parse(strip_bom(&target_raw));
        if let (Ok(Value::Object(bo)), Ok(Value::Object(to))) = (b, t) {
            if !jsjson::has_key_deletions_or_shrink(&bo, &to) {
                let delta = jsjson::extract_json_delta(&bo, &to);
                if !delta.is_empty() {
                    let mut m = Map::new();
                    m.insert("path".into(), json!(entry.path));
                    m.insert("delta".into(), Value::Object(delta));
                    tier3.push(Value::Object(m));
                    return Ok(());
                }
            }
        }
        // Fall through to Tier 2 hunk patching on deletions, shrink, empty delta, or malformed JSON
    }

    let hunks = extract_unique_hunks(repo, scope, &entry.path, &base_raw, &target_raw)?;
    if !hunks.is_empty() {
        let mut m = Map::new();
        m.insert("path".into(), json!(entry.path));
        m.insert("hunks".into(), Value::Array(hunks));
        tier2.push(Value::Object(m));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// public API
// ---------------------------------------------------------------------------

/// Port of `packVdiScripts(repoPath, options)`. Returns the same JSON shape:
/// `{ ok, scope, counts, files, outputs:[{fileName,absPath,sizeBytes,content}], selfTestPassed }`.
pub fn pack_vdi_scripts(repo: &Path, opts: &VdiOptions) -> Result<Value> {
    if repo.as_os_str().is_empty() || !repo.exists() {
        bail!("Thư mục repo không tồn tại.");
    }
    if !repo.join(".git").exists() {
        bail!("Thư mục hiện tại không phải git repository.");
    }

    let filter = FilterOpts {
        exclude_docs: opts.exclude_docs,
        include_png: opts.include_png,
        extra_excludes: opts
            .extra_excludes
            .split(['\r', '\n', ','])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    };

    let mut tier1a: Vec<Value> = Vec::new();
    let mut tier1b: Vec<Value> = Vec::new();
    let mut tier2: Vec<Value> = Vec::new();
    let mut tier3: Vec<Value> = Vec::new();
    let mut deletes: Vec<String> = Vec::new();
    let mut base_ref_overrides: HashMap<String, String> = HashMap::new();
    let mut target_scope_overrides: HashMap<String, ScopeInfo> = HashMap::new();
    let mut multi_segment_files: HashSet<String> = HashSet::new();

    let (scope, entries) = if opts.scope == "commits" {
        let (overall_scope, segments) =
            build_commit_segments(repo, &opts.selected_commits, opts.include_working_tree)?;
        if segments.len() == 1 {
            let single_scope = segments.into_iter().next().unwrap().scope;
            let entries = collect_changed_entries(repo, &single_scope, &filter)?;
            if entries.is_empty() {
                bail!(
                    "Không có file thay đổi nào trong phạm vi \"{}\".",
                    single_scope.label
                );
            }
            for entry in &entries {
                classify_entry_into_tiers(
                    repo,
                    &single_scope,
                    entry,
                    &mut tier1a,
                    &mut tier1b,
                    &mut tier2,
                    &mut tier3,
                    &mut deletes,
                )?;
            }
            (single_scope, entries)
        } else {
            // Non-contiguous cherry-pick commits: group per-file changes across chronological segments
            let mut per_file: HashMap<String, Vec<(ScopeInfo, Entry)>> = HashMap::new();
            for seg in &segments {
                let seg_entries = collect_changed_entries(repo, &seg.scope, &filter)?;
                for e in seg_entries {
                    per_file
                        .entry(e.path.clone())
                        .or_default()
                        .push((seg.scope.clone(), e));
                }
            }
            if per_file.is_empty() {
                bail!(
                    "Không có file thay đổi nào trong phạm vi \"{}\".",
                    overall_scope.label
                );
            }

            let mut sorted_paths: Vec<String> = per_file.keys().cloned().collect();
            sorted_paths.sort_by(|a, b| locale_compare(a, b));
            let mut combined_entries: Vec<Entry> = Vec::with_capacity(sorted_paths.len());

            for rel in sorted_paths {
                let touches = per_file.remove(&rel).unwrap_or_default();
                if touches.is_empty() {
                    continue;
                }
                let first_base = touches[0].0.base_ref.clone();
                let last_entry = touches[touches.len() - 1].1.clone();
                base_ref_overrides.insert(rel.clone(), first_base);
                combined_entries.push(last_entry.clone());

                if touches.len() == 1 {
                    let (seg_scope, entry) = &touches[0];
                    target_scope_overrides.insert(rel.clone(), seg_scope.clone());
                    classify_entry_into_tiers(
                        repo,
                        seg_scope,
                        entry,
                        &mut tier1a,
                        &mut tier1b,
                        &mut tier2,
                        &mut tier3,
                        &mut deletes,
                    )?;
                    continue;
                }

                // Multi-segment file (modified in >= 2 non-contiguous picked commits).
                // First check whether any unpicked commit between segments actually modified `rel`.
                // When the file blob is identical across every gap (i.e. skipped commits only touched
                // OTHER files), coalesce into one clean `first_base..last_target` diff so sequential
                // segment hunks never mutate each other's added lines and break Pass 2 idempotency!
                let (last_scope, _) = &touches[touches.len() - 1];
                let mut contiguous_for_file = true;
                for w in touches.windows(2) {
                    let prev_buf = read_target_buffer(repo, &w[0].0, &rel)?
                        .map(|b| normalize_lf(&lossy(&b)));
                    let next_base = git::read_blob(repo, &w[1].0.base_ref, &rel)
                        .map(|b| normalize_lf(&lossy(&b)));
                    if prev_buf != next_base {
                        contiguous_for_file = false;
                        break;
                    }
                }
                if contiguous_for_file {
                    let first_base_ref = touches[0].0.base_ref.clone();
                    let coalesced_scope = ScopeInfo {
                        base_ref: first_base_ref.clone(),
                        target_ref: last_scope.target_ref.clone(),
                        include_working_tree: last_scope.include_working_tree,
                        ..overall_scope.clone()
                    };
                    let first_created = touches[0].1.status == "A"
                        || git::read_blob(repo, &first_base_ref, &rel).is_none();
                    let coalesced_status = if last_entry.status == "D" {
                        "D".to_string()
                    } else if first_created {
                        "A".to_string()
                    } else {
                        "M".to_string()
                    };
                    let coalesced_entry = Entry {
                        status: coalesced_status,
                        path: rel.clone(),
                    };
                    target_scope_overrides.insert(rel.clone(), coalesced_scope.clone());
                    classify_entry_into_tiers(
                        repo,
                        &coalesced_scope,
                        &coalesced_entry,
                        &mut tier1a,
                        &mut tier1b,
                        &mut tier2,
                        &mut tier3,
                        &mut deletes,
                    )?;
                    continue;
                }

                multi_segment_files.insert(rel.clone());
                let ext = ext_lower(&rel);
                if last_entry.status == "D" {
                    if !is_shared_file(&rel) {
                        deletes.push(rel.clone());
                    }
                    continue;
                }

                let Some(last_target_buf) = read_target_buffer(repo, last_scope, &rel)? else {
                    continue;
                };

                if is_binary_bytes(&ext, &last_target_buf) {
                    target_scope_overrides.insert(rel.clone(), last_scope.clone());
                    let mut m = Map::new();
                    m.insert("path".into(), json!(rel));
                    m.insert("b64".into(), json!(B64.encode(&last_target_buf)));
                    m.insert("sha256".into(), json!(sha256_hex(&last_target_buf)));
                    m.insert("bytes".into(), json!(last_target_buf.len()));
                    tier1a.push(Value::Object(m));
                    continue;
                }

                let first_created = touches[0].1.status == "A"
                    || git::read_blob(repo, &touches[0].0.base_ref, &rel).is_none();

                if first_created {
                    // Verify no unpicked commit modified this newly created file between segments
                    for w in touches.windows(2) {
                        let prev_buf = read_target_buffer(repo, &w[0].0, &rel)?
                            .map(|b| normalize_lf(&lossy(&b)))
                            .unwrap_or_default();
                        let next_base = git::read_blob(repo, &w[1].0.base_ref, &rel)
                            .map(|b| normalize_lf(&lossy(&b)))
                            .unwrap_or_default();
                        if prev_buf != next_base {
                            bail!(
                                "File moi \"{rel}\" co commit trung gian chua duoc chon sua chen vao giua — hay chon them commit lien quan de tranh mat noi dung."
                            );
                        }
                    }
                    let target_lf = normalize_lf(&lossy(&last_target_buf));
                    let mut m = Map::new();
                    m.insert("path".into(), json!(rel));
                    m.insert("contentB64".into(), json!(B64.encode(target_lf.as_bytes())));
                    m.insert("sha256".into(), json!(sha256_hex(target_lf.as_bytes())));
                    tier1b.push(Value::Object(m));
                    continue;
                }

                if ext == ".json" {
                    let mut merged_delta = Map::new();
                    let mut json_ok = true;
                    for (seg_scope, seg_entry) in &touches {
                        if seg_entry.status == "D" {
                            continue;
                        }
                        let Some(sb) = git::read_blob(repo, &seg_scope.base_ref, &rel) else {
                            json_ok = false;
                            break;
                        };
                        let Some(tb) = read_target_buffer(repo, seg_scope, &rel)? else {
                            json_ok = false;
                            break;
                        };
                        let b = jsjson::parse(strip_bom(&lossy(&sb)));
                        let t = jsjson::parse(strip_bom(&lossy(&tb)));
                        if let (Ok(Value::Object(bo)), Ok(Value::Object(to))) = (b, t) {
                            if jsjson::has_key_deletions_or_shrink(&bo, &to) {
                                json_ok = false;
                                break;
                            }
                            let seg_delta = jsjson::extract_json_delta(&bo, &to);
                            jsjson::merge_json_objects(&mut merged_delta, &seg_delta);
                        } else {
                            json_ok = false;
                            break;
                        }
                    }
                    if json_ok && !merged_delta.is_empty() {
                        let mut m = Map::new();
                        m.insert("path".into(), json!(rel));
                        m.insert("delta".into(), Value::Object(merged_delta));
                        tier3.push(Value::Object(m));
                        continue;
                    }
                }

                // Multi-segment text/code: extract hunks per segment in chronological order
                let mut all_hunks: Vec<Value> = Vec::new();
                for (seg_scope, seg_entry) in &touches {
                    if seg_entry.status == "D" {
                        continue;
                    }
                    let Some(sb) = git::read_blob(repo, &seg_scope.base_ref, &rel) else {
                        continue;
                    };
                    let Some(tb) = read_target_buffer(repo, seg_scope, &rel)? else {
                        continue;
                    };
                    let base_raw = lossy(&sb);
                    let target_raw = lossy(&tb);
                    if normalize_lf(&base_raw) == normalize_lf(&target_raw) {
                        continue;
                    }
                    let hunks =
                        extract_unique_hunks(repo, seg_scope, &rel, &base_raw, &target_raw)?;
                    all_hunks.extend(hunks);
                }
                if !all_hunks.is_empty() {
                    let mut m = Map::new();
                    m.insert("path".into(), json!(rel));
                    m.insert("hunks".into(), Value::Array(all_hunks));
                    tier2.push(Value::Object(m));
                }
            }
            (overall_scope, combined_entries)
        }
    } else {
        let scope = resolve_scope(repo, opts)?;
        let entries = collect_changed_entries(repo, &scope, &filter)?;
        if entries.is_empty() {
            bail!(
                "Không có file thay đổi nào trong phạm vi \"{}\".",
                scope.label
            );
        }
        for entry in &entries {
            classify_entry_into_tiers(
                repo,
                &scope,
                entry,
                &mut tier1a,
                &mut tier1b,
                &mut tier2,
                &mut tier3,
                &mut deletes,
            )?;
        }
        (scope, entries)
    };

    let total = tier1a.len() + tier1b.len() + tier2.len() + tier3.len() + deletes.len();
    if total == 0 {
        bail!("Không có nội dung diff thực sự cần đóng gói (chỉ thay đổi CRLF/whitespace).");
    }

    // Ensure .git/info/exclude ignores vdi-apply*.ps1
    let exclude_file = repo.join(".git").join("info").join("exclude");
    if exclude_file.exists() {
        let cur = lossy(&fs::read(&exclude_file)?);
        if !cur.contains("vdi-apply*.ps1") {
            let mut f = fs::OpenOptions::new().append(true).open(exclude_file)?;
            f.write_all(b"\nvdi-apply*.ps1\nvdi-apply-assets-*.ps1\n")?;
        }
    }

    let mut scripts: Vec<Script> = Vec::new();
    let single = render_ps1_script(
        &manifest(&tier1a, &tier1b, &tier2, &tier3, &deletes),
        &format!("all | {}", scope.label),
    )?;

    if single.len() <= MAX_CLIPBOARD_PS1_BYTES {
        scripts.push(Script {
            file_name: "vdi-apply.ps1".into(),
            content: single,
        });
    } else {
        // 1. Pack ALL code tiers (deletes + tier3 + tier2 + tier1B) into scripts strictly <= MAX_CLIPBOARD_PS1_BYTES.
        let code_all = render_ps1_script(
            &manifest(&[], &tier1b, &tier2, &tier3, &deletes),
            &format!("code | {}", scope.label),
        )?;
        if code_all.len() <= MAX_CLIPBOARD_PS1_BYTES {
            scripts.push(Script {
                file_name: "vdi-apply.ps1".into(),
                content: code_all,
            });
        } else {
        const RAW_TEXT_CHUNK_BYTES: usize = 80 * 1024;
        let mut part_num = 1usize;
        let next_code_file_name = |n: &mut usize| -> (usize, String) {
            let cur = *n;
            *n += 1;
            let name = if cur == 1 {
                "vdi-apply.ps1".to_string()
            } else {
                format!("vdi-apply-part-{cur}.ps1")
            };
            (cur, name)
        };

        let mut cur_t1b: Vec<Value> = Vec::new();
        let mut cur_t2: Vec<Value> = Vec::new();
        let mut cur_t3: Vec<Value> = Vec::new();
        let mut cur_dels: Vec<String> = Vec::new();

        let batch_has_items = |t1b: &[Value], t2: &[Value], t3: &[Value], dels: &[String]| {
            !t1b.is_empty() || !t2.is_empty() || !t3.is_empty() || !dels.is_empty()
        };

        let flush_code_batch = |t1b: &mut Vec<Value>,
                                t2: &mut Vec<Value>,
                                t3: &mut Vec<Value>,
                                dels: &mut Vec<String>,
                                pn: &mut usize,
                                out: &mut Vec<Script>|
         -> Result<()> {
            if !batch_has_items(t1b, t2, t3, dels) {
                return Ok(());
            }
            let (idx, file_name) = next_code_file_name(pn);
            let content = render_ps1_script(
                &manifest(&[], t1b, t2, t3, dels),
                &format!("code-{idx} | {}", scope.label),
            )?;
            if content.len() > MAX_CLIPBOARD_PS1_BYTES {
                bail!("Một phần script code ({file_name}) vẫn vượt ngưỡng 145 KB ({} bytes).", content.len());
            }
            out.push(Script { file_name, content });
            t1b.clear();
            t2.clear();
            t3.clear();
            dels.clear();
            Ok(())
        };

        for del in &deletes {
            let mut cand_dels = cur_dels.clone();
            cand_dels.push(del.clone());
            let try_ps = render_ps1_script(
                &manifest(&[], &cur_t1b, &cur_t2, &cur_t3, &cand_dels),
                &format!("code-{part_num} | {}", scope.label),
            )?;
            if try_ps.len() <= MAX_CLIPBOARD_PS1_BYTES {
                cur_dels = cand_dels;
            } else {
                flush_code_batch(&mut cur_t1b, &mut cur_t2, &mut cur_t3, &mut cur_dels, &mut part_num, &mut scripts)?;
                cur_dels.push(del.clone());
            }
        }

        for item in &tier3 {
            let mut cand_t3 = cur_t3.clone();
            cand_t3.push(item.clone());
            let try_ps = render_ps1_script(
                &manifest(&[], &cur_t1b, &cur_t2, &cand_t3, &cur_dels),
                &format!("code-{part_num} | {}", scope.label),
            )?;
            if try_ps.len() <= MAX_CLIPBOARD_PS1_BYTES {
                cur_t3 = cand_t3;
            } else {
                flush_code_batch(&mut cur_t1b, &mut cur_t2, &mut cur_t3, &mut cur_dels, &mut part_num, &mut scripts)?;
                let solo = render_ps1_script(
                    &manifest(&[], &[], &[], std::slice::from_ref(item), &[]),
                    &format!("code-{part_num} | {}", scope.label),
                )?;
                if solo.len() > MAX_CLIPBOARD_PS1_BYTES {
                    let rel = item["path"].as_str().unwrap_or("file.json");
                    bail!("Thay đổi JSON trên `{rel}` vượt quá 145 KB ngay cả khi tách riêng ({} bytes).", solo.len());
                }
                cur_t3.push(item.clone());
            }
        }

        // Expand any individual tier2 item whose hunks exceed 145KB solo so large refactored files split cleanly
        let mut expanded_t2: Vec<Value> = Vec::new();
        for item in &tier2 {
            let solo = render_ps1_script(
                &manifest(&[], &[], std::slice::from_ref(item), &[], &[]),
                &format!("code-probe | {}", scope.label),
            )?;
            if solo.len() <= MAX_CLIPBOARD_PS1_BYTES {
                expanded_t2.push(item.clone());
            } else if let Some(hunks) = item.get("hunks").and_then(Value::as_array) {
                if hunks.len() <= 1 {
                    let rel = item["path"].as_str().unwrap_or("file");
                    bail!("Thay đổi 1 hunk trên `{rel}` vượt quá 145 KB ngay cả khi tách riêng ({} bytes).", solo.len());
                }
                let rel = item["path"].as_str().unwrap_or_default();
                for h in hunks {
                    expanded_t2.push(json!({ "path": rel, "hunks": [h] }));
                }
            }
        }

        for item in &expanded_t2 {
            let mut cand_t2 = cur_t2.clone();
            cand_t2.push(item.clone());
            let try_ps = render_ps1_script(
                &manifest(&[], &cur_t1b, &cand_t2, &cur_t3, &cur_dels),
                &format!("code-{part_num} | {}", scope.label),
            )?;
            if try_ps.len() <= MAX_CLIPBOARD_PS1_BYTES {
                cur_t2 = cand_t2;
            } else {
                flush_code_batch(&mut cur_t1b, &mut cur_t2, &mut cur_t3, &mut cur_dels, &mut part_num, &mut scripts)?;
                let solo = render_ps1_script(
                    &manifest(&[], &[], std::slice::from_ref(item), &[], &[]),
                    &format!("code-{part_num} | {}", scope.label),
                )?;
                if solo.len() > MAX_CLIPBOARD_PS1_BYTES {
                    let rel = item["path"].as_str().unwrap_or("file");
                    bail!("Một hunk trên `{rel}` vượt quá 145 KB ngay cả khi tách riêng ({} bytes).", solo.len());
                }
                cur_t2.push(item.clone());
            }
        }

        for item in &tier1b {
            let solo = render_ps1_script(
                &manifest(&[], std::slice::from_ref(item), &[], &[], &[]),
                &format!("code-probe | {}", scope.label),
            )?;
            if solo.len() > MAX_CLIPBOARD_PS1_BYTES {
                flush_code_batch(&mut cur_t1b, &mut cur_t2, &mut cur_t3, &mut cur_dels, &mut part_num, &mut scripts)?;
                let rel_path = item["path"].as_str().unwrap_or_default();
                let sha = item["sha256"].as_str().unwrap_or_default();
                let raw_bytes = B64.decode(item["contentB64"].as_str().unwrap_or_default())?;
                let raw_parts: Vec<&[u8]> = raw_bytes.chunks(RAW_TEXT_CHUNK_BYTES).collect();
                let total_parts = raw_parts.len().max(1);
                for (pi, slice) in raw_parts.into_iter().enumerate() {
                    let (idx, file_name) = next_code_file_name(&mut part_num);
                    let mut cm = Map::new();
                    cm.insert("path".into(), json!(rel_path));
                    cm.insert("partIndex".into(), json!(pi + 1));
                    cm.insert("totalParts".into(), json!(total_parts));
                    cm.insert("sha256".into(), json!(sha));
                    cm.insert("chunkB64".into(), json!(B64.encode(slice)));
                    let ps_chunk = render_ps1_script(
                        &manifest_with_chunks(&[Value::Object(cm)]),
                        &format!("code-{idx} ({}/{total_parts}) | {}", pi + 1, scope.label),
                    )?;
                    if ps_chunk.len() > MAX_CLIPBOARD_PS1_BYTES {
                        bail!("Phần chunk `{file_name}` của `{rel_path}` vượt quá 145 KB.");
                    }
                    scripts.push(Script { file_name, content: ps_chunk });
                }
                continue;
            }

            let mut cand_t1b = cur_t1b.clone();
            cand_t1b.push(item.clone());
            let try_ps = render_ps1_script(
                &manifest(&[], &cand_t1b, &cur_t2, &cur_t3, &cur_dels),
                &format!("code-{part_num} | {}", scope.label),
            )?;
            if try_ps.len() <= MAX_CLIPBOARD_PS1_BYTES {
                cur_t1b = cand_t1b;
            } else {
                flush_code_batch(&mut cur_t1b, &mut cur_t2, &mut cur_t3, &mut cur_dels, &mut part_num, &mut scripts)?;
                cur_t1b.push(item.clone());
            }
        }

        flush_code_batch(&mut cur_t1b, &mut cur_t2, &mut cur_t3, &mut cur_dels, &mut part_num, &mut scripts)?;
        }

        // 2. Pack binaries (`tier1A`) into `vdi-apply-assets-N.ps1` <= 145KB.
        //    If a SINGLE binary asset exceeds 145KB on its own (e.g. crisp high-res PNG background),
        //    split its raw bytes losslessly into `tier1AChunks` verified by SHA-256 on VDI!
        if !tier1a.is_empty() {
            const RAW_BINARY_CHUNK_BYTES: usize = 80 * 1024;
            let assets = |chunk: &[Value], idx: usize| -> Result<String> {
                render_ps1_script(
                    &manifest(chunk, &[], &[], &[], &[]),
                    &format!("assets-{idx} | {}", scope.label),
                )
            };
            let mut chunk: Vec<Value> = Vec::new();
            let mut chunk_idx = 1usize;

            for bin in &tier1a {
                let solo = assets(std::slice::from_ref(bin), chunk_idx)?;
                if solo.len() > MAX_CLIPBOARD_PS1_BYTES {
                    // Flush any accumulated smaller binaries first
                    if !chunk.is_empty() {
                        scripts.push(Script {
                            file_name: format!("vdi-apply-assets-{chunk_idx}.ps1"),
                            content: assets(&chunk, chunk_idx)?,
                        });
                        chunk_idx += 1;
                        chunk.clear();
                    }
                    let rel_path = bin["path"].as_str().unwrap_or_default();
                    let sha = bin["sha256"].as_str().unwrap_or_default();
                    let raw_bytes = B64.decode(bin["b64"].as_str().unwrap_or_default())?;
                    let raw_parts: Vec<&[u8]> = raw_bytes.chunks(RAW_BINARY_CHUNK_BYTES).collect();
                    let total_parts = raw_parts.len().max(1);
                    for (pi, slice) in raw_parts.into_iter().enumerate() {
                        let mut cm = Map::new();
                        cm.insert("path".into(), json!(rel_path));
                        cm.insert("partIndex".into(), json!(pi + 1));
                        cm.insert("totalParts".into(), json!(total_parts));
                        cm.insert("sha256".into(), json!(sha));
                        cm.insert("chunkB64".into(), json!(B64.encode(slice)));
                        let ps_chunk = render_ps1_script(
                            &manifest_with_chunks(&[Value::Object(cm)]),
                            &format!("assets-{chunk_idx} ({}/{total_parts}) | {}", pi + 1, scope.label),
                        )?;
                        scripts.push(Script {
                            file_name: format!("vdi-apply-assets-{chunk_idx}.ps1"),
                            content: ps_chunk,
                        });
                        chunk_idx += 1;
                    }
                    continue;
                }

                let mut candidate = chunk.clone();
                candidate.push(bin.clone());
                let test_ps = assets(&candidate, chunk_idx)?;
                if test_ps.len() > MAX_CLIPBOARD_PS1_BYTES && !chunk.is_empty() {
                    scripts.push(Script {
                        file_name: format!("vdi-apply-assets-{chunk_idx}.ps1"),
                        content: assets(&chunk, chunk_idx)?,
                    });
                    chunk_idx += 1;
                    chunk = vec![bin.clone()];
                } else {
                    chunk = candidate;
                }
            }
            if !chunk.is_empty() {
                scripts.push(Script {
                    file_name: format!("vdi-apply-assets-{chunk_idx}.ps1"),
                    content: assets(&chunk, chunk_idx)?,
                });
            }
        }
    }

    // Enforce clipboard byte limit across ALL generated scripts (both code & assets)
    for s in &scripts {
        if s.content.len() > MAX_CLIPBOARD_PS1_BYTES {
            bail!(
                "File script {} ({} bytes) vượt quá giới hạn 145 KB clipboard.",
                s.file_name,
                s.content.len()
            );
        }
    }

    // Self-test BEFORE deleting previous scripts or writing final files
    let extract_set = |items: &[Value]| -> HashSet<String> {
        items
            .iter()
            .filter_map(|v| v.get("path").and_then(Value::as_str).map(str::to_string))
            .collect()
    };
    let plan = SelfTestPlan {
        tier1a_paths: extract_set(&tier1a),
        tier1b_paths: extract_set(&tier1b),
        tier2_paths: extract_set(&tier2),
        tier3_paths: extract_set(&tier3),
        delete_paths: deletes.iter().cloned().collect(),
        base_ref_overrides,
        target_scope_overrides,
        multi_segment_files,
    };
    self_test_generated_ps1(repo, &scope, &scripts, &entries, &plan)?;

    // Remove old generated vdi-apply*.ps1 scripts in repo root only after self-test passes
    for e in fs::read_dir(repo)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if vdi_generated_re().is_match(&name) {
            fs::remove_file(e.path())?;
        }
    }

    let mut outputs: Vec<Value> = Vec::new();
    for s in &scripts {
        let dest = repo.join(&s.file_name);
        fs::write(&dest, s.content.as_bytes())?;
        let mut m = Map::new();
        m.insert("fileName".into(), json!(s.file_name));
        m.insert("absPath".into(), json!(dest.to_string_lossy()));
        m.insert("sizeBytes".into(), json!(s.content.len()));
        m.insert("content".into(), json!(s.content));
        outputs.push(Value::Object(m));
    }

    // Record HEAD SHA for future "latest" incremental packing
    if let Some(sp) = opts.state_path.as_ref().filter(|p| !p.as_os_str().is_empty()) {
        let head = git::run_str(repo, &["rev-parse", "HEAD"])?.trim().to_string();
        if let Some(parent) = sp.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut st = Map::new();
        st.insert("headSha".into(), json!(head));
        st.insert(
            "packedAt".into(),
            json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        );
        st.insert("label".into(), json!(scope.label));
        fs::write(sp, jsjson::stringify(&Value::Object(st), Some("  ")))?;
    }

    let path_of = |v: &Value| v["path"].as_str().unwrap_or_default().to_string();
    let mut counts = Map::new();
    counts.insert("tier1A".into(), json!(tier1a.len()));
    counts.insert("tier1B".into(), json!(tier1b.len()));
    counts.insert("tier2".into(), json!(tier2.len()));
    counts.insert("tier3".into(), json!(tier3.len()));
    counts.insert("deletes".into(), json!(deletes.len()));
    counts.insert("total".into(), json!(total));

    let tier2_files: Vec<String> = tier2
        .iter()
        .map(|x| {
            let n = x["hunks"].as_array().map(Vec::len).unwrap_or(0);
            format!("{} ({n} hunk)", path_of(x))
        })
        .collect();
    let mut files = Map::new();
    files.insert("tier1A".into(), json!(tier1a.iter().map(path_of).collect::<Vec<_>>()));
    files.insert("tier1B".into(), json!(tier1b.iter().map(path_of).collect::<Vec<_>>()));
    files.insert("tier2".into(), json!(tier2_files));
    files.insert("tier3".into(), json!(tier3.iter().map(path_of).collect::<Vec<_>>()));
    files.insert("deletes".into(), json!(deletes));

    let mut result = Map::new();
    result.insert("ok".into(), json!(true));
    result.insert("scope".into(), scope.to_json());
    result.insert("counts".into(), Value::Object(counts));
    result.insert("files".into(), Value::Object(files));
    result.insert("outputs".into(), Value::Array(outputs));
    result.insert("selfTestPassed".into(), json!(true));
    Ok(Value::Object(result))
}

/// Port of the legacy server's `listVdiFiles(repoPath)`: `vdi-apply*.ps1` files in the
/// repo root as `{ name, absPath, sizeBytes, updatedAt }`, `vdi-apply.ps1` first.
pub fn list_vdi_files(repo: &Path) -> Vec<Value> {
    if repo.as_os_str().is_empty() || !repo.exists() {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(repo) else {
        return Vec::new();
    };
    let mut items: Vec<(String, Value)> = Vec::new();
    for e in rd.flatten() {
        let is_file = e.file_type().map(|t| t.is_file()).unwrap_or(false);
        let name = e.file_name().to_string_lossy().into_owned();
        if !is_file || !vdi_file_re().is_match(&name) {
            continue;
        }
        let full = repo.join(&name);
        let Ok(meta) = fs::metadata(&full) else {
            continue;
        };
        let updated = meta
            .modified()
            .map(|t| {
                chrono::DateTime::<chrono::Utc>::from(t)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            })
            .unwrap_or_default();
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("absPath".into(), json!(full.to_string_lossy()));
        m.insert("sizeBytes".into(), json!(meta.len()));
        m.insert("updatedAt".into(), json!(updated));
        items.push((name, Value::Object(m)));
    }
    items.sort_by(|(a, _), (b, _)| {
        if a == "vdi-apply.ps1" {
            return std::cmp::Ordering::Less;
        }
        if b == "vdi-apply.ps1" {
            return std::cmp::Ordering::Greater;
        }
        locale_compare(a, b)
    });
    items.into_iter().map(|(_, v)| v).collect()
}

/// Decode the gzip+base64 JSON manifest embedded in a generated PS1 (diagnostics/tests).
#[doc(hidden)]
pub fn decode_ps1_manifest(ps_text: &str) -> Result<String> {
    let caps = re(r"(?s)\$payloadB64 = @'\r?\n(.*?)\r?\n'@")
        .captures(ps_text)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
        .context("payload not found")?;
    let clean: String = caps.chars().filter(|c| !c.is_whitespace()).collect();
    let gz = B64.decode(clean)?;
    let mut d = flate2::read::GzDecoder::new(&gz[..]);
    let mut s = String::new();
    std::io::Read::read_to_string(&mut d, &mut s)?;
    Ok(s)
}

struct WorktreeGuard {
    repo: PathBuf,
    wt_dir: PathBuf,
}

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        let _ = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["worktree", "remove", "--force"])
            .arg(&self.wt_dir)
            .output();
        let _ = fs::remove_dir_all(&self.wt_dir);
        let _ = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["worktree", "prune"])
            .output();
    }
}

fn run_git_capture(dir: &Path, args: &[&str]) -> Result<(bool, String, String)> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .with_context(|| format!("git {} failed to start", args.join(" ")))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

fn is_hex_sha_token(tok: &str) -> bool {
    tok.len() >= 7 && tok.len() <= 40 && tok.chars().all(|c| c.is_ascii_hexdigit())
}

/// Parses `# VDI Universal Non-Destructive Packager (... | <scope_label>)` from the first script
/// to infer the exact pre-pack base commit for incremental / working-tree / branch packs.
fn infer_target_from_scripts(repo: &Path, scripts: &[(String, String)]) -> Option<(String, String)> {
    let content = scripts.first().map(|(_, c)| c.as_str())?;
    let header_line = content.lines().nth(1)?.trim();
    let inner = header_line
        .strip_prefix("# VDI Universal Non-Destructive Packager (")?
        .strip_suffix(')')?;
    let label = inner.rsplit_once('|').map(|(_, rhs)| rhs).unwrap_or(inner).trim();
    if label.is_empty() {
        return None;
    }

    let try_rev = |spec: &str, display: String| -> Option<(String, String)> {
        let verify_spec = format!("{spec}^{{commit}}");
        if let Ok((true, sha, _)) = run_git_capture(repo, &["rev-parse", "--verify", &verify_spec]) {
            let s = sha.trim();
            if !s.is_empty() {
                return Some((display, s.to_string()));
            }
        }
        None
    };

    if label.starts_with("HEAD..WORKTREE") || label.eq_ignore_ascii_case("Working Tree") {
        return try_rev("HEAD", "HEAD (trước Working Tree)".to_string());
    }

    // Strip trailing annotations like " (1 commit)" or " + Working Tree"
    let core = label.split_whitespace().next().unwrap_or(label).trim();
    if let Some((left, right)) = core.split_once("..") {
        let left = left.trim();
        let right = right.trim();
        if !left.is_empty() && !left.starts_with('-') {
            if is_hex_sha_token(left) && (is_hex_sha_token(right) || right.is_empty()) {
                // `build_commit_segments` labels contiguous selected commits as `oldest..newest`
                // while diffing against `first_parent(oldest)` (`oldest~1`).
                let parent_spec = format!("{left}~1");
                if let Some(hit) = try_rev(&parent_spec, format!("{left}~1 (mốc trước gói)")) {
                    return Some(hit);
                }
            }
            if let Some(hit) = try_rev(left, format!("{left} (mốc gốc gói)")) {
                return Some(hit);
            }
        }
    } else if is_hex_sha_token(core) {
        let parent_spec = format!("{core}~1");
        if let Some(hit) = try_rev(&parent_spec, format!("{core}~1 (mốc trước gói)")) {
            return Some(hit);
        }
    }
    None
}

fn resolve_dry_run_target(
    repo: &Path,
    explicit_ref: &str,
    scripts: &[(String, String)],
) -> Result<(String, String)> {
    let trimmed = explicit_ref.trim();
    if !trimmed.is_empty() {
        if trimmed.starts_with('-')
            || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            bail!("Tên nhánh đích không hợp lệ: {trimmed}");
        }
        let spec = format!("{trimmed}^{{commit}}");
        let (ok, sha, err) = run_git_capture(repo, &["rev-parse", "--verify", &spec])?;
        if !ok || sha.trim().is_empty() {
            bail!(
                "Không tìm thấy nhánh/commit đích '{trimmed}' trong repo: {}",
                err.trim()
            );
        }
        return Ok((trimmed.to_string(), sha.trim().to_string()));
    }
    // Auto mode: infer the exact base commit recorded in the packed script header first
    // so incremental 1-commit / multi-commit / Working Tree packs dry-run accurately.
    if let Some(inferred) = infer_target_from_scripts(repo, scripts) {
        return Ok(inferred);
    }
    for cand in ["origin/features", "features", "origin/master", "master", "HEAD"] {
        let spec = format!("{cand}^{{commit}}");
        if let Ok((true, sha, _)) = run_git_capture(repo, &["rev-parse", "--verify", &spec]) {
            let s = sha.trim();
            if !s.is_empty() {
                return Ok((cand.to_string(), s.to_string()));
            }
        }
    }
    bail!("Không tìm thấy nhánh đích nào để chạy thử (origin/features, features, master, HEAD).")
}

/// Simulate applying generated `vdi-apply*.ps1` scripts onto a clean temporary detached worktree
/// checked out at `target_ref` (default `origin/features`), verifying BOTH Pass 1 (clean apply)
/// and Pass 2 (byte-for-byte idempotency) without ever modifying the real repository.
pub fn dry_run_apply_on_ref(
    repo: &Path,
    target_ref: &str,
    file_names: &[String],
) -> Result<Value> {
    let t0 = std::time::Instant::now();

    let mut chosen_names: Vec<String> = if file_names.is_empty() {
        let all: Vec<String> = list_vdi_files(repo)
            .into_iter()
            .filter_map(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
        let current_gen: Vec<String> = all
            .iter()
            .filter(|n| vdi_generated_re().is_match(n))
            .cloned()
            .collect();
        if current_gen.is_empty() {
            all
        } else {
            current_gen
        }
    } else {
        file_names
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };

    if chosen_names.is_empty() {
        bail!("Chưa có file vdi-apply*.ps1 nào trong repo để chạy thử.");
    }
    // Enforce safe relay order: vdi-apply.ps1 first, then parts, then assets
    let vdi_name_re = re(r"(?i)^vdi-apply[a-z0-9._-]*\.ps1$");
    for name in &chosen_names {
        if !vdi_name_re.is_match(name) || name.contains("..") || name.contains('/') || name.contains('\\') {
            bail!("Tên file VDI không hợp lệ: {name}");
        }
    }
    chosen_names.sort_by(|a, b| {
        let sort_key = |s: &str| -> (u8, u32) {
            let lower = s.to_ascii_lowercase();
            if lower == "vdi-apply.ps1" {
                return (0, 0);
            }
            if let Some(rest) = lower.split("-part-").nth(1) {
                let num = rest
                    .split('.')
                    .next()
                    .and_then(|d| d.parse::<u32>().ok())
                    .unwrap_or(u32::MAX);
                return (1, num);
            }
            if let Some(rest) = lower.split("-assets-").nth(1) {
                let num = rest
                    .split('.')
                    .next()
                    .and_then(|d| d.parse::<u32>().ok())
                    .unwrap_or(u32::MAX);
                return (2, num);
            }
            if lower.contains("-part") {
                return (1, u32::MAX);
            }
            (3, u32::MAX)
        };
        sort_key(a)
            .cmp(&sort_key(b))
            .then_with(|| locale_compare(a, b))
    });

    let mut scripts: Vec<(String, String)> = Vec::with_capacity(chosen_names.len());
    for name in &chosen_names {
        let full = repo.join(name);
        if !full.is_file() {
            bail!("Không tìm thấy file {name} trong repo.");
        }
        scripts.push((name.clone(), fs::read_to_string(&full)?));
    }

    let (resolved_ref, target_sha) = resolve_dry_run_target(repo, target_ref, &scripts)?;
    let target_short: String = target_sha.chars().take(8).collect();

    // Create a clean detached temporary worktree (guard armed BEFORE add so partial failures prune cleanly)
    let tmp_holder = node::TempDir::new("vdi-dryrun-")?;
    let wt_dir = tmp_holder.path().join("wt");
    let _guard = WorktreeGuard {
        repo: repo.to_path_buf(),
        wt_dir: wt_dir.clone(),
    };
    let wt_str = wt_dir.to_string_lossy().to_string();
    let (wt_ok, _, wt_err) = run_git_capture(
        repo,
        &["worktree", "add", "--detach", &wt_str, &target_sha],
    )?;
    if !wt_ok {
        bail!(
            "Không tạo được worktree tạm tại {resolved_ref}: {}",
            wt_err.trim()
        );
    }

    let mut logs: Vec<String> = Vec::new();
    // Pass 1: strict clean apply
    for (name, content) in &scripts {
        match run_engine_in_sandbox(content, &wt_dir) {
            Ok(out) => logs.push(format!("[Pass 1 · {name}]\n{}", out.trim())),
            Err(err) => {
                let msg = err.to_string();
                logs.push(format!("[Pass 1 · {name} FAILED]\n{msg}"));
                return Ok(json!({
                    "ok": true,
                    "targetRef": resolved_ref,
                    "targetSha": target_short,
                    "pass1Ok": false,
                    "pass2Idempotent": false,
                    "scriptsTested": chosen_names,
                    "changedFiles": [],
                    "changedCount": 0,
                    "durationMs": t0.elapsed().as_millis() as u64,
                    "error": msg,
                    "logs": logs,
                }));
            }
        }
    }

    // Mark newly created untracked files intent-to-add (`git add -N`) so `git diff` tracks
    // their exact bytes between Pass 1 and Pass 2 as well!
    let (add_ok, _, add_err) = run_git_capture(&wt_dir, &["add", "-N", "."])?;
    if !add_ok {
        bail!("Không đánh dấu file mới sau Pass 1: {}", add_err.trim());
    }
    let (s1_ok, status_pass1, s1_err) = run_git_capture(
        &wt_dir,
        &["-c", "core.quotepath=false", "status", "--porcelain", "-uall"],
    )?;
    if !s1_ok {
        bail!("Không đọc được git status sau Pass 1: {}", s1_err.trim());
    }
    let (d1_ok, diff_pass1, d1_err) = run_git_capture(&wt_dir, &["diff", "--binary"])?;
    if !d1_ok {
        bail!("Không đọc được git diff sau Pass 1: {}", d1_err.trim());
    }
    let changed_files: Vec<String> = status_pass1
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();

    // Pass 2: idempotency check (re-running all scripts must report zero changes and byte-identical tree)
    let mut pass2_ok = true;
    let mut pass2_err: Option<String> = None;
    for (name, content) in &scripts {
        match run_engine_in_sandbox(content, &wt_dir) {
            Ok(out) => {
                logs.push(format!("[Pass 2 · {name}]\n{}", out.trim()));
                if !is_zero_change(&out) {
                    pass2_ok = false;
                    pass2_err = Some(format!(
                        "Pass 2 ({name}) vẫn ghi thêm thay đổi (không đạt zero-change idempotent)."
                    ));
                    break;
                }
            }
            Err(err) => {
                pass2_ok = false;
                let msg = format!("Pass 2 ({name}) lỗi: {err}");
                logs.push(msg.clone());
                pass2_err = Some(msg);
                break;
            }
        }
    }

    let pass2_idempotent = if pass2_ok {
        let (add2_ok, _, add2_err) = run_git_capture(&wt_dir, &["add", "-N", "."])?;
        let (d2_ok, diff_pass2, d2_err) = run_git_capture(&wt_dir, &["diff", "--binary"])?;
        let (s2_ok, status_pass2, s2_err) = run_git_capture(
            &wt_dir,
            &["-c", "core.quotepath=false", "status", "--porcelain", "-uall"],
        )?;
        if !add2_ok || !d2_ok || !s2_ok {
            bail!(
                "Không đối chiếu được trạng thái sau Pass 2: {} {} {}",
                add2_err.trim(),
                d2_err.trim(),
                s2_err.trim()
            );
        }
        if diff_pass1 == diff_pass2 && status_pass1 == status_pass2 {
            true
        } else {
            pass2_err = Some(
                "Pass 2 làm thay đổi thêm file so với Pass 1 (không idempotent tuyệt đối)."
                    .to_string(),
            );
            false
        }
    } else {
        false
    };

    Ok(json!({
        "ok": true,
        "targetRef": resolved_ref,
        "targetSha": target_short,
        "pass1Ok": true,
        "pass2Idempotent": pass2_idempotent,
        "scriptsTested": chosen_names,
        "changedFiles": changed_files,
        "changedCount": changed_files.len(),
        "durationMs": t0.elapsed().as_millis() as u64,
        "error": pass2_err,
        "logs": logs,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_is_ascii_and_safe() {
        let e = engine_js_source();
        assert!(e.is_ascii());
        assert!(!e.contains("'@"));
        assert!(!e.contains('\r'));
        assert!(e.starts_with("'use strict';\nconst fs = require('fs');"));
        assert!(e.contains("function detectFileEol(raw, fallback)"));
        assert!(e.contains("function probeDefaultEol()"));
        assert!(e.ends_with("  } catch (_) {}\n}"));
    }

    #[test]
    fn extname_like_node() {
        assert_eq!(path_extname("a/b.PNG"), ".PNG");
        assert_eq!(path_extname("a/.gitignore"), "");
        assert_eq!(path_extname("a/b"), "");
        assert_eq!(path_extname("a.b/c"), "");
        assert_eq!(path_extname("a/b.tar.gz"), ".gz");
        assert_eq!(path_extname("a/b."), ".");
        assert_eq!(path_basename("x/y/z.ts"), "z.ts");
    }

    #[test]
    fn shared_patterns() {
        assert!(is_shared_file("src/app/app.routes.ts"));
        assert!(is_shared_file("src/app/features/x/index.ts"));
        assert!(is_shared_file("src/app/features/x/oa.service.ts"));
        assert!(is_shared_file("src/styles.scss"));
        assert!(!is_shared_file("src/app/features/x/x.component.ts"));
        assert!(!is_shared_file("index.ts"));
    }

    #[test]
    fn skip_rules() {
        let f = FilterOpts {
            exclude_docs: true,
            extra_excludes: vec!["/foo/bar/".into()],
            include_png: false,
        };
        assert!(should_skip_path("vdi-apply-assets-1.ps1", &f));
        assert!(should_skip_path("docs/a.md", &f));
        assert!(should_skip_path("dist", &f));
        assert!(should_skip_path("foo/bar/x.ts", &f));
        assert!(!should_skip_path("foo/barx.ts", &f));
        assert!(should_skip_path("src/a.PNG", &f));
        assert!(!should_skip_path("src/a.svg", &f));
    }

    #[test]
    fn wrap_76() {
        let s = "A".repeat(160);
        let w = wrap_base64(&s, 76);
        let parts: Vec<&str> = w.split("\r\n").collect();
        assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), vec![76, 76, 8]);
    }

    #[test]
    fn pack_picked_commits_single_contiguous_and_cherry_pick() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        git::run(repo, &["init", "-b", "master"]).unwrap();
        git::run(repo, &["config", "user.email", "test@example.com"]).unwrap();
        git::run(repo, &["config", "user.name", "Tester"]).unwrap();
        git::run(repo, &["config", "core.autocrlf", "false"]).unwrap();

        fs::write(repo.join("a.ts"), "export const A = 1;\nexport const B = 2;\nexport const C = 3;\nexport const D = 4;\nexport const E = 5;\nexport const F = 6;\nexport const G = 7;\nexport const H = 8;\nexport const I = 9;\n").unwrap();
        fs::write(repo.join("i18n.json"), "{\n  \"k0\": \"base\"\n}\n").unwrap();
        git::run(repo, &["add", "-A"]).unwrap();
        git::run(repo, &["commit", "-m", "base"]).unwrap();

        git::run(repo, &["checkout", "-b", "feat/pick-test"]).unwrap();

        // Commit 1: edit top of a.ts + add k1 to i18n.json
        fs::write(repo.join("a.ts"), "export const A = 10;\nexport const B = 2;\nexport const C = 3;\nexport const D = 4;\nexport const E = 5;\nexport const F = 6;\nexport const G = 7;\nexport const H = 8;\nexport const I = 9;\n").unwrap();
        fs::write(repo.join("i18n.json"), "{\n  \"k0\": \"base\",\n  \"k1\": \"from-c1\"\n}\n").unwrap();
        git::run(repo, &["add", "-A"]).unwrap();
        git::run(repo, &["commit", "-m", "c1"]).unwrap();
        let c1 = git::run_str(repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        // Commit 2 (will be SKIPPED in cherry-pick test): create skip.ts + add k2
        fs::write(repo.join("skip.ts"), "export const SKIP = true;\n").unwrap();
        fs::write(repo.join("i18n.json"), "{\n  \"k0\": \"base\",\n  \"k1\": \"from-c1\",\n  \"k2\": \"from-c2-skipped\"\n}\n").unwrap();
        git::run(repo, &["add", "-A"]).unwrap();
        git::run(repo, &["commit", "-m", "c2"]).unwrap();

        // Commit 3: edit bottom of a.ts + add k3 to i18n.json
        fs::write(repo.join("a.ts"), "export const A = 10;\nexport const B = 2;\nexport const C = 3;\nexport const D = 4;\nexport const E = 5;\nexport const F = 6;\nexport const G = 7;\nexport const H = 8;\nexport const I = 90;\n").unwrap();
        fs::write(repo.join("i18n.json"), "{\n  \"k0\": \"base\",\n  \"k1\": \"from-c1\",\n  \"k2\": \"from-c2-skipped\",\n  \"k3\": \"from-c3\"\n}\n").unwrap();
        git::run(repo, &["add", "-A"]).unwrap();
        git::run(repo, &["commit", "-m", "c3"]).unwrap();
        let c3 = git::run_str(repo, &["rev-parse", "HEAD"]).unwrap().trim().to_string();

        // 1) Pick single commit c3 only
        let single_res = pack_vdi_scripts(
            repo,
            &VdiOptions {
                scope: "commits".into(),
                selected_commits: vec![c3.clone()],
                include_working_tree: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(single_res["selfTestPassed"], true);
        let single_ps1 = single_res["outputs"][0]["content"].as_str().unwrap();
        let single_manifest = decode_ps1_manifest(single_ps1).unwrap();
        assert!(single_manifest.contains("from-c3"));
        assert!(!single_manifest.contains("from-c2-skipped"));
        assert!(!single_manifest.contains("skip.ts"));

        // 2) Pick non-contiguous cherry-pick [c3, c1] (skipping c2!)
        let pick_res = pack_vdi_scripts(
            repo,
            &VdiOptions {
                scope: "commits".into(),
                selected_commits: vec![c3.clone(), c1.clone()],
                include_working_tree: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(pick_res["selfTestPassed"], true);
        let pick_ps1 = pick_res["outputs"][0]["content"].as_str().unwrap();
        let pick_manifest = decode_ps1_manifest(pick_ps1).unwrap();
        assert!(pick_manifest.contains("from-c1"));
        assert!(pick_manifest.contains("from-c3"));
        assert!(!pick_manifest.contains("from-c2-skipped"));
        assert!(!pick_manifest.contains("skip.ts"));

        // 3) Pick working-tree-only (uncommitted change)
        fs::write(repo.join("wt_new.ts"), "export const WT = 42;\n").unwrap();
        let wt_res = pack_vdi_scripts(
            repo,
            &VdiOptions {
                scope: "commits".into(),
                selected_commits: vec![],
                include_working_tree: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(wt_res["selfTestPassed"], true);
        let wt_ps1 = wt_res["outputs"][0]["content"].as_str().unwrap();
        let wt_manifest = decode_ps1_manifest(wt_ps1).unwrap();
        assert!(wt_manifest.contains("wt_new.ts"));
        assert!(!wt_manifest.contains("skip.ts"));
    }

    #[test]
    fn adjacent_identical_pure_addition_hunks_both_apply() {
        let dir = node::TempDir::new("vdi-adjacent-hunks-").unwrap();
        let repo = dir.path();
        let run_git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(repo)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", lossy(&out.stderr));
        };
        run_git(&["init", "-b", "master"]);
        run_git(&["config", "user.email", "t@t.local"]);
        run_git(&["config", "user.name", "Test"]);
        run_git(&["config", "core.autocrlf", "false"]);
        fs::write(repo.join("package.json"), "{\n  \"name\": \"t\"\n}\n").unwrap();
        fs::write(repo.join("angular.json"), "{}\n").unwrap();
        let scss_base = concat!(
            ".card {\n",
            "  &__title {\n",
            "    font-size: 18px;\n",
            "    color: #1d1d1d;\n",
            "    margin: 0;\n",
            "  }\n",
            "\n",
            "  &__desc {\n",
            "    font-size: 14px;\n",
            "    color: #5e5e5e;\n",
            "    margin: 0;\n",
            "  }\n",
            "}\n",
        );
        fs::write(repo.join("addon-package.scss"), scss_base).unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "base"]);

        run_git(&["checkout", "-b", "feat/addon"]);
        let scss_target = concat!(
            ".card {\n",
            "  &__title {\n",
            "    font-size: 18px;\n",
            "    color: #1d1d1d;\n",
            "    margin: 0;\n",
            "    overflow-wrap: break-word;\n",
            "    word-break: break-word;\n",
            "  }\n",
            "\n",
            "  &__desc {\n",
            "    font-size: 14px;\n",
            "    color: #5e5e5e;\n",
            "    margin: 0;\n",
            "    overflow-wrap: break-word;\n",
            "    word-break: break-word;\n",
            "  }\n",
            "}\n",
        );
        fs::write(repo.join("addon-package.scss"), scss_target).unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "add identical wrap rules to title and desc"]);

        let res = pack_vdi_scripts(
            repo,
            &VdiOptions {
                scope: "branch".into(),
                base_ref: "master".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(res["selfTestPassed"], true);
    }

    #[test]
    fn splits_large_tier2_and_oversized_single_tier1b_under_clipboard_limit() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let run_git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(repo)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed", args);
        };
        run_git(&["init", "-b", "master"]);
        run_git(&["config", "user.email", "t@k.dev"]);
        run_git(&["config", "user.name", "Tester"]);
        run_git(&["config", "core.autocrlf", "false"]);

        // Create 8 distinct files on base branch so tier2 hunks total > 160 KB of unique random text
        for i in 0..8 {
            let mut body = format!("// header {i}\n");
            for ln in 0..10 {
                body.push_str(&format!("export const c_{i}_{ln} = {ln};\n"));
            }
            fs::write(repo.join(format!("mod_{i}.ts")), body).unwrap();
        }
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "base"]);
        run_git(&["checkout", "-b", "feat/split-test"]);

        // Modify all 8 files with non-compressible pseudo-random data (~30KB each => >240KB raw / >160KB gzip+b64)
        for i in 0..8 {
            let mut body = format!("// header {i}\n");
            for ln in 0..10 {
                body.push_str(&format!("export const c_{i}_{ln} = {ln};\n"));
            }
            for row in 0..380 {
                let h = sha256_hex(format!("t2-{i}-{row}").as_bytes());
                body.push_str(&format!("export const k_{i}_{row} = '{h}';\n"));
            }
            fs::write(repo.join(format!("mod_{i}.ts")), body).unwrap();
        }
        // Also add a single >220KB high-entropy text file (`tier1B`)
        let mut big_txt = String::new();
        for row in 0..2800 {
            let h = sha256_hex(format!("t1b-{row}").as_bytes());
            big_txt.push_str(&format!("LINE_{row:04}={h}{h}\n"));
        }
        fs::write(repo.join("big-data.txt"), &big_txt).unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "large refactor + huge text asset"]);

        let res = pack_vdi_scripts(
            repo,
            &VdiOptions {
                scope: "branch".into(),
                base_ref: "master".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(res["selfTestPassed"], true);
        let outputs = res["outputs"].as_array().unwrap();
        assert!(outputs.len() >= 2, "Expected split across multiple scripts, got {}", outputs.len());
        for o in outputs {
            let sz = o["sizeBytes"].as_u64().unwrap() as usize;
            assert!(
                sz <= MAX_CLIPBOARD_PS1_BYTES,
                "Script {} exceeded 145KB cap: {} bytes",
                o["fileName"],
                sz
            );
        }
    }

    #[test]
    fn json_key_deletion_and_object_shrink_fall_back_to_tier2() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let run_git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(repo)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed", args);
        };
        run_git(&["init", "-b", "master"]);
        run_git(&["config", "user.email", "t@k.dev"]);
        run_git(&["config", "user.name", "Tester"]);
        run_git(&["config", "core.autocrlf", "false"]);
        fs::write(
            repo.join("vi.json"),
            "{\n  \"KEEP\": \"ok\",\n  \"REMOVE_ME\": \"bye\",\n  \"GROUP\": {\n    \"A\": \"1\",\n    \"B\": \"2\"\n  }\n}\n",
        )
        .unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "base json"]);
        run_git(&["checkout", "-b", "feat/json-del"]);

        fs::write(
            repo.join("vi.json"),
            "{\n  \"KEEP\": \"ok\",\n  \"GROUP\": \"collapsed\"\n}\n",
        )
        .unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "delete key + collapse object"]);

        let res = pack_vdi_scripts(
            repo,
            &VdiOptions {
                scope: "branch".into(),
                base_ref: "master".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(res["selfTestPassed"], true);
        assert_eq!(res["counts"]["tier3"], 0);
        assert!(res["counts"]["tier2"].as_u64().unwrap() >= 1);
    }
}
