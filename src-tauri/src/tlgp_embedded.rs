//! Embedded In-App Multi-Image TLGP Studio:
//! - Multi-image management (`manifest.json` merging Figma screens + unlimited custom screenshots)
//! - Figma IR box auto-suggester
//! - Headless compact red-box PNG renderer (thin stroke, XS/S/M pills, 8 positions × 3 placements)
//! - Spec scaffolder & editor (preserving user/Agent semantic fields across re-annotations)
//! - Instant single-screen & multi-screen `.docx` compiler (`< 0.6s`, zero external window).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::tasks::{screen_dir, task_dir, task_id_of};
use crate::tlgp::resolve_docx_python;
use crate::util::{self, js, path_str};

const TLGP_STANDALONE_ENGINE_PY: &str = include_str!("scripts/tlgp_standalone_engine.py");

pub fn materialize_standalone_engine(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let script_path = dir.join("tlgp_standalone_engine.py");
    let up_to_date = std::fs::read_to_string(&script_path)
        .map(|cur| cur == TLGP_STANDALONE_ENGINE_PY)
        .unwrap_or(false);
    if !up_to_date {
        std::fs::write(&script_path, TLGP_STANDALONE_ENGINE_PY.as_bytes())?;
    }
    Ok(script_path)
}

fn tlgp_venv_python() -> String {
    let p = resolve_docx_python();
    if !p.is_empty() {
        return p;
    }
    let home = dirs::home_dir().unwrap_or_default();
    let fallback = if cfg!(windows) {
        home.join("tlgp-tools").join(".venv").join("Scripts").join("python.exe")
    } else {
        home.join("tlgp-tools").join(".venv").join("bin").join("python")
    };
    if fallback.exists() {
        path_str(&fallback)
    } else if cfg!(windows) {
        "python".into()
    } else {
        "python3".into()
    }
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        // Standalone markers without length
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        // SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && seg_len >= 7 {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += seg_len;
    }
    None
}

fn parse_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let chunk = &bytes[12..16];
    if chunk == b"VP8X" && bytes.len() >= 30 {
        let w = 1 + (bytes[24] as u32 | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
        let h = 1 + (bytes[27] as u32 | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    } else if chunk == b"VP8L" && bytes.len() >= 25 && bytes[20] == 0x2F {
        let b0 = bytes[21] as u32;
        let b1 = bytes[22] as u32;
        let b2 = bytes[23] as u32;
        let b3 = bytes[24] as u32;
        let w = 1 + (b0 | ((b1 & 0x3F) << 8));
        let h = 1 + (((b1 & 0xC0) >> 6) | (b2 << 2) | ((b3 & 0x0F) << 10));
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    } else if chunk == b"VP8 " && bytes.len() >= 30 && bytes[23] == 0x9D && bytes[24] == 0x01 && bytes[25] == 0x2A {
        let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
        let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

/// Fast native PNG/JPEG/WebP dimension reader (falls back to Python PIL only for exotic formats).
pub fn read_image_dimensions(path: &Path) -> Result<(u32, u32)> {
    let bytes = std::fs::read(path)?;
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Ok((w, h));
        }
    }
    if let Some(dim) = parse_jpeg_dimensions(&bytes) {
        return Ok(dim);
    }
    if let Some(dim) = parse_webp_dimensions(&bytes) {
        return Ok(dim);
    }
    let py = tlgp_venv_python();
    let out = Command::new(&py)
        .args([
            "-c",
            "import sys; from PIL import Image; im = Image.open(sys.argv[1]); print(f'{im.width}x{im.height}')",
            &path_str(path),
        ])
        .output()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some((ws, hs)) = s.trim().split_once('x') {
            if let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs.parse::<u32>()) {
                return Ok((w, h));
            }
        }
    }
    bail!("Khong doc duoc kich thuoc anh: {}", path.display())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CustomItemRecord {
    id: String,
    name: String,
    rel_path: String,
    #[serde(default)]
    origin_path: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TlgpManifest {
    #[serde(default)]
    custom_items: Vec<CustomItemRecord>,
}

fn manifest_path(tdir: &Path) -> PathBuf {
    tdir.join("tlgp").join("manifest.json")
}

fn read_manifest(tdir: &Path) -> TlgpManifest {
    let p = manifest_path(tdir);
    if !p.exists() {
        return TlgpManifest::default();
    }
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<TlgpManifest>(&s).ok())
        .unwrap_or_default()
}

fn write_manifest(tdir: &Path, manifest: &TlgpManifest) -> Result<()> {
    let p = manifest_path(tdir);
    let body = serde_json::to_string_pretty(manifest)?;
    crate::util::atomic_write_bytes(&p, body.as_bytes())
}

#[derive(Debug, Clone)]
pub struct ResolvedSource {
    pub item_id: String,
    pub kind: String, // "figma" | "custom" | "auto"
    pub screen_id: String,
    pub screen_name: String,
    pub is_screen: bool,
    pub route_hint: String,
    pub slug: String,
    pub export_dir: PathBuf,
    pub image_abs_path: PathBuf,
    pub image_rel_path: String,
    pub width: u32,
    pub height: u32,
    pub box_count: usize,
    pub root_box_count: usize,
    /// Optional parent annotated PNG path (e.g. `<out_dir>/annotated/01_table.png`)
    /// to keep in sync when user re-renders an auto-generated slice from `Chỉnh khung`.
    pub sync_annotated_target: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AutoEditableEntry {
    slug: String,
    title: String,
    #[serde(default)]
    section_id: String,
    #[serde(default)]
    is_screen: bool,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    box_count: usize,
    #[serde(default)]
    annotated_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AutoEditableIndex {
    #[serde(default)]
    items: Vec<AutoEditableEntry>,
}

/// Discovers all auto-generated interactive workspaces emitted by `tlgp_auto_generate.py`
/// under `<taskDir>/tlgp/**/editable/editable_index.json` (depth 0..2).
fn discover_auto_editable_items(tdir: &Path) -> Vec<ResolvedSource> {
    let tlgp_root = tdir.join("tlgp");
    if !tlgp_root.is_dir() {
        return Vec::new();
    }

    let mut index_paths: Vec<PathBuf> = Vec::new();
    let direct = tlgp_root.join("editable").join("editable_index.json");
    if direct.is_file() {
        index_paths.push(direct);
    }
    if let Ok(rd) = std::fs::read_dir(&tlgp_root) {
        let mut subdirs: Vec<PathBuf> = rd
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.path())
            .collect();
        subdirs.sort();
        for sub in subdirs {
            let cand = sub.join("editable").join("editable_index.json");
            if cand.is_file() {
                index_paths.push(cand);
            }
        }
    }

    // Sort index files newest-first and surface ONLY the latest non-empty auto-generate run
    // so stale runs from other scopes/features never pollute `Chỉnh khung` or `Xuất nhanh .docx`!
    index_paths.sort_by(|a, b| {
        let ma = std::fs::metadata(a).and_then(|m| m.modified()).ok();
        let mb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
        mb.cmp(&ma).then_with(|| a.cmp(b))
    });

    let mut out: Vec<ResolvedSource> = Vec::new();
    for idx_path in index_paths {
        let Some(editable_dir) = idx_path.parent() else { continue };
        let out_parent = editable_dir.parent();
        let Ok(raw) = std::fs::read_to_string(&idx_path) else { continue };
        let Ok(index) = serde_json::from_str::<AutoEditableIndex>(&raw) else { continue };

        for entry in index.items {
            if entry.slug.trim().is_empty() {
                continue;
            }
            let slice_dir = editable_dir.join(&entry.slug);
            let source_png = slice_dir.join("source.png");
            if !source_png.is_file() {
                continue;
            }
            let Ok(rel_under_tlgp) = slice_dir.strip_prefix(&tlgp_root) else { continue };
            let rel_slug = rel_under_tlgp.to_string_lossy().replace('\\', "/");
            let item_id = format!("auto::{rel_slug}");
            let (w, h) = if entry.width > 0 && entry.height > 0 {
                (entry.width, entry.height)
            } else {
                read_image_dimensions(&source_png).unwrap_or((1200, 720))
            };
            let (box_count, root_box_count) = read_workspace_counts(&slice_dir);
            let sync_target = if !entry.annotated_name.trim().is_empty() {
                out_parent.map(|p| p.join("annotated").join(entry.annotated_name.trim()))
            } else {
                None
            };
            out.push(ResolvedSource {
                item_id,
                kind: "auto".into(),
                screen_id: String::new(),
                screen_name: if entry.title.trim().is_empty() { entry.slug.clone() } else { entry.title },
                is_screen: entry.is_screen,
                route_hint: String::new(),
                slug: rel_slug.clone(),
                export_dir: slice_dir,
                image_abs_path: source_png,
                image_rel_path: format!("tlgp/{rel_slug}/source.png"),
                width: w,
                height: h,
                box_count,
                root_box_count,
                sync_annotated_target: sync_target,
            });
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

fn read_workspace_counts(export_dir: &Path) -> (usize, usize) {
    let ws_path = export_dir.join("workspace.json");
    if !ws_path.exists() {
        return (0, 0);
    }
    let Some(ws) = std::fs::read_to_string(&ws_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    else {
        return (0, 0);
    };
    let total = ws
        .get("components")
        .and_then(Value::as_object)
        .map(|m| m.len())
        .unwrap_or(0);
    let roots = ws
        .get("rootComponents")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    (total, roots)
}

fn list_annotated_rel_paths(export_dir: &Path, slug: &str) -> Vec<String> {
    let ann_dir = export_dir.join("annotated");
    if !ann_dir.exists() {
        return Vec::new();
    }
    let mut names: Vec<String> = std::fs::read_dir(&ann_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.to_lowercase().ends_with(".png") {
                Some(format!("tlgp/{slug}/annotated/{n}"))
            } else {
                None
            }
        })
        .collect();
    names.sort_by(|a, b| {
        let a_root = a.contains("/root_");
        let b_root = b.contains("/root_");
        b_root.cmp(&a_root).then_with(|| a.cmp(b))
    });
    names
}

/// Lists all annotatable images in a Feature: Figma screens + custom uploaded/picked screenshots.
pub fn list_media_items(tasks_dir: &Path, task: &Value) -> Result<Vec<ResolvedSource>> {
    let task_id = task_id_of(task);
    let tdir = task_dir(tasks_dir, &task_id)?;
    let mut manifest = read_manifest(&tdir);

    // Auto-import legacy single `tlgpConfig.imagePath` into `manifest.json` if present
    let legacy_img = task
        .pointer("/tlgpConfig/imagePath")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !legacy_img.is_empty() && Path::new(legacy_img).exists() {
        let already = manifest
            .custom_items
            .iter()
            .any(|c| c.origin_path == legacy_img || c.id == legacy_img);
        if !already {
            let _ = ingest_local_image(&tdir, &mut manifest, Path::new(legacy_img));
            let _ = write_manifest(&tdir, &manifest);
        }
    }

    let mut out: Vec<ResolvedSource> = Vec::new();

    // Reverse-sync FIRST: prioritize freshly auto-generated Live/Auto editable items before stale Figma screens
    out.extend(discover_auto_editable_items(&tdir));

    let screens = task
        .get("screens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    for scr in screens {
        let sid = js::to_string(scr.get("id").unwrap_or(&Value::Null));
        if sid.is_empty() {
            continue;
        }
        let Ok(sdir) = screen_dir(tasks_dir, &task_id, &sid) else {
            continue;
        };
        let ref_png = sdir.join("reference.png");
        if !ref_png.exists() {
            continue;
        }
        let sname = scr
            .get("name")
            .map(js::to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| sid.clone());
        let route_hint = scr.get("routeHint").map(js::to_string).unwrap_or_default();
        let slug = util::sanitize_slug(&sname, &sid);
        let export_dir = tdir.join("tlgp").join(&slug);
        let (w, h) = read_image_dimensions(&ref_png).unwrap_or((1440, 900));
        let (box_count, root_box_count) = read_workspace_counts(&export_dir);
        out.push(ResolvedSource {
            item_id: sid.clone(),
            kind: "figma".into(),
            screen_id: sid.clone(),
            screen_name: sname,
            is_screen: true,
            route_hint,
            slug,
            export_dir,
            image_abs_path: ref_png,
            image_rel_path: format!("screens/{sid}/reference.png"),
            width: w,
            height: h,
            box_count,
            root_box_count,
            sync_annotated_target: None,
        });
    }

    for rec in &manifest.custom_items {
        let img_abs = tdir.join(&rec.rel_path);
        if !img_abs.exists() {
            continue;
        }
        let slug = rec.id.clone();
        let export_dir = tdir.join("tlgp").join(&slug);
        let (w, h) = if rec.width > 0 && rec.height > 0 {
            (rec.width, rec.height)
        } else {
            read_image_dimensions(&img_abs).unwrap_or((1440, 900))
        };
        let (box_count, root_box_count) = read_workspace_counts(&export_dir);
        out.push(ResolvedSource {
            item_id: rec.id.clone(),
            kind: "custom".into(),
            screen_id: String::new(),
            screen_name: rec.name.clone(),
            is_screen: false,
            route_hint: String::new(),
            slug,
            export_dir,
            image_abs_path: img_abs,
            image_rel_path: rec.rel_path.clone(),
            width: w,
            height: h,
            box_count,
            root_box_count,
            sync_annotated_target: None,
        });
    }

    Ok(out)
}

fn serialize_items(items: &[ResolvedSource]) -> Vec<Value> {
    items
        .iter()
        .map(|it| {
            json!({
                "id": it.item_id,
                "kind": it.kind,
                "name": it.screen_name,
                "isScreen": it.is_screen,
                "routeHint": it.route_hint,
                "slug": it.slug,
                "imageRelPath": it.image_rel_path,
                "width": it.width,
                "height": it.height,
                "boxCount": it.box_count,
                "rootBoxCount": it.root_box_count,
                "annotatedRelPaths": list_annotated_rel_paths(&it.export_dir, &it.slug),
            })
        })
        .collect()
}

fn ingest_local_image(tdir: &Path, manifest: &mut TlgpManifest, src_path: &Path) -> Result<String> {
    if !src_path.exists() {
        bail!("File anh khong ton tai: {}", src_path.display());
    }
    let ext = src_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "png".into());
    let stem = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Màn hình".into());
    let short_id = format!("img-{}", &Uuid::new_v4().simple().to_string()[..8]);
    let item_dir = tdir.join("tlgp").join(&short_id);
    std::fs::create_dir_all(&item_dir)?;
    let dest_name = format!("source.{ext}");
    let dest_abs = item_dir.join(&dest_name);
    std::fs::copy(src_path, &dest_abs)?;
    let (w, h) = read_image_dimensions(&dest_abs)?;
    let rel_path = format!("tlgp/{short_id}/{dest_name}");
    manifest.custom_items.push(CustomItemRecord {
        id: short_id.clone(),
        name: stem,
        rel_path,
        origin_path: path_str(src_path),
        width: w,
        height: h,
    });
    Ok(short_id)
}

/// Adds one or multiple custom images (from native file paths or base64 payloads) to the Feature's TLGP list.
pub fn add_custom_images(tasks_dir: &Path, task: &Value, body: &Value) -> Result<Value> {
    let task_id = task_id_of(task);
    let tdir = task_dir(tasks_dir, &task_id)?;
    let mut manifest = read_manifest(&tdir);
    let mut added_ids: Vec<String> = Vec::new();

    if let Some(paths) = body.get("paths").and_then(Value::as_array) {
        for pv in paths {
            let p_str = js::to_string(pv).trim().to_string();
            if p_str.is_empty() {
                continue;
            }
            let id = ingest_local_image(&tdir, &mut manifest, Path::new(&p_str))?;
            added_ids.push(id);
        }
    }

    if let Some(files) = body.get("files").and_then(Value::as_array) {
        for fv in files {
            let raw_name = js::or_str(fv.get("name"), "image.png");
            let b64 = js::or_str(fv.get("base64"), "");
            let payload = b64.split(',').next_back().unwrap_or("").trim();
            if payload.is_empty() {
                continue;
            }
            let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
            let ext = Path::new(&raw_name)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| "png".into());
            let stem = Path::new(&raw_name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Màn hình".into());
            let short_id = format!("img-{}", &Uuid::new_v4().simple().to_string()[..8]);
            let item_dir = tdir.join("tlgp").join(&short_id);
            std::fs::create_dir_all(&item_dir)?;
            let dest_name = format!("source.{ext}");
            let dest_abs = item_dir.join(&dest_name);
            std::fs::write(&dest_abs, &bytes)?;
            let (w, h) = read_image_dimensions(&dest_abs)?;
            manifest.custom_items.push(CustomItemRecord {
                id: short_id.clone(),
                name: stem,
                rel_path: format!("tlgp/{short_id}/{dest_name}"),
                origin_path: String::new(),
                width: w,
                height: h,
            });
            added_ids.push(short_id);
        }
    }

    write_manifest(&tdir, &manifest)?;
    let items = list_media_items(tasks_dir, task)?;
    Ok(json!({
        "ok": true,
        "addedIds": added_ids,
        "items": serialize_items(&items),
    }))
}

pub fn rename_custom_image(tasks_dir: &Path, task: &Value, item_id: &str, name: &str) -> Result<Value> {
    let task_id = task_id_of(task);
    let tdir = task_dir(tasks_dir, &task_id)?;
    let clean = name.trim();
    if clean.is_empty() {
        bail!("Ten anh khong duoc de trong");
    }
    if let Some(rel_slug) = item_id.strip_prefix("auto::") {
        let slice_dir = tdir.join("tlgp").join(rel_slug);
        if let Some(editable_dir) = slice_dir.parent() {
            let idx_path = editable_dir.join("editable_index.json");
            let slice_slug = slice_dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if idx_path.is_file() {
                if let Ok(raw) = std::fs::read_to_string(&idx_path) {
                    if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
                        if let Some(arr) = val.get_mut("items").and_then(Value::as_array_mut) {
                            for it in arr {
                                if it.get("slug").and_then(Value::as_str) == Some(slice_slug) {
                                    if let Some(obj) = it.as_object_mut() {
                                        obj.insert("title".into(), json!(clean));
                                    }
                                }
                            }
                        }
                        let _ = std::fs::write(&idx_path, serde_json::to_string_pretty(&val)?);
                    }
                }
            }
            let ws_path = slice_dir.join("workspace.json");
            if ws_path.is_file() {
                if let Ok(mut ws) = std::fs::read_to_string(&ws_path)
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .ok_or_else(|| anyhow!(""))
                {
                    if let Some(scr) = ws.get_mut("screen").and_then(Value::as_object_mut) {
                        scr.insert("name".into(), json!(clean));
                    }
                    let _ = std::fs::write(&ws_path, serde_json::to_string_pretty(&ws)?);
                }
            }
        }
        let items = list_media_items(tasks_dir, task)?;
        return Ok(json!({ "ok": true, "items": serialize_items(&items) }));
    }

    let mut manifest = read_manifest(&tdir);
    let mut found = false;
    for rec in &mut manifest.custom_items {
        if rec.id == item_id {
            rec.name = clean.to_string();
            found = true;
            break;
        }
    }
    if !found {
        bail!("Khong tim thay anh tuy chon: {item_id}");
    }
    write_manifest(&tdir, &manifest)?;
    let items = list_media_items(tasks_dir, task)?;
    Ok(json!({ "ok": true, "items": serialize_items(&items) }))
}

pub fn remove_custom_image(tasks_dir: &Path, task: &Value, item_id: &str) -> Result<Value> {
    let task_id = task_id_of(task);
    let tdir = task_dir(tasks_dir, &task_id)?;
    if let Some(rel_slug) = item_id.strip_prefix("auto::") {
        let tlgp_root = tdir.join("tlgp");
        let slice_dir = tlgp_root.join(rel_slug);
        if slice_dir.starts_with(&tlgp_root) {
            if let Some(editable_dir) = slice_dir.parent() {
                let idx_path = editable_dir.join("editable_index.json");
                let slice_slug = slice_dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if idx_path.is_file() {
                    if let Ok(raw) = std::fs::read_to_string(&idx_path) {
                        if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
                            if let Some(arr) = val.get_mut("items").and_then(Value::as_array_mut) {
                                arr.retain(|it| it.get("slug").and_then(Value::as_str) != Some(slice_slug));
                            }
                            let _ = std::fs::write(&idx_path, serde_json::to_string_pretty(&val)?);
                        }
                    }
                }
            }
            if slice_dir.exists() {
                let _ = std::fs::remove_dir_all(&slice_dir);
            }
        }
        let items = list_media_items(tasks_dir, task)?;
        return Ok(json!({ "ok": true, "items": serialize_items(&items) }));
    }

    let mut manifest = read_manifest(&tdir);
    manifest.custom_items.retain(|r| r.id != item_id);
    write_manifest(&tdir, &manifest)?;
    if item_id.starts_with("img-") {
        let dir = tdir.join("tlgp").join(item_id);
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    let items = list_media_items(tasks_dir, task)?;
    Ok(json!({ "ok": true, "items": serialize_items(&items) }))
}

pub fn resolve_screen_and_image(
    tasks_dir: &Path,
    task: &Value,
    item_or_screen_id: &str,
    custom_image_opt: &str,
) -> Result<ResolvedSource> {
    let items = list_media_items(tasks_dir, task)?;
    let req_id = item_or_screen_id.trim();

    if !req_id.is_empty() {
        if let Some(found) = items.iter().find(|it| it.item_id == req_id || it.screen_id == req_id) {
            std::fs::create_dir_all(&found.export_dir)?;
            return Ok(found.clone());
        }
    }

    let custom_trimmed = custom_image_opt.trim();
    if !custom_trimmed.is_empty() {
        // Check if already ingested
        let task_id = task_id_of(task);
        let tdir = task_dir(tasks_dir, &task_id)?;
        let mut manifest = read_manifest(&tdir);
        if let Some(rec) = manifest
            .custom_items
            .iter()
            .find(|r| r.origin_path == custom_trimmed || r.id == custom_trimmed)
            .cloned()
        {
            if let Some(found) = items.iter().find(|it| it.item_id == rec.id) {
                std::fs::create_dir_all(&found.export_dir)?;
                return Ok(found.clone());
            }
        }
        let new_id = ingest_local_image(&tdir, &mut manifest, Path::new(custom_trimmed))?;
        write_manifest(&tdir, &manifest)?;
        let refreshed = list_media_items(tasks_dir, task)?;
        if let Some(found) = refreshed.into_iter().find(|it| it.item_id == new_id) {
            std::fs::create_dir_all(&found.export_dir)?;
            return Ok(found);
        }
    }

    if let Some(first_boxed) = items.iter().find(|it| it.root_box_count > 0).cloned() {
        std::fs::create_dir_all(&first_boxed.export_dir)?;
        return Ok(first_boxed);
    }

    if let Some(first) = items.into_iter().next() {
        std::fs::create_dir_all(&first.export_dir)?;
        return Ok(first);
    }

    bail!("Chưa có màn hình Figma hay ảnh chụp nào cho TLGP. Hãy bấm '+ Thêm ảnh' để bắt đầu.")
}

fn fresh_workspace(src: &ResolvedSource) -> Value {
    let fname = src
        .image_abs_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "screenshot.png".into());
    json!({
        "version": 1,
        "workspaceId": Uuid::new_v4().to_string(),
        "revision": 0,
        "readOnly": false,
        "screen": {
            "name": src.screen_name,
            "description": "",
        },
        "image": {
            "filename": fname,
            "width": src.width,
            "height": src.height,
        },
        "renderStyle": {
            "strokeWidth": 1.0,
            "badgeSize": "sm",
            "defaultPosition": "top_left",
            "badgePlacement": "edge",
        },
        "cutLines": [],
        "rootComponents": [],
        "components": {},
    })
}

pub fn load_workspace_and_spec(
    tasks_dir: &Path,
    task: &Value,
    screen_id_opt: &str,
    custom_image_opt: &str,
) -> Result<Value> {
    let items = list_media_items(tasks_dir, task)?;
    let src = match resolve_screen_and_image(tasks_dir, task, screen_id_opt, custom_image_opt) {
        Ok(s) => s,
        Err(e) => {
            return Ok(json!({
                "ok": true,
                "hasImage": false,
                "message": e.to_string(),
                "items": serialize_items(&items),
                "workspace": null,
                "spec": null,
                "annotatedRelPaths": [],
            }));
        }
    };

    let ws_path = src.export_dir.join("workspace.json");
    let mut workspace: Value = if ws_path.exists() {
        std::fs::read_to_string(&ws_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or_else(|| fresh_workspace(&src))
    } else {
        let ws = fresh_workspace(&src);
        let _ = std::fs::write(&ws_path, serde_json::to_string_pretty(&ws)?);
        ws
    };

    let fname = src
        .image_abs_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "screenshot.png".into());
    if let Some(obj) = workspace.as_object_mut() {
        obj.insert(
            "image".into(),
            json!({
                "filename": fname,
                "width": src.width,
                "height": src.height,
            }),
        );
    }

    let spec_path = src.export_dir.join("spec.json");
    let spec: Option<Value> = if spec_path.exists() {
        std::fs::read_to_string(&spec_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    } else {
        None
    };

    let refreshed_items = list_media_items(tasks_dir, task)?;
    Ok(json!({
        "ok": true,
        "hasImage": true,
        "itemId": src.item_id,
        "screenId": src.screen_id,
        "screenName": src.screen_name,
        "routeHint": src.route_hint,
        "slug": src.slug,
        "exportDir": path_str(&src.export_dir),
        "imageAbsPath": path_str(&src.image_abs_path),
        "imageRelPath": src.image_rel_path,
        "imageWidth": src.width,
        "imageHeight": src.height,
        "items": serialize_items(&refreshed_items),
        "workspace": workspace,
        "spec": spec,
        "annotatedRelPaths": list_annotated_rel_paths(&src.export_dir, &src.slug),
    }))
}

pub fn save_workspace_only(
    tasks_dir: &Path,
    task: &Value,
    screen_id_opt: &str,
    custom_image_opt: &str,
    workspace: &Value,
) -> Result<Value> {
    let src = resolve_screen_and_image(tasks_dir, task, screen_id_opt, custom_image_opt)?;
    let ws_path = src.export_dir.join("workspace.json");
    let body = serde_json::to_string_pretty(workspace)?;
    crate::util::atomic_write_bytes(&ws_path, body.as_bytes())?;
    let items = list_media_items(tasks_dir, task)?;
    Ok(json!({
        "ok": true,
        "items": serialize_items(&items),
    }))
}

fn nearest_pill_corner(pos: &str) -> &'static str {
    match pos {
        "top_right" | "middle_right" => "top_right",
        "bottom_left" => "bottom_left",
        "bottom_center" | "bottom_right" => "bottom_right",
        _ => "top_left",
    }
}

/// Applies `renderStyle` (stroke width, badge size, badge position & placement) across ALL images in the Feature.
pub fn apply_style_to_all_items(tasks_dir: &Path, task: &Value, render_style: &Value) -> Result<Value> {
    let items = list_media_items(tasks_dir, task)?;
    let pos = js::or_str(render_style.get("defaultPosition"), "top_left");
    let place = js::or_str(render_style.get("badgePlacement"), "edge");
    let pc = nearest_pill_corner(&pos);

    for src in &items {
        let ws_path = src.export_dir.join("workspace.json");
        if !ws_path.exists() {
            continue;
        }
        let Ok(mut ws) = std::fs::read_to_string(&ws_path).and_then(|s| Ok(serde_json::from_str::<Value>(&s)?)) else {
            continue;
        };
        ws["renderStyle"] = render_style.clone();
        if let Some(comps) = ws.get_mut("components").and_then(Value::as_object_mut) {
            for (_cid, comp) in comps.iter_mut() {
                comp["style"] = json!({
                    "pillCorner": pc,
                    "badgePosition": pos,
                    "badgePlacement": place,
                });
            }
        }
        let _ = std::fs::write(&ws_path, serde_json::to_string_pretty(&ws)?);
    }

    Ok(json!({ "ok": true, "updatedCount": items.len() }))
}

/// Suggests initial top-level bounding boxes from Figma `design-ir.json` children (`<= 20` meaningful regions).
pub fn suggest_boxes_from_figma_ir(
    tasks_dir: &Path,
    task: &Value,
    screen_id_opt: &str,
    custom_image_opt: &str,
) -> Result<Value> {
    let task_id = task_id_of(task);
    let src = resolve_screen_and_image(tasks_dir, task, screen_id_opt, custom_image_opt)?;
    if src.screen_id.is_empty() {
        bail!("Chỉ hỗ trợ gợi ý khung tự động cho màn hình đến từ Figma (có design-ir.json).");
    }

    let sdir = screen_dir(tasks_dir, &task_id, &src.screen_id)?;
    let ir_path = sdir.join("design-ir.json");
    if !ir_path.exists() {
        bail!("Màn hình này không có file design-ir.json.");
    }
    let ir: Value = serde_json::from_str(&std::fs::read_to_string(&ir_path)?)?;

    // Preserve user's chosen renderStyle if workspace.json already exists
    let ws_path = src.export_dir.join("workspace.json");
    let prev_render_style = if ws_path.exists() {
        std::fs::read_to_string(&ws_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("renderStyle").cloned())
    } else {
        None
    };

    let def_pos = prev_render_style
        .as_ref()
        .and_then(|r| r.get("defaultPosition"))
        .and_then(Value::as_str)
        .unwrap_or("top_left")
        .to_string();
    let def_place = prev_render_style
        .as_ref()
        .and_then(|r| r.get("badgePlacement"))
        .and_then(Value::as_str)
        .unwrap_or("edge")
        .to_string();
    let def_pc = nearest_pill_corner(&def_pos);

    let root_w = ir
        .pointer("/layout/width")
        .and_then(Value::as_f64)
        .filter(|&w| w > 0.0)
        .unwrap_or(src.width as f64);
    let root_h = ir
        .pointer("/layout/height")
        .and_then(Value::as_f64)
        .filter(|&h| h > 0.0)
        .unwrap_or(src.height as f64);

    let scale_x = (src.width as f64) / root_w;
    let scale_y = (src.height as f64) / root_h;

    let mut container: &Value = &ir;
    let mut candidates: Vec<&Value> = ir
        .get("children")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    if candidates.len() == 1 {
        if let Some(grand) = candidates[0].get("children").and_then(Value::as_array) {
            if !grand.is_empty() {
                container = candidates[0];
                candidates = grand.iter().collect();
            }
        }
    }

    let pad_l = container.pointer("/layout/paddingLeft").and_then(Value::as_f64).unwrap_or(0.0);
    let pad_t = container.pointer("/layout/paddingTop").and_then(Value::as_f64).unwrap_or(0.0);
    let gap = container.pointer("/layout/itemSpacing").and_then(Value::as_f64).unwrap_or(12.0);
    let is_horiz = container.pointer("/layout/layoutMode").and_then(Value::as_str) == Some("HORIZONTAL");

    let mut cursor_x = container.pointer("/layout/rx").and_then(Value::as_f64).unwrap_or(0.0) + pad_l;
    let mut cursor_y = container.pointer("/layout/ry").and_then(Value::as_f64).unwrap_or(0.0) + pad_t;
    let mut root_ids: Vec<String> = Vec::new();
    let mut comps = serde_json::Map::new();

    let img_w_i = (src.width as i64).max(16);
    let img_h_i = (src.height as i64).max(16);

    for (idx, child) in candidates.into_iter().take(20).enumerate() {
        let cw = child
            .pointer("/layout/width")
            .and_then(Value::as_f64)
            .filter(|&w| w > 0.0)
            .unwrap_or(root_w * 0.8);
        let ch = child
            .pointer("/layout/height")
            .and_then(Value::as_f64)
            .filter(|&h| h > 0.0)
            .unwrap_or(48.0);

        // Prefer pixel-exact root-relative `rx`/`ry` from Figma plugin when available
        let raw_x = child.pointer("/layout/rx").and_then(Value::as_f64).unwrap_or(cursor_x);
        let raw_y = child.pointer("/layout/ry").and_then(Value::as_f64).unwrap_or(cursor_y);

        let px = ((raw_x * scale_x).round() as i64).clamp(0, (img_w_i - 12).max(0));
        let py = ((raw_y * scale_y).round() as i64).clamp(0, (img_h_i - 12).max(0));
        let max_pw = (img_w_i - px).max(4);
        let max_ph = (img_h_i - py).max(4);
        let pw = ((cw * scale_x).round() as i64).clamp(12_i64.min(max_pw), max_pw);
        let ph = ((ch * scale_y).round() as i64).clamp(12_i64.min(max_ph), max_ph);

        if is_horiz {
            cursor_x += cw + gap;
        } else {
            cursor_y += ch + gap;
        }

        let id = Uuid::new_v4().to_string();
        let label = child
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        root_ids.push(id.clone());
        comps.insert(
            id.clone(),
            json!({
                "id": id,
                "number": format!("{}", idx + 1),
                "label": label,
                "parentId": Value::Null,
                "childrenIds": [],
                "bounds": { "x": px, "y": py, "w": pw, "h": ph },
                "style": {
                    "pillCorner": def_pc,
                    "badgePosition": def_pos,
                    "badgePlacement": def_place,
                },
            }),
        );
    }

    let mut ws = fresh_workspace(&src);
    if let Some(obj) = ws.as_object_mut() {
        if let Some(rs) = prev_render_style {
            obj.insert("renderStyle".into(), rs);
        }
        obj.insert("rootComponents".into(), json!(root_ids));
        obj.insert("components".into(), Value::Object(comps));
    }
    std::fs::write(&ws_path, serde_json::to_string_pretty(&ws)?)?;
    let items = list_media_items(tasks_dir, task)?;

    Ok(json!({
        "ok": true,
        "workspace": ws,
        "items": serialize_items(&items),
    }))
}

fn export_single_source(src: &ResolvedSource, options: &Value) -> Result<(Value, Value)> {
    let section_prefix = {
        let s = js::or_str(options.get("sectionPrefix"), "1.4").trim().to_string();
        if s.is_empty() { "1.4".into() } else { s }
    };
    let section_title = js::or_str(options.get("sectionTitle"), "").trim().to_string();
    let module_title = js::or_str(options.get("moduleTitle"), "").trim().to_string();

    std::fs::create_dir_all(&src.export_dir)?;
    let ws_path = src.export_dir.join("workspace.json");
    if let Some(ws_in) = options.get("workspace").filter(|v| v.is_object()) {
        std::fs::write(&ws_path, serde_json::to_string_pretty(ws_in)?)?;
    }
    if !ws_path.exists() {
        let ws = fresh_workspace(src);
        std::fs::write(&ws_path, serde_json::to_string_pretty(&ws)?)?;
    }

    // Only emit `screenLocation` when an explicit `routeHint` exists on the screen
    let screen_location = if !src.route_hint.trim().is_empty() {
        format!("{} ({})", src.screen_name, src.route_hint.trim())
    } else {
        String::new()
    };

    let mut engine_dir = src.export_dir.parent().unwrap_or(&src.export_dir);
    if engine_dir.file_name().and_then(|s| s.to_str()) == Some("editable") {
        engine_dir = engine_dir.parent().unwrap_or(engine_dir);
    }
    let engine_script = materialize_standalone_engine(engine_dir)?;
    let py = tlgp_venv_python();

    let out = Command::new(&py)
        .args([
            &path_str(&engine_script),
            "scaffold",
            &path_str(&ws_path),
            &path_str(&src.image_abs_path),
            &path_str(&src.export_dir),
            &section_prefix,
            &section_title,
            &module_title,
            &screen_location,
        ])
        .output()
        .map_err(|e| anyhow!("Khong chay duoc Python TLGP engine ({py}): {e}. Can cai Pillow (`pip install Pillow python-docx`)."))?;

    if !out.status.success() {
        bail!(
            "Lỗi xuất ảnh / scaffold TLGP ({}): {}",
            src.screen_name,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    // Keep top-level auto-generated annotated PNG in sync when user edits boxes in `Chỉnh khung`
    if let Some(ref target_png) = src.sync_annotated_target {
        let freshly_rendered = src.export_dir.join("annotated").join("root_1.png");
        if freshly_rendered.is_file() {
            if let Some(parent) = target_png.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(&freshly_rendered, target_png);
        }
    }

    let spec_path = src.export_dir.join("spec.json");
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(&spec_path)?)?;
    let updated_ws: Value = serde_json::from_str(&std::fs::read_to_string(&ws_path)?)?;
    Ok((updated_ws, spec))
}

pub fn export_and_scaffold_headless(
    tasks_dir: &Path,
    task: &Value,
    options: &Value,
) -> Result<Value> {
    let screen_id_opt = js::or_str(options.get("screenId"), "");
    let custom_img_opt = js::or_str(options.get("imagePath"), "");
    let src = resolve_screen_and_image(tasks_dir, task, &screen_id_opt, &custom_img_opt)?;
    let (updated_ws, spec) = export_single_source(&src, options)?;
    let spec_path = src.export_dir.join("spec.json");
    let items = list_media_items(tasks_dir, task)?;

    Ok(json!({
        "ok": true,
        "workspace": updated_ws,
        "spec": spec,
        "exportDir": path_str(&src.export_dir),
        "specPath": path_str(&spec_path),
        "annotatedRelPaths": list_annotated_rel_paths(&src.export_dir, &src.slug),
        "items": serialize_items(&items),
    }))
}

/// Exports ALL items in the Feature that have `>= 1` annotated root box.
/// Returns the list of exported `(screen_name, export_dir, spec_path)` entries!
pub fn export_all_annotated_items(
    tasks_dir: &Path,
    task: &Value,
    options: &Value,
) -> Result<Vec<(String, PathBuf, PathBuf)>> {
    let items = list_media_items(tasks_dir, task)?;
    let mut non_ws_opts = options.clone();
    if let Some(obj) = non_ws_opts.as_object_mut() {
        obj.remove("workspace");
    }

    let mut exported: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    for src in items {
        if src.root_box_count == 0 {
            continue;
        }
        export_single_source(&src, &non_ws_opts)?;
        let sp = src.export_dir.join("spec.json");
        exported.push((src.screen_name.clone(), src.export_dir.clone(), sp));
    }
    Ok(exported)
}

pub fn save_spec_json(
    tasks_dir: &Path,
    task: &Value,
    screen_id_opt: &str,
    custom_image_opt: &str,
    spec: &Value,
) -> Result<Value> {
    let src = resolve_screen_and_image(tasks_dir, task, screen_id_opt, custom_image_opt)?;
    let spec_path = src.export_dir.join("spec.json");
    std::fs::write(&spec_path, serde_json::to_string_pretty(spec)?)?;
    Ok(json!({ "ok": true, "specPath": path_str(&spec_path) }))
}

fn auto_fill_spec_file(spec_path: &Path, fallback_screen_name: &str, options: &Value) -> Result<Value> {
    let mut spec: Value = serde_json::from_str(&std::fs::read_to_string(spec_path)?)?;
    if let Some(sp) = options.get("sectionPrefix").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        spec["sectionPrefix"] = json!(sp);
    }
    if let Some(st) = options.get("sectionTitle").and_then(Value::as_str).map(str::trim) {
        if st.is_empty() {
            if let Some(o) = spec.as_object_mut() {
                o.remove("sectionTitle");
            }
        } else {
            spec["sectionTitle"] = json!(st);
        }
    }
    if let Some(mt) = options.get("moduleTitle").and_then(Value::as_str).map(str::trim) {
        if mt.is_empty() {
            if let Some(o) = spec.as_object_mut() {
                o.remove("moduleTitle");
            }
        } else {
            spec["moduleTitle"] = json!(mt);
        }
    }

    if let Some(Value::Array(nodes)) = spec.get_mut("nodes") {
        for (idx, n) in nodes.iter_mut().enumerate() {
            let is_root = n.get("id").and_then(Value::as_str) == Some("root");
            let has_children = n
                .get("childrenIds")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false);

            let cur_lbl = n.get("label").and_then(Value::as_str).unwrap_or("").to_string();
            let clean_lbl = if cur_lbl.contains("TODO") || cur_lbl.trim().is_empty() {
                if is_root {
                    fallback_screen_name.to_string()
                } else {
                    format!("Thành phần {}", idx)
                }
            } else {
                cur_lbl
            };
            n["label"] = json!(clean_lbl.clone());

            if is_root {
                n["controlType"] = json!("Screen");
            } else if has_children {
                n["controlType"] = json!("Component");
            } else {
                n["interactions"] = json!([]);
                n["apis"] = json!([]);
                let cur_ct = n.get("controlType").and_then(Value::as_str).unwrap_or("").to_string();
                if cur_ct.contains("TODO")
                    || cur_ct.trim().is_empty()
                    || cur_ct == "Screen"
                    || cur_ct == "Component"
                {
                    n["controlType"] = json!("Text");
                }
            }

            let cur_desc = n.get("description").and_then(Value::as_str).unwrap_or("").to_string();
            if cur_desc.contains("TODO") || cur_desc.trim().is_empty() {
                let default_desc = if is_root {
                    format!("Cung cấp giao diện và các thao tác nghiệp vụ cho màn hình {}.", clean_lbl)
                } else {
                    format!("Hiển thị và xử lý thông tin cho thành phần {}.", clean_lbl)
                };
                n["description"] = json!(default_desc);
            }

            if !is_root {
                if n.get("required").map(Value::is_null).unwrap_or(true) {
                    n["required"] = json!(false);
                }
                if n.get("editable").map(Value::is_null).unwrap_or(true) {
                    let ct_low = n
                        .get("controlType")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase();
                    let is_interactive_input = matches!(
                        ct_low.as_str(),
                        "textfield" | "textbox" | "input" | "select" | "datepicker" | "checkbox" | "switch" | "radio" | "textarea"
                    );
                    n["editable"] = json!(is_interactive_input);
                }
            }
        }
    }
    std::fs::write(spec_path, serde_json::to_string_pretty(&spec)?)?;
    Ok(spec)
}

fn workspace_newer_than_spec(export_dir: &Path) -> bool {
    let ws = export_dir.join("workspace.json");
    let sp = export_dir.join("spec.json");
    if !sp.exists() {
        return true;
    }
    let Ok(wm) = std::fs::metadata(&ws).and_then(|m| m.modified()) else {
        return false;
    };
    let Ok(sm) = std::fs::metadata(&sp).and_then(|m| m.modified()) else {
        return true;
    };
    wm >= sm
}

/// Automatically populates initial bounding boxes from Figma `design-ir.json`
/// for any Figma screen in the Feature that has not been annotated yet (`root_box_count == 0`).
/// Returns the number of screens auto-populated.
pub fn auto_suggest_missing_figma_boxes(tasks_dir: &Path, task: &Value) -> usize {
    let Ok(items) = list_media_items(tasks_dir, task) else {
        return 0;
    };
    let mut suggested = 0usize;
    for src in items {
        if src.kind == "figma" && src.root_box_count == 0 {
            if suggest_boxes_from_figma_ir(tasks_dir, task, &src.screen_id, "").is_ok() {
                suggested += 1;
            }
        }
    }
    suggested
}

/// Prepares and auto-fills `spec.json` + annotated images for one or all annotated screens
/// in a Feature so both `.docx` generation and Google Docs push share the same inputs.
pub fn prepare_specs_for_export(
    tasks_dir: &Path,
    task: &Value,
    options: &Value,
) -> Result<Value> {
    let scope = js::or_str(options.get("scope"), "all");
    let screen_id_opt = js::or_str(options.get("screenId"), "");
    let custom_img_opt = js::or_str(options.get("imagePath"), "");
    let auto_fill = options.get("autoFillDefaults") != Some(&Value::Bool(false));

    let capture_mode = js::or_str(options.get("captureMode"), "auto").to_ascii_lowercase();
    let initial_items = list_media_items(tasks_dir, task)?;
    let has_auto = initial_items.iter().any(|it| it.kind == "auto" && it.root_box_count > 0);

    // Auto-First: populate boxes from Figma IR only when no Live/Auto generated items are active
    if !has_auto || capture_mode == "figma" {
        let _ = auto_suggest_missing_figma_boxes(tasks_dir, task);
    }

    let targets: Vec<ResolvedSource> = if scope == "single" {
        let src = resolve_screen_and_image(tasks_dir, task, &screen_id_opt, &custom_img_opt)?;
        vec![src]
    } else {
        let all_items = list_media_items(tasks_dir, task)?;
        let annotated: Vec<ResolvedSource> = if has_auto && capture_mode != "figma" {
            all_items
                .into_iter()
                .filter(|it| (it.kind == "auto" || it.kind == "custom") && it.root_box_count > 0)
                .collect()
        } else if capture_mode == "figma" {
            all_items
                .into_iter()
                .filter(|it| it.kind != "auto" && it.root_box_count > 0)
                .collect()
        } else {
            all_items.into_iter().filter(|it| it.root_box_count > 0).collect()
        };
        if annotated.is_empty() {
            bail!("Chưa có khung thành phần nào trên ảnh. Hãy bấm 'Tạo TLGP tự động' hoặc mở tab 'Chỉnh khung'.");
        }
        annotated
    };

    let mut non_ws_opts = options.clone();
    if targets.len() > 1 {
        if let Some(obj) = non_ws_opts.as_object_mut() {
            obj.remove("workspace");
        }
    }

    let mut spec_paths: Vec<String> = Vec::new();
    let mut active_spec = Value::Null;
    let mut last_spec = Value::Null;
    for src in &targets {
        let opts_ref = if targets.len() == 1 { options } else { &non_ws_opts };
        let has_ws_override = opts_ref.get("workspace").filter(|v| v.is_object()).is_some();
        let sp = src.export_dir.join("spec.json");
        if has_ws_override || !sp.exists() || src.kind != "auto" || workspace_newer_than_spec(&src.export_dir) {
            export_single_source(src, opts_ref)?;
        }
        let spec_val = if auto_fill {
            auto_fill_spec_file(&sp, &src.screen_name, options)?
        } else {
            serde_json::from_str(&std::fs::read_to_string(&sp)?)?
        };
        let root_has_children = spec_val
            .get("nodes")
            .and_then(Value::as_array)
            .and_then(|arr| arr.iter().find(|n| n.get("id").and_then(Value::as_str) == Some("root")))
            .and_then(|r| r.get("childrenIds"))
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if !root_has_children {
            bail!(
                "Ảnh \"{}\" chưa có khung thành phần nào. Hãy khoanh ít nhất 1 khung trước khi đẩy Google Docs.",
                src.screen_name
            );
        }
        if !screen_id_opt.is_empty() && (src.item_id == screen_id_opt || src.screen_id == screen_id_opt) {
            active_spec = spec_val.clone();
        }
        last_spec = spec_val;
        spec_paths.push(path_str(&sp));
    }
    let returned_spec = if !active_spec.is_null() { active_spec } else { last_spec };

    let items = serialize_items(&list_media_items(tasks_dir, task)?);
    Ok(json!({
        "specPaths": spec_paths,
        "screenCount": targets.len(),
        "spec": returned_spec,
        "items": items,
    }))
}

/// Compiles one OR multiple annotated screens/images directly into a single unified `.docx` (`< 0.6s`).
/// - `scope: "all"` (default when multiple images are annotated): merges all annotated images in order!
/// - `scope: "single"`: compiles only the currently selected image (`screenId`).
pub fn compile_docx_direct(
    tasks_dir: &Path,
    task: &Value,
    options: &Value,
) -> Result<Value> {
    let task_id = task_id_of(task);
    let tdir = task_dir(tasks_dir, &task_id)?;
    let scope = js::or_str(options.get("scope"), "all");
    let screen_id_opt = js::or_str(options.get("screenId"), "");
    let custom_img_opt = js::or_str(options.get("imagePath"), "");
    let output_opt = js::or_str(options.get("outputPath"), "").trim().to_string();
    let auto_fill = options.get("autoFillDefaults") != Some(&Value::Bool(false));

    let capture_mode = js::or_str(options.get("captureMode"), "auto").to_ascii_lowercase();
    let initial_items = list_media_items(tasks_dir, task)?;
    let has_auto = initial_items.iter().any(|it| it.kind == "auto" && it.root_box_count > 0);

    // Auto-First: populate boxes from Figma IR only when no Live/Auto generated items are active
    if !has_auto || capture_mode == "figma" {
        let _ = auto_suggest_missing_figma_boxes(tasks_dir, task);
    }

    let targets: Vec<ResolvedSource> = if scope == "single" {
        let src = resolve_screen_and_image(tasks_dir, task, &screen_id_opt, &custom_img_opt)?;
        vec![src]
    } else {
        let all_items = list_media_items(tasks_dir, task)?;
        let annotated: Vec<ResolvedSource> = if has_auto && capture_mode != "figma" {
            all_items
                .into_iter()
                .filter(|it| (it.kind == "auto" || it.kind == "custom") && it.root_box_count > 0)
                .collect()
        } else if capture_mode == "figma" {
            all_items
                .into_iter()
                .filter(|it| it.kind != "auto" && it.root_box_count > 0)
                .collect()
        } else {
            all_items.into_iter().filter(|it| it.root_box_count > 0).collect()
        };
        if annotated.is_empty() {
            bail!("Chưa có khung thành phần nào trên ảnh. Hãy bấm 'Tạo TLGP tự động' hoặc mở tab 'Chỉnh khung'.");
        }
        annotated
    };

    let mut non_ws_opts = options.clone();
    if targets.len() > 1 {
        if let Some(obj) = non_ws_opts.as_object_mut() {
            obj.remove("workspace");
        }
    }

    let mut spec_paths: Vec<String> = Vec::new();
    let mut active_spec: Value = Value::Null;
    let mut last_spec: Value = Value::Null;

    for src in &targets {
        let opts_ref = if targets.len() == 1 { options } else { &non_ws_opts };
        let has_ws_override = opts_ref.get("workspace").filter(|v| v.is_object()).is_some();
        let spec_exists = src.export_dir.join("spec.json").exists();
        if has_ws_override || !spec_exists {
            export_single_source(src, opts_ref)?;
        } else if src.kind != "auto" || workspace_newer_than_spec(&src.export_dir) {
            // Re-render modified auto slices or manual screens so latest box/style edits are reflected
            export_single_source(src, &non_ws_opts)?;
        }

        let sp = src.export_dir.join("spec.json");
        let spec_val = if auto_fill {
            auto_fill_spec_file(&sp, &src.screen_name, options)?
        } else {
            serde_json::from_str(&std::fs::read_to_string(&sp)?)?
        };

        let root_has_children = spec_val
            .get("nodes")
            .and_then(Value::as_array)
            .and_then(|arr| arr.iter().find(|n| n.get("id").and_then(Value::as_str) == Some("root")))
            .and_then(|r| r.get("childrenIds"))
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if !root_has_children {
            bail!(
                "Ảnh \"{}\" chưa có khung thành phần nào. Hãy khoanh ít nhất 1 khung trước khi xuất .docx.",
                src.screen_name
            );
        }

        if !screen_id_opt.is_empty() && (src.item_id == screen_id_opt || src.screen_id == screen_id_opt) {
            active_spec = spec_val.clone();
        }
        last_spec = spec_val;
        spec_paths.push(path_str(&sp));
    }
    let returned_spec = if !active_spec.is_null() { active_spec } else { last_spec };

    let default_doc_name = if targets.len() > 1 {
        let feat_title = js::or_str(task.get("title"), "Feature");
        format!("TLGP_{}.docx", util::sanitize_file_name(&feat_title, "Feature"))
    } else {
        format!("{}.docx", util::sanitize_file_name(&targets[0].screen_name, "TLGP"))
    };

    let final_out_path = if !output_opt.is_empty() {
        if output_opt.to_lowercase().ends_with(".docx") {
            PathBuf::from(&output_opt)
        } else {
            Path::new(&output_opt).join(&default_doc_name)
        }
    } else if targets.len() > 1 {
        tdir.join("tlgp").join(&default_doc_name)
    } else {
        targets[0].export_dir.join(&default_doc_name)
    };

    let engine_script = materialize_standalone_engine(&tdir.join("tlgp"))?;
    let py = tlgp_venv_python();

    let mut cmd = Command::new(&py);
    cmd.arg(&engine_script).arg("compile").arg(path_str(&final_out_path));
    for sp in &spec_paths {
        cmd.arg(sp);
    }

    let out = cmd.output().map_err(|e| anyhow!("Khong chay duoc Python TLGP compiler ({py}): {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if let Ok(res_json) = serde_json::from_str::<Value>(stdout.trim()) {
        if res_json.get("valid") != Some(&Value::Bool(true)) {
            let errs = res_json
                .get("errors")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(js::to_string).collect::<Vec<_>>().join("; "))
                .unwrap_or_else(|| stdout.clone());
            bail!("Spec chưa hợp lệ: {errs}");
        }
        let items = list_media_items(tasks_dir, task)?;
        return Ok(json!({
            "ok": true,
            "result": res_json,
            "outputPath": res_json.get("output_path").cloned().unwrap_or(Value::Null),
            "screenCount": targets.len(),
            "spec": returned_spec,
            "items": serialize_items(&items),
        }));
    }

    if !out.status.success() {
        bail!(
            "Lỗi xuất .docx: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    Ok(json!({
        "ok": true,
        "outputPath": path_str(&final_out_path),
        "screenCount": targets.len(),
        "spec": returned_spec,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_image_export_scaffold_and_combined_docx_roundtrip() {
        let py = tlgp_venv_python();
        // Standalone engine requires ONLY standard `python-docx` + `Pillow` (zero ~/tlgp-tools!).
        let probe = Command::new(&py)
            .args(["-c", "import docx, PIL"])
            .status();
        if !probe.map(|s| s.success()).unwrap_or(false) {
            return;
        }

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý nhân viên")).unwrap();
        let id = task_id_of(&task);
        let sdir = screen_dir(dir, &id, "scr-1").unwrap();
        std::fs::create_dir_all(&sdir).unwrap();
        let ref_png = sdir.join("reference.png");
        let extra_png = dir.join("popup_add.png");

        let gen = Command::new(&py)
            .args([
                "-c",
                "import sys; from PIL import Image; Image.new('RGB', (800, 600), (20, 22, 28)).save(sys.argv[1]); Image.new('RGB', (640, 480), (30, 32, 40)).save(sys.argv[2])",
                &path_str(&ref_png),
                &path_str(&extra_png),
            ])
            .status()
            .unwrap();
        assert!(gen.success());

        task["screens"] = json!([
            {"id": "scr-1", "name": "Danh sách nhân viên", "routeHint": "/employees", "included": true, "hasReferencePng": true}
        ]);

        // Add second custom screenshot
        let added = add_custom_images(dir, &task, &json!({ "paths": [path_str(&extra_png)] })).unwrap();
        let added_id = added["addedIds"][0].as_str().unwrap().to_string();
        assert_eq!(added["items"].as_array().unwrap().len(), 2);

        // Annotate screen 1 (with custom top_right + outside badge position)
        let c1 = Uuid::new_v4().to_string();
        let ws1 = json!({
            "version": 1,
            "workspaceId": Uuid::new_v4().to_string(),
            "revision": 1,
            "readOnly": false,
            "screen": { "name": "Danh sách nhân viên", "description": "" },
            "image": { "filename": "reference.png", "width": 800, "height": 600 },
            "renderStyle": {
                "strokeWidth": 1.0,
                "badgeSize": "xs",
                "defaultPosition": "top_right",
                "badgePlacement": "outside"
            },
            "cutLines": [],
            "rootComponents": [c1],
            "components": {
                c1.clone(): {
                    "id": c1,
                    "number": "1",
                    "label": "Bảng dữ liệu",
                    "parentId": Value::Null,
                    "childrenIds": [],
                    "bounds": { "x": 24, "y": 40, "w": 720, "h": 480 },
                    "style": { "pillCorner": "top_right", "badgePosition": "top_right", "badgePlacement": "outside" }
                }
            }
        });
        export_and_scaffold_headless(dir, &task, &json!({ "screenId": "scr-1", "workspace": ws1 })).unwrap();

        // Annotate screen 2 (custom popup image)
        let c2 = Uuid::new_v4().to_string();
        let ws2 = json!({
            "version": 1,
            "workspaceId": Uuid::new_v4().to_string(),
            "revision": 1,
            "readOnly": false,
            "screen": { "name": "Popup Thêm mới", "description": "" },
            "image": { "filename": "source.png", "width": 640, "height": 480 },
            "cutLines": [],
            "rootComponents": [c2],
            "components": {
                c2.clone(): {
                    "id": c2,
                    "number": "1",
                    "label": "Nút Lưu",
                    "parentId": Value::Null,
                    "childrenIds": [],
                    "bounds": { "x": 400, "y": 380, "w": 160, "h": 44 },
                    "style": { "pillCorner": "bottom_right", "badgePosition": "bottom_center", "badgePlacement": "edge" }
                }
            }
        });
        export_and_scaffold_headless(dir, &task, &json!({ "screenId": added_id, "workspace": ws2 })).unwrap();

        // Compile BOTH images into a single unified `.docx`!
        let comp = compile_docx_direct(
            dir,
            &task,
            &json!({
                "scope": "all",
                "sectionPrefix": "1.4",
                "sectionTitle": "Chi tiết các chức năng yêu cầu",
                "moduleTitle": "Phân hệ Nhân sự",
            }),
        )
        .unwrap();

        assert_eq!(comp["ok"], true);
        assert_eq!(comp["screenCount"], 2);
        let out_docx = PathBuf::from(comp["outputPath"].as_str().unwrap());
        assert!(out_docx.exists());
        assert!(std::fs::metadata(&out_docx).unwrap().len() > 2000);
    }

    #[test]
    fn auto_generate_reverse_sync_appears_in_annotator_and_recompiles_docx() {
        let py = resolve_docx_python();
        if py.is_empty() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý nhân sự")).unwrap();
        let id = task_id_of(&task);
        // Attach an unrelated legacy Figma screen to verify newly generated `auto` items take priority #1!
        task["screens"] = json!([
            { "id": "scr-legacy", "name": "Content cũ", "routeHint": "/post-management", "included": true }
        ]);
        let legacy_scr_dir = dir.join(&id).join("screens").join("scr-legacy");
        std::fs::create_dir_all(&legacy_scr_dir).unwrap();
        let tlgp_root = dir.join(&id).join("tlgp");
        let auto_py = crate::tlgp::materialize_tlgp_toolkit(&tlgp_root).unwrap();

        let out_dir = tlgp_root.join("quan-ly-nhan-su");
        std::fs::create_dir_all(&out_dir).unwrap();
        let raw_src = out_dir.join("raw_screen.png");
        let modal_src = out_dir.join("modal_screen.png");
        let legacy_png = legacy_scr_dir.join("reference.png");
        let gen = Command::new(&py)
            .args([
                "-c",
                "import sys; from PIL import Image; Image.new('RGB', (1200, 700), (245, 246, 248)).save(sys.argv[1]); Image.new('RGB', (600, 400), (255, 255, 255)).save(sys.argv[2]); Image.new('RGB', (800, 500), (230, 230, 230)).save(sys.argv[3])",
                &path_str(&raw_src),
                &path_str(&modal_src),
                &path_str(&legacy_png),
            ])
            .status()
            .unwrap();
        assert!(gen.success());

        let bp_path = out_dir.join("blueprint.json");
        let bp = json!({
            "moduleTitle": "Quản lý nhân sự",
            "sectionTitle": "Chi tiết các chức năng yêu cầu",
            "sectionPrefix": "1.4",
            "outputName": "TLGP_QLNS",
            "docMode": "full",
            "sourceImage": path_str(&raw_src),
            "sections": [
                {
                    "id": "bulk_bar",
                    "title": "Thanh thao tác hàng loạt",
                    "isScreen": false,
                    "description": "Hiển thị khi chọn nhiều nhân sự.",
                    "crop": [40, 60, 1160, 260],
                    "items": [
                        {
                            "label": "Nút Xóa hàng loạt",
                            "controlType": "Button",
                            "required": false,
                            "editable": true,
                            "maxLength": null,
                            "description": "Xóa các nhân sự đã chọn.",
                            "bounds": [920, 110, 1120, 170]
                        },
                        {
                            "label": "Nhãn số lượng đã chọn",
                            "controlType": "Text",
                            "required": false,
                            "editable": false,
                            "maxLength": null,
                            "description": "Hiển thị tổng số dòng được tick.",
                            "bounds": [80, 115, 340, 165]
                        }
                    ],
                    "interactions": [
                        { "action": "Bấm Nút Xóa hàng loạt", "reaction": "Hiển thị popup xác nhận xóa." }
                    ],
                    "apis": [
                        {
                            "name": "API Xóa nhân sự hàng loạt",
                            "url": "POST /api/v1/employees/bulk-delete",
                            "requestBody": {
                                "rootType": "BulkDeleteRequest",
                                "payloads": [
                                    {
                                        "type": "BulkDeleteRequest",
                                        "fields": [
                                            { "name": "ids", "description": "Danh sách ID", "required": true, "type": "string[]" }
                                        ]
                                    }
                                ]
                            }
                        }
                    ]
                },
                {
                    "id": "confirm_modal",
                    "title": "Popup xác nhận xóa",
                    "isScreen": false,
                    "sourceImage": path_str(&modal_src),
                    "description": "Xác nhận trước khi xóa hàng loạt.",
                    "crop": [0, 0, 600, 400],
                    "items": [
                        {
                            "label": "Nút Xác nhận",
                            "controlType": "Button",
                            "required": false,
                            "editable": true,
                            "maxLength": null,
                            "description": "Thực hiện xóa bản ghi đã chọn.",
                            "bounds": [420, 320, 560, 368]
                        }
                    ],
                    "interactions": [
                        { "action": "Bấm Nút Xác nhận", "reaction": "Gọi API xóa và đóng popup." }
                    ],
                    "apis": []
                },
                {
                    "id": "employee_screen",
                    "title": "Màn hình Quản lý nhân sự",
                    "isScreen": true,
                    "description": "Màn hình chính quản lý danh sách nhân sự.",
                    "crop": [0, 0, 1200, 700],
                    "items": [
                        {
                            "label": "Thanh thao tác hàng loạt",
                            "controlType": "Component",
                            "refSectionId": "bulk_bar",
                            "required": false,
                            "editable": false,
                            "maxLength": null,
                            "description": "Khối thao tác hàng loạt ở đầu trang.",
                            "bounds": [40, 60, 1160, 260]
                        },
                        {
                            "label": "Nút Thêm mới",
                            "controlType": "Button",
                            "required": false,
                            "editable": true,
                            "maxLength": null,
                            "description": "Mở form thêm mới nhân sự.",
                            "bounds": [960, 540, 1140, 590]
                        }
                    ],
                    "interactions": [
                        { "action": "Bấm Nút Thêm mới", "reaction": "Mở modal thêm mới nhân sự." }
                    ],
                    "apis": []
                }
            ]
        });
        std::fs::write(&bp_path, serde_json::to_string_pretty(&bp).unwrap()).unwrap();

        let run = Command::new(&py)
            .args([
                &path_str(&auto_py),
                "--blueprint",
                &path_str(&bp_path),
                "--out-dir",
                &path_str(&out_dir),
            ])
            .output()
            .unwrap();
        assert!(run.status.success(), "stderr: {}", String::from_utf8_lossy(&run.stderr));

        // 1. Reverse-sync prioritizes auto items BEFORE legacy Figma screen,
        //    and nests `bulk_bar` inside `employee_screen` (2 auto items + 1 legacy figma = 3 total, ZERO duplicates)!
        let items = list_media_items(dir, &task).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].kind, "auto");
        assert_eq!(items[0].screen_name, "Popup xác nhận xóa");
        assert_eq!(items[0].is_screen, false);
        assert_eq!(items[1].kind, "auto");
        assert_eq!(items[1].screen_name, "Màn hình Quản lý nhân sự");
        assert_eq!(items[1].is_screen, true);
        assert_eq!(items[1].root_box_count, 2);
        assert_eq!(items[1].box_count, 4); // 2 root boxes + 2 nested children inside bulk_bar!
        assert_eq!(items[2].kind, "figma");

        // 2. `list_auto_annotated_groups` skips duplicate raw annotated dir when editable_index.json exists
        let fallback_groups = crate::tlgp::list_auto_annotated_groups(dir, &id).unwrap();
        assert_eq!(fallback_groups.len(), 0);

        // 3. Load parent screen workspace & verify drilling into Box #1 (`Thanh thao tác hàng loạt`) shows all 2 numbered child boxes!
        let main_item_id = items[1].item_id.clone();
        let loaded = load_workspace_and_spec(dir, &task, &main_item_id, "").unwrap();
        assert_eq!(loaded["hasImage"], true);
        let mut ws = loaded["workspace"].clone();
        let root_ids = ws["rootComponents"].as_array().unwrap();
        assert_eq!(root_ids.len(), 2);
        let comp_box_id = root_ids[0].as_str().unwrap().to_string();
        let child_ids = ws["components"][&comp_box_id]["childrenIds"].as_array().unwrap();
        assert_eq!(child_ids.len(), 2);
        let first_child_id = child_ids[0].as_str().unwrap().to_string();
        assert_eq!(ws["components"][&first_child_id]["parentId"], json!(comp_box_id));
        assert_eq!(ws["components"][&first_child_id]["number"], json!("1"));
        assert_eq!(ws["components"][child_ids[1].as_str().unwrap()]["number"], json!("2"));

        // Verify nested Component spec node retains interactions & annotated image while EXCLUDING API output!
        let spec_nodes = loaded["spec"]["nodes"].as_array().unwrap();
        assert_eq!(spec_nodes.len(), 5); // root + 2 roots + 2 nested children
        let comp_spec = spec_nodes.iter().find(|n| n["id"] == comp_box_id).unwrap();
        assert_eq!(comp_spec["controlType"], "Component");
        assert_eq!(comp_spec["apis"].as_array().unwrap().len(), 0);
        assert_eq!(comp_spec["interactions"].as_array().unwrap().len(), 1);
        assert_eq!(comp_spec["annotatedImages"].as_array().unwrap().len(), 1);

        // Verify TLGP_preview.md and auto-generated .docx exclude ALL API sections/tables!
        let md_content = std::fs::read_to_string(out_dir.join("TLGP_preview.md")).unwrap();
        assert!(!md_content.contains("Chi tiết API"));
        assert!(!md_content.contains("API Xóa nhân sự hàng loạt"));
        assert!(!md_content.contains("BulkDeleteRequest"));
        assert!(!md_content.contains("API thêm/sửa"));

        let auto_docx = out_dir.join("TLGP_QLNS.docx");
        let check_no_api = Command::new(&py)
            .args([
                "-c",
                "import sys, docx; d = docx.Document(sys.argv[1]); txt = '\\n'.join([p.text for p in d.paragraphs] + [c.text for t in d.tables for r in t.rows for c in r.cells]); assert 'BulkDeleteRequest' not in txt and 'API Xóa nhân sự' not in txt and 'Tên tham số' not in txt, txt",
                &path_str(&auto_docx),
            ])
            .status()
            .unwrap();
        assert!(check_no_api.success(), "Auto-generated .docx still contained API content!");

        // 4. Simulate user dragging nested child box #1 in `Chỉnh khung` & re-scaffolding -> preserves interactions & child description!
        ws["components"][&first_child_id]["bounds"]["x"] = json!(850);
        let scaf = export_and_scaffold_headless(
            dir,
            &task,
            &json!({ "screenId": main_item_id, "workspace": ws }),
        )
        .unwrap();
        let scaf_nodes = scaf["spec"]["nodes"].as_array().unwrap();
        let scaf_comp = scaf_nodes.iter().find(|n| n["id"] == comp_box_id).unwrap();
        assert_eq!(scaf_comp["controlType"], "Component");
        assert_eq!(scaf_comp["childrenIds"].as_array().unwrap().len(), 2);
        assert_eq!(scaf_comp["apis"].as_array().unwrap().len(), 0);
        assert_eq!(scaf_comp["interactions"].as_array().unwrap().len(), 1);
        let btn_node = scaf_nodes.iter().find(|n| n["id"] == first_child_id).unwrap();
        assert_eq!(btn_node["description"], "Xóa các nhân sự đã chọn.");

        // 5. Instant `.docx` recompilation compiles ONLY the 2 auto items (ignoring stale Figma screen) and emits ZERO API tables!
        let comp = compile_docx_direct(dir, &task, &json!({ "scope": "all" })).unwrap();
        assert_eq!(comp["ok"], true);
        assert_eq!(comp["screenCount"], 2);
        let recompiled_docx = PathBuf::from(comp["outputPath"].as_str().unwrap());
        assert!(recompiled_docx.exists());
        let check_recompiled_no_api = Command::new(&py)
            .args([
                "-c",
                "import sys, docx; d = docx.Document(sys.argv[1]); txt = '\\n'.join([p.text for p in d.paragraphs] + [c.text for t in d.tables for r in t.rows for c in r.cells]); assert 'BulkDeleteRequest' not in txt and 'API Xóa nhân sự' not in txt and 'Tên tham số' not in txt, txt",
                &path_str(&recompiled_docx),
            ])
            .status()
            .unwrap();
        assert!(check_recompiled_no_api.success(), "Recompiled .docx still contained API content!");

        // 6. Verify `tlgp_gdocs_push.py` also omits API blocks even if a legacy spec.json contains `apis`!
        let legacy_api_spec = out_dir.join("legacy_with_api_spec.json");
        std::fs::write(
            &legacy_api_spec,
            serde_json::to_string_pretty(&json!({
                "sectionPrefix": "1.4",
                "moduleTitle": "Quản lý nhân sự",
                "rootId": "root",
                "nodes": [
                    {
                        "id": "root",
                        "label": "Màn hình test",
                        "controlType": "Screen",
                        "description": "Mô tả",
                        "childrenIds": [],
                        "interactions": [{ "action": "Bấm nút", "reaction": "Hiển thị kết quả" }],
                        "apis": [{ "name": "Legacy API", "url": "GET /api/legacy", "requestQueryParam": [{ "name": "q", "description": "x", "required": true, "type": "string" }] }]
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        let gdocs_py = tlgp_root.join("tlgp_gdocs_push.py");
        let check_gdocs_no_api = Command::new(&py)
            .args([
                "-c",
                "import sys, importlib.util; from pathlib import Path; spec = importlib.util.spec_from_file_location('gp', sys.argv[1]); m = importlib.util.module_from_spec(spec); sys.modules['gp'] = m; spec.loader.exec_module(m); b = m.DocBlockBuilder('', 'S', 'E'); plan = m.InsertionPlan(1, 1, False, False, 1); m.populate_builder_from_specs(b, [Path(sys.argv[2])], plan, '1.4', '', 'Mod', False); txt = b.full_text() + '\\n' + '\\n'.join(cell for tbl in b.tables for row in tbl.rows for cell in row); assert 'Legacy API' not in txt and '/api/legacy' not in txt and 'Tên tham số' not in txt, txt; assert len(b.tables) == 1",
                &path_str(&gdocs_py),
                &path_str(&legacy_api_spec),
            ])
            .status()
            .unwrap();
        assert!(check_gdocs_no_api.success(), "Google Docs builder still emitted API content!");
    }

    #[test]
    fn hierarchy_optimizer_inlines_and_coalesces_small_static_components_and_isolates_latest_run() {
        let py = resolve_docx_python();
        if py.is_empty() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let task = crate::tasks::create_empty_task(dir, Path::new("/repo"), json!("Quản lý")).unwrap();
        let id = task_id_of(&task);
        let tlgp_root = dir.join(&id).join("tlgp");
        let auto_py = crate::tlgp::materialize_tlgp_toolkit(&tlgp_root).unwrap();

        // Create two PNGs: main screen + widened table capture
        let out_old = tlgp_root.join("quan-ly");
        let out_new = tlgp_root.join("employee-management");
        std::fs::create_dir_all(&out_old).unwrap();
        std::fs::create_dir_all(&out_new).unwrap();
        let main_png = out_new.join("main.png");
        let table_png = out_new.join("table_widened.png");
        let gen = Command::new(&py)
            .args([
                "-c",
                "import sys; from PIL import Image; Image.new('RGB', (1440, 900), (248, 249, 250)).save(sys.argv[1]); Image.new('RGB', (2000, 500), (255, 255, 255)).save(sys.argv[2])",
                &path_str(&main_png),
                &path_str(&table_png),
            ])
            .status()
            .unwrap();
        assert!(gen.success());

        // Seed an older auto run (`quan-ly`) first to verify latest-run isolation later
        let old_bp = out_old.join("blueprint.json");
        std::fs::write(
            &old_bp,
            serde_json::to_string_pretty(&json!({
                "moduleTitle": "Quản lý",
                "outputName": "TLGP_old",
                "sourceImage": path_str(&main_png),
                "sections": [{
                    "id": "old_post_screen",
                    "title": "Màn hình Quản lý bài viết cũ",
                    "isScreen": true,
                    "description": "Bài viết cũ",
                    "crop": [0, 0, 1440, 900],
                    "items": [{ "label": "Tiêu đề cũ", "controlType": "Text", "required": false, "editable": false, "description": "Cũ", "bounds": [20, 20, 200, 60] }],
                    "interactions": []
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let old_run = Command::new(&py)
            .args([&path_str(&auto_py), "--blueprint", &path_str(&old_bp), "--out-dir", &path_str(&out_old)])
            .output()
            .unwrap();
        assert!(old_run.status.success());
        // Ensure distinct mtime between old run and new run
        std::thread::sleep(std::time::Duration::from_millis(30));

        // Phase 1 test: header (4 static) + toolbar (5 static) + pagination (10 static) + table (1 protected widened capture) -> 20/20 on main_screen!
        let make_boxes = |count: usize, y1: i32, y2: i32, prefix: &str| -> Vec<Value> {
            (0..count)
                .map(|i| {
                    let x1 = 20 + (i as i32) * 120;
                    json!({
                        "label": format!("{prefix} {}", i + 1),
                        "controlType": "Button",
                        "required": false,
                        "editable": false,
                        "maxLength": null,
                        "description": format!("Mô tả {prefix} {}", i + 1),
                        "bounds": [x1, y1, x1 + 90, y2]
                    })
                })
                .collect()
        };

        let bp1_path = out_new.join("blueprint.json");
        std::fs::write(
            &bp1_path,
            serde_json::to_string_pretty(&json!({
                "moduleTitle": "Quản lý",
                "outputName": "TLGP_employee-management",
                "sourceImage": path_str(&main_png),
                "sections": [
                    {
                        "id": "header_bar",
                        "title": "Component Thanh tiêu đề",
                        "isScreen": false,
                        "description": "Tiêu đề & nút thêm.",
                        "crop": [0, 0, 1440, 90],
                        "items": make_boxes(4, 15, 65, "Header"),
                        "interactions": [{ "action": "Bấm Thêm mới", "reaction": "Mở popup thêm" }]
                    },
                    {
                        "id": "toolbar_bar",
                        "title": "Component Thanh tìm kiếm và công cụ",
                        "isScreen": false,
                        "description": "Tìm kiếm và lọc.",
                        "crop": [0, 100, 1440, 180],
                        "items": make_boxes(5, 115, 165, "Tool"),
                        "interactions": [{ "action": "Nhập từ khóa", "reaction": "Lọc danh sách" }]
                    },
                    {
                        "id": "employee_table",
                        "title": "Component Bảng danh sách nhân sự",
                        "isScreen": false,
                        "sourceImage": path_str(&table_png),
                        "description": "Bảng đầy đủ cột.",
                        "crop": [0, 0, 2000, 500],
                        "items": make_boxes(10, 20, 70, "Col"),
                        "interactions": []
                    },
                    {
                        "id": "pagination_bar",
                        "title": "Component Thanh phân trang",
                        "isScreen": false,
                        "description": "Điều hướng trang.",
                        "crop": [0, 800, 1440, 890],
                        "items": make_boxes(10, 820, 870, "Page"),
                        "interactions": [{ "action": "Chọn trang 2", "reaction": "Tải trang 2" }]
                    },
                    {
                        "id": "main_screen",
                        "title": "Màn hình Quản lý danh sách nhân sự",
                        "isScreen": true,
                        "description": "Màn hình nhân sự.",
                        "crop": [0, 0, 1440, 900],
                        "items": [
                            { "label": "Thanh tiêu đề", "controlType": "Component", "refSectionId": "header_bar", "required": false, "editable": false, "description": "Header", "bounds": [0, 0, 1440, 90] },
                            { "label": "Thanh tìm kiếm và công cụ", "controlType": "Component", "refSectionId": "toolbar_bar", "required": false, "editable": false, "description": "Toolbar", "bounds": [0, 100, 1440, 180] },
                            { "label": "Bảng danh sách nhân sự", "controlType": "Component", "refSectionId": "employee_table", "required": false, "editable": false, "description": "Bảng", "bounds": [0, 200, 1440, 780] },
                            { "label": "Thanh phân trang", "controlType": "Component", "refSectionId": "pagination_bar", "required": false, "editable": false, "description": "Phân trang", "bounds": [0, 800, 1440, 890] }
                        ],
                        "interactions": []
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let run1 = Command::new(&py)
            .args([&path_str(&auto_py), "--blueprint", &path_str(&bp1_path), "--out-dir", &path_str(&out_new)])
            .output()
            .unwrap();
        assert!(run1.status.success(), "stderr: {}", String::from_utf8_lossy(&run1.stderr));
        let res1: Value = serde_json::from_slice(&run1.stdout).unwrap();
        let budget1 = res1["budget"].as_array().unwrap();
        // Only 2 sections remain: protected `employee_table` (10) + optimized `main_screen` (20/20)!
        assert_eq!(budget1.len(), 2);
        assert_eq!(budget1[0]["title"], "Component Bảng danh sách nhân sự");
        assert_eq!(budget1[1]["title"], "Màn hình Quản lý danh sách nhân sự");
        assert_eq!(budget1[1]["units"], 20);
        // Verify 1-shot contact sheet (`_verify_grid.png`) was generated OUTSIDE `annotated/`
        let verify_grid = PathBuf::from(res1["verifyGridPath"].as_str().unwrap());
        assert!(verify_grid.is_file());
        assert_eq!(verify_grid.file_name().unwrap(), "_verify_grid.png");
        assert!(!out_new.join("annotated").join("_verify_grid.png").exists());

        // Verify merged interactions preserved on main_screen spec
        let spec1: Value = serde_json::from_str(&std::fs::read_to_string(out_new.join("spec.json")).unwrap()).unwrap();
        let root1 = spec1["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "root").unwrap();
        assert_eq!(root1["interactions"].as_array().unwrap().len(), 3);

        // Verify latest-run isolation: `list_media_items` returns ONLY `employee-management` (2 items), NOT `quan-ly` old post screen!
        let items = list_media_items(dir, &task).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|it| !it.screen_name.contains("bài viết cũ")));

        // Phase 2 test: When main_screen already has 16 direct controls + header(4) + toolbar(5) (= 25 > 20),
        // neither can both inline -> Phase 2 MUST coalesce adjacent header(4) + toolbar(5) into ONE 9-unit Component!
        let out_p2 = tlgp_root.join("phase2-coalesce");
        std::fs::create_dir_all(&out_p2).unwrap();
        let mut screen_items_p2: Vec<Value> = vec![
            json!({ "label": "Thanh tiêu đề", "controlType": "Component", "refSectionId": "header_bar", "required": false, "editable": false, "description": "Header", "bounds": [0, 0, 1440, 90] }),
            json!({ "label": "Thanh tìm kiếm và công cụ", "controlType": "Component", "refSectionId": "toolbar_bar", "required": false, "editable": false, "description": "Toolbar", "bounds": [0, 100, 1440, 180] }),
        ];
        screen_items_p2.extend(make_boxes(8, 300, 360, "DirectA"));
        screen_items_p2.extend(make_boxes(8, 420, 480, "DirectB")); // total = 18 items on main_screen (inlining 4 -> 21 > 20!)

        let bp2_path = out_p2.join("blueprint.json");
        std::fs::write(
            &bp2_path,
            serde_json::to_string_pretty(&json!({
                "moduleTitle": "Quản lý",
                "outputName": "TLGP_phase2",
                "sourceImage": path_str(&main_png),
                "sections": [
                    {
                        "id": "header_bar",
                        "title": "Component Thanh tiêu đề",
                        "isScreen": false,
                        "description": "Tiêu đề.",
                        "crop": [0, 0, 1440, 90],
                        "items": make_boxes(4, 15, 65, "Header"),
                        "interactions": [{ "action": "Bấm A", "reaction": "Phản hồi A" }]
                    },
                    {
                        "id": "toolbar_bar",
                        "title": "Component Thanh tìm kiếm và công cụ",
                        "isScreen": false,
                        "description": "Tìm kiếm.",
                        "crop": [0, 100, 1440, 180],
                        "items": make_boxes(5, 115, 165, "Tool"),
                        "interactions": [{ "action": "Bấm B", "reaction": "Phản hồi B" }]
                    },
                    {
                        "id": "main_screen",
                        "title": "Màn hình tổng dày đặc",
                        "isScreen": true,
                        "description": "Nhiều thành phần trực tiếp.",
                        "crop": [0, 0, 1440, 900],
                        "items": screen_items_p2,
                        "interactions": []
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let run2 = Command::new(&py)
            .args([&path_str(&auto_py), "--blueprint", &path_str(&bp2_path), "--out-dir", &path_str(&out_p2)])
            .output()
            .unwrap();
        assert!(run2.status.success(), "stderr: {}", String::from_utf8_lossy(&run2.stderr));
        let res2: Value = serde_json::from_slice(&run2.stdout).unwrap();
        let budget2 = res2["budget"].as_array().unwrap();
        assert_eq!(budget2.len(), 2);
        assert_eq!(budget2[0]["title"], "Component Thanh tiêu đề & Thanh tìm kiếm và công cụ");
        assert_eq!(budget2[0]["units"], 9); // 4 + 5 coalesced cleanly!
        assert_eq!(budget2[1]["title"], "Màn hình tổng dày đặc");
        assert_eq!(budget2[1]["units"], 17); // 18 - 2 + 1 = 17!
    }
}
