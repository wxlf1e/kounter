//! Pure-code Git Delta Analyzer for Viettel OA TLGP Upgrade Mode (TLGP Nâng cấp).
//!
//! Native Rust port of `tlgp_git_delta.py` (with the latent `scope_norm` -> `scope_norms`
//! bug fixed) comparing an upgrade branch (`HEAD` + working tree, or a specific ref)
//! against a base ref (default `master`).

use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

static I18N_KEY_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"['"]([a-zA-Z0-9_-]+\.[a-zA-Z0-9_.-]+)['"]\s*\|\s*translate"#).unwrap());
static TH_BLOCK_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<th\b([^>]*)>(.*?)</th>").unwrap());
static CHECKBOX_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"type="checkbox""#).unwrap());
static CLASS_ATTR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"class="([^"]+)""#).unwrap());
static HTML_TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
static MULTI_WS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static APP_TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<(app-[a-z0-9-]+)\b").unwrap());
static TH_CLASS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"<th[^>]*class="([^"]+)""#).unwrap());
static EVENT_HANDLER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\((?:click|change|input|submit|[a-zA-Z]+)\)="([a-zA-Z0-9_]+)\("#).unwrap()
});
static METHOD_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\+?\s*(?:public\s+|private\s+|protected\s+)?(?:async\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*\(")
        .unwrap()
});
static HTTP_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)this\.(?:api|apiService|http)\.(get|post|put|patch|delete)\s*(?:<[^>]+>)?\s*\(\s*`?([^`,\n)]+)`?",
    )
    .unwrap()
});
static SERVICE_IMPORT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"from\s+['"]([^'"]*service[^'"]*)['"]"#).unwrap());
static SCOPE_SPLIT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[,\n;]+").unwrap());

const IGNORED_COMPONENT_DIRS: &[&str] =
    &["utils", "models", "constants", "enums", "pipes", "services"];
const IGNORED_METHOD_PREFIXES: &[&str] =
    &["if", "for", "while", "switch", "return", "catch", "const", "let"];

fn run_git(repo: &Path, args: &[&str], allow_fail: bool) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| anyhow!("git {} failed to start: {e}", args.join(" ")))?;
    if !out.status.success() && !allow_fail {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("git {} failed: {stderr}", args.join(" "));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn resolve_base_ref(repo: &Path, base: &str) -> Result<String> {
    let origin_base = format!("origin/{base}");
    for cand in [base, origin_base.as_str(), "main", "origin/main"] {
        let out = run_git(repo, &["rev-parse", "--verify", cand], true)?;
        if !out.trim().is_empty() {
            return Ok(cand.to_string());
        }
    }
    bail!(
        "Không tìm thấy nhánh gốc '{base}' trong repo {}",
        repo.display()
    )
}

pub fn is_spec_file(rel_path: &str) -> bool {
    rel_path.ends_with(".spec.ts") || rel_path.ends_with(".test.ts")
}

pub fn flatten_json(val: &Value, prefix: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Value::Object(map) = val {
        for (k, v) in map {
            let full = if prefix.is_empty() {
                k.clone()
            } else {
                format!("{prefix}.{k}")
            };
            if v.is_object() {
                out.extend(flatten_json(v, &full));
            } else {
                let s = match v {
                    Value::String(st) => st.clone(),
                    Value::Null => "None".to_string(),
                    Value::Bool(true) => "True".to_string(),
                    Value::Bool(false) => "False".to_string(),
                    other => other.to_string(),
                };
                out.insert(full, s);
            }
        }
    }
    out
}

/// Extract semantic column identifiers (i18n key, checkbox, text, or class) from `<th>` blocks.
pub fn extract_th_semantic_keys(html_src: &str) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for cap in TH_BLOCK_RE.captures_iter(html_src) {
        let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let inner = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        if let Some(i18n_m) = I18N_KEY_RE.captures(inner) {
            keys.insert(i18n_m[1].to_string());
            continue;
        }
        if CHECKBOX_RE.is_match(inner) {
            keys.insert("checkbox_select_all".to_string());
            continue;
        }
        let plain_stripped = HTML_TAG_RE.replace_all(inner, " ");
        let plain = MULTI_WS_RE.replace_all(&plain_stripped, " ").trim().to_string();
        if !plain.is_empty() {
            let truncated: String = plain.chars().take(40).collect();
            keys.insert(truncated);
        } else if let Some(cls_m) = CLASS_ATTR_RE.captures(attrs) {
            keys.insert(cls_m[1].trim().to_string());
        }
    }
    keys.into_iter().collect()
}

fn extract_signals(blob: &str) -> Value {
    let app_tags: Vec<String> = APP_TAG_RE
        .captures_iter(blob)
        .map(|c| c[1].to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let classes: BTreeSet<String> = CLASS_ATTR_RE
        .captures_iter(blob)
        .map(|c| c[1].to_string())
        .collect();
    let flat_classes: Vec<String> = classes
        .iter()
        .flat_map(|grp| grp.split_whitespace())
        .filter(|c| !c.is_empty() && !c.starts_with("text-"))
        .map(str::to_string)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(40)
        .collect();

    let i18n_keys: Vec<String> = I18N_KEY_RE
        .captures_iter(blob)
        .map(|c| c[1].to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let th_classes: Vec<String> = TH_CLASS_RE
        .captures_iter(blob)
        .map(|c| c[1].to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let handlers: Vec<String> = EVENT_HANDLER_RE
        .captures_iter(blob)
        .map(|c| c[1].to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    json!({
        "childComponents": app_tags,
        "tableHeaders": th_classes,
        "i18nKeys": i18n_keys,
        "eventHandlers": handlers,
        "cssClasses": flat_classes,
    })
}

fn value_str_set(val: &Value, key: &str) -> BTreeSet<String> {
    val.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn extract_html_delta(diff_text: &str, old_html: &str, new_html: &str) -> Value {
    let mut added_lines: Vec<&str> = Vec::new();
    let mut removed_lines: Vec<&str> = Vec::new();
    for line in diff_text.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            added_lines.push(rest);
        } else if let Some(rest) = line.strip_prefix('-') {
            removed_lines.push(rest);
        }
    }

    let added_blob = added_lines.join("\n");
    let removed_blob = removed_lines.join("\n");

    let add_sig = extract_signals(&added_blob);
    let rem_sig = extract_signals(&removed_blob);

    let old_th: BTreeSet<String> = if old_html.is_empty() {
        BTreeSet::new()
    } else {
        extract_th_semantic_keys(old_html).into_iter().collect()
    };
    let new_th: BTreeSet<String> = if new_html.is_empty() {
        BTreeSet::new()
    } else {
        extract_th_semantic_keys(new_html).into_iter().collect()
    };

    let (net_added_cols, net_removed_cols): (Vec<String>, Vec<String>) =
        if !old_html.is_empty() || !new_html.is_empty() {
            (
                new_th.difference(&old_th).cloned().collect(),
                old_th.difference(&new_th).cloned().collect(),
            )
        } else {
            let add_th = value_str_set(&add_sig, "tableHeaders");
            let rem_th = value_str_set(&rem_sig, "tableHeaders");
            (
                add_th.difference(&rem_th).cloned().collect(),
                rem_th.difference(&add_th).cloned().collect(),
            )
        };

    let add_cc = value_str_set(&add_sig, "childComponents");
    let rem_cc = value_str_set(&rem_sig, "childComponents");
    let add_i18n = value_str_set(&add_sig, "i18nKeys");
    let rem_i18n = value_str_set(&rem_sig, "i18nKeys");
    let add_h = value_str_set(&add_sig, "eventHandlers");
    let rem_h = value_str_set(&rem_sig, "eventHandlers");

    json!({
        "addedLineCount": added_lines.len(),
        "removedLineCount": removed_lines.len(),
        "added": add_sig,
        "removed": rem_sig,
        "netAddedChildComponents": add_cc.difference(&rem_cc).cloned().collect::<Vec<_>>(),
        "netRemovedChildComponents": rem_cc.difference(&add_cc).cloned().collect::<Vec<_>>(),
        "netAddedTableHeaders": net_added_cols,
        "netRemovedTableHeaders": net_removed_cols,
        "netAddedI18nKeys": add_i18n.difference(&rem_i18n).cloned().collect::<Vec<_>>(),
        "netRemovedI18nKeys": rem_i18n.difference(&add_i18n).cloned().collect::<Vec<_>>(),
        "netAddedHandlers": add_h.difference(&rem_h).cloned().collect::<Vec<_>>(),
    })
}

pub fn extract_service_api_deltas(
    repo: &Path,
    merge_base: &str,
    rel_path: &str,
    status: &str,
    target: &str,
) -> Result<Vec<Value>> {
    let range_spec = format!("{merge_base}..{target}");
    let diff_text = if target == "HEAD" {
        run_git(repo, &["diff", "-U8", merge_base, "--", rel_path], true)?
    } else {
        run_git(repo, &["diff", "-U8", &range_spec, "--", rel_path], true)?
    };

    let diff_lines: Vec<String> = if status == "A" && repo.join(rel_path).is_file() {
        let full_src = std::fs::read_to_string(repo.join(rel_path)).unwrap_or_default();
        full_src.lines().map(|l| format!("+{l}")).collect()
    } else {
        diff_text.lines().map(str::to_string).collect()
    };

    let mut apis: Vec<Value> = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut cur_method = String::new();
    let mut cur_comment = String::new();
    let mut pending_comment = String::new();

    for line in &diff_lines {
        if line.starts_with("@@") {
            pending_comment.clear();
            continue;
        }
        let raw = if line.starts_with('+') || line.starts_with('-') || line.starts_with(' ') {
            &line[1..]
        } else {
            line.as_str()
        };
        let stripped = raw.trim();
        if stripped.starts_with("//") {
            pending_comment = stripped.trim_start_matches('/').trim().to_string();
            continue;
        }
        if let Some(m_fn) = METHOD_RE.captures(line) {
            if !IGNORED_METHOD_PREFIXES
                .iter()
                .any(|kw| stripped.starts_with(kw))
            {
                cur_method = m_fn[1].to_string();
                cur_comment = pending_comment.clone();
                pending_comment.clear();
            }
        }
        if line.starts_with('+') && !line.starts_with("+++") {
            if let Some(m_http) = HTTP_RE.captures(raw) {
                let verb = m_http[1].to_uppercase();
                let url_expr = m_http[2].trim().trim_matches(|c| c == '\'' || c == '"');
                let url_clean = url_expr
                    .replace("${this.baseUrl}", "/api/v1")
                    .replace("${environment.api.oaGateway}", "/api/v1");
                let key = (verb.clone(), url_clean.clone());
                if seen.insert(key) {
                    apis.push(json!({
                        "serviceFile": rel_path,
                        "methodName": cur_method,
                        "httpMethod": verb,
                        "url": url_clean,
                        "comment": cur_comment,
                        "changeType": if status == "A" { "added" } else { "added_or_modified" },
                    }));
                    cur_comment.clear();
                }
            }
        }
    }
    Ok(apis)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn extract_imported_service_paths(repo: &Path, ts_files: &[String]) -> BTreeSet<String> {
    let mut imports = BTreeSet::new();
    let repo_canon = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    for rel in ts_files {
        let p = repo.join(rel);
        if !p.is_file() {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&p) else {
            continue;
        };
        for cap in SERVICE_IMPORT_RE.captures_iter(&src) {
            let spec = &cap[1];
            let cand = if let Some(rest) = spec.strip_prefix("@/") {
                format!("src/{rest}.ts")
            } else if spec.starts_with('.') {
                let parent = p.parent().unwrap_or(repo);
                let joined = parent.join(format!("{spec}.ts"));
                let resolved = joined
                    .canonicalize()
                    .unwrap_or_else(|_| normalize_lexical(&joined));
                let Ok(rel_p) = resolved.strip_prefix(&repo_canon) else {
                    continue;
                };
                rel_p.to_string_lossy().replace('\\', "/")
            } else {
                continue;
            };
            let cand = cand.replace('\\', "/");
            if repo.join(&cand).is_file() {
                imports.insert(cand);
            }
        }
    }
    imports
}

fn read_target_text(repo: &Path, target: &str, rel: &str) -> String {
    if target == "HEAD" {
        let p = repo.join(rel);
        std::fs::read_to_string(p).unwrap_or_default()
    } else {
        let spec = format!("{target}:{rel}");
        run_git(repo, &["show", &spec], true).unwrap_or_default()
    }
}

fn collect_html_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    children.sort();
    for path in children {
        if path.is_dir() {
            collect_html_files_recursive(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("html") {
            out.push(path);
        }
    }
}

fn path_to_slash(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.is_empty() {
        ".".to_string()
    } else {
        s
    }
}

pub fn analyze_git_delta(
    repo: &Path,
    base: &str,
    target: &str,
    scope: &str,
) -> Result<Value> {
    let repo = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let base_arg = if base.trim().is_empty() { "master" } else { base.trim() };
    let base_ref = resolve_base_ref(&repo, base_arg)?;
    let current_branch = {
        let b = run_git(&repo, &["branch", "--show-current"], true)?;
        let t = b.trim();
        if t.is_empty() {
            "HEAD".to_string()
        } else {
            t.to_string()
        }
    };
    let raw_target = {
        let t = target.trim();
        if t.is_empty() { "HEAD" } else { t }
    };
    let effective_target = if raw_target == "HEAD" || raw_target == current_branch {
        "HEAD"
    } else {
        raw_target
    };
    let display_target = if effective_target == "HEAD" {
        current_branch.as_str()
    } else {
        effective_target
    };
    let merge_base = run_git(&repo, &["merge-base", &base_ref, effective_target], false)?
        .trim()
        .to_string();

    let diff_range = format!("{merge_base}..{effective_target}");
    let name_status_raw = if effective_target == "HEAD" {
        run_git(
            &repo,
            &["-c", "core.quotepath=false", "diff", "--name-status", &merge_base],
            false,
        )?
    } else {
        run_git(
            &repo,
            &["-c", "core.quotepath=false", "diff", "--name-status", &diff_range],
            false,
        )?
    };

    let mut file_status: BTreeMap<String, String> = BTreeMap::new();
    for line in name_status_raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.is_empty() {
            continue;
        }
        let st = parts[0].chars().next().map(|c| c.to_string()).unwrap_or_default();
        let rel = parts[parts.len() - 1].trim().to_string();
        if !rel.is_empty() && !st.is_empty() {
            file_status.insert(rel, st);
        }
    }

    if effective_target == "HEAD" {
        let untracked_raw = run_git(
            &repo,
            &["-c", "core.quotepath=false", "ls-files", "--others", "--exclude-standard"],
            true,
        )?;
        for line in untracked_raw.lines() {
            let rel = line.trim();
            if !rel.is_empty() {
                file_status
                    .entry(rel.to_string())
                    .or_insert_with(|| "A".to_string());
            }
        }
    }

    let scope_norms: Vec<String> = SCOPE_SPLIT_RE
        .split(scope)
        .map(|s| s.trim().replace('\\', "/").trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let scoped_files: BTreeMap<String, String> = file_status
        .iter()
        .filter(|(rel, _)| {
            scope_norms.is_empty()
                || scope_norms
                    .iter()
                    .any(|sn| rel.starts_with(&format!("{sn}/")) || rel.as_str() == sn.as_str())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    let mut comp_dirs_changed: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (rel, st) in &scoped_files {
        if is_spec_file(rel) {
            continue;
        }
        if rel.ends_with(".html") || rel.ends_with(".ts") || rel.ends_with(".scss") {
            let parent_path = Path::new(rel).parent().unwrap_or_else(|| Path::new(""));
            let parent_name = parent_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if IGNORED_COMPONENT_DIRS.contains(&parent_name) {
                continue;
            }
            let parent = path_to_slash(parent_path);
            comp_dirs_changed
                .entry(parent)
                .or_default()
                .insert(rel.clone(), st.clone());
        }
    }

    let mut unchanged_components: Vec<String> = Vec::new();
    let mut seen_unchanged: BTreeSet<String> = BTreeSet::new();
    for sn in &scope_norms {
        let dir = repo.join(sn);
        if dir.is_dir() {
            let mut html_files = Vec::new();
            collect_html_files_recursive(&dir, &mut html_files);
            html_files.sort();
            for hf in html_files {
                if let Some(parent) = hf.parent() {
                    if let Ok(rel_dir) = parent.strip_prefix(&repo) {
                        let d = path_to_slash(rel_dir);
                        if !comp_dirs_changed.contains_key(&d) && seen_unchanged.insert(d.clone()) {
                            unchanged_components.push(d);
                        }
                    }
                }
            }
        }
    }

    let mut new_components: Vec<Value> = Vec::new();
    let mut modified_components: Vec<Value> = Vec::new();
    let mut deleted_components: Vec<Value> = Vec::new();
    let mut referenced_i18n_keys: BTreeSet<String> = BTreeSet::new();
    let mut changed_ts_files: Vec<String> = Vec::new();

    for (comp_dir, fdict) in &comp_dirs_changed {
        let statuses: BTreeSet<&str> = fdict.values().map(String::as_str).collect();
        let html_files: Vec<&String> = fdict.keys().filter(|f| f.ends_with(".html")).collect();
        let ts_files: Vec<&String> = fdict.keys().filter(|f| f.ends_with(".ts")).collect();
        changed_ts_files.extend(ts_files.iter().map(|s| (*s).clone()));

        let existed_on_base = !run_git(
            &repo,
            &["ls-tree", "--name-only", &merge_base, "--", comp_dir],
            true,
        )?
        .trim()
        .is_empty();

        let comp_name = Path::new(comp_dir)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(comp_dir.as_str())
            .to_string();

        if !existed_on_base && statuses.len() == 1 && statuses.contains("A") {
            let mut comp_i18n: BTreeSet<String> = BTreeSet::new();
            for hf in &html_files {
                let src = read_target_text(&repo, effective_target, hf);
                for cap in I18N_KEY_RE.captures_iter(&src) {
                    comp_i18n.insert(cap[1].to_string());
                }
            }
            referenced_i18n_keys.extend(comp_i18n.iter().cloned());
            let files: Vec<String> = fdict.keys().cloned().collect();
            new_components.push(json!({
                "dir": comp_dir,
                "name": comp_name,
                "changeType": "new",
                "files": files,
                "i18nKeys": comp_i18n.into_iter().collect::<Vec<_>>(),
            }));
        } else if statuses.len() == 1 && statuses.contains("D") {
            let files: Vec<String> = fdict.keys().cloned().collect();
            deleted_components.push(json!({
                "dir": comp_dir,
                "name": comp_name,
                "files": files,
            }));
        } else {
            let mut html_deltas = Map::new();
            for hf in &html_files {
                let hdiff = if effective_target == "HEAD" {
                    run_git(&repo, &["diff", "-w", "-U0", &merge_base, "--", hf], true)?
                } else {
                    run_git(&repo, &["diff", "-w", "-U0", &diff_range, "--", hf], true)?
                };
                let old_spec = format!("{merge_base}:{hf}");
                let old_html = run_git(&repo, &["show", &old_spec], true)?;
                let new_html = read_target_text(&repo, effective_target, hf);
                let hd = extract_html_delta(&hdiff, &old_html, &new_html);
                if let Some(added) = hd.get("added") {
                    for k in value_str_set(added, "i18nKeys") {
                        referenced_i18n_keys.insert(k);
                    }
                }
                html_deltas.insert((*hf).clone(), hd);
            }
            let files_map: Map<String, Value> = fdict
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect();
            modified_components.push(json!({
                "dir": comp_dir,
                "name": comp_name,
                "changeType": "modified",
                "files": files_map,
                "htmlDeltas": html_deltas,
            }));
        }
    }

    let mut candidate_services: BTreeSet<String> = scoped_files
        .keys()
        .filter(|rel| rel.ends_with(".service.ts") && !is_spec_file(rel))
        .cloned()
        .collect();
    for imp in extract_imported_service_paths(&repo, &changed_ts_files) {
        if file_status.contains_key(&imp) {
            candidate_services.insert(imp);
        }
    }

    let mut api_deltas: Vec<Value> = Vec::new();
    for svc in &candidate_services {
        let st = file_status.get(svc).map(String::as_str).unwrap_or("M");
        api_deltas.extend(extract_service_api_deltas(
            &repo,
            &merge_base,
            svc,
            st,
            effective_target,
        )?);
    }

    let i18n_path = "src/assets/i18n/vi.json";
    let mut i18n_added = Map::new();
    let mut i18n_modified = Map::new();
    if file_status.contains_key(i18n_path) {
        let old_spec = format!("{merge_base}:{i18n_path}");
        let old_raw = run_git(&repo, &["show", &old_spec], true)?;
        let new_raw = read_target_text(&repo, effective_target, i18n_path);
        let old_val: Option<Value> = if old_raw.trim().is_empty() {
            Some(json!({}))
        } else {
            serde_json::from_str(&old_raw).ok()
        };
        let new_val: Option<Value> = if new_raw.trim().is_empty() {
            Some(json!({}))
        } else {
            serde_json::from_str(&new_raw).ok()
        };
        if let (Some(ov), Some(nv)) = (old_val, new_val) {
            let old_map = flatten_json(&ov, "");
            let new_map = flatten_json(&nv, "");
            let prefixes: BTreeSet<String> = referenced_i18n_keys
                .iter()
                .filter_map(|k| k.split_once('.').map(|(p, _)| format!("{p}.")))
                .collect();
            let has_scope = !scope_norms.is_empty();
            for (k, val) in new_map {
                if has_scope
                    && !prefixes.is_empty()
                    && !prefixes.iter().any(|pf| k.starts_with(pf))
                {
                    continue;
                }
                match old_map.get(&k) {
                    None => {
                        i18n_added.insert(k, Value::String(val));
                    }
                    Some(prev) if prev != &val => {
                        i18n_modified.insert(
                            k,
                            json!({
                                "before": prev,
                                "after": val,
                            }),
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    let scope_display = if scope_norms.is_empty() {
        "(entire repo)".to_string()
    } else {
        scope_norms.join(", ")
    };
    let merge_base_short: String = merge_base.chars().take(10).collect();

    let mut report = json!({
        "ok": true,
        "repo": repo.to_string_lossy().to_string(),
        "currentBranch": display_target,
        "targetBranch": display_target,
        "baseRef": base_ref,
        "mergeBase": merge_base_short,
        "scope": scope_display,
        "summary": {
            "newComponentsCount": new_components.len(),
            "modifiedComponentsCount": modified_components.len(),
            "unchangedComponentsCount": unchanged_components.len(),
            "deletedComponentsCount": deleted_components.len(),
            "apiChangesCount": api_deltas.len(),
            "i18nAddedCount": i18n_added.len(),
            "i18nModifiedCount": i18n_modified.len(),
        },
        "newComponents": new_components,
        "modifiedComponents": modified_components,
        "unchangedComponents": unchanged_components,
        "deletedComponents": deleted_components,
        "apiDeltas": api_deltas,
        "i18nAdded": i18n_added,
        "i18nModified": i18n_modified,
    });
    let md = render_delta_markdown(&report);
    if let Some(obj) = report.as_object_mut() {
        obj.insert("summaryMarkdown".into(), Value::String(md));
    }
    Ok(report)
}

pub fn render_delta_markdown(report: &Value) -> String {
    let s = &report["summary"];
    let cur = report["currentBranch"].as_str().unwrap_or("");
    let base = report["baseRef"].as_str().unwrap_or("");
    let mb = report["mergeBase"].as_str().unwrap_or("");
    let scope = report["scope"].as_str().unwrap_or("");

    let mut lines: Vec<String> = vec![
        format!("# Báo cáo Delta Nâng cấp TLGP (`{cur}` vs `{base}` @ `{mb}`)"),
        String::new(),
        format!("- **Phạm vi:** `{scope}`"),
        format!(
            "- **Component mới (bóc tách 100%):** {}",
            s["newComponentsCount"].as_u64().unwrap_or(0)
        ),
        format!(
            "- **Component chỉnh sửa (chỉ bóc tách phần thêm/sửa):** {}",
            s["modifiedComponentsCount"].as_u64().unwrap_or(0)
        ),
        format!(
            "- **Component giữ nguyên (loại bỏ khỏi TLGP nâng cấp):** {}",
            s["unchangedComponentsCount"].as_u64().unwrap_or(0)
        ),
        format!(
            "- **API thêm/sửa:** {} | **i18n mới/sửa:** {}/{}",
            s["apiChangesCount"].as_u64().unwrap_or(0),
            s["i18nAddedCount"].as_u64().unwrap_or(0),
            s["i18nModifiedCount"].as_u64().unwrap_or(0)
        ),
        String::new(),
    ];

    if let Some(arr) = report["newComponents"].as_array() {
        if !arr.is_empty() {
            lines.push("## 1. Component thêm mới (đánh số toàn bộ ≤ 20 đơn vị)".into());
            for c in arr {
                let name = c["name"].as_str().unwrap_or("");
                let dir = c["dir"].as_str().unwrap_or("");
                let fcount = c["files"].as_array().map(|a| a.len()).unwrap_or(0);
                lines.push(format!("- **`{name}`** (`{dir}`) — {fcount} file mới"));
            }
            lines.push(String::new());
        }
    }

    if let Some(arr) = report["modifiedComponents"].as_array() {
        if !arr.is_empty() {
            lines.push("## 2. Component / Màn hình chỉnh sửa (chỉ đánh số phần thay đổi)".into());
            for c in arr {
                let name = c["name"].as_str().unwrap_or("");
                let dir = c["dir"].as_str().unwrap_or("");
                lines.push(format!("- **`{name}`** (`{dir}`)"));
                if let Some(deltas) = c["htmlDeltas"].as_object() {
                    for (hf, hd) in deltas {
                        let fname = Path::new(hf)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(hf.as_str());
                        let add_cnt = hd["addedLineCount"].as_u64().unwrap_or(0);
                        let rem_cnt = hd["removedLineCount"].as_u64().unwrap_or(0);
                        let mut line = format!("  - `{fname}`: +{add_cnt}/-{rem_cnt} dòng");
                        if let Some(cc) = hd["netAddedChildComponents"].as_array() {
                            let joined: Vec<&str> = cc.iter().filter_map(Value::as_str).collect();
                            if !joined.is_empty() {
                                line.push_str(&format!(" | Child mới: `{}`", joined.join(", ")));
                            }
                        }
                        if let Some(th) = hd["netAddedTableHeaders"].as_array() {
                            let joined: Vec<&str> = th.iter().filter_map(Value::as_str).collect();
                            if !joined.is_empty() {
                                line.push_str(&format!(" | Cột bảng mới: `{}`", joined.join(", ")));
                            }
                        }
                        if let Some(hs) = hd["netAddedHandlers"].as_array() {
                            let joined: Vec<&str> =
                                hs.iter().filter_map(Value::as_str).take(8).collect();
                            if !joined.is_empty() {
                                line.push_str(&format!(" | Handler mới: `{}`", joined.join(", ")));
                            }
                        }
                        lines.push(line);
                    }
                }
            }
            lines.push(String::new());
        }
    }

    if let Some(arr) = report["unchangedComponents"].as_array() {
        if !arr.is_empty() {
            lines.push("## 3. Component không đổi (BỎ QUA trong TLGP nâng cấp)".into());
            for u in arr {
                if let Some(s) = u.as_str() {
                    lines.push(format!("- `{s}`"));
                }
            }
            lines.push(String::new());
        }
    }

    if let Some(arr) = report["apiDeltas"].as_array() {
        if !arr.is_empty() {
            lines.push("## 4. API thêm mới / thay đổi".into());
            lines.push("| Method | URL | Hàm Service | Ghi chú |".into());
            lines.push("|---|---|---|---|".into());
            for a in arr {
                let m = a["httpMethod"].as_str().unwrap_or("");
                let u = a["url"].as_str().unwrap_or("");
                let fn_name = a["methodName"].as_str().unwrap_or("");
                let comment = a["comment"].as_str().unwrap_or("");
                lines.push(format!("| `{m}` | `{u}` | `{fn_name}` | {comment} |"));
            }
            lines.push(String::new());
        }
    }

    lines.join("\n")
}

/// Analyze git delta and persist `delta_report.json` + `delta_summary.md` if paths are provided.
pub fn analyze_git_delta_and_write(
    repo: &Path,
    base: &str,
    target: &str,
    scope: &str,
    out_json: Option<&Path>,
    out_md: Option<&Path>,
) -> Result<Value> {
    let report = analyze_git_delta(repo, base, target, scope)?;
    if let Some(json_p) = out_json {
        if let Some(parent) = json_p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(json_p, serde_json::to_string_pretty(&report)?)?;
    }
    if let Some(md_p) = out_md {
        if let Some(parent) = md_p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let md = report["summaryMarkdown"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| render_delta_markdown(&report));
        std::fs::write(md_p, md)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_th_semantic_keys_and_html_delta() {
        let old_html = r#"
            <table>
              <thead>
                <tr>
                  <th><input type="checkbox" /></th>
                  <th class="col-name">{{ 'emp.name' | translate }}</th>
                </tr>
              </thead>
            </table>
        "#;
        let new_html = r#"
            <table>
              <thead>
                <tr>
                  <th><input type="checkbox" /></th>
                  <th class="col-name">{{ 'emp.name' | translate }}</th>
                  <th class="col-role">{{ 'emp.role' | translate }}</th>
                </tr>
              </thead>
            </table>
            <app-role-badge (click)="onOpenRole()"></app-role-badge>
        "#;
        let diff = r#"
+++ b/list.html
+                  <th class="col-role">{{ 'emp.role' | translate }}</th>
+            <app-role-badge (click)="onOpenRole()"></app-role-badge>
"#;
        let hd = extract_html_delta(diff, old_html, new_html);
        assert_eq!(hd["netAddedTableHeaders"], json!(["emp.role"]));
        assert_eq!(hd["netAddedChildComponents"], json!(["app-role-badge"]));
        assert_eq!(hd["netAddedHandlers"], json!(["onOpenRole"]));
        assert_eq!(hd["netAddedI18nKeys"], json!(["emp.role"]));
    }

    #[test]
    fn analyzes_real_temp_git_repo_including_scope_and_i18n() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-b", "master"]);
        git(&["config", "user.email", "test@viettel.local"]);
        git(&["config", "user.name", "Test"]);

        std::fs::create_dir_all(repo.join("src/app/features/demo/list")).unwrap();
        std::fs::create_dir_all(repo.join("src/app/features/demo/unchanged")).unwrap();
        std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();
        std::fs::write(
            repo.join("src/app/features/demo/list/list.component.html"),
            "<table><tr><th>{{ 'demo.colA' | translate }}</th></tr></table>\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/app/features/demo/unchanged/u.component.html"),
            "<div>stable</div>\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/assets/i18n/vi.json"),
            r#"{"demo": {"colA": "Cột A"}, "other": {"x": "1"}}"#,
        )
        .unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);

        git(&["checkout", "-b", "feat/upgrade"]);
        // Modify list component, add new modal component, add service API, update i18n
        std::fs::write(
            repo.join("src/app/features/demo/list/list.component.html"),
            "<table><tr><th>{{ 'demo.colA' | translate }}</th><th>{{ 'demo.colB' | translate }}</th></tr></table>\n<app-new-modal (click)=\"openModal()\"></app-new-modal>\n",
        )
        .unwrap();
        std::fs::create_dir_all(repo.join("src/app/features/demo/new-modal")).unwrap();
        std::fs::write(
            repo.join("src/app/features/demo/new-modal/new-modal.component.html"),
            "<div>{{ 'demo.modalTitle' | translate }}</div>\n",
        )
        .unwrap();
        std::fs::create_dir_all(repo.join("src/app/features/demo/services")).unwrap();
        std::fs::write(
            repo.join("src/app/features/demo/services/demo.service.ts"),
            "// Fetch roles\ngetRoles() {\n  return this.api.get(`${this.baseUrl}/roles`);\n}\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/assets/i18n/vi.json"),
            r#"{"demo": {"colA": "Cột A mới", "colB": "Cột B", "modalTitle": "Tiêu đề"}, "other": {"x": "1", "y": "2"}}"#,
        )
        .unwrap();

        let rep = analyze_git_delta(repo, "master", "HEAD", "src/app/features/demo").unwrap();
        assert_eq!(rep["ok"], json!(true));
        assert_eq!(rep["scope"], json!("src/app/features/demo"));
        assert_eq!(rep["summary"]["newComponentsCount"], json!(1));
        assert_eq!(rep["summary"]["modifiedComponentsCount"], json!(1));
        assert_eq!(rep["summary"]["unchangedComponentsCount"], json!(1));
        assert_eq!(rep["summary"]["apiChangesCount"], json!(1));
        // Scope-filtered i18n: only `demo.*` keys included, `other.y` excluded!
        assert_eq!(rep["summary"]["i18nAddedCount"], json!(2));
        assert_eq!(rep["summary"]["i18nModifiedCount"], json!(1));
        assert_eq!(rep["apiDeltas"][0]["httpMethod"], json!("GET"));
        assert_eq!(rep["apiDeltas"][0]["url"], json!("/api/v1/roles"));
        assert!(rep["summaryMarkdown"].as_str().unwrap().contains("new-modal"));
    }
}
