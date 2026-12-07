//! Cross-screen content-hash (SHA-256) asset deduplication, existing-repo reuse scanner,
//! and pre-export Asset Inspector for Kounter's Figma → Code pipeline.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use regex::Regex;
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::svg_export::{
    canonical_svg_dedup_hash, classify_non_asset_svg, monochrome_shape_hash, optimize_svg,
    NonAssetVerdict, SvgExportOptions,
};
use crate::tasks::{obj_mut, screen_dir, task_id_of};
use crate::util::{self, js, path_str};

static RE_TRAILING_HASH8: Lazy<Regex> = Lazy::new(|| Regex::new(r"-[0-9a-f]{8}$").unwrap());

#[derive(Debug, Clone)]
pub struct ExportTaskAssetsParams {
    pub screen_id: String,
    pub icon_dir: String,
    pub image_dir: String,
    pub add_prefix: bool,
    pub reuse_repo_assets: bool,
    pub svg_opts: SvgExportOptions,
    pub skip_hashes: HashSet<String>,
    pub rename_map: HashMap<String, String>,
    pub overwrite_existing: bool,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

/// Strips Figma plugin's trailing `-<8hex>` content-hash suffix from a filename stem when clean.
/// e.g. `ic_search-a1b2c3d4.svg` -> `ic_search.svg`.
pub fn strip_trailing_hash_suffix(name: &str) -> String {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return RE_TRAILING_HASH8.replace(name, "").into_owned();
    };
    let clean_stem = RE_TRAILING_HASH8.replace(stem, "");
    if clean_stem.is_empty() {
        name.to_string()
    } else {
        format!("{clean_stem}.{ext}")
    }
}

/// Recursively indexes existing assets under `dir` (up to `max_depth`) by normalized content SHA-256
/// so Kounter can reuse identical icons/images that already exist in the target repository.
pub fn scan_existing_repo_assets(
    repo_root: &Path,
    rel_dirs: &[&str],
    svg_opts: &SvgExportOptions,
) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();

    for rel in rel_dirs {
        let trimmed = rel.trim().trim_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let abs = repo_root.join(trimmed);
        if !abs.is_dir() || !visited_dirs.insert(abs.clone()) {
            continue;
        }
        walk_asset_dir(repo_root, &abs, 0, 3, svg_opts, &mut map);
    }
    map
}

fn walk_asset_dir(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    svg_opts: &SvgExportOptions,
    out: &mut HashMap<String, String>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        if p.is_dir() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            walk_asset_dir(repo_root, &p, depth + 1, max_depth, svg_opts, out);
            continue;
        }
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "svg" | "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let Ok(meta) = p.metadata() else { continue };
        // Skip huge files (> 2MB) to keep scanning instantaneous
        if meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(raw) = std::fs::read(&p) else { continue };
        let Ok(rel_p) = p.strip_prefix(repo_root) else { continue };
        let rel_str = path_str(rel_p).replace('\\', "/");

        // Index exact raw bytes
        let raw_hash = sha256_hex(&raw);
        out.entry(raw_hash).or_insert_with(|| rel_str.clone());

        // For SVGs, index both optimized bytes and float-jitter/ID-agnostic canonical fingerprint
        if ext == "svg" {
            let raw_str = String::from_utf8_lossy(&raw);
            let opt = optimize_svg(&raw_str, "", svg_opts);
            let opt_hash = sha256_hex(opt.svg.as_bytes());
            out.entry(opt_hash).or_insert_with(|| rel_str.clone());
            let canon_hash = canonical_svg_dedup_hash(&opt.svg);
            out.entry(canon_hash).or_insert_with(|| rel_str.clone());
        }
    }
}

struct PreparedAsset {
    screen_idx: usize,
    screen_id: String,
    screen_name: String,
    screen_group: String,
    src_name: String,
    clean_name: String,
    category: &'static str,
    is_svg: bool,
    kind: String,
    width: Option<f64>,
    height: Option<f64>,
    prefixed_id_count: usize,
    out_bytes: Vec<u8>,
    sha256: String,
    shape_hash: Option<String>,
    non_asset: Option<NonAssetVerdict>,
    warnings: Vec<String>,
}

fn resolve_screen_group(scr: &Value, by_id: &HashMap<String, &Value>) -> String {
    let role = js::trim_str(scr.get("frameRole"));
    if role == "shared-component" {
        let cname = js::trim_str(scr.get("componentName"));
        if !cname.is_empty() {
            return format!("Dùng chung · {cname}");
        }
        return "Dùng chung".to_string();
    }
    let direct = js::trim_str(scr.get("screenName"));
    if !direct.is_empty() {
        return direct;
    }
    let mut cur = scr;
    for _ in 0..4 {
        let pid = {
            let p = js::trim_str(cur.get("parentScreenId"));
            if !p.is_empty() { p } else { js::trim_str(cur.get("stateOfScreenId")) }
        };
        if pid.is_empty() {
            break;
        }
        let Some(parent) = by_id.get(&pid) else {
            break;
        };
        let psn = js::trim_str(parent.get("screenName"));
        if !psn.is_empty() {
            return psn;
        }
        cur = parent;
    }
    js::or_str(cur.get("name"), "Screen")
}

fn prepare_task_assets(
    tasks_dir: &Path,
    task: &Value,
    screen_filter: &str,
    add_prefix: bool,
    svg_opts: &SvgExportOptions,
) -> Result<Vec<PreparedAsset>> {
    let tid = task_id_of(task);
    let export_all = screen_filter.is_empty() || screen_filter == "all";
    let mut prepared = Vec::new();

    let Some(Value::Array(screens)) = task.get("screens") else {
        return Ok(prepared);
    };

    let by_id: HashMap<String, &Value> = screens
        .iter()
        .filter_map(|s| {
            let id = js::tpl(s.get("id"));
            if id.is_empty() { None } else { Some((id, s)) }
        })
        .collect();

    for (screen_idx, scr) in screens.iter().enumerate() {
        let sid = js::tpl(scr.get("id"));
        let sname = js::or_str(scr.get("name"), "Screen");
        let sgroup = resolve_screen_group(scr, &by_id);
        if export_all {
            if scr.get("included") == Some(&Value::Bool(false))
                || js::trim_str(scr.get("frameRole")) == "reference"
            {
                continue;
            }
        } else if sid != screen_filter {
            continue;
        }
        let s_dir = screen_dir(tasks_dir, &tid, &sid)?;
        let assets_dir = s_dir.join("assets");
        let assets = scr
            .get("assets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        for a in &assets {
            let src_name = js::tpl(a.get("fileName"));
            if src_name.is_empty() {
                continue;
            }
            let src_path = assets_dir.join(&src_name);
            if !src_path.is_file() {
                continue;
            }
            let safe = util::sanitize_file_name(&src_name, "asset.svg");
            let kind_s = a.get("kind").and_then(Value::as_str);
            let mime_s = a.get("mimeType").and_then(Value::as_str);
            let is_svg = matches!(kind_s, Some(k) if k.eq_ignore_ascii_case("svg"))
                || matches!(mime_s, Some(m) if m.eq_ignore_ascii_case("image/svg+xml"))
                || safe.to_ascii_lowercase().ends_with(".svg");

            let raw_bytes = std::fs::read(&src_path)?;
            let mut warnings = Vec::new();

            let (out_bytes, width, height, prefixed_id_count, hash, shape_hash, non_asset) = if is_svg {
                let raw_svg = String::from_utf8_lossy(&raw_bytes).to_string();
                let opt = optimize_svg(&raw_svg, &safe, svg_opts);
                if opt.view_box.is_none() {
                    warnings.push("SVG thiếu viewBox chuẩn".to_string());
                }
                if raw_svg.contains("data:image/") {
                    warnings.push("SVG chứa ảnh raster nhúng (nên cân nhắc PNG@2x)".to_string());
                }
                let eff_w = opt.width.or_else(|| a.get("width").and_then(Value::as_f64));
                let eff_h = opt.height.or_else(|| a.get("height").and_then(Value::as_f64));
                let canon_hash = canonical_svg_dedup_hash(&opt.svg);
                let shape_h = monochrome_shape_hash(&opt.svg);
                let verdict = classify_non_asset_svg(&opt.svg, eff_w, eff_h);
                (
                    opt.svg.into_bytes(),
                    eff_w,
                    eff_h,
                    opt.prefixed_id_count,
                    canon_hash,
                    shape_h,
                    verdict,
                )
            } else {
                let w = a.get("width").and_then(Value::as_f64);
                let h = a.get("height").and_then(Value::as_f64);
                let h_raw = sha256_hex(&raw_bytes);
                (raw_bytes, w, h, 0usize, h_raw, None, None)
            };

            let category = crate::figma::classify_export_category(
                a.get("category").and_then(Value::as_str),
                &safe,
                is_svg,
                width,
                height,
            );
            if is_svg && category == "image" && non_asset.is_none() {
                let max_dim = width.unwrap_or(0.0).max(height.unwrap_or(0.0));
                if max_dim > 160.0 {
                    warnings.push(format!(
                        "Illustration SVG lớn ({}px) — sẽ lưu vào thư mục images/",
                        max_dim.round() as i64
                    ));
                }
            }

            let stripped = strip_trailing_hash_suffix(&safe);
            let clean_name = if add_prefix {
                crate::figma::ensure_category_prefix(&stripped, category, is_svg)
            } else {
                stripped
            };

            prepared.push(PreparedAsset {
                screen_idx,
                screen_id: sid.clone(),
                screen_name: sname.clone(),
                screen_group: sgroup.clone(),
                src_name,
                clean_name,
                category,
                is_svg,
                kind: if is_svg {
                    "svg".to_string()
                } else {
                    kind_s.unwrap_or("png@2x").to_string()
                },
                width,
                height,
                prefixed_id_count,
                out_bytes,
                sha256: hash,
                shape_hash,
                non_asset,
                warnings,
            });
        }
    }

    Ok(prepared)
}

/// Inspects all assets across selected screens, grouping identical files via SHA-256
/// and checking whether identical files already exist in the target repo.
pub fn inspect_task_assets(
    tasks_dir: &Path,
    task: &Value,
    repo_root: Option<&Path>,
    icon_dir: &str,
    image_dir: &str,
    screen_filter: &str,
    add_prefix: bool,
    svg_opts: &SvgExportOptions,
) -> Result<Value> {
    let prepared = prepare_task_assets(tasks_dir, task, screen_filter, add_prefix, svg_opts)?;
    let total_raw = prepared.len();

    let repo_map = match repo_root.filter(|r| r.is_dir()) {
        Some(root) => scan_existing_repo_assets(
            root,
            &[icon_dir, image_dir, "src/assets/icon", "src/assets/icons", "src/assets/images"],
            svg_opts,
        ),
        None => HashMap::new(),
    };

    // Group by (category, sha256) preserving first-seen order
    let mut order: Vec<String> = Vec::new();
    struct GroupAgg {
        sha256: String,
        suggested_name: String,
        category: &'static str,
        is_svg: bool,
        kind: String,
        width: Option<f64>,
        height: Option<f64>,
        size_bytes: usize,
        sample_screen_id: String,
        sample_src_name: String,
        screen_ids: Vec<String>,
        screen_names: Vec<String>,
        screen_groups: Vec<String>,
        reused_repo_rel_path: Option<String>,
        shape_hash: Option<String>,
        non_asset: Option<NonAssetVerdict>,
        warnings: Vec<String>,
    }
    let mut groups: HashMap<String, GroupAgg> = HashMap::new();

    for p in prepared {
        let key = format!("{}:{}", p.category, p.sha256);
        if let Some(g) = groups.get_mut(&key) {
            if !g.screen_ids.contains(&p.screen_id) {
                g.screen_ids.push(p.screen_id);
                g.screen_names.push(p.screen_name);
            }
            if !p.screen_group.is_empty() && !g.screen_groups.contains(&p.screen_group) {
                g.screen_groups.push(p.screen_group);
            }
            for w in p.warnings {
                if !g.warnings.contains(&w) {
                    g.warnings.push(w);
                }
            }
        } else {
            let reused = repo_map.get(&p.sha256).cloned();
            order.push(key.clone());
            groups.insert(
                key,
                GroupAgg {
                    sha256: p.sha256,
                    suggested_name: p.clean_name,
                    category: p.category,
                    is_svg: p.is_svg,
                    kind: p.kind,
                    width: p.width,
                    height: p.height,
                    size_bytes: p.out_bytes.len(),
                    sample_screen_id: p.screen_id.clone(),
                    sample_src_name: p.src_name,
                    screen_ids: vec![p.screen_id],
                    screen_names: vec![p.screen_name],
                    screen_groups: if p.screen_group.is_empty() {
                        Vec::new()
                    } else {
                        vec![p.screen_group]
                    },
                    reused_repo_rel_path: reused,
                    shape_hash: p.shape_hash,
                    non_asset: p.non_asset,
                    warnings: p.warnings,
                },
            );
        }
    }

    // Count color-only duplicate groups among valid monochrome SVGs (same shape, different color)
    let mut shape_counts: HashMap<String, usize> = HashMap::new();
    for key in &order {
        if let Some(g) = groups.get(key) {
            if g.non_asset.is_none() {
                if let Some(ref sh) = g.shape_hash {
                    *shape_counts.entry(sh.clone()).or_insert(0) += 1;
                }
            }
        }
    }
    let color_dup_groups_count = shape_counts.values().filter(|&&c| c > 1).count();

    // Disambiguate colliding suggested names among DIFFERENT sha256 groups in same category
    let mut used_names_ci: HashSet<(String, String)> = HashSet::new();
    let mut items = Vec::with_capacity(order.len());
    let mut reused_count = 0usize;
    let mut warning_count = 0usize;
    let mut html_css_count = 0usize;
    let mut icon_count = 0usize;
    let mut image_count = 0usize;

    for key in order {
        let mut g = groups.remove(&key).expect("group exists");
        if g.reused_repo_rel_path.is_some() {
            reused_count += 1;
        }
        if !g.warnings.is_empty() {
            warning_count += 1;
        }
        if g.non_asset.is_some() {
            html_css_count += 1;
        }
        if g.category == "icon" {
            icon_count += 1;
        } else {
            image_count += 1;
        }

        let cat_key = g.category.to_string();
        if used_names_ci.contains(&(cat_key.clone(), g.suggested_name.to_ascii_lowercase())) {
            let (stem, ext) = match g.suggested_name.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), format!(".{e}")),
                None => (g.suggested_name.clone(), String::new()),
            };
            let mut n = 2;
            loop {
                let cand = format!("{stem}-{n}{ext}");
                if !used_names_ci.contains(&(cat_key.clone(), cand.to_ascii_lowercase())) {
                    g.suggested_name = cand;
                    break;
                }
                n += 1;
            }
        }
        used_names_ci.insert((cat_key, g.suggested_name.to_ascii_lowercase()));

        let color_dup_count = g
            .shape_hash
            .as_ref()
            .and_then(|sh| shape_counts.get(sh))
            .copied()
            .unwrap_or(0)
            .saturating_sub(1);

        items.push(json!({
            "sha256": g.sha256,
            "fileName": g.suggested_name,
            "category": g.category,
            "isSvg": g.is_svg,
            "kind": g.kind,
            "width": g.width,
            "height": g.height,
            "sizeBytes": g.size_bytes,
            "sampleScreenId": g.sample_screen_id,
            "sampleFileName": g.sample_src_name,
            "screenIds": g.screen_ids,
            "screenNames": g.screen_names,
            "screenGroups": g.screen_groups,
            "occurrences": g.screen_ids.len(),
            "reusedRepoRelPath": g.reused_repo_rel_path,
            "suggestedHtmlCss": g.non_asset.is_some(),
            "htmlCssKind": g.non_asset.as_ref().map(|v| v.kind),
            "htmlCssReason": g.non_asset.as_ref().map(|v| v.reason),
            "colorDuplicateCount": if g.non_asset.is_none() { color_dup_count } else { 0 },
            "warnings": g.warnings,
        }));
    }

    let existing_repo_files: Vec<Value> = match repo_root.filter(|r| r.is_dir()) {
        Some(root) => collect_existing_dir_files(root, &[icon_dir, image_dir], svg_opts),
        None => Vec::new(),
    };

    let unique_count = items.len();
    let dedup_saved = total_raw.saturating_sub(unique_count);

    Ok(json!({
        "ok": true,
        "totalRawCount": total_raw,
        "uniqueCount": unique_count,
        "dedupSavedCount": dedup_saved,
        "reusedRepoCount": reused_count,
        "warningCount": warning_count,
        "htmlCssCount": html_css_count,
        "colorDuplicateGroupsCount": color_dup_groups_count,
        "iconCount": icon_count,
        "imageCount": image_count,
        "items": items,
        "existingRepoFiles": existing_repo_files,
    }))
}

fn collect_existing_dir_files(
    repo_root: &Path,
    rel_dirs: &[&str],
    svg_opts: &SvgExportOptions,
) -> Vec<Value> {
    fn walk_dir_items(
        repo_root: &Path,
        base_rel: &str,
        dir: &Path,
        depth: usize,
        max_depth: usize,
        svg_opts: &SvgExportOptions,
        out: &mut Vec<Value>,
    ) {
        if depth > max_depth {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let dname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if dname.starts_with('.') || dname == "node_modules" {
                    continue;
                }
                walk_dir_items(repo_root, base_rel, &p, depth + 1, max_depth, svg_opts, out);
                continue;
            }
            if !p.is_file() {
                continue;
            }
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(ext.as_str(), "svg" | "png" | "jpg" | "jpeg" | "webp") {
                continue;
            }
            let Ok(meta) = p.metadata() else { continue };
            if meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
                continue;
            }
            let Ok(raw) = std::fs::read(&p) else { continue };
            let hash = if ext == "svg" {
                let raw_str = String::from_utf8_lossy(&raw);
                let opt = optimize_svg(&raw_str, fname, svg_opts);
                canonical_svg_dedup_hash(&opt.svg)
            } else {
                sha256_hex(&raw)
            };
            let rel_path = p
                .strip_prefix(repo_root)
                .map(|rp| path_str(rp).replace('\\', "/"))
                .unwrap_or_else(|_| format!("{base_rel}/{fname}"));
            let dir_rel = p
                .parent()
                .and_then(|par| par.strip_prefix(repo_root).ok())
                .map(|dp| path_str(dp).replace('\\', "/"))
                .unwrap_or_else(|| base_rel.to_string());
            out.push(json!({
                "relPath": rel_path,
                "dir": dir_rel,
                "fileName": fname,
                "sha256": hash,
            }));
        }
    }

    let mut out = Vec::new();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    for rel in rel_dirs {
        let clean = rel.trim().trim_matches('/');
        if clean.is_empty() {
            continue;
        }
        let abs = repo_root.join(clean);
        if !abs.is_dir() || !seen_dirs.insert(abs.clone()) {
            continue;
        }
        walk_dir_items(repo_root, clean, &abs, 0, 3, svg_opts, &mut out);
    }
    out
}

/// Exports deduplicated assets across 1 or all included screens into the target repo.
/// Identical content (SHA-256) across 16 screens writes ONLY ONE file and maps every screen to it;
/// identical files already in the repo are reused in place when `reuse_repo_assets` is true.
pub fn export_task_assets_deduped(
    tasks_dir: &Path,
    task_snap: Value,
    repo_root: &Path,
    params: &ExportTaskAssetsParams,
) -> Result<(Value, Value)> {
    let icon_out_dir = repo_root.join(&params.icon_dir);
    let image_out_dir = repo_root.join(&params.image_dir);

    let prepared = prepare_task_assets(
        tasks_dir,
        &task_snap,
        &params.screen_id,
        params.add_prefix,
        &params.svg_opts,
    )?;

    if prepared.is_empty() {
        bail!("Khong tim thay file asset nao de xuat trong man hinh da chon.");
    }

    let repo_map = if params.reuse_repo_assets {
        scan_existing_repo_assets(
            repo_root,
            &[
                &params.icon_dir,
                &params.image_dir,
                "src/assets/icon",
                "src/assets/icons",
                "src/assets/images",
            ],
            &params.svg_opts,
        )
    } else {
        HashMap::new()
    };

    let mut task_mut = task_snap;
    let candidate_screen_indices: Vec<usize> = prepared
        .iter()
        .map(|p| p.screen_idx)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut written_by_key: HashMap<String, Value> = HashMap::new();
    let mut used_ci: HashSet<(PathBuf, String)> = HashSet::new();
    let mut per_screen_exported: HashMap<usize, Vec<Value>> = HashMap::new();
    let mut saved_unique: Vec<Value> = Vec::new();

    let mut icon_count = 0usize;
    let mut image_count = 0usize;
    let mut deduped_count = 0usize;
    let mut reused_repo_count = 0usize;
    let mut written_count = 0usize;
    let mut skipped_count = 0usize;

    for item in prepared {
        if params.skip_hashes.contains(&item.sha256) {
            skipped_count += 1;
            continue;
        }
        let dedup_key = format!("{}:{}", item.category, item.sha256);

        if let Some(existing) = written_by_key.get(&dedup_key) {
            // Identical asset already exported (or reused) in an earlier screen — share canonical relPath!
            deduped_count += 1;
            let mut rec = existing.clone();
            obj_mut(&mut rec).insert("sourceFileName".into(), json!(item.src_name));
            per_screen_exported.entry(item.screen_idx).or_default().push(rec);
            continue;
        }

        // Check existing repo asset reuse first
        if let Some(repo_rel) = repo_map.get(&item.sha256) {
            reused_repo_count += 1;
            if item.category == "icon" {
                icon_count += 1;
            } else {
                image_count += 1;
            }
            let repo_abs = repo_root.join(repo_rel);
            let file_name = Path::new(repo_rel)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&item.clean_name)
                .to_string();
            let rec = json!({
                "sourceFileName": item.src_name,
                "fileName": file_name,
                "category": item.category,
                "relPath": repo_rel,
                "absPath": path_str(&repo_abs),
                "sizeBytes": item.out_bytes.len(),
                "prefixedIdCount": item.prefixed_id_count,
                "sha256": item.sha256,
                "reusedFromRepo": true,
            });
            written_by_key.insert(dedup_key, rec.clone());
            saved_unique.push(rec.clone());
            per_screen_exported.entry(item.screen_idx).or_default().push(rec);
            continue;
        }

        // Choose final file name (honoring user renameMap if provided)
        let custom_name = params.rename_map.get(&item.sha256).map(|s| s.trim()).filter(|s| !s.is_empty());
        let mut final_name = if let Some(cn) = custom_name {
            let safe_cn = util::sanitize_file_name(cn, &item.clean_name);
            if params.add_prefix {
                crate::figma::ensure_category_prefix(&safe_cn, item.category, item.is_svg)
            } else {
                safe_cn
            }
        } else {
            item.clean_name.clone()
        };

        let (target_rel, out_dir) = if item.category == "icon" {
            icon_count += 1;
            (&params.icon_dir, &icon_out_dir)
        } else {
            image_count += 1;
            (&params.image_dir, &image_out_dir)
        };

        let disk_conflicts = |cand_name: &str| -> bool {
            if params.overwrite_existing {
                return false;
            }
            let p = out_dir.join(cand_name);
            if !p.is_file() {
                return false;
            }
            let Ok(existing_bytes) = std::fs::read(&p) else {
                return true;
            };
            let existing_hash = if item.is_svg {
                let txt = String::from_utf8_lossy(&existing_bytes);
                let opt = optimize_svg(&txt, cand_name, &params.svg_opts);
                canonical_svg_dedup_hash(&opt.svg)
            } else {
                sha256_hex(&existing_bytes)
            };
            existing_hash != item.sha256
        };

        // Disambiguate collisions within the batch OR against existing different-content repo files
        if used_ci.contains(&(out_dir.clone(), final_name.to_ascii_lowercase())) || disk_conflicts(&final_name) {
            let (stem, ext) = match final_name.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), format!(".{e}")),
                None => (final_name.clone(), String::new()),
            };
            let mut n = 2;
            loop {
                let cand = format!("{stem}-{n}{ext}");
                if !used_ci.contains(&(out_dir.clone(), cand.to_ascii_lowercase())) && !disk_conflicts(&cand) {
                    final_name = cand;
                    break;
                }
                n += 1;
            }
        }
        used_ci.insert((out_dir.clone(), final_name.to_ascii_lowercase()));

        std::fs::create_dir_all(out_dir)?;
        let abs_file = out_dir.join(&final_name);
        std::fs::write(&abs_file, &item.out_bytes)
            .map_err(|e| anyhow!("Khong ghi duoc {}: {e}", abs_file.display()))?;
        written_count += 1;

        let rel_file = format!("{}/{}", target_rel.trim_end_matches('/'), final_name);
        let rec = json!({
            "sourceFileName": item.src_name,
            "fileName": final_name,
            "category": item.category,
            "relPath": rel_file,
            "absPath": path_str(&abs_file),
            "sizeBytes": item.out_bytes.len(),
            "prefixedIdCount": item.prefixed_id_count,
            "sha256": item.sha256,
            "reusedFromRepo": false,
        });
        written_by_key.insert(dedup_key, rec.clone());
        saved_unique.push(rec.clone());
        per_screen_exported.entry(item.screen_idx).or_default().push(rec);
    }

    if let Some(Value::Array(screens)) = obj_mut(&mut task_mut).get_mut("screens") {
        for idx in candidate_screen_indices {
            if let Some(scr) = screens.get_mut(idx) {
                let records = per_screen_exported.remove(&idx).unwrap_or_default();
                obj_mut(scr).insert("exportedAssets".into(), Value::Array(records));
            }
        }
    }

    if saved_unique.is_empty() {
        bail!("Khong co asset nao duoc chon de xuat.");
    }

    let summary = json!({
        "ok": true,
        "iconDir": params.icon_dir,
        "imageDir": params.image_dir,
        "iconCount": icon_count,
        "imageCount": image_count,
        "writtenCount": written_count,
        "dedupedCount": deduped_count,
        "reusedRepoCount": reused_repo_count,
        "skippedCount": skipped_count,
        "saved": saved_unique,
    });

    Ok((task_mut, summary))
}

fn walk_repo_svgs_dir(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        if p.is_dir() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            walk_repo_svgs_dir(repo_root, &p, depth + 1, max_depth, out);
            continue;
        }
        if !p.is_file() {
            continue;
        }
        let is_svg = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("svg"))
            .unwrap_or(false);
        if is_svg {
            out.push(p);
        }
    }
}

/// Scans all `.svg` files across the target repo's asset directories, computing normalized
/// SHA-256 hashes to detect duplicate SVG files already existing in the repository.
pub fn list_repo_svgs(
    repo_root: &Path,
    rel_dirs: &[&str],
    svg_opts: &SvgExportOptions,
) -> Result<Value> {
    if !repo_root.is_dir() {
        bail!("Thư mục Repo đích không tồn tại.");
    }
    let mut svg_paths: Vec<PathBuf> = Vec::new();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();

    for rel in rel_dirs {
        let trimmed = rel.trim().trim_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let abs = repo_root.join(trimmed);
        if !abs.is_dir() || !visited_dirs.insert(abs.clone()) {
            continue;
        }
        let mut found = Vec::new();
        walk_repo_svgs_dir(repo_root, &abs, 0, 4, &mut found);
        for f in found {
            if seen_files.insert(f.clone()) {
                svg_paths.push(f);
            }
        }
    }

    struct RawRepoSvg {
        rel_path: String,
        dir: String,
        file_name: String,
        sha256: String,
        size_bytes: usize,
        width: Option<f64>,
        height: Option<f64>,
        view_box: Option<String>,
        svg_content: Option<String>,
    }

    let mut records: Vec<RawRepoSvg> = Vec::new();
    let mut by_hash: HashMap<String, Vec<String>> = HashMap::new();
    let mut dir_set: Vec<String> = Vec::new();

    for abs in svg_paths {
        let Ok(meta) = abs.metadata() else { continue };
        if meta.len() == 0 || meta.len() > 512 * 1024 {
            continue;
        }
        let Ok(raw_bytes) = std::fs::read(&abs) else { continue };
        let Ok(rel_p) = abs.strip_prefix(repo_root) else { continue };
        let rel_path = path_str(rel_p).replace('\\', "/");
        let file_name = abs
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let dir = rel_p
            .parent()
            .map(|p| path_str(p).replace('\\', "/"))
            .unwrap_or_default();
        if !dir.is_empty() && !dir_set.contains(&dir) {
            dir_set.push(dir.clone());
        }

        let raw_str = String::from_utf8_lossy(&raw_bytes).to_string();
        let opt = optimize_svg(&raw_str, &file_name, svg_opts);
        let hash = canonical_svg_dedup_hash(&opt.svg);
        by_hash.entry(hash.clone()).or_default().push(rel_path.clone());

        let svg_content = if raw_bytes.len() <= 32 * 1024 {
            Some(raw_str)
        } else {
            None
        };

        records.push(RawRepoSvg {
            rel_path,
            dir,
            file_name,
            sha256: hash,
            size_bytes: raw_bytes.len(),
            width: opt.width,
            height: opt.height,
            view_box: opt.view_box,
            svg_content,
        });
    }

    dir_set.sort();
    let duplicate_groups_count = by_hash.values().filter(|v| v.len() > 1).count();
    let mut duplicate_files_count = 0usize;

    let items: Vec<Value> = records
        .into_iter()
        .map(|r| {
            let group = by_hash.get(&r.sha256).cloned().unwrap_or_default();
            let dup_paths: Vec<String> = group
                .into_iter()
                .filter(|p| p != &r.rel_path)
                .collect();
            if !dup_paths.is_empty() {
                duplicate_files_count += 1;
            }
            json!({
                "relPath": r.rel_path,
                "dir": r.dir,
                "fileName": r.file_name,
                "sha256": r.sha256,
                "sizeBytes": r.size_bytes,
                "width": r.width,
                "height": r.height,
                "viewBox": r.view_box,
                "svgContent": r.svg_content,
                "duplicatePaths": dup_paths,
            })
        })
        .collect();

    Ok(json!({
        "ok": true,
        "totalCount": items.len(),
        "duplicateGroupsCount": duplicate_groups_count,
        "duplicateFilesCount": duplicate_files_count,
        "dirs": dir_set,
        "items": items,
    }))
}

fn resolve_repo_svg_path(repo_root: &Path, rel_path: &str) -> Result<PathBuf> {
    let clean = rel_path.trim().replace('\\', "/").trim_start_matches('/').to_string();
    let rp = Path::new(&clean);
    if clean.is_empty()
        || rp.is_absolute()
        || rp
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_)))
    {
        bail!("Đường dẫn file SVG không hợp lệ.");
    }
    let abs = repo_root.join(rp);
    if !abs.is_file() {
        bail!("File SVG không tồn tại: {clean}");
    }
    let canon_root = std::fs::canonicalize(repo_root)?;
    let canon_file = std::fs::canonicalize(&abs)?;
    if !canon_file.starts_with(&canon_root) {
        bail!("Đường dẫn nằm ngoài thư mục Repo.");
    }
    let is_svg = canon_file
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("svg"))
        .unwrap_or(false);
    if !is_svg {
        bail!("Chỉ hỗ trợ thao tác trên file .svg.");
    }
    Ok(canon_file)
}

/// Safely renames an existing `.svg` file within the same directory in the repository.
pub fn rename_repo_svg(repo_root: &Path, rel_path: &str, new_file_name: &str) -> Result<Value> {
    let src = resolve_repo_svg_path(repo_root, rel_path)?;
    let canon_root = std::fs::canonicalize(repo_root)?;
    let parent = src.parent().ok_or_else(|| anyhow!("Không xác định được thư mục chứa file."))?;

    let mut clean_name = util::sanitize_file_name(new_file_name.trim(), "");
    if clean_name.is_empty() {
        bail!("Tên file SVG mới không hợp lệ.");
    }
    if !clean_name.to_ascii_lowercase().ends_with(".svg") {
        clean_name.push_str(".svg");
    }

    let dst = parent.join(&clean_name);
    if dst == src {
        let same_rel = path_str(src.strip_prefix(&canon_root).unwrap_or(&src)).replace('\\', "/");
        return Ok(json!({
            "ok": true,
            "oldRelPath": same_rel,
            "newRelPath": same_rel,
            "fileName": clean_name,
        }));
    }
    if dst.exists() {
        bail!("Đã tồn tại file \"{clean_name}\" trong cùng thư mục.");
    }

    std::fs::rename(&src, &dst)?;
    let old_rel = path_str(src.strip_prefix(&canon_root).unwrap_or(&src)).replace('\\', "/");
    let new_rel = path_str(dst.strip_prefix(&canon_root).unwrap_or(&dst)).replace('\\', "/");
    Ok(json!({
        "ok": true,
        "oldRelPath": old_rel,
        "newRelPath": new_rel,
        "fileName": clean_name,
    }))
}

/// Safely deletes an `.svg` file inside the repository.
pub fn delete_repo_svg(repo_root: &Path, rel_path: &str) -> Result<Value> {
    let src = resolve_repo_svg_path(repo_root, rel_path)?;
    let canon_root = std::fs::canonicalize(repo_root)?;
    let rel = path_str(src.strip_prefix(&canon_root).unwrap_or(&src)).replace('\\', "/");
    std::fs::remove_file(&src)?;
    Ok(json!({
        "ok": true,
        "relPath": rel,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn deduplicates_identical_svg_across_16_screens_into_single_file() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(repo_root.join("src/assets/icon")).unwrap();
        std::fs::create_dir_all(repo_root.join("src/assets/images")).unwrap();

        let same_svg = r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><g id="Layer_Search"><path d="M2 2h16v16H2z" fill="#1D1D1D"/></g></svg>"##;
        let same_svg_diff_layer = r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><g id="Other_Unused_Layer_99"><path d="M2 2h16v16H2z" fill="#1D1D1D"/></g></svg>"##;
        let diff_svg_same_name = r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="10" cy="10" r="8" fill="#EE0033"/></svg>"##;

        let mut screens = Vec::new();
        for i in 1..=16 {
            let sid = format!("scr-{i}");
            let a_dir = tasks_dir.join("feat-16").join("screens").join(&sid).join("assets");
            std::fs::create_dir_all(&a_dir).unwrap();
            let svg_body = if i % 2 == 0 { same_svg_diff_layer } else { same_svg };
            std::fs::write(a_dir.join("ic_search-a1b2c3d4.svg"), svg_body).unwrap();
            let mut assets = vec![json!({
                "fileName": "ic_search-a1b2c3d4.svg",
                "kind": "svg",
                "width": 20,
                "height": 20
            })];
            if i == 16 {
                std::fs::write(a_dir.join("ic_search-deadbeef.svg"), diff_svg_same_name).unwrap();
                assets.push(json!({
                    "fileName": "ic_search-deadbeef.svg",
                    "kind": "svg",
                    "width": 20,
                    "height": 20
                }));
            }
            screens.push(json!({
                "id": sid,
                "name": format!("Screen {i}"),
                "included": true,
                "assets": assets,
            }));
        }

        let task = json!({
            "id": "feat-16",
            "title": "16 Screen Feature",
            "screens": screens,
        });

        let params = ExportTaskAssetsParams {
            screen_id: "all".into(),
            icon_dir: "src/assets/icon".into(),
            image_dir: "src/assets/images".into(),
            add_prefix: true,
            reuse_repo_assets: true,
            svg_opts: SvgExportOptions::default(),
            skip_hashes: HashSet::new(),
            rename_map: HashMap::new(),
            overwrite_existing: false,
        };

        let (updated, summary) =
            export_task_assets_deduped(&tasks_dir, task, &repo_root, &params).unwrap();

        // 16 identical search icons collapsed into 1 + 1 different icon with same name => 2 files total!
        assert_eq!(summary["writtenCount"].as_u64(), Some(2));
        assert_eq!(summary["dedupedCount"].as_u64(), Some(15));
        assert_eq!(summary["reusedRepoCount"].as_u64(), Some(0));
        assert!(repo_root.join("src/assets/icon/ic_search.svg").is_file());
        assert!(repo_root.join("src/assets/icon/ic_search-2.svg").is_file());
        assert!(!repo_root.join("src/assets/icon/ic_search-3.svg").exists());

        // Screen 1..16 all map ic_search-a1b2c3d4.svg -> src/assets/icon/ic_search.svg
        let scr_arr = updated["screens"].as_array().unwrap();
        for i in 0..16 {
            let ex = scr_arr[i]["exportedAssets"].as_array().unwrap();
            assert_eq!(ex[0]["relPath"].as_str(), Some("src/assets/icon/ic_search.svg"));
        }

        // Re-running export reuses BOTH files directly from repo with 0 new writes!
        let (_, summary2) =
            export_task_assets_deduped(&tasks_dir, updated, &repo_root, &params).unwrap();
        assert_eq!(summary2["writtenCount"].as_u64(), Some(0));
        assert_eq!(summary2["reusedRepoCount"].as_u64(), Some(2));
        assert_eq!(summary2["dedupedCount"].as_u64(), Some(15));
    }

    #[test]
    fn inspect_aggregates_logical_screen_groups_and_skips_reference_frames() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let svg_a = r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M1 1h18v18H1z" fill="#000"/></svg>"##;
        let svg_ref = r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="10" cy="10" r="6" fill="#f00"/></svg>"##;
        for (sid, fname, body) in [
            ("s1", "ic_pkg-11111111.svg", svg_a),
            ("s1-state", "ic_pkg-22222222.svg", svg_a),
            ("s2", "ic_pkg-33333333.svg", svg_a),
            ("ref1", "ic_flow-44444444.svg", svg_ref),
        ] {
            let d = tasks_dir.join("feat-g").join("screens").join(sid).join("assets");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(fname), body).unwrap();
        }
        let task = json!({
            "id": "feat-g",
            "title": "Gói cước",
            "screens": [
                { "id": "s1", "name": "Màn hình: Quản lý gói - Mặc định", "screenName": "Quản lý gói", "frameRole": "screen", "included": true, "assets": [{ "fileName": "ic_pkg-11111111.svg", "kind": "svg", "width": 20, "height": 20 }] },
                { "id": "s1-state", "name": "AF03 Hết hạn", "frameRole": "state", "parentScreenId": "s1", "included": true, "assets": [{ "fileName": "ic_pkg-22222222.svg", "kind": "svg", "width": 20, "height": 20 }] },
                { "id": "s2", "name": "Màn hình: Lịch sử gói - Có data", "screenName": "Lịch sử gói", "frameRole": "screen", "included": true, "assets": [{ "fileName": "ic_pkg-33333333.svg", "kind": "svg", "width": 20, "height": 20 }] },
                { "id": "ref1", "name": "Sơ đồ tham khảo", "frameRole": "reference", "included": true, "assets": [{ "fileName": "ic_flow-44444444.svg", "kind": "svg", "width": 20, "height": 20 }] }
            ]
        });

        let res = inspect_task_assets(
            &tasks_dir,
            &task,
            None,
            "src/assets/icon",
            "src/assets/images",
            "all",
            true,
            &SvgExportOptions::default(),
        )
        .unwrap();
        let items = res["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "reference frame asset should be excluded: {res}");
        assert_eq!(items[0]["occurrences"].as_u64(), Some(3));
        let groups: Vec<&str> = items[0]["screenGroups"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(groups, vec!["Quản lý gói", "Lịch sử gói"]);
    }

    #[test]
    fn repo_svg_scan_detects_duplicates_and_supports_safe_rename_delete() {
        let tmp = tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let icon_dir = repo_root.join("src/assets/icon");
        std::fs::create_dir_all(&icon_dir).unwrap();

        let svg1 = r##"<svg width="24" height="24" viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><path d="M2 2h20v20H2z" fill="#111"/></svg>"##;
        let svg1_dup = r##"<svg width="24" height="24" viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><!-- comment --><path d="M2 2h20v20H2z" fill="#111"/></svg>"##;
        let svg2 = r##"<svg width="24" height="24" viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><circle cx="12" cy="12" r="8" fill="#111"/></svg>"##;

        std::fs::write(icon_dir.join("ic_box.svg"), svg1).unwrap();
        std::fs::write(icon_dir.join("ic_box_copy.svg"), svg1_dup).unwrap();
        std::fs::write(icon_dir.join("ic_dot.svg"), svg2).unwrap();

        let scan = list_repo_svgs(&repo_root, &["src/assets/icon"], &SvgExportOptions::default()).unwrap();
        assert_eq!(scan["totalCount"].as_u64(), Some(3));
        assert_eq!(scan["duplicateGroupsCount"].as_u64(), Some(1));
        assert_eq!(scan["duplicateFilesCount"].as_u64(), Some(2));

        // Rename collision must fail safely
        assert!(rename_repo_svg(&repo_root, "src/assets/icon/ic_dot.svg", "ic_box.svg").is_err());

        // Valid rename succeeds
        let renamed = rename_repo_svg(&repo_root, "src/assets/icon/ic_dot.svg", "ic_circle").unwrap();
        assert_eq!(renamed["newRelPath"].as_str(), Some("src/assets/icon/ic_circle.svg"));
        assert!(icon_dir.join("ic_circle.svg").is_file());

        // Delete duplicate succeeds
        let deleted = delete_repo_svg(&repo_root, "src/assets/icon/ic_box_copy.svg").unwrap();
        assert_eq!(deleted["relPath"].as_str(), Some("src/assets/icon/ic_box_copy.svg"));
        assert!(!icon_dir.join("ic_box_copy.svg").exists());
    }
}
