# Figma AGY Studio (Rust) — Architecture & Contracts

Rewrite of the legacy Electron/Node app at `../figma-agy-studio/` (DO NOT modify the legacy app).

## Stack
- Backend: Tauri v2 + Rust (`src-tauri/`), tokio, axum (HTTP bridge :4789).
- VDI packager: isolated workspace crate `src-tauri/crates/vdi-packager` (compiled independently).
- Frontend: Svelte 5 (runes) + TypeScript + Tailwind CSS 4 + `@lucide/svelte` icons (`src/`).

## Legacy sources to port (read-only references)
- `../figma-agy-studio/desktop/server.mjs` — all backend logic + `handleApiRoute`.
- `../figma-agy-studio/desktop/scripts/vdi-packager.mjs` — VDI packager.
- `../figma-agy-studio/desktop/public/{index.html,app.js,styles.css}` — legacy UI behaviour.
- `../figma-agy-studio/electron/{main.cjs,preload.cjs}` — desktop shell.
- `../figma-agy-studio/figma-plugin/` — Figma plugin (unchanged; talks to bridge :4789).

## Single API router (contract between UI and backend)
`src-tauri/src/router.rs`:
```rust
pub struct ApiResponse { pub status: u16, pub data: serde_json::Value }
pub async fn handle(state: Arc<AppState>, method: &str, path: &str,
                    query: &HashMap<String,String>, body: Value) -> ApiResponse
```
Exposed:
- to the UI via Tauri command `api_request({ method, url, body }) -> { status, data }`
  (url may contain `?query`), plus `app_info() -> { tasksDir, defaultRepoPath, bridgePort, bridgeOnline, version }`.
- to the Figma plugin via the axum bridge (`bridge.rs`, already written).

Errors: return `{ ok: false, error: "<message>" }` with status 400/404/500 (legacy behaviour: handler
errors became `500 {ok:false,error}`). Success payloads MUST keep the exact JSON shapes of the legacy
Node routes (the UI and existing `task.json` files depend on them).

### Routes (identical to legacy, minus removed `tlgp-skill-*`)
| Method | Path | Notes |
|---|---|---|
| POST | /api/figma-bundle (`?taskId=`) | ingest Figma bundle → emits `figma-received` |
| GET | /api/tasks | `{ok, tasks, focus, defaultRepoPath}` |
| POST | /api/tasks | create task `{title}` |
| DELETE | /api/tasks | delete ALL tasks (stops runs, returns `{ok, deleted}`) |
| PATCH/DELETE | /api/tasks/:id/screens/:screenId | edit / delete screen |
| PATCH/DELETE | /api/tasks/:id | update fields (title, repoPath, mode, model, effort, autoApprove, tlnvNote, tlnvScope, apiNote, extraPrompt, tlgpConfig, tlgpSkillConfig) / delete |
| POST/DELETE | /api/tasks/:id/docs | add (`files:[{localPath}|{name,base64}]`, `category: tlnv|api`) / remove (`absPath`) |
| POST | /api/tasks/:id/run | start agy run (`mode`, `followupPrompt`, `screenIds`, `resetConversation`, `model`, `effort`, `autoApprove`) |
| GET | /api/tasks/:id/tlnv-digest | |
| POST | /api/tasks/:id/audit-tlnv | |
| POST | /api/tasks/:id/stop | |
| GET | /api/tasks/:id/git-diff | |
| GET | /api/tasks/:id/vdi-files | |
| GET | /api/tasks/:id/vdi-content?fileName= | `{ok,fileName,absPath,sizeBytes,content}` |
| POST | /api/tasks/:id/vdi-copy | copies file to clipboard (pbcopy) |
| DELETE | /api/tasks/:id/vdi-file | |
| POST | /api/tasks/:id/vdi-pack (alias vdi-run) | `{scope, customRange, includePng, excludeDocs, extraExcludes}` → packager result + `vdiFiles` |
| GET | /api/tasks/:id/tlgp-info (alias tlgp-files) | `{ok,status,git,files}` |
| POST | /api/tasks/:id/tlgp-annotator | fast annotator launch `{screenId,imagePath}` → `{ok,url,alreadyRunning,task}` |
| POST | /api/tasks/:id/tlgp-run | unified TLGP (`action: plan|compile|annotator` + tlgpConfig fields) |
| POST | /api/tasks/:id/open-path | `{absPath, reveal}` (allowed roots only) |

### Events (`studio-event` on the webview, `{ event, data }`; SSE on bridge `/api/events`)
- `figma-received` `{task, screen}`
- `task-updated` `<task>`
- `task-deleted` `{taskId}`
- `agy-event` `{taskId, runId, payload}` (payload = parsed `agy --output-format stream-json` line, or `{event:'stderr',text}`)
- `agy-done` `{taskId, runId, code, signal, status}`

### Task files
UI loads images via `studio-file://localhost/<taskId>/<relPath>` (e.g. `screens/<screenId>/reference.png`).
Backend: `tasks::resolve_task_file_path(&AppState, task_id, rel) -> Option<PathBuf>` (must stay inside the task dir).

### Data dir
Shared with legacy Electron: `~/Library/Application Support/figma-agy-studio/tasks` (override `STUDIO_TASKS_DIR`).

### VDI crate API (`vdi_packager`)
```rust
pub struct VdiOptions { pub scope: String, pub custom_range: String, pub include_png: bool,
                        pub exclude_docs: bool, pub extra_excludes: String, pub state_path: Option<PathBuf> }
pub fn pack_vdi_scripts(repo: &Path, opts: &VdiOptions) -> anyhow::Result<serde_json::Value>; // same JSON as JS packVdiScripts (outputs include `content`)
pub fn list_vdi_files(repo: &Path) -> Vec<serde_json::Value>; // {name, absPath, sizeBytes, updatedAt}, vdi-apply.ps1 first
```

