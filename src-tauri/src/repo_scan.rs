//! Automatic target-repository context scanner (`docs/repo-context.md`) and
//! TLNV Use-Case / Heading section extractor for Kounter's Guided Precision Pipeline.

use std::path::{Path, PathBuf};

use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::prompts::compile_tlnv_digest;
use crate::tasks::{task_dir, task_id_of};
use crate::util::{js, path_str};

static RE_MD_HEADING: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(#{1,4})\s+(.+?)\s*$").unwrap());
static RE_SCSS_USE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"@(?:use|import)\s+['"]([^'"]+)['"]"#).unwrap());
static RE_SCSS_VAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*(\$[a-zA-Z0-9_-]+|--[a-zA-Z0-9_-]+)\s*:\s*([^;]+);").unwrap());
static RE_SCSS_MIXIN: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*@mixin\s+([a-zA-Z0-9_-]+)").unwrap());
static RE_NG_SELECTOR: Lazy<Regex> = Lazy::new(|| Regex::new(r#"selector\s*:\s*['"]([^'"]+)['"]"#).unwrap());

/// Scans the target repository (read-only) to detect framework, styling, i18n,
/// reusable shared components, and existing feature directories, writing `<taskDir>/docs/repo-context.md`.
pub fn scan_repo_context(tasks_dir: &Path, task: &Value, repo_root: &Path) -> Result<Value> {
    let tid = task_id_of(task);
    let out_path = task_dir(tasks_dir, &tid)?.join("docs").join("repo-context.md");
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    if !repo_root.is_dir() {
        return Ok(json!({
            "ok": false,
            "error": "Thư mục Repo đích không tồn tại.",
        }));
    }

    // 1. Inspect package.json
    let mut framework = "Unknown".to_string();
    let mut styling: Vec<String> = Vec::new();
    let mut i18n_lib = String::new();
    let mut ui_libs: Vec<String> = Vec::new();
    let pkg_path = repo_root.join("package.json");
    if let Ok(raw) = std::fs::read_to_string(&pkg_path) {
        if let Ok(pkg) = serde_json::from_str::<Value>(&raw) {
            let get_dep = |name: &str| -> Option<String> {
                pkg.get("dependencies")
                    .and_then(|d| d.get(name))
                    .or_else(|| pkg.get("devDependencies").and_then(|d| d.get(name)))
                    .and_then(Value::as_str)
                    .map(String::from)
            };
            if let Some(v) = get_dep("@angular/core") {
                framework = format!("Angular {v}");
            } else if let Some(v) = get_dep("next") {
                framework = format!("Next.js {v}");
            } else if let Some(v) = get_dep("react") {
                framework = format!("React {v}");
            } else if let Some(v) = get_dep("svelte") {
                framework = format!("Svelte {v}");
            } else if let Some(v) = get_dep("vue") {
                framework = format!("Vue {v}");
            }
            if get_dep("tailwindcss").is_some() {
                styling.push("Tailwind CSS".into());
            }
            if get_dep("sass").is_some() || repo_root.join("src/styles.scss").is_file() {
                styling.push("SCSS".into());
            }
            if get_dep("@ngx-translate/core").is_some() {
                i18n_lib = "@ngx-translate/core".into();
            } else if get_dep("i18next").is_some() {
                i18n_lib = "i18next".into();
            }
            for (dep, label) in [
                ("@angular/material", "Angular Material"),
                ("ng-zorro-antd", "NG-ZORRO"),
                ("primeng", "PrimeNG"),
                ("lucide-angular", "Lucide Icons"),
                ("@lucide/svelte", "Lucide Icons"),
                ("lucide-react", "Lucide Icons"),
            ] {
                if get_dep(dep).is_some() {
                    ui_libs.push(label.into());
                }
            }
        }
    }

    // 2. Detect i18n files
    let mut i18n_files = Vec::new();
    for cand in [
        "src/assets/i18n/vi.json",
        "src/assets/i18n/en.json",
        "public/locales/vi/common.json",
        "src/i18n/vi.json",
    ] {
        if repo_root.join(cand).is_file() {
            i18n_files.push(cand.to_string());
        }
    }

    // 3. Detect shared UI components (up to 60, deduped by relPath, with Angular selector when available)
    let mut shared_components: Vec<Value> = Vec::new();
    let mut seen_shared_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    for shared_root in [
        "src/app/shared/components",
        "src/app/shared",
        "src/components/shared",
        "src/components/ui",
        "src/lib/components/ui",
    ] {
        let abs = repo_root.join(shared_root);
        if !abs.is_dir() {
            continue;
        }
        collect_shared_components(repo_root, &abs, 0, 2, &mut seen_shared_paths, &mut shared_components);
        if shared_components.len() >= 60 {
            break;
        }
    }
    shared_components.truncate(60);

    // 4. Detect existing feature folders (up to 40)
    let mut feature_dirs: Vec<String> = Vec::new();
    for feat_root in ["src/app/features", "src/features", "src/app/pages", "src/pages"] {
        let abs = repo_root.join(feat_root);
        if !abs.is_dir() {
            continue;
        }
        collect_feature_dirs(repo_root, &abs, 0, 2, &mut feature_dirs);
        if feature_dirs.len() >= 40 {
            break;
        }
    }
    feature_dirs.sort();
    feature_dirs.dedup();

    // 5. Global style / token files (auto-follows @use/@import and scans shared/styles directories)
    let style_files = discover_style_token_files(repo_root);
    let tokens = extract_design_tokens(repo_root, &style_files);

    // 6. Write concise docs/repo-context.md
    let mut md = vec![
        format!("# Repo Context — {}", repo_root.file_name().and_then(|s| s.to_str()).unwrap_or("repo")),
        format!("- **Framework**: {framework}"),
        format!(
            "- **Styling**: {}",
            if styling.is_empty() { "CSS".to_string() } else { styling.join(", ") }
        ),
    ];
    if !i18n_lib.is_empty() || !i18n_files.is_empty() {
        md.push(format!(
            "- **i18n**: {} ({})",
            if i18n_lib.is_empty() { "Custom" } else { &i18n_lib },
            if i18n_files.is_empty() { "chưa thấy file".to_string() } else { i18n_files.join(", ") }
        ));
    }
    if !ui_libs.is_empty() {
        md.push(format!("- **UI Libraries**: {}", ui_libs.join(", ")));
    }
    if !style_files.is_empty() {
        md.push(format!("- **Global Styles / Token Files**: {}", style_files.join(", ")));
    }

    let target_dir = js::trim_str(task.get("targetFeatureDir"));
    if !target_dir.is_empty() {
        md.push(format!("- **Target Feature Dir**: `{target_dir}`"));
    }

    if !tokens.colors.is_empty()
        || !tokens.typography.is_empty()
        || !tokens.layout.is_empty()
        || !tokens.mixins.is_empty()
    {
        md.push(String::new());
        md.push("## Design Tokens & SCSS Variables (MANDATORY REUSE — NEVER HARDCODE WHEN A TOKEN EXISTS)".into());
        if !tokens.token_sources.is_empty() {
            md.push(format!(
                "- Import via `@use` from: {}",
                tokens
                    .token_sources
                    .iter()
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !tokens.colors.is_empty() {
            md.push("- **Colors**:".into());
            for (k, v) in tokens.colors.iter().take(60) {
                md.push(format!("  - `{k}`: `{v}`"));
            }
        }
        if !tokens.typography.is_empty() {
            md.push("- **Typography Tokens**:".into());
            for (k, v) in tokens.typography.iter().take(35) {
                md.push(format!("  - `{k}`: `{v}`"));
            }
        }
        if !tokens.mixins.is_empty() {
            md.push(format!(
                "- **Typography / Style Mixins (`@include`)**: {}",
                tokens
                    .mixins
                    .iter()
                    .take(25)
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !tokens.layout.is_empty() {
            md.push("- **Breakpoints, Radius, Shadow & Spacing Tokens**:".into());
            for (k, v) in tokens.layout.iter().take(45) {
                md.push(format!("  - `{k}`: `{v}`"));
            }
        }
    }

    md.push(String::new());
    md.push("## Shared Components in Repo (REUSE FIRST — DO NOT RE-IMPLEMENT)".into());
    if shared_components.is_empty() {
        md.push("- (Không phát hiện thư mục shared components tiêu chuẩn)".into());
    } else {
        for c in &shared_components {
            let name = js::tpl(c.get("name"));
            let rel = js::tpl(c.get("relPath"));
            let sel = js::trim_str(c.get("selector"));
            if sel.is_empty() {
                md.push(format!("- `{name}` → `{rel}`"));
            } else {
                md.push(format!("- `{name}` (`<{sel}>`) → `{rel}`"));
            }
        }
    }

    if !feature_dirs.is_empty() {
        md.push(String::new());
        md.push("## Existing Feature Directories (Follow Repo Convention & Routing)".into());
        for f in feature_dirs.iter().take(25) {
            md.push(format!("- `{f}`"));
        }
    }
    md.push(String::new());

    std::fs::write(&out_path, md.join("\n"))?;

    Ok(json!({
        "ok": true,
        "path": path_str(&out_path),
        "framework": framework,
        "styling": styling,
        "i18nLib": i18n_lib,
        "i18nFiles": i18n_files,
        "uiLibs": ui_libs,
        "styleFiles": style_files,
        "tokenCount": tokens.colors.len() + tokens.typography.len() + tokens.layout.len() + tokens.mixins.len(),
        "sharedComponents": shared_components,
        "featureDirs": feature_dirs,
    }))
}

#[derive(Default)]
struct ExtractedTokens {
    token_sources: Vec<String>,
    colors: Vec<(String, String)>,
    typography: Vec<(String, String)>,
    layout: Vec<(String, String)>,
    mixins: Vec<String>,
}

fn resolve_scss_import(base_dir: &Path, spec: &str) -> Option<PathBuf> {
    let clean = spec.trim();
    if clean.is_empty()
        || clean.starts_with('~')
        || clean.starts_with("sass:")
        || (!clean.starts_with('.') && !clean.starts_with('/'))
    {
        return None;
    }
    let raw = base_dir.join(clean);
    let mut cands = Vec::new();
    cands.push(raw.clone());
    if raw.extension().is_none() {
        cands.push(raw.with_extension("scss"));
        cands.push(raw.with_extension("css"));
    }
    if let (Some(parent), Some(fname)) = (raw.parent(), raw.file_name().and_then(|s| s.to_str())) {
        if !fname.starts_with('_') {
            let underscored = parent.join(format!("_{fname}"));
            cands.push(underscored.clone());
            if underscored.extension().is_none() {
                cands.push(underscored.with_extension("scss"));
            }
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

fn discover_style_token_files(repo_root: &Path) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push_rel = |abs: &Path| {
        let canonical = std::fs::canonicalize(abs).unwrap_or_else(|_| abs.to_path_buf());
        let root_canon = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        if let Ok(rel) = canonical.strip_prefix(&root_canon) {
            let s = path_str(rel).replace('\\', "/");
            if seen.insert(s.clone()) {
                found.push(s);
            }
        }
    };

    // 1. Entry style files + their @use / @import targets
    for entry in ["src/styles.scss", "src/styles.css", "src/app.css", "src/app/app.scss"] {
        let abs = repo_root.join(entry);
        if !abs.is_file() {
            continue;
        }
        push_rel(&abs);
        if let (Some(base_dir), Ok(raw)) = (abs.parent(), std::fs::read_to_string(&abs)) {
            for line in raw.lines().take(60) {
                for cap in RE_SCSS_USE.captures_iter(line) {
                    if let Some(m) = cap.get(1) {
                        if let Some(resolved) = resolve_scss_import(base_dir, m.as_str()) {
                            push_rel(&resolved);
                        }
                    }
                }
            }
        }
    }

    // 2. Common token directories (`src/app/shared/styles/`, `src/styles/`, `src/scss/`, `src/theme/`)
    for dir_rel in [
        "src/app/shared/styles",
        "src/styles",
        "src/scss",
        "src/theme",
        "src/assets/styles",
    ] {
        let abs_dir = repo_root.join(dir_rel);
        if !abs_dir.is_dir() {
            continue;
        }
        if let Ok(rd) = std::fs::read_dir(&abs_dir) {
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for p in entries {
                if !p.is_file() {
                    continue;
                }
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
                if ext == "scss" || ext == "css" {
                    push_rel(&p);
                }
            }
        }
    }

    found
}

fn extract_design_tokens(repo_root: &Path, style_files: &[String]) -> ExtractedTokens {
    let mut out = ExtractedTokens::default();
    let mut seen_vars: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_mixins: std::collections::HashSet<String> = std::collections::HashSet::new();

    for rel in style_files {
        let abs = repo_root.join(rel);
        let Ok(raw) = std::fs::read_to_string(&abs) else { continue };
        let mut file_has_tokens = false;
        for line in raw.lines().take(450) {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with("/*") {
                continue;
            }
            if let Some(cap) = RE_SCSS_MIXIN.captures(trimmed) {
                if let Some(m) = cap.get(1) {
                    let name = m.as_str().to_string();
                    if seen_mixins.insert(name.clone()) {
                        out.mixins.push(name);
                        file_has_tokens = true;
                    }
                }
                continue;
            }
            if let Some(cap) = RE_SCSS_VAR.captures(trimmed) {
                let name = cap.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
                let mut val = cap.get(2).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
                if let Some(idx) = val.find("//") {
                    val = val[..idx].trim().to_string();
                }
                if name.is_empty() || val.is_empty() || !seen_vars.insert(name.clone()) {
                    continue;
                }
                let nl = name.to_ascii_lowercase();
                let vl = val.to_ascii_lowercase();
                file_has_tokens = true;
                if nl.contains("color")
                    || nl.contains("bg")
                    || nl.contains("border")
                    || nl.contains("text")
                    || vl.starts_with('#')
                    || vl.starts_with("rgb")
                {
                    out.colors.push((name, val));
                } else if nl.contains("font") || nl.contains("line-height") || nl.contains("letter") {
                    out.typography.push((name, val));
                } else if nl.contains("radius")
                    || nl.contains("shadow")
                    || nl.contains("spacing")
                    || nl.contains("space")
                    || nl.contains("gap")
                    || nl.contains("breakpoint")
                    || nl.contains("screen")
                    || nl.contains("z-")
                {
                    out.layout.push((name, val));
                }
            }
        }
        if file_has_tokens {
            out.token_sources.push(rel.clone());
        }
    }
    out
}

fn extract_angular_selector(dir_or_file: &Path) -> String {
    let check_file = |p: &Path| -> Option<String> {
        let raw = std::fs::read_to_string(p).ok()?;
        let cap = RE_NG_SELECTOR.captures(&raw)?;
        Some(cap.get(1)?.as_str().trim().to_string())
    };
    if dir_or_file.is_file() {
        return check_file(dir_or_file).unwrap_or_default();
    }
    if let Ok(rd) = std::fs::read_dir(dir_or_file) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("ts") {
                if let Some(sel) = check_file(&p) {
                    return sel;
                }
            }
        }
    }
    String::new()
}

fn collect_shared_components(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    seen_rel: &mut std::collections::HashSet<String>,
    out: &mut Vec<Value>,
) {
    if depth > max_depth || out.len() >= 60 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        if out.len() >= 60 {
            break;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if name.starts_with('.') || name == "constants" || name == "models" || name == "services" || name == "pipes" || name == "directives" || name == "styles" {
            continue;
        }
        if p.is_dir() {
            // Check if this folder contains a component template/ts file
            let has_component_file = std::fs::read_dir(&p)
                .ok()
                .map(|rd| {
                    rd.flatten().any(|e| {
                        let fnm = e.file_name().to_string_lossy().to_string();
                        fnm.ends_with(".html")
                            || fnm.ends_with(".component.ts")
                            || fnm.ends_with(".tsx")
                            || fnm.ends_with(".svelte")
                            || fnm.ends_with(".service.ts")
                            || (fnm.ends_with(".ts") && !fnm.ends_with(".spec.ts") && fnm != "index.ts")
                    })
                })
                .unwrap_or(false);
            if has_component_file {
                if let Ok(rel) = p.strip_prefix(repo_root) {
                    let rel_str = path_str(rel).replace('\\', "/");
                    if seen_rel.insert(rel_str.clone()) {
                        let selector = extract_angular_selector(&p);
                        out.push(json!({
                            "name": name,
                            "relPath": rel_str,
                            "selector": selector,
                        }));
                    }
                }
            } else {
                collect_shared_components(repo_root, &p, depth + 1, max_depth, seen_rel, out);
            }
        } else if depth == 0
            && (name.ends_with(".component.ts")
                || name.ends_with(".tsx")
                || name.ends_with(".svelte")
                || name.ends_with(".vue"))
        {
            if let Ok(rel) = p.strip_prefix(repo_root) {
                let rel_str = path_str(rel).replace('\\', "/");
                if seen_rel.insert(rel_str.clone()) {
                    let selector = extract_angular_selector(&p);
                    out.push(json!({
                        "name": name,
                        "relPath": rel_str,
                        "selector": selector,
                    }));
                }
            }
        }
    }
}

fn collect_feature_dirs(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<String>,
) {
    if depth > max_depth || out.len() >= 40 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        if !p.is_dir() || out.len() >= 40 {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.starts_with('.') || name == "components" || name == "utils" || name == "models" || name == "services" {
            continue;
        }
        let has_code = std::fs::read_dir(&p)
            .ok()
            .map(|rd| {
                rd.flatten().any(|e| {
                    let fnm = e.file_name().to_string_lossy().to_string();
                    fnm.ends_with(".ts") || fnm.ends_with(".tsx") || fnm.ends_with(".svelte")
                })
            })
            .unwrap_or(false);
        if has_code {
            if let Ok(rel) = p.strip_prefix(repo_root) {
                out.push(path_str(rel).replace('\\', "/"));
            }
        }
        if depth < max_depth {
            collect_feature_dirs(repo_root, &p, depth + 1, max_depth, out);
        }
    }
}

/// Extracts Markdown headings & UC/BR sections from the task's TLNV files (via `tlnv-digest.md`)
/// so the user can check off only the exact UCs needed instead of feeding a 50-page spec blindly.
pub fn extract_tlnv_sections(tasks_dir: &Path, task: &Value) -> Result<Value> {
    let tlnv_files = task
        .get("tlnvFiles")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    if tlnv_files == 0 {
        return Ok(json!({
            "ok": true,
            "sections": [],
            "digestPath": "",
        }));
    }

    let digest_path = compile_tlnv_digest(tasks_dir, task)?;
    let raw = std::fs::read_to_string(&digest_path).unwrap_or_default();
    let lines: Vec<&str> = raw.lines().collect();

    let mut sections: Vec<Value> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let Some(cap) = RE_MD_HEADING.captures(line.trim()) else { continue };
        let level = cap.get(1).map(|m| m.as_str().len()).unwrap_or(2);
        let title = cap.get(2).map(|m| m.as_str().trim()).unwrap_or("");
        if title.is_empty()
            || title.starts_with("TLNV DIGEST")
            || title.starts_with("MUC LUC")
            || title.starts_with("FILE GOC")
        {
            continue;
        }
        let line_no = idx + 1;
        // Grab 1-line preview from next non-empty non-heading line
        let preview = lines
            .iter()
            .skip(idx + 1)
            .take(6)
            .map(|l| l.trim())
            .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("---"))
            .unwrap_or("")
            .chars()
            .take(110)
            .collect::<String>();

        sections.push(json!({
            "id": format!("sec-{line_no}"),
            "title": title,
            "level": level,
            "line": line_no,
            "preview": preview,
        }));
        if sections.len() >= 60 {
            break;
        }
    }

    Ok(json!({
        "ok": true,
        "digestPath": path_str(&digest_path),
        "sections": sections,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scans_angular_repo_shared_components_and_features() {
        let tmp = tempdir().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        let repo = tmp.path().join("oa-repo");
        std::fs::create_dir_all(repo.join("src/app/shared/components/confirm-modal")).unwrap();
        std::fs::create_dir_all(repo.join("src/app/shared/styles")).unwrap();
        std::fs::create_dir_all(repo.join("src/app/features/oa-management/employee-management")).unwrap();
        std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();
        std::fs::write(
            repo.join("package.json"),
            r#"{"dependencies":{"@angular/core":"^20.0.0","@ngx-translate/core":"^16.0.0"}}"#,
        )
        .unwrap();
        std::fs::write(
            repo.join("src/styles.scss"),
            "@use './app/shared/styles/colors' as *;\n@use './app/shared/styles/variables' as *;\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/shared/styles/_colors.scss"),
            "$color-text-hint: #494949;\n$color-red-primary: #EE0033;\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/shared/styles/_variables.scss"),
            "$radius-md: 12px;\n$font-size-sm: 14px;\n@mixin text-body-sm-semibold { font-size: 14px; }\n",
        )
        .unwrap();
        std::fs::write(repo.join("src/assets/i18n/vi.json"), "{}").unwrap();
        std::fs::write(
            repo.join("src/app/shared/components/confirm-modal/confirm-modal.html"),
            "<div></div>",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/shared/components/confirm-modal/confirm-modal.ts"),
            "@Component({ selector: 'app-confirm-modal' }) export class ConfirmModal {}",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/features/oa-management/employee-management/employee-management.ts"),
            "export class Emp {}",
        )
        .unwrap();

        let task = json!({
            "id": "feat-scan",
            "title": "Scan Test",
            "targetFeatureDir": "src/app/features/oa-management/employee-management",
        });

        let res = scan_repo_context(&tasks_dir, &task, &repo).unwrap();
        assert_eq!(res["ok"].as_bool(), Some(true));
        assert_eq!(res["framework"].as_str(), Some("Angular ^20.0.0"));
        assert_eq!(res["sharedComponents"].as_array().unwrap().len(), 1);
        assert_eq!(res["sharedComponents"][0]["selector"].as_str(), Some("app-confirm-modal"));
        assert_eq!(res["featureDirs"].as_array().unwrap().len(), 1);
        assert!(res["tokenCount"].as_u64().unwrap() >= 4);
        let md_content = std::fs::read_to_string(res["path"].as_str().unwrap()).unwrap();
        assert!(md_content.contains("$color-text-hint"));
        assert!(md_content.contains("#494949"));
        assert!(md_content.contains("text-body-sm-semibold"));
        assert!(md_content.contains("<app-confirm-modal>"));
    }
}
