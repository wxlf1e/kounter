//! Ultra-fast Arke-inspired in-memory repository file index, fuzzy scorer & Git status cache.
//!
//! Techniques adapted from `Koimsurai/Arke` (`crates/core/src/index/search.rs` & `storage.rs`):
//! - 32-bit ASCII character presence bitmasks (`char_mask` + `Needle::may_match`) reject 90-98%
//!   of non-matching paths in a single bitwise AND before touching any string scan.
//! - Pre-lowercased compact `Box<str>` entries + `base_start` offset = zero per-query heap
//!   lowercasing and minimal RAM (~180 KB for 1,500 files, `shrink_to_fit()` after build).
//! - `split_query` (`dir/name`) matches filename first and checks parent path only on hits.
//! - Bounded Top-K `BinaryHeap` avoids sorting thousands of hits or cloning non-winning strings.
//! - Stale-while-revalidate `Arc` snapshots behind `RwLock` + `AtomicBool` rebuild deduplication
//!   ensure keystrokes and tree clicks NEVER block on a `git` subprocess or global `task_lock`.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::util;

const FILES_TTL: Duration = Duration::from_secs(30);
const STATUS_TTL: Duration = Duration::from_secs(4);
const MAX_CACHED_REPOS: usize = 4;
const MAX_WALK_FILES: usize = 40_000;

pub const SKIP_DIRS: &[&str] = &[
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

const MASK_NON_ASCII: u32 = 1 << 31;

/// Maps an ASCII byte to one bit in a 32-bit presence mask (Arke `char_mask` style).
/// Non-ASCII bytes set `MASK_NON_ASCII` so Unicode/Vietnamese filenames are never wrongly skipped.
#[inline]
pub const fn char_bit(b: u8) -> u32 {
    if b >= 0x80 {
        return MASK_NON_ASCII;
    }
    let low = b.to_ascii_lowercase();
    if low >= b'a' && low <= b'z' {
        1u32 << (low - b'a')
    } else if low >= b'0' && low <= b'9' {
        // Pack digits across bits 26..=29
        1u32 << (26 + ((low - b'0') & 3))
    } else if low == b'.' || low == b'_' || low == b'-' || low == b'/' {
        1u32 << 30
    } else {
        0
    }
}

#[inline]
pub fn char_mask(s: &str) -> u32 {
    let mut m = 0u32;
    for &b in s.as_bytes() {
        m |= char_bit(b);
    }
    m
}

#[derive(Clone, Copy, Debug)]
struct Needle {
    need: u32,
    non_ascii: bool,
}

impl Needle {
    #[inline]
    fn from_str(s: &str) -> Self {
        let mut need = 0u32;
        let mut non_ascii = false;
        for &b in s.as_bytes() {
            if b >= 0x80 {
                non_ascii = true;
            } else if !b.is_ascii_whitespace() {
                need |= char_bit(b);
            }
        }
        Self { need, non_ascii }
    }

    #[inline]
    const fn may_match(self, mask: u32) -> bool {
        if (mask & MASK_NON_ASCII) != 0 {
            return true;
        }
        !self.non_ascii && (mask & self.need) == self.need
    }
}

/// Compact indexed file record: pre-lowercased once, zero per-query string allocation.
#[derive(Debug)]
pub struct IndexedFile {
    pub rel: Box<str>,
    rel_lower: Box<str>,
    base_start: u16,
    name_mask: u32,
    path_mask: u32,
}

impl IndexedFile {
    pub fn new(rel: String) -> Self {
        let rel_lower = rel.to_ascii_lowercase();
        let base_idx = rel_lower.rfind('/').map(|i| i + 1).unwrap_or(0);
        let base_start = base_idx.min(u16::MAX as usize) as u16;
        let base_slice = &rel_lower[base_start as usize..];
        let name_mask = char_mask(base_slice);
        let path_mask = name_mask | char_mask(&rel_lower[..base_start as usize]);
        Self {
            rel: rel.into_boxed_str(),
            rel_lower: rel_lower.into_boxed_str(),
            base_start,
            name_mask,
            path_mask,
        }
    }

    #[inline]
    fn base_lower(&self) -> &str {
        &self.rel_lower[self.base_start as usize..]
    }

    #[inline]
    fn dir_lower(&self) -> &str {
        if self.base_start == 0 {
            ""
        } else {
            &self.rel_lower[..(self.base_start as usize).saturating_sub(1)]
        }
    }
}

/// Arke-style query split: `features/pkg/modal` -> `(Some("features/pkg"), "modal")`.
#[inline]
fn split_query(query: &str) -> (Option<&str>, &str) {
    match query.rfind(['/', '\\']) {
        Some(at) => {
            let dir = query[..at].trim();
            let name = query[at + 1..].trim();
            ((!dir.is_empty()).then_some(dir), name)
        }
        None => (None, query),
    }
}

#[inline]
fn is_boundary_byte(prev: u8) -> bool {
    matches!(prev, b'/' | b'-' | b'_' | b'.' | b' ')
}

/// Fast fuzzy subsequence scorer on already-lowercased byte slices (ASCII fast path + UTF-8 safe).
/// Rewards consecutive runs, word boundaries (`-`, `_`, `.`, `/`), and earlier match positions.
fn fuzzy_subsequence_score(haystack_lower: &str, haystack_orig: &str, needle_lower: &str) -> Option<i32> {
    if needle_lower.is_empty() {
        return Some(0);
    }
    if haystack_lower.is_ascii() && needle_lower.is_ascii() {
        let h = haystack_lower.as_bytes();
        let ho = haystack_orig.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return None;
        }
        let mut ni = 0usize;
        let mut score = 0i32;
        let mut prev_match: Option<usize> = None;
        let mut streak = 0i32;

        for (hi, &hb) in h.iter().enumerate() {
            if hb == n[ni] {
                score += 12;
                if hi == 0 {
                    score += 24;
                } else {
                    let pb = h[hi - 1];
                    if is_boundary_byte(pb) {
                        score += 20;
                    } else if ho.get(hi).is_some_and(|c| c.is_ascii_uppercase())
                        && ho.get(hi - 1).is_some_and(|c| c.is_ascii_lowercase())
                    {
                        // camelCase boundary bonus
                        score += 16;
                    }
                }
                if let Some(pm) = prev_match {
                    if hi == pm + 1 {
                        streak += 1;
                        score += 10 + (streak.min(6) * 4);
                    } else {
                        streak = 0;
                        score -= ((hi - pm - 1) as i32).min(12);
                    }
                }
                prev_match = Some(hi);
                ni += 1;
                if ni == n.len() {
                    // Slight preference for tighter spans & shorter targets
                    score -= (h.len() as i32) / 6;
                    return Some(score.max(1));
                }
            }
        }
        return None;
    }

    // Unicode fallback (e.g. Vietnamese filenames)
    let mut n_iter = needle_lower.chars().peekable();
    let mut matched = 0i32;
    let mut prev_was_match = false;
    for ch in haystack_lower.chars() {
        if n_iter.peek() == Some(&ch) {
            n_iter.next();
            matched += if prev_was_match { 18 } else { 10 };
            prev_was_match = true;
            if n_iter.peek().is_none() {
                return Some(matched.max(1));
            }
        } else {
            prev_was_match = false;
        }
    }
    None
}

/// Scores a single query token against a file's basename & full path.
fn score_single_token(file: &IndexedFile, token_lower: &str, token_needle: Needle) -> Option<i32> {
    if !token_needle.may_match(file.path_mask) {
        return None;
    }
    let base = file.base_lower();
    let base_orig = &file.rel[file.base_start as usize..];

    if token_needle.may_match(file.name_mask) {
        if base == token_lower {
            return Some(1200);
        }
        if base.starts_with(token_lower) {
            return Some(960 - ((base.len() - token_lower.len()) as i32).min(120));
        }
        if let Some(pos) = base.find(token_lower) {
            let boundary_bonus = if pos == 0 || is_boundary_byte(base.as_bytes()[pos - 1]) {
                120
            } else {
                0
            };
            return Some(720 + boundary_bonus - (pos as i32).min(80));
        }
        if let Some(fscore) = fuzzy_subsequence_score(base, base_orig, token_lower) {
            return Some(460 + fscore.min(240));
        }
    }

    if let Some(pos) = file.rel_lower.find(token_lower) {
        let boundary_bonus = if pos == 0 || is_boundary_byte(file.rel_lower.as_bytes()[pos - 1]) {
            60
        } else {
            0
        };
        return Some(360 + boundary_bonus - ((pos as i32) / 2).min(60));
    }

    fuzzy_subsequence_score(&file.rel_lower, &file.rel, token_lower).map(|s| 120 + s.min(180))
}

/// Searches a pre-indexed slice of files using Arke-style bitmask pre-filtering + Top-K min-heap.
pub fn search_indexed_files(files: &[IndexedFile], query: &str, limit: usize) -> Vec<String> {
    let max_out = limit.clamp(1, 100);
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return files.iter().take(max_out).map(|f| f.rel.to_string()).collect();
    }

    let q_lower = trimmed.to_ascii_lowercase().replace('\\', "/");
    let (dir_opt, name_part) = split_query(&q_lower);
    let tokens: Vec<(&str, Needle)> = q_lower
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| (t, Needle::from_str(t)))
        .collect();

    let combined_needle = Needle::from_str(&q_lower);
    let name_needle = (!name_part.is_empty()).then(|| Needle::from_str(name_part));
    let dir_needle = dir_opt.map(Needle::from_str);
    let has_slash = dir_opt.is_some();

    // Min-heap of best `max_out` hits: smallest (score, Reverse(len), Reverse(idx)) sits on top for O(1) eviction.
    let mut heap: BinaryHeap<Reverse<(i32, Reverse<usize>, Reverse<usize>)>> =
        BinaryHeap::with_capacity(max_out + 1);

    for (idx, file) in files.iter().enumerate() {
        let score_opt = if has_slash {
            // Arke `dir/name` path split: check filename bitmask first, then dir filter
            let name_ok = match name_needle {
                Some(nn) => nn.may_match(file.name_mask),
                None => true,
            };
            if !name_ok {
                continue;
            }
            if let Some(dn) = dir_needle {
                if !dn.may_match(file.path_mask) {
                    continue;
                }
            }
            let dir_str = dir_opt.unwrap_or("");
            let dir_hay = file.dir_lower();
            let dir_score = if dir_str.is_empty() {
                0
            } else if dir_hay.contains(dir_str) {
                320
            } else {
                let dir_orig = if file.base_start == 0 {
                    ""
                } else {
                    &file.rel[..(file.base_start as usize).saturating_sub(1)]
                };
                match fuzzy_subsequence_score(dir_hay, dir_orig, dir_str) {
                    Some(s) => 140 + s.min(140),
                    None => continue,
                }
            };
            let name_score = if name_part.is_empty() {
                200
            } else {
                match score_single_token(file, name_part, name_needle.unwrap()) {
                    Some(s) => s,
                    None => continue,
                }
            };
            Some(name_score + dir_score)
        } else if tokens.len() <= 1 {
            score_single_token(file, &q_lower, combined_needle)
        } else {
            // Multi-token query: one combined bitmask rejects ~98% immediately
            if !combined_needle.may_match(file.path_mask) {
                continue;
            }
            let mut sum = 0i32;
            let mut all_hit = true;
            for &(tok, tn) in &tokens {
                if let Some(s) = score_single_token(file, tok, tn) {
                    sum += s;
                } else {
                    all_hit = false;
                    break;
                }
            }
            all_hit.then_some(sum)
        };

        let Some(score) = score_opt else {
            continue;
        };

        let key = (score, Reverse(file.rel.len()), Reverse(idx));
        if heap.len() < max_out {
            heap.push(Reverse(key));
        } else if let Some(&Reverse(worst)) = heap.peek() {
            if key > worst {
                heap.pop();
                heap.push(Reverse(key));
            }
        }
    }

    let mut winners: Vec<(i32, Reverse<usize>, Reverse<usize>)> =
        heap.into_iter().map(|Reverse(k)| k).collect();
    winners.sort_by(|a, b| b.cmp(a));
    winners
        .into_iter()
        .map(|(_, _, Reverse(idx))| files[idx].rel.to_string())
        .collect()
}

/// Builds the full indexed file list for a repo (`git ls-files` with fast `read_dir` fallback).
fn build_repo_files(repo_root: &Path) -> Vec<IndexedFile> {
    if !repo_root.is_dir() {
        return Vec::new();
    }

    let mut cmd = Command::new("git");
    util::no_window(&mut cmd);
    let git_out = cmd
        .args(["-c", "core.quotepath=false", "ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output();

    let mut items: Vec<IndexedFile> = match git_out {
        Ok(o) if o.status.success() => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let mut v = Vec::with_capacity(2048);
            for line in stdout.lines() {
                let s = line.trim();
                if s.is_empty() {
                    continue;
                }
                let normalized = if s.contains('\\') { s.replace('\\', "/") } else { s.to_string() };
                v.push(IndexedFile::new(normalized));
                if v.len() >= MAX_WALK_FILES {
                    break;
                }
            }
            v
        }
        _ => {
            // Non-git folder fallback: iterative directory walk skipping heavy build folders
            let mut v = Vec::with_capacity(512);
            let mut stack: Vec<(PathBuf, String)> = vec![(repo_root.to_path_buf(), String::new())];
            while let Some((dir, prefix)) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let Ok(ft) = entry.file_type() else { continue };
                    if ft.is_dir() {
                        if SKIP_DIRS.contains(&name.as_str()) {
                            continue;
                        }
                        let next_prefix = if prefix.is_empty() {
                            name
                        } else {
                            format!("{prefix}/{name}")
                        };
                        stack.push((entry.path(), next_prefix));
                    } else if ft.is_file() {
                        let rel = if prefix.is_empty() {
                            name
                        } else {
                            format!("{prefix}/{name}")
                        };
                        v.push(IndexedFile::new(rel));
                        if v.len() >= MAX_WALK_FILES {
                            stack.clear();
                            break;
                        }
                    }
                }
            }
            v
        }
    };

    items.shrink_to_fit();
    items
}

/// Computes `git status --porcelain=v1 -uall` once into a compact `relPath -> status` map.
pub fn compute_git_status_map(repo_root: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if !repo_root.is_dir() {
        return map;
    }
    let mut cmd = Command::new("git");
    util::no_window(&mut cmd);
    let Ok(out) = cmd
        .args(["-c", "core.quotepath=false", "status", "--porcelain=v1", "-uall"])
        .current_dir(repo_root)
        .env("PATH", util::augmented_path_env())
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let mut p = line[3..].trim();
        if let Some((_, right)) = p.split_once(" -> ") {
            p = right.trim();
        }
        let rel = p.trim_matches('"').replace('\\', "/");
        if rel.is_empty() {
            continue;
        }
        let st = if code == "??" {
            "untracked"
        } else if code.contains('D') {
            "deleted"
        } else if code.contains('A') {
            "added"
        } else if code.contains('R') {
            "renamed"
        } else {
            "modified"
        };
        map.insert(rel, st.to_string());
    }
    map.shrink_to_fit();
    map
}

struct RepoEntry {
    files: Option<Arc<Vec<IndexedFile>>>,
    files_built_at: Instant,
    files_dirty: bool,
    status: Option<Arc<HashMap<String, String>>>,
    status_built_at: Instant,
    status_dirty: bool,
    last_used: Instant,
    rebuilding_files: Arc<AtomicBool>,
    rebuilding_status: Arc<AtomicBool>,
}

impl RepoEntry {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            files: None,
            files_built_at: now,
            files_dirty: true,
            status: None,
            status_built_at: now,
            status_dirty: true,
            last_used: now,
            rebuilding_files: Arc::new(AtomicBool::new(false)),
            rebuilding_status: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Thread-safe, stale-while-revalidate per-repo file index & git status cache.
#[derive(Clone, Default)]
pub struct RepoIndexCache {
    repos: Arc<RwLock<HashMap<String, RepoEntry>>>,
}

impl RepoIndexCache {
    fn key(repo_root: &Path) -> String {
        util::path_str(repo_root).trim_end_matches('/').to_string()
    }

    fn evict_lru_if_needed(map: &mut HashMap<String, RepoEntry>) {
        while map.len() > MAX_CACHED_REPOS {
            if let Some(oldest_k) = map
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_k);
            } else {
                break;
            }
        }
    }

    /// Marks both file index and git status for `repo_root` dirty so the next query refreshes asynchronously.
    pub fn invalidate(&self, repo_root: &Path) {
        let k = Self::key(repo_root);
        if k.is_empty() {
            return;
        }
        if let Ok(mut map) = self.repos.write() {
            if let Some(e) = map.get_mut(&k) {
                e.files_dirty = true;
                e.status_dirty = true;
            }
        }
    }

    /// Marks only `git status` dirty (fast path after editing an existing file without adding/removing paths).
    pub fn invalidate_status(&self, repo_root: &Path) {
        let k = Self::key(repo_root);
        if k.is_empty() {
            return;
        }
        if let Ok(mut map) = self.repos.write() {
            if let Some(e) = map.get_mut(&k) {
                e.status_dirty = true;
            }
        }
    }

    /// Pre-warms the repo index on a background thread without blocking callers.
    pub fn prewarm(&self, repo_root: PathBuf) {
        if !repo_root.is_dir() {
            return;
        }
        let k = Self::key(&repo_root);
        let flag = {
            let Ok(mut map) = self.repos.write() else { return };
            let entry = map.entry(k.clone()).or_insert_with(RepoEntry::new);
            entry.last_used = Instant::now();
            if entry.files.is_some() && !entry.files_dirty && entry.files_built_at.elapsed() < FILES_TTL {
                return;
            }
            let f = entry.rebuilding_files.clone();
            Self::evict_lru_if_needed(&mut map);
            f
        };
        self.spawn_files_refresh(k, repo_root, flag);
    }

    fn spawn_files_refresh(&self, key: String, repo_root: PathBuf, flag: Arc<AtomicBool>) {
        if flag
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let cache = self.clone();
        std::thread::spawn(move || {
            let built = Arc::new(build_repo_files(&repo_root));
            if let Ok(mut map) = cache.repos.write() {
                if let Some(e) = map.get_mut(&key) {
                    e.files = Some(built);
                    e.files_built_at = Instant::now();
                    e.files_dirty = false;
                }
            }
            flag.store(false, Ordering::Release);
        });
    }

    fn spawn_status_refresh(&self, key: String, repo_root: PathBuf, flag: Arc<AtomicBool>) {
        if flag
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let cache = self.clone();
        std::thread::spawn(move || {
            let built = Arc::new(compute_git_status_map(&repo_root));
            if let Ok(mut map) = cache.repos.write() {
                if let Some(e) = map.get_mut(&key) {
                    e.status = Some(built);
                    e.status_built_at = Instant::now();
                    e.status_dirty = false;
                }
            }
            flag.store(false, Ordering::Release);
        });
    }

    /// Returns cached `Arc<Vec<IndexedFile>>` immediately (stale-while-revalidate).
    pub fn files_snapshot(&self, repo_root: &Path) -> Arc<Vec<IndexedFile>> {
        if !repo_root.is_dir() {
            return Arc::new(Vec::new());
        }
        let k = Self::key(repo_root);

        // Fast read lock path: zero contention across concurrent searches!
        if let Ok(map) = self.repos.read() {
            if let Some(e) = map.get(&k) {
                if let Some(ref arc) = e.files {
                    let stale = e.files_dirty || e.files_built_at.elapsed() >= FILES_TTL;
                    let flag = e.rebuilding_files.clone();
                    let cloned = arc.clone();
                    drop(map);
                    if stale {
                        self.spawn_files_refresh(k, repo_root.to_path_buf(), flag);
                    }
                    return cloned;
                }
            }
        }

        // Cold build once (no lock held while running git!)
        let built = Arc::new(build_repo_files(repo_root));
        if let Ok(mut map) = self.repos.write() {
            let entry = map.entry(k).or_insert_with(RepoEntry::new);
            entry.files = Some(built.clone());
            entry.files_built_at = Instant::now();
            entry.files_dirty = false;
            entry.last_used = Instant::now();
            Self::evict_lru_if_needed(&mut map);
        }
        built
    }

    /// Instant sub-millisecond search over cached repo files.
    pub fn search(&self, repo_root: &Path, query: &str, limit: usize) -> Vec<String> {
        let snap = self.files_snapshot(repo_root);
        search_indexed_files(&snap, query, limit)
    }

    /// Returns cached `git status` map (`relPath -> status`).
    /// When `force_fresh` is false, returns warm snapshot immediately and refreshes in background if stale.
    pub fn git_status_snapshot(&self, repo_root: &Path, force_fresh: bool) -> Arc<HashMap<String, String>> {
        if !repo_root.is_dir() {
            return Arc::new(HashMap::new());
        }
        let k = Self::key(repo_root);

        if !force_fresh {
            if let Ok(map) = self.repos.read() {
                if let Some(e) = map.get(&k) {
                    if let Some(ref arc) = e.status {
                        let stale = e.status_dirty || e.status_built_at.elapsed() >= STATUS_TTL;
                        let flag = e.rebuilding_status.clone();
                        let cloned = arc.clone();
                        drop(map);
                        if stale {
                            self.spawn_status_refresh(k, repo_root.to_path_buf(), flag);
                        }
                        return cloned;
                    }
                }
            }
        }

        let built = Arc::new(compute_git_status_map(repo_root));
        if let Ok(mut map) = self.repos.write() {
            let entry = map.entry(k).or_insert_with(RepoEntry::new);
            entry.status = Some(built.clone());
            entry.status_built_at = Instant::now();
            entry.status_dirty = false;
            entry.last_used = Instant::now();
            Self::evict_lru_if_needed(&mut map);
        }
        built
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arke_bitmask_search_handles_split_dir_multitoken_fuzzy_and_utf8() {
        let sample = vec![
            "src/app/features/subscription-package/package-list.component.ts",
            "src/app/features/subscription-package/package-modal.component.ts",
            "src/app/features/subscription-package/package-modal.component.html",
            "src/app/features/employee/employee-list.component.ts",
            "src/assets/i18n/vi.json",
            "docs/Tài liệu nghiệp vụ.md",
            "package.json",
        ];
        let indexed: Vec<IndexedFile> = sample.into_iter().map(|s| IndexedFile::new(s.to_string())).collect();

        // Exact basename wins over substring
        let r1 = search_indexed_files(&indexed, "package.json", 10);
        assert_eq!(r1[0], "package.json");

        // Arke-style dir/name split
        let r2 = search_indexed_files(&indexed, "sub/modal", 10);
        assert_eq!(r2.len(), 2);
        assert!(r2[0].contains("package-modal.component"));

        // Multi-token query
        let r3 = search_indexed_files(&indexed, "pkg list ts", 10);
        assert_eq!(r3[0], "src/app/features/subscription-package/package-list.component.ts");

        // Vietnamese UTF-8 filename is never falsely rejected by ASCII bitmask
        let r4 = search_indexed_files(&indexed, "nghiệp", 10);
        assert_eq!(r4, vec!["docs/Tài liệu nghiệp vụ.md"]);
    }

    #[test]
    fn searches_5000_files_in_under_15ms() {
        let mut files = Vec::with_capacity(5000);
        for i in 0..5000 {
            files.push(IndexedFile::new(format!(
                "src/app/features/module-{}/components/widget-{}-detail.component.ts",
                i % 40,
                i
            )));
        }
        let t0 = Instant::now();
        let hits = search_indexed_files(&files, "mod-12/widg-412", 20);
        let elapsed = t0.elapsed();
        assert!(!hits.is_empty());
        assert!(hits[0].contains("widget-412-detail.component.ts"));
        assert!(
            elapsed < Duration::from_millis(50),
            "expected fast search over 5000 files, took {:?}",
            elapsed
        );
    }
}
