//! Offline Angular Component Inspector for Kounter's Code Map.
//!
//! Extracts exact resolved UI texts (`vi.json` keys + literals + shared usage counts) and
//! interactive event handlers (`(click)`, `(input)`, etc.) mapped to `.html` and `.ts` lines.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::bugfix_graph::{FeatureCodeGraph, I18nIndexEntry};

static RE_INLINE_TEMPLATE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?s)template\s*:\s*`([^`]*)`"#).unwrap());
static RE_SELECTOR_META: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"selector\s*:\s*['"]([^'"]+)['"]"#).unwrap());
static RE_ATTR_TRANSLATE_DQ: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"\[(placeholder|title|value|alt|aria-label|attr\.aria-label|attr\.placeholder|attr\.title)\]\s*=\s*"[^"]*?['"]([A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]+)+)['"]\s*\|\s*translate[^"]*""#,
    )
    .unwrap()
});
static RE_ATTR_TRANSLATE_SQ: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"\[(placeholder|title|value|alt|aria-label|attr\.aria-label|attr\.placeholder|attr\.title)\]\s*=\s*'[^']*?["']([A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]+)+)["']\s*\|\s*translate[^']*'"#,
    )
    .unwrap()
});
static RE_PLAIN_ATTR: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\b(placeholder|title|aria-label)\s*=\s*"([^"{}]{2,120})""#).unwrap()
});
static RE_MUSTACHE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{\{([\s\S]*?)\}\}").unwrap());
static RE_KEY_IN_PIPE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"['"]([A-Za-z][A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]+)+)['"]\s*\|\s*translate"#)
        .unwrap()
});
static RE_EVENT_BIND_DQ: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\(([a-zA-Z0-9_.-]+)\)\s*=\s*"([^"]+)""#).unwrap()
});
static RE_EVENT_BIND_SQ: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\(([a-zA-Z0-9_.-]+)\)\s*=\s*'([^']+)'"#).unwrap()
});
static RE_CALL_IDENT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\(").unwrap());
static RE_HTML_COMMENT: Lazy<Regex> = Lazy::new(|| Regex::new(r"<!--[\s\S]*?-->").unwrap());
static RE_HTTP_VERB: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"([A-Za-z0-9_$]*)\s*\.\s*(get|post|put|patch|delete)\b").unwrap());
static RE_DTO_DECL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?m)^\s*(?:export\s+)?(?:interface\s+([A-Za-z_][A-Za-z0-9_]*)(?:\s*<[^>{}]*>)?(?:\s+extends\s+[^{;]+)?|type\s+([A-Za-z_][A-Za-z0-9_]*)(?:\s*<[^>{}]*>)?\s*=\s*(?:[A-Za-z_][A-Za-z0-9_.]*\s*&\s*)?)\s*\{",
    )
    .unwrap()
});
static RE_DTO_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:readonly\s+)?([A-Za-z_$][A-Za-z0-9_$]*)\s*\??\s*:").unwrap());

const HANDLED_EVENTS: &[&str] = &[
    "click",
    "input",
    "change",
    "submit",
    "ngSubmit",
    "ngModelChange",
    "keydown.enter",
    "keydown.space",
    "beforeinput",
];

/// Extracts the primary element tag selector from `@Component({ selector: '...' })`.
fn extract_component_selector(ts_raw: &str) -> String {
    let Some(caps) = RE_SELECTOR_META.captures(ts_raw) else {
        return String::new();
    };
    let raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    for part in raw.split(',') {
        let trimmed = part.trim();
        let clean = trimmed.split(['[', '.', ':', ' ']).next().unwrap_or("").trim();
        if !clean.is_empty() && clean.contains('-') {
            return clean.to_string();
        }
    }
    raw.split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn find_ts_method_line(ts_raw: &str, handler: &str) -> usize {
    if handler.is_empty() || handler.starts_with('$') {
        return 0;
    }
    let needle = format!("{handler}(");
    for (idx, line) in ts_raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        // Check signal-like handler calls aren't declarations; look for `foo(` at declaration position
        let normalized = trimmed
            .trim_start_matches("public ")
            .trim_start_matches("private ")
            .trim_start_matches("protected ")
            .trim_start_matches("async ")
            .trim_start_matches("override ");
        if normalized.starts_with(&needle)
            || normalized.starts_with(&format!("{handler} ("))
            || normalized.starts_with(&format!("{handler}<"))
        {
            return idx + 1;
        }
    }
    // Fallback: match `<handler>(...) {` or `<handler> = (` anywhere
    for (idx, line) in ts_raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.contains(&needle) && (trimmed.contains('{') || trimmed.contains("=>")) && !trimmed.contains("this.") {
            return idx + 1;
        }
    }
    0
}

fn extract_handler_name(raw_expr: &str) -> String {
    for stmt in raw_expr.split(';') {
        let s = stmt.trim();
        if s.is_empty() || s.starts_with("$event") {
            continue;
        }
        if let Some(caps) = RE_CALL_IDENT.captures(s) {
            if let Some(ident) = caps.get(1).map(|m| m.as_str()) {
                if ident != "$event" {
                    return ident.to_string();
                }
            }
        }
    }
    raw_expr
        .split(['(', '=', ';'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn strip_html_tags_preserving_lines(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut i = 0usize;
    let mut in_tag = false;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if !in_tag {
            if b == b'<'
                && bytes
                    .get(i + 1)
                    .is_some_and(|n| n.is_ascii_alphabetic() || *n == b'/' || *n == b'!')
            {
                in_tag = true;
                quote = None;
                out.push(' ');
                i += 1;
                continue;
            }
            if b == b'\n' {
                out.push('\n');
                i += 1;
                continue;
            }
            let ch = html[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        } else {
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
            } else if b == b'>' {
                in_tag = false;
                out.push(' ');
                i += 1;
                continue;
            }
            if b == b'\n' {
                out.push('\n');
                i += 1;
            } else {
                let ch = html[i..].chars().next().unwrap();
                out.push(' ');
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn strip_html_comments_preserving_lines(html: &str) -> String {
    RE_HTML_COMMENT
        .replace_all(html, |caps: &regex::Captures| {
            let m = caps.get(0).map(|x| x.as_str()).unwrap_or("");
            let nl_count = m.bytes().filter(|&b| b == b'\n').count();
            "\n".repeat(nl_count)
        })
        .into_owned()
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_meaningful_literal(s: &str) -> bool {
    let trimmed = s.trim();
    let len = trimmed.chars().count();
    if !(2..=120).contains(&len) {
        return false;
    }
    if trimmed.starts_with('@')
        || trimmed.starts_with("{{")
        || trimmed.starts_with('&')
        || trimmed.contains('<')
        || trimmed.contains('>')
    {
        return false;
    }
    // Require at least 2 alphabetic characters so punctuation like "*, /, %, ->" is skipped
    trimmed.chars().filter(|c| c.is_alphabetic()).count() >= 2
}

fn strip_ts_comments_preserving_offsets(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                out.push('\\');
                i += 1;
                let ch = src[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            if b == q {
                quote = None;
                out.push(b as char);
                i += 1;
                continue;
            }
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        } else if b == b'\'' || b == b'"' || b == b'`' {
            quote = Some(b);
            out.push(b as char);
            i += 1;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            out.push_str("  ");
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                let ch = src[i..].chars().next().unwrap();
                out.push(' ');
                i += ch.len_utf8();
            }
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            out.push_str("  ");
            i += 2;
            while i < bytes.len() {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    out.push_str("  ");
                    i += 2;
                    break;
                }
                if bytes[i] == b'\n' {
                    out.push('\n');
                    i += 1;
                } else {
                    let ch = src[i..].chars().next().unwrap();
                    out.push(' ');
                    i += ch.len_utf8();
                }
            }
        } else {
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn skip_ws(s: &str, mut pos: usize) -> usize {
    while pos < s.len() {
        let ch = s[pos..].chars().next().unwrap();
        if ch.is_whitespace() {
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    pos
}

fn clean_generic_type(raw: &str) -> String {
    normalize_ws(raw)
        .replace("< ", "<")
        .replace(" <", "<")
        .replace(" >", ">")
        .replace(" []", "[]")
        .replace(" ,", ",")
}

fn split_first_top_level_arg(s: &str) -> &str {
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return &s[..idx],
            _ => {}
        }
    }
    s
}

fn first_non_trivial_union_branch(s: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut prev = '\0';
    let mut start = 0usize;
    let mut branches: Vec<&str> = Vec::new();
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' if prev != '=' => depth = depth.saturating_sub(1),
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                branches.push(s[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
        prev = ch;
    }
    if branches.is_empty() {
        return None;
    }
    branches.push(s[start..].trim());
    branches
        .into_iter()
        .find(|b| !b.is_empty() && !matches!(*b, "null" | "undefined" | "void" | "never"))
}

fn unwrap_dto_type(raw: &str) -> Option<String> {
    let mut cur = raw.trim();
    if cur.is_empty() {
        return None;
    }
    for _ in 0..8 {
        cur = cur.trim();
        if cur.starts_with('(') && cur.ends_with(')') && cur.len() >= 2 {
            cur = cur[1..cur.len() - 1].trim();
            continue;
        }
        if let Some(branch) = first_non_trivial_union_branch(cur) {
            if branch != cur {
                cur = branch;
                continue;
            }
        }
        if let Some(inner) = cur.strip_suffix("[]") {
            cur = inner.trim();
            continue;
        }
        if let Some(inner) = cur.strip_prefix("readonly ") {
            cur = inner.trim();
            continue;
        }
        if let Some(lt) = cur.find('<') {
            if cur.ends_with('>') {
                let outer = cur[..lt].trim();
                let inner = cur[lt + 1..cur.len() - 1].trim();
                let outer_low = outer.to_ascii_lowercase();
                if matches!(
                    outer_low.as_str(),
                    "apiresponse"
                        | "baseresponse"
                        | "basedataresponse"
                        | "apidetailresponse"
                        | "tresponse"
                        | "response"
                        | "res"
                        | "result"
                        | "pagedresult"
                        | "pageresult"
                        | "paginatedresponse"
                        | "array"
                        | "readonlyarray"
                        | "observable"
                        | "promise"
                        | "httpresponse"
                ) || outer_low.ends_with("response")
                {
                    cur = split_first_top_level_arg(inner).trim();
                    continue;
                }
                cur = outer;
                continue;
            }
        }
        break;
    }

    let clean = cur.trim();
    if clean.is_empty()
        || !clean
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    {
        return None;
    }
    let low = clean.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "any"
            | "unknown"
            | "void"
            | "never"
            | "null"
            | "undefined"
            | "boolean"
            | "number"
            | "string"
            | "object"
            | "bigint"
            | "symbol"
            | "blob"
            | "arraybuffer"
            | "record"
    ) {
        return None;
    }
    Some(clean.to_string())
}

fn push_dto_prop(fields: &mut Vec<String>, slice: &str) -> bool {
    let trimmed = slice.trim();
    if trimmed.is_empty() || fields.len() >= 16 {
        return fields.len() >= 16;
    }
    if let Some(p_caps) = RE_DTO_PROP.captures(trimmed) {
        if let Some(prop) = p_caps.get(1).map(|m| m.as_str()) {
            if !fields.iter().any(|f| f == prop) {
                fields.push(prop.to_string());
            }
        }
    }
    fields.len() >= 16
}

fn extract_dto_fields_from_ts(ts_raw: &str, dto_name: &str) -> Vec<String> {
    let clean = strip_ts_comments_preserving_offsets(ts_raw);
    for caps in RE_DTO_DECL.captures_iter(&clean) {
        let name = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map(|m| m.as_str())
            .unwrap_or("");
        if name != dto_name {
            continue;
        }
        let open_brace = caps.get(0).map(|m| m.end()).unwrap_or(clean.len());
        if open_brace >= clean.len() {
            continue;
        }
        let body = &clean[open_brace..];
        let bytes = body.as_bytes();
        let mut fields: Vec<String> = Vec::new();
        let mut brace_depth = 1usize;
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut quote: Option<u8> = None;
        let mut escaped = false;
        let mut stmt_start = 0usize;
        let mut idx = 0usize;

        while idx < bytes.len() {
            let b = bytes[idx];
            if quote.is_some() {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if Some(b) == quote {
                    quote = None;
                }
                let ch = body[idx..].chars().next().unwrap();
                idx += ch.len_utf8();
                continue;
            }
            match b {
                b'\'' | b'"' | b'`' => quote = Some(b),
                b'{' => brace_depth += 1,
                b'}' => {
                    brace_depth = brace_depth.saturating_sub(1);
                    if brace_depth == 0 {
                        push_dto_prop(&mut fields, &body[stmt_start..idx]);
                        break;
                    }
                }
                b'(' => paren_depth += 1,
                b')' => paren_depth = paren_depth.saturating_sub(1),
                b'[' => bracket_depth += 1,
                b']' => bracket_depth = bracket_depth.saturating_sub(1),
                b'\n' | b';' | b','
                    if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 =>
                {
                    if push_dto_prop(&mut fields, &body[stmt_start..idx]) {
                        break;
                    }
                    stmt_start = idx + 1;
                }
                _ => {}
            }
            let ch = body[idx..].chars().next().unwrap();
            idx += ch.len_utf8();
        }
        return fields;
    }
    Vec::new()
}

struct ExtractedHttpCall {
    method: String,
    url: String,
    line: usize,
    response_type: String,
}

fn scan_http_calls(ts_raw: &str) -> Vec<ExtractedHttpCall> {
    let clean = strip_ts_comments_preserving_offsets(ts_raw);
    let bytes = clean.as_bytes();
    let mut calls = Vec::new();

    for caps in RE_HTTP_VERB.captures_iter(&clean) {
        let receiver = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let Some(verb_m) = caps.get(2) else {
            continue;
        };
        let method = verb_m.as_str().to_ascii_uppercase();
        let line = clean[..verb_m.start()].bytes().filter(|&b| b == b'\n').count() + 1;

        let mut pos = skip_ws(&clean, caps.get(0).unwrap().end());
        let mut response_type = String::new();

        if bytes.get(pos) == Some(&b'<') {
            let mut depth = 1usize;
            let mut brace_depth = 0usize;
            let mut scan = pos + 1;
            let limit = (pos + 250).min(clean.len());
            let mut prev_byte = b'<';
            let mut closed_at = None;

            while scan < limit {
                let b = bytes[scan];
                if b == b'{' {
                    brace_depth += 1;
                } else if b == b'}' {
                    if brace_depth == 0 {
                        break;
                    }
                    brace_depth -= 1;
                } else if b == b';' && brace_depth == 0 {
                    break;
                } else if b == b'<' {
                    depth += 1;
                } else if b == b'>' && prev_byte != b'=' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && brace_depth == 0 {
                        closed_at = Some(scan);
                        break;
                    }
                }
                prev_byte = b;
                let ch = clean[scan..].chars().next().unwrap();
                scan += ch.len_utf8();
            }

            let Some(end_pos) = closed_at else {
                continue;
            };
            response_type = clean_generic_type(&clean[pos + 1..end_pos]);
            pos = skip_ws(&clean, end_pos + 1);
        }

        if bytes.get(pos) != Some(&b'(') {
            continue;
        }
        pos = skip_ws(&clean, pos + 1);

        let Some(&q) = bytes.get(pos) else {
            continue;
        };
        if !matches!(q, b'\'' | b'"' | b'`') {
            continue;
        }

        let url_start = pos + 1;
        let mut scan = url_start;
        let mut escaped = false;
        let mut tpl_depth = 0usize;
        let mut url_end = None;

        while scan < bytes.len() {
            let b = bytes[scan];
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q && tpl_depth == 0 {
                url_end = Some(scan);
                break;
            } else if q == b'`' && b == b'$' && bytes.get(scan + 1) == Some(&b'{') {
                tpl_depth += 1;
                scan += 2;
                continue;
            } else if q == b'`' && tpl_depth > 0 && b == b'{' {
                tpl_depth += 1;
            } else if q == b'`' && tpl_depth > 0 && b == b'}' {
                tpl_depth -= 1;
            }
            let ch = clean[scan..].chars().next().unwrap();
            scan += ch.len_utf8();
        }

        let Some(end) = url_end else {
            continue;
        };
        let url = clean[url_start..end].trim().to_string();
        if url.len() < 2 {
            continue;
        }

        if method == "GET" || method == "DELETE" {
            let rec_low = receiver.to_ascii_lowercase();
            let http_receiver = rec_low.contains("http")
                || rec_low.contains("api")
                || rec_low.contains("client")
                || rec_low.contains("rest")
                || rec_low.contains("request");
            let has_generic = !response_type.is_empty();
            let looks_like_url =
                url.contains('/') || url.starts_with("http") || url.contains("${");
            if !(has_generic || http_receiver || looks_like_url) {
                continue;
            }
        }

        calls.push(ExtractedHttpCall {
            method,
            url,
            line,
            response_type,
        });
    }

    calls
}

fn extract_component_apis(
    repo_root: &Path,
    graph: &FeatureCodeGraph,
    node: &crate::bugfix_graph::GraphNode,
    ts_file: &str,
    ts_raw: &str,
) -> Vec<Value> {
    let mut candidates: Vec<(String, String, Option<String>)> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();

    if !ts_file.is_empty() && seen_files.insert(ts_file.to_string()) {
        candidates.push((node.label.clone(), ts_file.to_string(), Some(ts_raw.to_string())));
    }

    for edge in &graph.edges {
        if edge.from != node.id {
            continue;
        }
        if !matches!(
            edge.kind.as_str(),
            "injects" | "imports" | "uses" | "calls" | "mutates_state"
        ) {
            continue;
        }
        let Some(target) = graph.nodes.iter().find(|n| n.id == edge.to) else {
            continue;
        };
        if !matches!(target.kind.as_str(), "service" | "store") {
            continue;
        }
        let target_ts = if target.rel_path.ends_with(".ts") && !target.rel_path.ends_with(".spec.ts") {
            target.rel_path.clone()
        } else {
            target
                .files
                .iter()
                .find(|f| f.ends_with(".ts") && !f.ends_with(".spec.ts"))
                .cloned()
                .unwrap_or_default()
        };
        if !target_ts.is_empty() && seen_files.insert(target_ts.clone()) {
            candidates.push((target.label.clone(), target_ts, None));
        }
    }

    let mut raw_entries: Vec<(String, String, String, String, usize, String)> = Vec::new();
    let mut seen_apis: HashSet<(String, String, String, usize)> = HashSet::new();

    for (service_name, service_file, preloaded) in &candidates {
        let content = match preloaded {
            Some(raw) => raw.clone(),
            None => std::fs::read_to_string(repo_root.join(service_file)).unwrap_or_default(),
        };
        if content.is_empty() {
            continue;
        }
        for call in scan_http_calls(&content) {
            let dedup_key = (
                call.method.clone(),
                call.url.clone(),
                service_file.clone(),
                call.line,
            );
            if seen_apis.insert(dedup_key) {
                raw_entries.push((
                    call.method,
                    call.url,
                    service_name.clone(),
                    service_file.clone(),
                    call.line,
                    call.response_type,
                ));
            }
        }
    }

    let mut scoped_ts_cache: Option<Vec<String>> = None;
    let mut dto_cache: HashMap<String, Vec<String>> = HashMap::new();
    let mut apis: Vec<Value> = Vec::with_capacity(raw_entries.len());

    for (method, url, service_name, service_file, service_line, response_type) in raw_entries {
        let fields = if let Some(dto_name) = unwrap_dto_type(&response_type) {
            if let Some(cached) = dto_cache.get(&dto_name) {
                cached.clone()
            } else {
                let contents = scoped_ts_cache.get_or_insert_with(|| {
                    let mut list = Vec::new();
                    let mut seen_scoped: HashSet<String> = HashSet::new();
                    for rel in graph
                        .all_scoped_files
                        .iter()
                        .chain(candidates.iter().map(|(_, f, _)| f))
                    {
                        if rel.ends_with(".ts")
                            && !rel.ends_with(".spec.ts")
                            && seen_scoped.insert(rel.clone())
                        {
                            if let Ok(txt) = std::fs::read_to_string(repo_root.join(rel)) {
                                list.push(txt);
                            }
                        }
                    }
                    list
                });

                let mut found = Vec::new();
                for txt in contents.iter() {
                    let extracted = extract_dto_fields_from_ts(txt, &dto_name);
                    if !extracted.is_empty() {
                        found = extracted;
                        break;
                    }
                }
                dto_cache.insert(dto_name, found.clone());
                found
            }
        } else {
            Vec::new()
        };

        apis.push(json!({
            "method": method,
            "url": url,
            "serviceName": service_name,
            "serviceFile": service_file,
            "serviceLine": service_line,
            "responseType": response_type,
            "fields": fields,
        }));
    }

    apis
}

/// Inspects an Angular component node: extracts its selector, resolved i18n/literal UI texts
/// with exact `vi.json` / `.html` line numbers, and template action bindings linked to `.ts` lines.
pub fn inspect_component(repo_root: &Path, graph: &FeatureCodeGraph, node_id: &str) -> Result<Value> {
    let Some(node) = graph.nodes.iter().find(|n| n.id == node_id) else {
        return Ok(json!({
            "ok": true,
            "nodeId": node_id,
            "label": node_id,
            "selector": "",
            "tsFile": "",
            "htmlFile": "",
            "scssFile": "",
            "texts": [],
            "actions": [],
            "apis": [],
        }));
    };

    let ts_file = node.rel_path.clone();
    let html_file = node
        .files
        .iter()
        .find(|f| f.ends_with(".html"))
        .cloned()
        .unwrap_or_default();
    let scss_file = node
        .files
        .iter()
        .find(|f| f.ends_with(".scss") || f.ends_with(".css"))
        .cloned()
        .unwrap_or_default();

    let ts_raw = if !ts_file.is_empty() {
        std::fs::read_to_string(repo_root.join(&ts_file)).unwrap_or_default()
    } else {
        String::new()
    };

    let mut selector = extract_component_selector(&ts_raw);
    if selector.is_empty() {
        selector = node.selector.clone().unwrap_or_default();
    }

    let mut raw_html = if !html_file.is_empty() {
        std::fs::read_to_string(repo_root.join(&html_file)).unwrap_or_default()
    } else {
        String::new()
    };
    if raw_html.trim().is_empty() && !ts_raw.is_empty() {
        if let Some(cap) = RE_INLINE_TEMPLATE.captures(&ts_raw) {
            raw_html = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        }
    }

    let mut usage_counts: HashMap<&str, usize> = HashMap::new();
    for n in &graph.nodes {
        for k in &n.i18n_keys {
            *usage_counts.entry(k.as_str()).or_insert(0) += 1;
        }
    }

    let i18n_map: HashMap<&str, &I18nIndexEntry> = graph
        .i18n_entries
        .iter()
        .map(|e| (e.key.as_str(), e))
        .collect();

    let clean_html = strip_html_comments_preserving_lines(&raw_html);
    let mut texts: Vec<Value> = Vec::new();
    let mut seen_texts: HashSet<(String, String)> = HashSet::new();

    let mut push_text = |text: String, key: String, i18n_line: usize, html_line: usize, kind: &str| {
        if texts.len() >= 45 {
            return;
        }
        let norm = normalize_ws(&text);
        if norm.is_empty() {
            return;
        }
        let dedup_key = (key.clone(), norm.to_lowercase());
        if !seen_texts.insert(dedup_key) {
            return;
        }
        let shared = if key.is_empty() {
            1
        } else {
            usage_counts.get(key.as_str()).copied().unwrap_or(1).max(1)
        };
        texts.push(json!({
            "text": norm,
            "key": key,
            "i18nLine": i18n_line,
            "htmlLine": html_line,
            "kind": kind,
            "sharedCount": shared,
        }));
    };

    // Pass 1: collect texts per line (preserving line numbers)
    for (idx, line) in clean_html.lines().enumerate() {
        let html_line = idx + 1;

        for caps in RE_ATTR_TRANSLATE_DQ
            .captures_iter(line)
            .chain(RE_ATTR_TRANSLATE_SQ.captures_iter(line))
        {
            let attr = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let key = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let entry = i18n_map.get(key).copied();
            let text = entry
                .map(|e| e.value.clone())
                .unwrap_or_else(|| key.to_string());
            let i18n_line = entry.map(|e| e.line).unwrap_or(0);
            let kind = if attr.contains("placeholder") {
                "placeholder"
            } else {
                "attr"
            };
            push_text(text, key.to_string(), i18n_line, html_line, kind);
        }

        for caps in RE_PLAIN_ATTR.captures_iter(line) {
            let attr = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let val = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let kind = if attr == "placeholder" {
                "placeholder"
            } else {
                "attr"
            };
            push_text(val.to_string(), String::new(), 0, html_line, kind);
        }

        for caps in RE_MUSTACHE.captures_iter(line) {
            let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if let Some(p_cap) = RE_KEY_IN_PIPE.captures(inner) {
                let key = p_cap.get(1).map(|m| m.as_str()).unwrap_or("");
                let entry = i18n_map.get(key).copied();
                let text = entry
                    .map(|e| e.value.clone())
                    .unwrap_or_else(|| key.to_string());
                let i18n_line = entry.map(|e| e.line).unwrap_or(0);
                push_text(text, key.to_string(), i18n_line, html_line, "i18n");
            }
        }
    }

    // Pass 1b: collect static literal text using multi-line quote-aware tag stripping (never leaks `<input` / `<button`)
    let tag_stripped = strip_html_tags_preserving_lines(&clean_html);
    let mustache_stripped = RE_MUSTACHE.replace_all(&tag_stripped, |caps: &regex::Captures| {
        let m = caps.get(0).map(|x| x.as_str()).unwrap_or("");
        "\n".repeat(m.bytes().filter(|&b| b == b'\n').count())
    });
    for (idx, line) in mustache_stripped.lines().enumerate() {
        let html_line = idx + 1;
        let stripped = normalize_ws(line);
        if !stripped.starts_with('@')
            && !stripped.starts_with('}')
            && is_meaningful_literal(&stripped)
        {
            push_text(stripped, String::new(), 0, html_line, "literal");
        }
    }

    // Pass 2: also support multiline mustache `{{\n  'key' | translate\n}}`
    for caps in RE_MUSTACHE.captures_iter(&clean_html) {
        let m = caps.get(0).unwrap();
        let inner = caps.get(1).map(|c| c.as_str()).unwrap_or("");
        if !inner.contains('\n') {
            continue;
        }
        if let Some(p_cap) = RE_KEY_IN_PIPE.captures(inner) {
            let key = p_cap.get(1).map(|x| x.as_str()).unwrap_or("");
            let html_line = clean_html[..m.start()].bytes().filter(|&b| b == b'\n').count() + 1;
            let entry = i18n_map.get(key).copied();
            let text = entry
                .map(|e| e.value.clone())
                .unwrap_or_else(|| key.to_string());
            let i18n_line = entry.map(|e| e.line).unwrap_or(0);
            push_text(text, key.to_string(), i18n_line, html_line, "i18n");
        }
    }

    // Extract template event actions and resolve nearby label + TS method line
    let mut actions: Vec<Value> = Vec::new();
    let mut seen_actions: HashSet<(String, String, usize)> = HashSet::new();

    for (idx, line) in clean_html.lines().enumerate() {
        if actions.len() >= 35 {
            break;
        }
        let html_line = idx + 1;
        for caps in RE_EVENT_BIND_DQ
            .captures_iter(line)
            .chain(RE_EVENT_BIND_SQ.captures_iter(line))
        {
            let ev = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if !HANDLED_EVENTS.contains(&ev) {
                continue;
            }
            let raw_expr = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            let handler = extract_handler_name(raw_expr);
            if handler.is_empty() {
                continue;
            }
            if !seen_actions.insert((ev.to_string(), handler.clone(), html_line)) {
                continue;
            }
            let ts_line = find_ts_method_line(&ts_raw, &handler);

            // Pick nearest label from texts within [html_line - 2 ..= html_line + 8]
            let mut label = String::new();
            let mut best_dist = usize::MAX;
            for t in &texts {
                let tl = t.get("htmlLine").and_then(Value::as_u64).unwrap_or(0) as usize;
                let txt = t.get("text").and_then(Value::as_str).unwrap_or("");
                if txt.is_empty() || tl == 0 {
                    continue;
                }
                if tl >= html_line && tl <= html_line + 8 {
                    let d = tl - html_line;
                    if d < best_dist {
                        best_dist = d;
                        label = txt.to_string();
                    }
                } else if html_line > tl && html_line - tl <= 2 && best_dist == usize::MAX {
                    best_dist = html_line - tl + 10;
                    label = txt.to_string();
                }
            }

            actions.push(json!({
                "event": ev,
                "handler": handler,
                "rawExpr": raw_expr,
                "htmlLine": html_line,
                "tsLine": ts_line,
                "label": label,
            }));
        }
    }

    // Re-sort texts by htmlLine cleanly in case multiline pass appended at the end
    texts.sort_by_key(|v| v.get("htmlLine").and_then(Value::as_u64).unwrap_or(0));

    let apis = extract_component_apis(repo_root, graph, node, &ts_file, &ts_raw);

    Ok(json!({
        "ok": true,
        "nodeId": node.id,
        "label": node.label,
        "selector": selector,
        "tsFile": ts_file,
        "htmlFile": html_file,
        "scssFile": scss_file,
        "texts": texts,
        "actions": actions,
        "apis": apis,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bugfix_graph::build_feature_code_graph;

    #[test]
    fn inspects_component_texts_and_actions() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/sub");
        std::fs::create_dir_all(feat.join("components/payment-info")).unwrap();
        std::fs::create_dir_all(repo.join("src/assets/i18n")).unwrap();

        std::fs::write(
            repo.join("src/assets/i18n/vi.json"),
            r#"{
  "sub": {
    "title": "Thông tin thanh toán",
    "placeholder": "Nhập mã giới thiệu",
    "apply": "Áp dụng"
  }
}"#,
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-info/payment-info.ts"),
            "@Component({\n  selector: 'app-payment-info, [appPaymentInfo]',\n  templateUrl: './payment-info.html',\n  styleUrl: './payment-info.scss'\n})\nexport class PaymentInfoComponent {\n  onApply(): void {}\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-info/payment-info.html"),
            "<div class=\"card\">\n  <h2>{{ 'sub.title' | translate }}</h2>\n  <input\n    type=\"text\"\n    [placeholder]=\"'sub.placeholder' | translate\"\n  />\n  <p>Phiên bản nội bộ</p>\n  <button\n    type=\"button\"\n    (click)=\"onApply()\">\n    {{ 'sub.apply' | translate }}\n  </button>\n</div>\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-info/payment-info.scss"),
            ":host { display: block; }\n",
        )
        .unwrap();

        let graph = build_feature_code_graph(
            &repo,
            &vault,
            "src/app/features/sub",
            &[],
            &[],
        )
        .unwrap();

        let node = graph
            .nodes
            .iter()
            .find(|n| n.label == "PaymentInfoComponent")
            .unwrap();

        let res = inspect_component(&repo, &graph, &node.id).unwrap();
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["selector"], json!("app-payment-info"));

        let texts = res["texts"].as_array().unwrap();
        assert!(!texts.iter().any(|t| t["text"].as_str().unwrap_or("").contains('<')));
        assert!(texts.iter().any(|t| t["text"] == json!("Thông tin thanh toán") && t["i18nLine"] == json!(3) && t["htmlLine"] == json!(2)));
        assert!(texts.iter().any(|t| t["text"] == json!("Nhập mã giới thiệu") && t["kind"] == json!("placeholder")));
        assert!(texts.iter().any(|t| t["text"] == json!("Phiên bản nội bộ") && t["kind"] == json!("literal")));

        let actions = res["actions"].as_array().unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["event"], json!("click"));
        assert_eq!(actions[0]["handler"], json!("onApply"));
        assert_eq!(actions[0]["htmlLine"], json!(10));
        assert_eq!(actions[0]["tsLine"], json!(7));
        assert_eq!(actions[0]["label"], json!("Áp dụng"));
        assert_eq!(res["apis"], json!([]));
    }

    #[test]
    fn inspects_component_injected_service_apis_and_dto_fields() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/sub");
        std::fs::create_dir_all(feat.join("components/payment-info")).unwrap();
        std::fs::create_dir_all(feat.join("services")).unwrap();
        std::fs::create_dir_all(feat.join("models")).unwrap();

        std::fs::write(
            feat.join("models/payment.model.ts"),
            "export interface PaymentResp {\n  totalAmount: number;\n  cardPermission: string;\n  status: string;\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("services/payment.service.ts"),
            "import { inject, Injectable } from '@angular/core';\nimport { HttpClient } from '@angular/common/http';\nimport { PaymentResp } from '../models/payment.model';\n\n@Injectable({ providedIn: 'root' })\nexport class PaymentService {\n  private http = inject(HttpClient);\n\n  getInfo() {\n    return this.http.get<PaymentResp>('/api/v1/payment/info');\n  }\n\n  submit(body: unknown) {\n    return this.http.post('/api/v1/payment/submit', body);\n  }\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/payment-info/payment-info.ts"),
            "import { Component, inject } from '@angular/core';\nimport { PaymentService } from '../../services/payment.service';\n\n@Component({\n  selector: 'app-payment-info',\n  template: '<div>Payment</div>',\n})\nexport class PaymentInfoComponent {\n  private paymentService = inject(PaymentService);\n}\n",
        )
        .unwrap();

        let graph = build_feature_code_graph(
            &repo,
            &vault,
            "src/app/features/sub",
            &[],
            &[],
        )
        .unwrap();

        let node = graph
            .nodes
            .iter()
            .find(|n| n.label == "PaymentInfoComponent")
            .unwrap();

        let res = inspect_component(&repo, &graph, &node.id).unwrap();
        let apis = res["apis"].as_array().unwrap();
        assert_eq!(apis.len(), 2);

        let get_api = apis
            .iter()
            .find(|a| a["method"] == json!("GET") && a["url"] == json!("/api/v1/payment/info"))
            .unwrap();
        assert_eq!(get_api["serviceName"], json!("PaymentService"));
        assert_eq!(get_api["responseType"], json!("PaymentResp"));
        let fields: Vec<&str> = get_api["fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(fields.contains(&"totalAmount"));
        assert!(fields.contains(&"cardPermission"));
        assert!(fields.contains(&"status"));

        let post_api = apis
            .iter()
            .find(|a| a["method"] == json!("POST") && a["url"] == json!("/api/v1/payment/submit"))
            .unwrap();
        assert!(post_api["serviceLine"].as_u64().unwrap_or(0) > 0);
    }

    #[test]
    fn inspects_wrapped_dtos_multiline_http_and_skips_false_positives() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let vault = tmp.path().join("vault");
        let feat = repo.join("src/app/features/billing");
        std::fs::create_dir_all(feat.join("components/billing-view")).unwrap();
        std::fs::create_dir_all(feat.join("services")).unwrap();
        std::fs::create_dir_all(feat.join("models")).unwrap();

        std::fs::write(
            feat.join("models/billing.model.ts"),
            "export interface InvoiceDto {\n  invoiceId: string;\n  readonly amount?: number;\n  meta: {\n    page: number;\n    total: number;\n  };\n}\n\nexport type SummaryType = {\n  totalPaid: number;\n  currency: string;\n};\n\nexport interface SummaryDto {\n  cycle: string;\n  balance: number;\n}\n\nexport interface LargeDto {\n  f1: string; f2: string; f3: string; f4: string;\n  f5: string; f6: string; f7: string; f8: string;\n  f9: string; f10: string; f11: string; f12: string;\n  f13: string; f14: string; f15: string; f16: string;\n  f17: string;\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("services/billing.service.ts"),
            "import { inject, Injectable } from '@angular/core';\nimport { HttpClient } from '@angular/common/http';\n\n@Injectable({ providedIn: 'root' })\nexport class BillingService {\n  private http = inject(HttpClient);\n  private baseUrl = '/api/v2';\n\n  // this.http.get('/api/v2/commented-out')\n  listInvoices() {\n    return this.http.get<\n      ApiResponse<InvoiceDto[]>\n    >(\n      `${this.baseUrl}/invoices`\n    );\n  }\n\n  getSummary() {\n    return this.http.post<BaseResponse<SummaryType>>\n      ('/api/v2/summary', {});\n  }\n\n  getNullableSummary() {\n    return this.http.get<ApiResponse<SummaryDto | null>>('/api/v2/summary-nullable');\n  }\n\n  getInlineItems() {\n    return this.http.get<{ items: InvoiceDto[]; total: number }>('/api/v2/items');\n  }\n\n  getLarge() {\n    return this.http.patch<LargeDto>('/api/v2/large', {});\n  }\n}\n",
        )
        .unwrap();

        std::fs::write(
            feat.join("components/billing-view/billing-view.ts"),
            "import { Component, inject } from '@angular/core';\nimport { HttpClient } from '@angular/common/http';\nimport { BillingService } from '../../services/billing.service';\n\n@Component({\n  selector: 'app-billing-view',\n  template: '<div>Billing</div>',\n})\nexport class BillingViewComponent {\n  private billing = inject(BillingService);\n  private http = inject(HttpClient);\n  form = { get: (_k: string) => null };\n\n  init() {\n    const email = this.form.get('email');\n    if (email) {\n      return this.http.delete('/api/v2/draft/1');\n    }\n    return null;\n  }\n}\n",
        )
        .unwrap();

        let graph = build_feature_code_graph(
            &repo,
            &vault,
            "src/app/features/billing",
            &[],
            &[],
        )
        .unwrap();

        let node = graph
            .nodes
            .iter()
            .find(|n| n.label == "BillingViewComponent")
            .unwrap();

        let res = inspect_component(&repo, &graph, &node.id).unwrap();
        let apis = res["apis"].as_array().unwrap();
        assert_eq!(apis.len(), 6);
        assert!(!apis.iter().any(|a| a["url"] == json!("email")));
        assert!(!apis.iter().any(|a| a["url"] == json!("/api/v2/commented-out")));

        let inv = apis.iter().find(|a| a["url"] == json!("${this.baseUrl}/invoices")).unwrap();
        assert_eq!(inv["method"], json!("GET"));
        assert_eq!(inv["responseType"], json!("ApiResponse<InvoiceDto[]>"));
        assert_eq!(inv["fields"], json!(["invoiceId", "amount", "meta"]));

        let sum = apis.iter().find(|a| a["url"] == json!("/api/v2/summary")).unwrap();
        assert_eq!(sum["method"], json!("POST"));
        assert_eq!(sum["responseType"], json!("BaseResponse<SummaryType>"));
        assert_eq!(sum["fields"], json!(["totalPaid", "currency"]));

        let nullable_sum = apis
            .iter()
            .find(|a| a["url"] == json!("/api/v2/summary-nullable"))
            .unwrap();
        assert_eq!(nullable_sum["method"], json!("GET"));
        assert_eq!(nullable_sum["responseType"], json!("ApiResponse<SummaryDto | null>"));
        assert_eq!(nullable_sum["fields"], json!(["cycle", "balance"]));

        let inline_items = apis.iter().find(|a| a["url"] == json!("/api/v2/items")).unwrap();
        assert_eq!(inline_items["method"], json!("GET"));
        assert_eq!(inline_items["fields"], json!([]));

        let large = apis.iter().find(|a| a["url"] == json!("/api/v2/large")).unwrap();
        assert_eq!(large["fields"].as_array().unwrap().len(), 16);

        let del = apis.iter().find(|a| a["url"] == json!("/api/v2/draft/1")).unwrap();
        assert_eq!(del["method"], json!("DELETE"));
        assert_eq!(del["serviceName"], json!("BillingViewComponent"));
    }
}
