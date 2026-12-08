//! Native Rust One-Shot TLGP Auto-Generator (port of `tlgp_auto_generate.py`).
//!
//! Orchestrates:
//!   1. Optional native Rust `git_delta` analysis
//!   2. Optional live Chrome capture via `node tlgp_live_capture.mjs`
//!   3. `resolve_blueprint_rects` + 2-phase `optimize_section_hierarchy` + red-box PNGs
//!      + reverse-sync `editable/` + `spec.json` + native `.docx` + `TLGP_preview.md` + `_verify_grid.png`
//!   4. Optional native Rust `gdocs_push` to Google Docs

pub mod optimizer;
pub mod pipeline;
pub mod renderer;

use crate::gdocs_push::{push_to_google_doc, PushOptions};
use crate::git_delta::analyze_git_delta_and_write;
use anyhow::{anyhow, bail, Result};
use pipeline::build_tlgp_outputs;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct AutoGenOptions {
    pub blueprint: PathBuf,
    pub out_dir: PathBuf,
    pub capture_plan: Option<PathBuf>,
    pub capture_script: Option<PathBuf>,
    pub rects_file: Option<PathBuf>,
    pub git_delta_repo: Option<PathBuf>,
    pub git_delta_base: String,
    pub git_delta_target: String,
    pub git_delta_scope: String,
    pub gdocs_id: String,
    pub gdocs_mode: String,
    pub gdocs_tab: String,
    pub create_backup: bool,
    pub number_headings: bool,
    /// Mode the user picked in Kounter (`upgrade` | `full`). Overrides the AI-written
    /// blueprint `docMode`, so "Nâng cấp" can never silently become "Tạo mới".
    pub doc_mode: String,
}

fn find_node_bin() -> Option<String> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("node");
            if cand.is_file() {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        let nvm_dir = home.join(".nvm/versions/node");
        if nvm_dir.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&nvm_dir) {
                let mut vers: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
                vers.sort();
                vers.reverse();
                for v in vers {
                    let cand = v.join("bin/node");
                    if cand.is_file() {
                        return Some(cand.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    for cand in ["/opt/homebrew/bin/node", "/usr/local/bin/node"] {
        if Path::new(cand).is_file() {
            return Some(cand.to_string());
        }
    }
    None
}

fn locate_capture_script(opts: &AutoGenOptions) -> Option<PathBuf> {
    if let Some(p) = &opts.capture_script {
        if p.is_file() {
            return Some(p.clone());
        }
    }
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(p) = opts.capture_plan.as_ref().and_then(|cp| cp.parent()) {
        search_dirs.push(p.to_path_buf());
        if let Some(pp) = p.parent() {
            search_dirs.push(pp.to_path_buf());
        }
    }
    if let Some(p) = opts.blueprint.parent() {
        search_dirs.push(p.to_path_buf());
        if let Some(pp) = p.parent() {
            search_dirs.push(pp.to_path_buf());
        }
    }
    search_dirs.push(opts.out_dir.clone());
    if let Some(p) = opts.out_dir.parent() {
        search_dirs.push(p.to_path_buf());
    }
    for dir in search_dirs {
        let cand = dir.join("tlgp_live_capture.mjs");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Run the complete TLGP auto-generation pipeline natively in Rust.
pub fn run_auto_generate(opts: &AutoGenOptions) -> Result<Value> {
    let out_dir = if opts.out_dir.is_absolute() {
        opts.out_dir.clone()
    } else {
        std::env::current_dir()?.join(&opts.out_dir)
    };
    std::fs::create_dir_all(&out_dir)?;
    let out_dir = out_dir.canonicalize().unwrap_or(out_dir);

    let mut delta_meta: Option<Value> = None;
    if let Some(repo) = &opts.git_delta_repo {
        let delta_json = out_dir.join("delta_report.json");
        let delta_md = out_dir.join("delta_summary.md");
        let base = if opts.git_delta_base.trim().is_empty() {
            "master"
        } else {
            opts.git_delta_base.trim()
        };
        let target = if opts.git_delta_target.trim().is_empty() {
            "HEAD"
        } else {
            opts.git_delta_target.trim()
        };
        let rep = analyze_git_delta_and_write(
            repo,
            base,
            target,
            opts.git_delta_scope.trim(),
            Some(&delta_json),
            Some(&delta_md),
        )?;
        delta_meta = Some(json!({
            "reportPath": delta_json.to_string_lossy().to_string(),
            "summaryPath": delta_md.to_string_lossy().to_string(),
            "summary": rep.get("summary").cloned().unwrap_or_else(|| json!({})),
        }));
    }

    let mut captured_rects: Option<Value> = None;
    if let Some(cap_plan) = &opts.capture_plan {
        let node_bin = find_node_bin().ok_or_else(|| {
            anyhow!("Không tìm thấy `node` trong PATH/nvm/homebrew để chạy tlgp_live_capture.mjs.")
        })?;
        let cap_script = locate_capture_script(opts).ok_or_else(|| {
            anyhow!("Không tìm thấy `tlgp_live_capture.mjs` cạnh blueprint/capture_plan/out_dir.")
        })?;
        let raw_dir = out_dir.join("raw");
        std::fs::create_dir_all(&raw_dir)?;
        let cap_abs = cap_plan.canonicalize().unwrap_or_else(|_| cap_plan.clone());
        let status = Command::new(&node_bin)
            .arg(&cap_script)
            .arg("--plan")
            .arg(&cap_abs)
            .arg("--out-dir")
            .arg(&raw_dir)
            .status()
            .map_err(|e| anyhow!("Không chạy được tlgp_live_capture.mjs: {e}"))?;
        if !status.success() {
            bail!("tlgp_live_capture.mjs thoát với mã lỗi {:?}", status.code());
        }
        let rects_path = raw_dir.join("captured_dom_rects.json");
        if rects_path.is_file() {
            let txt = std::fs::read_to_string(&rects_path)?;
            captured_rects = Some(serde_json::from_str(&txt)?);
        }
    } else if let Some(rf) = &opts.rects_file {
        let txt = std::fs::read_to_string(rf)
            .map_err(|e| anyhow!("Không đọc được rects file {}: {e}", rf.display()))?;
        captured_rects = Some(serde_json::from_str(&txt)?);
    }

    let bp_txt = std::fs::read_to_string(&opts.blueprint)
        .map_err(|e| anyhow!("Không đọc được blueprint {}: {e}", opts.blueprint.display()))?;
    let mut bp: Value = serde_json::from_str(&bp_txt)
        .map_err(|e| anyhow!("Blueprint JSON không hợp lệ: {e}"))?;
    if let Some(mode) = effective_doc_mode(opts) {
        if let Some(obj) = bp.as_object_mut() {
            obj.insert("docMode".into(), json!(mode));
        }
    }

    let mut res = build_tlgp_outputs(&bp, &out_dir, captured_rects.as_ref())?;
    if let Some(dm) = delta_meta {
        if let Some(obj) = res.as_object_mut() {
            obj.insert("gitDelta".into(), dm);
        }
    }

    if !opts.gdocs_id.trim().is_empty() {
        let spec_path = PathBuf::from(res["specPath"].as_str().unwrap_or(""));
        let push_mode = if opts.gdocs_mode.trim().is_empty() {
            "upsert_module".to_string()
        } else {
            opts.gdocs_mode.trim().to_string()
        };
        let push_res = push_to_google_doc(&PushOptions {
            doc_id: opts.gdocs_id.trim().to_string(),
            tab: opts.gdocs_tab.trim().to_string(),
            mode: push_mode,
            section_prefix: bp
                .get("sectionPrefix")
                .and_then(Value::as_str)
                .unwrap_or("1.4")
                .to_string(),
            section_title: bp
                .get("sectionTitle")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            module_title: bp
                .get("moduleTitle")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            number_headings: opts.number_headings,
            specs: vec![spec_path],
            create_backup: opts.create_backup,
            ..Default::default()
        })?;
        if let Some(obj) = res.as_object_mut() {
            obj.insert("gdocsPush".into(), push_res);
        }
    }

    Ok(res)
}

/// User-selected doc mode wins over the blueprint; a git-delta run is always an upgrade.
fn effective_doc_mode(opts: &AutoGenOptions) -> Option<&'static str> {
    match opts.doc_mode.trim().to_ascii_lowercase().as_str() {
        "upgrade" => Some("upgrade"),
        "full" => Some("full"),
        _ if opts.git_delta_repo.is_some() => Some("upgrade"),
        _ => None,
    }
}

/// Parse CLI flags matching `tlgp_auto_generate.py` 1:1.
pub fn parse_cli_args(args: &[String]) -> Result<AutoGenOptions> {
    let mut opts = AutoGenOptions {
        git_delta_base: "master".to_string(),
        git_delta_target: "HEAD".to_string(),
        gdocs_mode: "upsert_module".to_string(),
        ..Default::default()
    };
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = |idx: &mut usize, name: &str| -> Result<String> {
            *idx += 1;
            args.get(*idx)
                .cloned()
                .ok_or_else(|| anyhow!("Thiếu giá trị cho tham số {name}"))
        };
        match flag {
            "--blueprint" => opts.blueprint = PathBuf::from(next(&mut i, "--blueprint")?),
            "--out-dir" => opts.out_dir = PathBuf::from(next(&mut i, "--out-dir")?),
            "--capture-plan" => {
                let v = next(&mut i, "--capture-plan")?;
                if !v.trim().is_empty() {
                    opts.capture_plan = Some(PathBuf::from(v));
                }
            }
            "--capture-script" => {
                let v = next(&mut i, "--capture-script")?;
                if !v.trim().is_empty() {
                    opts.capture_script = Some(PathBuf::from(v));
                }
            }
            "--rects-file" => {
                let v = next(&mut i, "--rects-file")?;
                if !v.trim().is_empty() {
                    opts.rects_file = Some(PathBuf::from(v));
                }
            }
            "--git-delta-repo" => {
                let v = next(&mut i, "--git-delta-repo")?;
                if !v.trim().is_empty() {
                    opts.git_delta_repo = Some(PathBuf::from(v));
                }
            }
            "--git-delta-base" => opts.git_delta_base = next(&mut i, "--git-delta-base")?,
            "--git-delta-target" => opts.git_delta_target = next(&mut i, "--git-delta-target")?,
            "--git-delta-scope" => opts.git_delta_scope = next(&mut i, "--git-delta-scope")?,
            "--gdocs-id" => opts.gdocs_id = next(&mut i, "--gdocs-id")?,
            "--gdocs-mode" => opts.gdocs_mode = next(&mut i, "--gdocs-mode")?,
            "--gdocs-tab" => opts.gdocs_tab = next(&mut i, "--gdocs-tab")?,
            "--create-backup" => opts.create_backup = true,
            "--doc-mode" => opts.doc_mode = next(&mut i, "--doc-mode")?,
            "--number-headings" => {
                let v = next(&mut i, "--number-headings")?;
                opts.number_headings = v.trim().eq_ignore_ascii_case("true");
            }
            other => bail!("Tham số không hợp lệ: {other}"),
        }
        i += 1;
    }
    if opts.blueprint.as_os_str().is_empty() {
        bail!("Thiếu tham số bắt buộc --blueprint");
    }
    if opts.out_dir.as_os_str().is_empty() {
        bail!("Thiếu tham số bắt buộc --out-dir");
    }
    Ok(opts)
}

/// CLI entrypoint (`figma-agy-studio tlgp-auto-generate --blueprint ... --out-dir ...`).
pub fn run_cli(args: &[String]) -> i32 {
    match parse_cli_args(args).and_then(|opts| run_auto_generate(&opts)) {
        Ok(res) => {
            println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            0
        }
        Err(err) => {
            eprintln!("{}", json!({ "ok": false, "error": err.to_string() }));
            1
        }
    }
}
