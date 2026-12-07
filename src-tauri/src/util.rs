//! Generic helpers shared by all modules.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const FIGMA_PLUGIN_MANIFEST: &str = include_str!("../../figma-plugin/manifest.json");
const FIGMA_PLUGIN_CODE: &str = include_str!("../../figma-plugin/code.js");
const FIGMA_PLUGIN_UI: &str = include_str!("../../figma-plugin/ui.html");

static EXTRACTED_FIGMA_MANIFEST: OnceLock<PathBuf> = OnceLock::new();
static CACHED_AUGMENTED_PATH: OnceLock<String> = OnceLock::new();

/// Materialize the embedded Figma plugin (`manifest.json`, `code.js`, `ui.html`) into the
/// user's application data directory so colleagues installing the packaged app can import
/// `manifest.json` into Figma Desktop without cloning the source repo.
/// Cached after first extraction so periodic `app_info` calls incur zero disk I/O.
pub fn ensure_figma_plugin_extracted() -> anyhow::Result<PathBuf> {
    if let Some(cached) = EXTRACTED_FIGMA_MANIFEST.get() {
        if cached.is_file() {
            return Ok(cached.clone());
        }
    }
    let plugin_dir = dirs::data_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default())
        .join("figma-agy-studio")
        .join("figma-plugin");
    std::fs::create_dir_all(&plugin_dir)?;
    for (name, content) in [
        ("manifest.json", FIGMA_PLUGIN_MANIFEST),
        ("code.js", FIGMA_PLUGIN_CODE),
        ("ui.html", FIGMA_PLUGIN_UI),
    ] {
        let path = plugin_dir.join(name);
        let unchanged = std::fs::read_to_string(&path)
            .map(|existing| existing == content)
            .unwrap_or(false);
        if !unchanged {
            std::fs::write(&path, content.as_bytes())?;
        }
    }
    let manifest_path = plugin_dir.join("manifest.json");
    let _ = EXTRACTED_FIGMA_MANIFEST.set(manifest_path.clone());
    Ok(manifest_path)
}

/// Prevent Windows from flashing a console window when spawning background CLI tools (`git`, `node`, `python`, `powershell`, `taskkill`).
pub fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Async (`tokio::process::Command`) variant of [`no_window`].
pub fn no_window_tokio(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// ISO-8601 UTC timestamp with milliseconds, matching JS `new Date().toISOString()`.
pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Atomically writes `bytes` to `dest` via a unique PID+UUID temporary file in the same directory
/// so concurrent writers never collide on a shared `.tmp` path.
pub fn atomic_write_bytes(dest: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tmp_name = format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = dest.with_file_name(tmp_name);
    std::fs::write(&tmp_path, bytes)?;
    if let Err(err) = std::fs::rename(&tmp_path, dest) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

/// Guess the default target repo (parent folder of the app source when it contains package.json + angular.json).
/// Never falls back to `$HOME` on colleague machines — returns empty `PathBuf` so the UI prompts to choose a repo.
pub fn guess_default_repo() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors() {
            if anc.join("package.json").exists() && (anc.join("angular.json").exists() || anc.join(".git").exists()) {
                return anc.to_path_buf();
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        for anc in manifest.ancestors() {
            if anc.join("angular.json").exists() {
                return anc.to_path_buf();
            }
        }
    }
    PathBuf::new()
}

/// Find an executable binary by name across current `PATH` (handling Windows `.exe`/`.cmd`/`.bat`).
pub fn resolve_bin_in_path(name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    if p.is_absolute() && p.is_file() {
        return Some(p.to_path_buf());
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(trimmed);
            if cand.is_file() {
                return Some(cand);
            }
            #[cfg(windows)]
            {
                if p.extension().is_none() {
                    for ext in ["exe", "cmd", "bat"] {
                        let with_ext = dir.join(format!("{trimmed}.{ext}"));
                        if with_ext.is_file() {
                            return Some(with_ext);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Discover `agy` CLI binary across env override, PATH, and standard macOS/Windows/Linux locations.
pub fn discover_agy_bin(custom_override: &str) -> Option<PathBuf> {
    if !custom_override.trim().is_empty() {
        let p = PathBuf::from(custom_override.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(env_bin) = std::env::var("AGY_BIN") {
        let p = PathBuf::from(env_bin.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(found) = resolve_bin_in_path("agy") {
        return Some(found);
    }
    let home = dirs::home_dir().unwrap_or_default();
    #[allow(unused_mut)]
    let mut extras = vec![
        home.join(".gemini/antigravity/bin/agy"),
        PathBuf::from("/Applications/Antigravity.app/Contents/Resources/app/bin/agy"),
        home.join(".local/bin/agy"),
        PathBuf::from("/opt/homebrew/bin/agy"),
        PathBuf::from("/usr/local/bin/agy"),
    ];
    #[cfg(windows)]
    {
        extras.push(home.join(".gemini/antigravity/bin/agy.cmd"));
        extras.push(home.join(".gemini/antigravity/bin/agy.exe"));
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(local_app);
            extras.push(base.join("Programs/Antigravity/resources/app/bin/agy.cmd"));
            extras.push(base.join("Programs/Antigravity/resources/app/bin/agy.exe"));
            extras.push(base.join("Programs/Antigravity/bin/agy.cmd"));
        }
        if let Ok(app_data) = std::env::var("APPDATA") {
            extras.push(PathBuf::from(app_data).join("npm/agy.cmd"));
        }
    }
    extras.into_iter().find(|p| p.is_file())
}

#[derive(Debug, Clone)]
pub struct DiscoveredAgent {
    pub provider: &'static str,
    pub label: &'static str,
    pub bin: PathBuf,
}

fn discover_named_cli(name: &str, extra_paths: &[PathBuf]) -> Option<PathBuf> {
    if let Some(found) = resolve_bin_in_path(name) {
        return Some(found);
    }
    extra_paths.iter().find(|p| p.is_file()).cloned()
}

pub fn discover_claude_bin() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    discover_named_cli(
        "claude",
        &[
            home.join(".claude/local/claude"),
            home.join(".local/bin/claude"),
            PathBuf::from("/opt/homebrew/bin/claude"),
            PathBuf::from("/usr/local/bin/claude"),
        ],
    )
}

pub fn discover_codex_bin() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    discover_named_cli(
        "codex",
        &[
            home.join(".local/bin/codex"),
            PathBuf::from("/opt/homebrew/bin/codex"),
            PathBuf::from("/usr/local/bin/codex"),
        ],
    )
}

pub fn discover_gemini_bin() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    discover_named_cli(
        "gemini",
        &[
            home.join(".local/bin/gemini"),
            PathBuf::from("/opt/homebrew/bin/gemini"),
            PathBuf::from("/usr/local/bin/gemini"),
        ],
    )
}

/// Detect all supported coding Agent CLIs installed on this machine.
pub fn discover_all_agents(custom_override: &str) -> Vec<DiscoveredAgent> {
    let mut out = Vec::new();
    if let Some(p) = discover_agy_bin(if infer_provider_from_bin(custom_override) == Some("agy") { custom_override } else { "" }) {
        out.push(DiscoveredAgent { provider: "agy", label: "Antigravity CLI (agy)", bin: p });
    }
    if let Some(p) = discover_claude_bin() {
        out.push(DiscoveredAgent { provider: "claude", label: "Claude Code (claude)", bin: p });
    }
    if let Some(p) = discover_codex_bin() {
        out.push(DiscoveredAgent { provider: "codex", label: "OpenAI Codex (codex)", bin: p });
    }
    if let Some(p) = discover_gemini_bin() {
        out.push(DiscoveredAgent { provider: "gemini", label: "Gemini CLI (gemini)", bin: p });
    }
    out
}

pub fn infer_provider_from_bin(bin: &str) -> Option<&'static str> {
    let base = Path::new(bin.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    if base == "agy" || base.starts_with("agy.") {
        Some("agy")
    } else if base == "claude" || base.starts_with("claude.") {
        Some("claude")
    } else if base == "codex" || base.starts_with("codex.") {
        Some("codex")
    } else if base == "gemini" || base.starts_with("gemini.") {
        Some("gemini")
    } else {
        None
    }
}

/// Resolve the active `(provider, binary_path)` based on user settings (`agentProvider` + `agyBin` override).
pub fn resolve_active_agent(agent_provider: &str, custom_bin: &str) -> Option<(String, PathBuf)> {
    let pref = agent_provider.trim().to_ascii_lowercase();
    let custom = custom_bin.trim();

    if pref == "custom" {
        if custom.is_empty() {
            return None;
        }
        let p = resolve_bin_in_path(custom).unwrap_or_else(|| PathBuf::from(custom));
        return Some(("custom".to_string(), p));
    }

    // Explicit binary override provided
    if !custom.is_empty() {
        if let Some(p) = resolve_bin_in_path(custom) {
            let inferred = if matches!(pref.as_str(), "agy" | "claude" | "codex" | "gemini") {
                pref.clone()
            } else {
                infer_provider_from_bin(custom).unwrap_or("agy").to_string()
            };
            return Some((inferred, p));
        }
    }

    match pref.as_str() {
        "agy" => discover_agy_bin(custom).map(|p| ("agy".into(), p)),
        "claude" => discover_claude_bin().map(|p| ("claude".into(), p)),
        "codex" => discover_codex_bin().map(|p| ("codex".into(), p)),
        "gemini" => discover_gemini_bin().map(|p| ("gemini".into(), p)),
        _ => {
            // "auto" (or empty): prefer agy -> claude -> codex -> gemini
            if let Some(p) = discover_agy_bin(custom) {
                Some(("agy".into(), p))
            } else if let Some(p) = discover_claude_bin() {
                Some(("claude".into(), p))
            } else if let Some(p) = discover_codex_bin() {
                Some(("codex".into(), p))
            } else {
                discover_gemini_bin().map(|p| ("gemini".into(), p))
            }
        }
    }
}

/// Discover Google Chrome / Chromium / Edge binary for headless live capture (`tlgp_live_capture.mjs`).
pub fn discover_chrome_bin() -> Option<PathBuf> {
    if let Ok(env_bin) = std::env::var("CHROME_BIN") {
        let p = PathBuf::from(env_bin.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    #[allow(unused_mut)]
    let mut cands = vec![
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
        PathBuf::from("/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"),
        PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
        PathBuf::from("/usr/bin/google-chrome"),
        PathBuf::from("/usr/bin/chromium"),
    ];
    #[cfg(windows)]
    {
        for env_key in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            if let Ok(base_str) = std::env::var(env_key) {
                let base = PathBuf::from(base_str);
                cands.push(base.join("Google/Chrome/Application/chrome.exe"));
                cands.push(base.join("Microsoft/Edge/Application/msedge.exe"));
                cands.push(base.join("BraveSoftware/Brave-Browser/Application/brave.exe"));
                cands.push(base.join("Chromium/Application/chrome.exe"));
            }
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

/// Discover version-manager & CLI bin directories across macOS, Windows, and Linux.
pub fn collect_extra_path_dirs() -> Vec<String> {
    let home = dirs::home_dir().unwrap_or_default();
    let mut dirs_out: Vec<String> = Vec::new();
    let mut push_if_dir = |p: PathBuf| {
        if p.is_dir() {
            let s = p.to_string_lossy().to_string();
            if !dirs_out.contains(&s) {
                dirs_out.push(s);
            }
        }
    };

    push_if_dir(home.join(".gemini/antigravity/bin"));
    push_if_dir(PathBuf::from("/Applications/Antigravity.app/Contents/Resources/app/bin"));
    push_if_dir(home.join(".claude/local"));
    push_if_dir(home.join("tlgp-tools/.venv/bin"));
    push_if_dir(home.join(".volta/bin"));
    push_if_dir(home.join(".fnm/current/bin"));
    push_if_dir(home.join(".local/share/mise/shims"));
    push_if_dir(home.join(".asdf/shims"));
    push_if_dir(home.join(".pyenv/shims"));

    #[cfg(windows)]
    {
        push_if_dir(home.join("tlgp-tools/.venv/Scripts"));
        if let Ok(app_data) = std::env::var("APPDATA") {
            push_if_dir(PathBuf::from(&app_data).join("npm"));
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(&local_app);
            push_if_dir(base.join("Programs/Antigravity/resources/app/bin"));
            push_if_dir(base.join("Programs/Antigravity/bin"));
            push_if_dir(base.join("Programs/Git/cmd"));
            push_if_dir(base.join("Programs/Git/bin"));
            push_if_dir(base.join("Volta/bin"));
        }
        if let Ok(nvm_sym) = std::env::var("NVM_SYMLINK") {
            push_if_dir(PathBuf::from(nvm_sym));
        }
        if let Ok(pf) = std::env::var("PROGRAMFILES") {
            let base = PathBuf::from(&pf);
            push_if_dir(base.join("nodejs"));
            push_if_dir(base.join("Git/cmd"));
            push_if_dir(base.join("Git/bin"));
        }
        if let Ok(pf86) = std::env::var("PROGRAMFILES(X86)") {
            push_if_dir(PathBuf::from(pf86).join("Git/cmd"));
        }
    }

    // Scan ~/.nvm/versions/node/*/bin sorted newest semver first
    let nvm_root = std::env::var("NVM_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home.join(".nvm"))
        .join("versions")
        .join("node");
    if let Ok(rd) = std::fs::read_dir(&nvm_root) {
        let mut versions: Vec<(Vec<u64>, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let bin = e.path().join("bin");
                if !bin.is_dir() {
                    return None;
                }
                let name = e.file_name().to_string_lossy().to_string();
                let nums: Vec<u64> = name
                    .trim_start_matches('v')
                    .split('.')
                    .filter_map(|part| part.parse::<u64>().ok())
                    .collect();
                Some((nums, bin))
            })
            .collect();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, bin) in versions.into_iter().take(3) {
            push_if_dir(bin);
        }
    }

    push_if_dir(home.join(".local/bin"));
    push_if_dir(home.join(".cargo/bin"));
    push_if_dir(PathBuf::from("/opt/homebrew/bin"));
    push_if_dir(PathBuf::from("/usr/local/bin"));
    dirs_out
}

/// Build an augmented `PATH` string prepending version-manager & CLI bin directories
/// so spawned child processes (Agents, Node, Python, Chrome) inherit full tooling even under GUI launch.
/// Computed once and cached via `OnceLock` so subprocess spawns avoid repeated filesystem scans.
pub fn augmented_path_env() -> String {
    CACHED_AUGMENTED_PATH
        .get_or_init(|| {
            let mut paths: Vec<PathBuf> = collect_extra_path_dirs().into_iter().map(PathBuf::from).collect();
            if let Some(existing) = std::env::var_os("PATH") {
                for seg in std::env::split_paths(&existing) {
                    if !seg.as_os_str().is_empty() && !paths.contains(&seg) {
                        paths.push(seg);
                    }
                }
            }
            std::env::join_paths(&paths)
                .map(|os| os.to_string_lossy().to_string())
                .unwrap_or_else(|_| std::env::var("PATH").unwrap_or_default())
        })
        .clone()
}

/// Port of JS `sanitizeFileName`: basename + `[^a-zA-Z0-9._-]` -> `_`.
pub fn sanitize_file_name(name: &str, fallback: &str) -> String {
    let base = Path::new(if name.is_empty() { fallback } else { name })
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| fallback.to_string());
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() { fallback.to_string() } else { cleaned }
}

/// Port of JS `sanitizeSlug`: strip Vietnamese diacritics, lowercase, `[^a-z0-9]+` -> `-`.
pub fn sanitize_slug(name: &str, fallback: &str) -> String {
    let src = if name.trim().is_empty() { fallback } else { name };
    let mut out = String::new();
    let mut last_dash = false;
    for c in src.chars() {
        let c = strip_diacritic(c).to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { fallback.to_string() } else { trimmed }
}

fn strip_diacritic(c: char) -> char {
    const MAP: &[(&str, char)] = &[
        ("àáạảãâầấậẩẫăằắặẳẵ", 'a'),
        ("ÀÁẠẢÃÂẦẤẬẨẪĂẰẮẶẲẴ", 'A'),
        ("èéẹẻẽêềếệểễ", 'e'),
        ("ÈÉẸẺẼÊỀẾỆỂỄ", 'E'),
        ("ìíịỉĩ", 'i'),
        ("ÌÍỊỈĨ", 'I'),
        ("òóọỏõôồốộổỗơờớợởỡ", 'o'),
        ("ÒÓỌỎÕÔỒỐỘỔỖƠỜỚỢỞỠ", 'O'),
        ("ùúụủũưừứựửữ", 'u'),
        ("ÙÚỤỦŨƯỪỨỰỬỮ", 'U'),
        ("ỳýỵỷỹ", 'y'),
        ("ỲÝỴỶỸ", 'Y'),
        ("đ", 'd'),
        ("Đ", 'D'),
    ];
    for (set, rep) in MAP {
        if set.contains(c) {
            return *rep;
        }
    }
    c
}

/// Lexical path normalisation (resolves `.` and `..` without touching the filesystem),
/// matching Node's `path.normalize` for absolute paths.
pub fn normalize_path(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => out.push(c.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                // Never pop past the root (same as Node).
                if out.parent().is_some() {
                    out.pop();
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

/// Port of Node `path.resolve(base, rel)`: absolute `rel` wins, result is normalised and absolute.
pub fn resolve_path(base: &Path, rel: &str) -> PathBuf {
    let joined = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        base.join(rel)
    };
    let abs = if joined.is_absolute() {
        joined
    } else {
        std::env::current_dir().unwrap_or_default().join(joined)
    };
    normalize_path(&abs)
}

/// Port of Node `path.resolve(p)` (relative to the current working directory).
pub fn resolve_abs(p: &str) -> PathBuf {
    resolve_path(&std::env::current_dir().unwrap_or_default(), p)
}

/// Path → String (lossy), as used inside prompts/JSON.
pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// `fs.Stats.mtime.toISOString()`.
pub fn mtime_iso(meta: &std::fs::Metadata) -> String {
    match meta.modified() {
        Ok(t) => {
            let dt: chrono::DateTime<chrono::Utc> = t.into();
            dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        }
        Err(_) => now_iso(),
    }
}

/// Helpers reproducing JavaScript value semantics on `serde_json::Value`
/// (truthiness, `String(x)`, template literals, UTF-16 lengths...).
pub mod js {
    use serde_json::Value;

    /// JS truthiness. `None` stands for `undefined`.
    pub fn truthy(v: Option<&Value>) -> bool {
        match v {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
            Some(Value::String(s)) => !s.is_empty(),
            Some(_) => true,
        }
    }

    /// JS `String(v)`.
    pub fn to_string(v: &Value) -> String {
        match v {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    i.to_string()
                } else if let Some(u) = n.as_u64() {
                    u.to_string()
                } else {
                    let f = n.as_f64().unwrap_or(0.0);
                    if f.fract() == 0.0 && f.abs() < 1e21 {
                        (f as i128).to_string()
                    } else {
                        format!("{f}")
                    }
                }
            }
            Value::String(s) => s.clone(),
            Value::Array(a) => a
                .iter()
                .map(|x| match x {
                    Value::Null => String::new(),
                    other => to_string(other),
                })
                .collect::<Vec<_>>()
                .join(","),
            Value::Object(_) => "[object Object]".into(),
        }
    }

    /// Value inside a JS template literal: `undefined` for missing values.
    pub fn tpl(v: Option<&Value>) -> String {
        match v {
            None => "undefined".into(),
            Some(v) => to_string(v),
        }
    }

    /// JS `String(v || fallback)`.
    pub fn or_str(v: Option<&Value>, fallback: &str) -> String {
        if truthy(v) {
            to_string(v.unwrap_or(&Value::Null))
        } else {
            fallback.to_string()
        }
    }

    /// JS `v?.trim()` treated as a string (non-strings → "").
    pub fn trim_str(v: Option<&Value>) -> String {
        match v {
            Some(Value::String(s)) => s.trim().to_string(),
            _ => String::new(),
        }
    }

    /// `str.length` in JS (UTF-16 code units).
    pub fn utf16_len(s: &str) -> usize {
        s.encode_utf16().count()
    }

    /// `str.slice(0, n)` in JS (UTF-16 code units; never splits a surrogate pair).
    pub fn slice_utf16(s: &str, n: usize) -> String {
        let mut used = 0usize;
        let mut out = String::new();
        for c in s.chars() {
            let l = c.len_utf16();
            if used + l > n {
                break;
            }
            used += l;
            out.push(c);
        }
        out
    }

    /// `Number.prototype.toString(36)` for non-negative integers.
    pub fn base36(mut n: u64) -> String {
        const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        if n == 0 {
            return "0".into();
        }
        let mut buf = Vec::new();
        while n > 0 {
            buf.push(DIGITS[(n % 36) as usize]);
            n /= 36;
        }
        buf.reverse();
        String::from_utf8(buf).unwrap_or_default()
    }

    /// `Date.now()`.
    pub fn now_ms() -> u64 {
        chrono::Utc::now().timestamp_millis().max(0) as u64
    }

    /// Lenient base64 decoding similar to Node's `Buffer.from(s, 'base64')`
    /// (accepts URL-safe alphabet, ignores invalid characters, padding optional).
    pub fn decode_base64(s: &str) -> Vec<u8> {
        use base64::Engine;
        let mut cleaned = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                'A'..='Z' | 'a'..='z' | '0'..='9' | '+' | '/' => cleaned.push(c),
                '-' => cleaned.push('+'),
                '_' => cleaned.push('/'),
                '=' => break,
                _ => {}
            }
        }
        // A dangling single char cannot encode a byte (Node drops it as well).
        if cleaned.len() % 4 == 1 {
            cleaned.pop();
        }
        base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(cleaned.as_bytes())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_helpers() {
        use serde_json::json;
        assert!(!js::truthy(None));
        assert!(!js::truthy(Some(&json!(""))));
        assert!(!js::truthy(Some(&json!(0))));
        assert!(js::truthy(Some(&json!([]))));
        assert_eq!(js::to_string(&json!(12)), "12");
        assert_eq!(js::to_string(&json!(1.5)), "1.5");
        assert_eq!(js::tpl(None), "undefined");
        assert_eq!(js::or_str(Some(&json!(null)), "x"), "x");
        assert_eq!(js::base36(0), "0");
        assert_eq!(js::base36(35), "z");
        assert_eq!(js::base36(36), "10");
        assert_eq!(js::slice_utf16("ab😀c", 3), "ab");
        assert_eq!(js::utf16_len("😀"), 2);
        assert_eq!(js::decode_base64("aGVsbG8="), b"hello");
        assert_eq!(js::decode_base64("aGVsbG8"), b"hello");
        assert_eq!(js::decode_base64("aGV sbG8=\n"), b"hello");
    }

    #[test]
    fn path_resolution() {
        #[cfg(unix)]
        {
            assert_eq!(resolve_path(Path::new("/a/b"), "../c"), PathBuf::from("/a/c"));
            assert_eq!(resolve_path(Path::new("/a/b"), "/x/./y"), PathBuf::from("/x/y"));
            assert_eq!(resolve_path(Path::new("/a"), "../../.."), PathBuf::from("/"));
        }
        #[cfg(windows)]
        {
            assert_eq!(resolve_path(Path::new(r"C:\a\b"), "../c"), PathBuf::from(r"C:\a\c"));
            assert_eq!(resolve_path(Path::new(r"C:\a\b"), r"C:\x\.\y"), PathBuf::from(r"C:\x\y"));
            assert_eq!(resolve_path(Path::new(r"C:\a"), "../../.."), PathBuf::from(r"C:\"));
        }
    }

    #[test]
    fn slug_strips_vietnamese() {
        assert_eq!(sanitize_slug("Quản lý nhân sự", "x"), "quan-ly-nhan-su");
        assert_eq!(sanitize_slug("  ", "screen"), "screen");
    }

    #[test]
    fn file_name_sanitized() {
        assert_eq!(sanitize_file_name("a b/c d.txt", "f"), "c_d.txt");
    }
}
