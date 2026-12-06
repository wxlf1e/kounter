# Kounter #2 "Hiểu nghiệp vụ" (Bizflow Handbook) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace Kounter's unused `ArchifyCanvas` graph with a 2-stage Business Handbook (`Tóm tắt TLNV` before coding + `Ghép Code & API` after coding) and 5-second meeting lookup answering APIs, UI↔API fields, business rules, error/edge-case handling, and documentation gaps with persistent `Đã chốt` team decisions.

**Architecture:** Replace the 1,906-line legacy UC parser in `src-tauri/src/bizflow.rs` with a lean `BusinessHandbook` engine persisted at `<taskDir>/bizflow/handbook.json`, powered by read-only `mode: "plan"` ACP prompts grounded with `prompts::read_tlnv_source`, `bugfix_graph`, and `component_inspector`; delete ~110 KB of legacy graph UI files and build `bizflowHandbook.ts`, 3 focused Svelte 5 components, and a clean `BizflowView.svelte`.

**Tech Stack:** Rust (`axum`, `serde`, `regex`), Tauri v2, Svelte 5 runes, TypeScript, Tailwind v4, `node --test`, `cargo test`.

**Spec:** `docs/superpowers/specs/2026-12-06-kounter-bizflow-handbook-design.md`

## Global Constraints
- Flat matte 1px hairline UI tokens only; `0` occurrences of `transition-all` across `src/**/*.svelte`.
- Both `POST /bizflow/summarize` and `POST /bizflow/map-code` MUST run Antigravity ACP in read-only `mode: "plan"`, `persistConversation: false`, and MUST NEVER overwrite an existing `handbook.json` when a run fails, is cancelled, or returns invalid JSON.
- Re-running Stage 1 (`Tóm tắt TLNV`) MUST clear stale `mappedAt` while preserving 100% of prior `resolved` or annotated (`resolutionNote`) gaps across both `source: "tlnv"` and `source: "code_diff"`.
- Keep internal `TabId = 'bizflow'` untouched; rename visible label to `'Hiểu nghiệp vụ'`.
- Avoid nested ternary operators, avoid `!` non-null assertions, handle empty lists cleanly; all user-facing text in clear everyday Vietnamese.
- Verification gates: `npm run check` (`0` errors, `0` warnings), `npm run test` all pass, `cargo test` all pass (`0` warnings), `0` `transition-all`.
- DO NOT run `git commit`, `git checkout`, or `git clean` on the dirty local tree.

## Review Focus
1. **Huge multi-byte UTF-8 TLNV (>48 KB)** read via `read_tlnv_source` must truncate on a valid UTF-8 char boundary without panicking and include absolute file paths -> pinned in Task 1 (`build_summarize_prompt_truncates_large_utf8_tlnv_safely`).
2. **Re-running Stage 1 (`Tóm tắt TLNV`) after Stage 2 (`Ghép Code & API`)** must clear `mappedAt` while carrying forward every `resolved` or annotated gap (including `source: "code_diff"`) -> pinned in Task 1 (`apply_summarize_result_clears_stale_map_but_preserves_resolved_tlnv_and_code_diff_gaps`).
3. **ACP run error, cancel, or non-JSON prose output** must NEVER overwrite or delete an existing `handbook.json` -> pinned in Task 1 (`apply_summarize_and_map_do_not_overwrite_existing_handbook_on_error_or_cancel`).
4. **Vietnamese diacritic-insensitive search & diverse `codeRef` formats** (`path:142`, `path#L142-L150`, `@path:142`, empty) must match accurately and never throw -> pinned in Task 3 (`tests/fe/bizflowHandbook.test.ts`).
5. **Tasks with only legacy `bizflow.json` or zero TLNV files** must load with `exists: false` and return clear Vietnamese errors on `POST /bizflow/summarize` -> pinned in Task 2 (`bizflow_handbook_routes_and_gap_resolution`).

---

## File Structure
- Rewrite: `src-tauri/src/bizflow.rs` — `BusinessHandbook` structs, `handbook.json` persistence, gap resolution update, Stage 1 & Stage 2 read-only prompt builders, JSON parser, gap-resolution preservation merge, `on_close` appliers.
- Modify: `src-tauri/src/router.rs:2053-2158` — replace legacy bizflow routes with `GET /bizflow`, `PUT /bizflow/gaps/:gapId`, `POST /bizflow/summarize`, `POST /bizflow/map-code`.
- Modify: `src-tauri/tests/router_smoke.rs` — add `bizflow_handbook_routes_and_gap_resolution` integration test.
- Delete: `src/lib/bizflow.ts`, `src/lib/bizflowHtmlExport.ts`, `src/lib/components/bizflow/{ArchifyCanvas,DetailPanel,ApiErrorMap,RuleMatrix,GapList,NodeFinderModal,StatusPill}.svelte`.
- Create: `src/lib/bizflowHandbook.ts` + `tests/fe/bizflowHandbook.test.ts` — TS types + `filterHandbook`, `flattenHandbookApis`, `parseCodeRefLocation`, `handbookToMarkdown`.
- Create: `src/lib/components/bizflow/HandbookActionDetail.svelte`, `HandbookGapsView.svelte`, `HandbookApiLookup.svelte`.
- Modify: `src/lib/views/BizflowView.svelte`, `src/lib/stores/tasks.svelte.ts`, `src/lib/components/{Sidebar,Header,CommandPalette,AntigravityDrawer,SettingsDialog}.svelte`, `src/lib/errorTranslate.ts`.

---

### Task 1: Backend Business Handbook Engine (`src-tauri/src/bizflow.rs`)

**Files:**
- Rewrite: `src-tauri/src/bizflow.rs`

**Interfaces:**
- Consumes: `crate::prompts::read_tlnv_source`, `crate::bugfix_graph::{build_feature_code_graph, discover_feature_dirs}`, `crate::component_inspector::inspect_component`, `crate::tasks::{obj_mut, task_dir, task_id_of}`, `crate::util`.
- Produces (in `crate::bizflow`):
  - `pub const SCHEMA_VERSION: u32 = 2;`
  - `pub struct BusinessHandbook`, `HandbookSource`, `HandbookScreen`, `HandbookAction`, `HandbookActionApi`, `HandbookFieldMapping`, `HandbookEdgeCase`, `HandbookDeviation`, `HandbookGap` (all `#[serde(rename_all = "camelCase")]` + `#[serde(default)]` where appropriate).
  - `pub fn handbook_path(tasks_dir: &Path, task_id: &str) -> Result<PathBuf>` (`<taskDir>/bizflow/handbook.json`).
  - `pub fn load(tasks_dir: &Path, task_id: &str) -> Result<Option<BusinessHandbook>>`.
  - `pub fn save(tasks_dir: &Path, task_id: &str, handbook: &BusinessHandbook) -> Result<PathBuf>`.
  - `pub fn load_response(tasks_dir: &Path, task: &Value) -> Result<Value>` returning `{ ok, exists, handbook, tlnvFiles, featureDirs, defaultScope }`.
  - `pub fn update_gap_resolution(tasks_dir: &Path, task_id: &str, gap_id: &str, resolved: bool, resolution_note: &str) -> Result<BusinessHandbook>`.
  - `pub fn build_summarize_prompt(task: &Value) -> Result<String>`.
  - `pub fn build_map_code_prompt(tasks_dir: &Path, task: &Value, repo_root: &Path, scope_dir: Option<&str>) -> Result<(String, String)>` (returns `(prompt, resolved_scope_dir)`).
  - `pub fn parse_handbook_response(response_text: &str) -> Option<BusinessHandbook>`.
  - `pub fn apply_summarize_result(tasks_dir: &Path, task: &mut Value, run_status: &str, response_text: &str) -> Result<()>`.
  - `pub fn apply_map_code_result(tasks_dir: &Path, task: &mut Value, repo_root: &Path, scope_dir: &str, run_status: &str, response_text: &str) -> Result<()>`.

- [ ] **Step 1: Write failing Rust unit tests in `src-tauri/src/bizflow.rs`**

Add 7 unit tests in `#[cfg(test)] mod tests`:
- `deserializes_handbook_with_missing_optional_fields`
- `build_summarize_prompt_truncates_large_utf8_tlnv_safely` (>50 KB Vietnamese UTF-8 file, verifies no panic, clipped safely, contains read-only rule & file path)
- `parse_handbook_response_extracts_fenced_block_and_normalizes_ids` (extracts ```` ```kounter-handbook ... ``` ```` and assigns default `scr-1`/`act-1`/`gap-1` when omitted, normalizes severity/direction/status)
- `apply_summarize_result_clears_stale_map_but_preserves_resolved_tlnv_and_code_diff_gaps` (existing handbook has `mapped_at: Some(...)`, a resolved `tlnv` gap, and a resolved `code_diff` gap; new Stage 1 output clears `mapped_at` and preserves BOTH resolved gaps + `resolution_note`)
- `apply_map_code_result_stamps_branch_scope_and_preserves_resolutions`
- `apply_summarize_and_map_do_not_overwrite_existing_handbook_on_error_or_cancel`
- `update_gap_resolution_persists_resolved_and_note`

- [ ] **Step 2: Implement `BusinessHandbook` engine in `src-tauri/src/bizflow.rs` and run tests**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml --lib bizflow::tests`
Expected: 7 passed, 0 failed, 0 warnings (note: temporarily check `router.rs` compilation in Task 2 if `router.rs` still calls old functions — or run Task 1+2 verification smoothly).

---

### Task 2: Backend Routes & Integration Smoke Test (`src-tauri/src/router.rs`, `src-tauri/tests/router_smoke.rs`)

**Files:**
- Modify: `src-tauri/src/router.rs:2053-2158`
- Modify: `src-tauri/tests/router_smoke.rs`

**Interfaces:**
- Consumes: Task 1's `bizflow::{load_response, update_gap_resolution, build_summarize_prompt, build_map_code_prompt, apply_summarize_result, apply_map_code_result}`.
- Produces (under `/api/tasks/:id`):
  - `GET /bizflow` -> `{ ok, exists, handbook, tlnvFiles, featureDirs, defaultScope }`
  - `PUT /bizflow/gaps/:gapId` -> `{ ok, handbook }`
  - `POST /bizflow/summarize` -> runs read-only `mode: "plan"`, `resetConversation: true`, `persistConversation: false`, `on_close` calls `apply_summarize_result` + `write_task` + `broadcast("task-updated", ...)`
  - `POST /bizflow/map-code` -> accepts `{ scopeDir? }`, runs read-only `mode: "plan"`, `resetConversation: true`, `persistConversation: false`, `on_close` calls `apply_map_code_result` + `write_task` + `broadcast("task-updated", ...)`

- [ ] **Step 1: Write failing integration test `bizflow_handbook_routes_and_gap_resolution` in `src-tauri/tests/router_smoke.rs`**

Verifies:
- `GET /api/tasks/:id/bizflow` returns `exists: false` when only legacy `bizflow.json` exists or empty.
- `POST /api/tasks/:id/bizflow/summarize` returns HTTP 500 with Vietnamese error when `tlnvFiles` is empty.
- After writing a sample `handbook.json`, `GET /api/tasks/:id/bizflow` returns `exists: true` with screens & gaps, and `PUT /api/tasks/:id/bizflow/gaps/gap-1` persists `resolved: true` and `resolutionNote` across reload.

- [ ] **Step 2: Replace legacy bizflow routes in `src-tauri/src/router.rs` and verify full `cargo test`**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml`
Expected: All lib & `router_smoke` tests PASS with `0` warnings.

---

### Task 3: Frontend Pure Module (`src/lib/bizflowHandbook.ts`) + Delete Obsolete Graph Files

**Files:**
- Delete: `src/lib/bizflow.ts`, `src/lib/bizflowHtmlExport.ts`, `src/lib/components/bizflow/ArchifyCanvas.svelte`, `DetailPanel.svelte`, `ApiErrorMap.svelte`, `RuleMatrix.svelte`, `GapList.svelte`, `NodeFinderModal.svelte`, `StatusPill.svelte`
- Create: `src/lib/bizflowHandbook.ts`
- Create: `tests/fe/bizflowHandbook.test.ts`

**Interfaces:**
- Produces in `src/lib/bizflowHandbook.ts`:
  - Types: `HandbookFieldDirection`, `HandbookEdgeStatus`, `HandbookGapSeverity`, `HandbookGapCategory`, `HandbookGapSource`, `HandbookSource`, `HandbookFieldMapping`, `HandbookActionApi`, `HandbookEdgeCase`, `HandbookDeviation`, `HandbookAction`, `HandbookScreen`, `HandbookGap`, `BusinessHandbook`, `BizflowHandbookResponse`, `HandbookApiLookupRow`, `FilteredHandbookResult`.
  - `filterHandbook(handbook: BusinessHandbook, query: string): FilteredHandbookResult`
  - `flattenHandbookApis(handbook: BusinessHandbook): HandbookApiLookupRow[]`
  - `parseCodeRefLocation(codeRef?: string | null): { file: string; line?: number } | null`
  - `handbookToMarkdown(handbook: BusinessHandbook): string`

- [ ] **Step 1: Write failing FE tests in `tests/fe/bizflowHandbook.test.ts`**

Covers:
- `filterHandbook`: empty query returns all; Vietnamese diacritic-insensitive match (`"xac nhan"` matches `"Xác nhận thanh toán"`); matches API field (`"finalAmt"`), error code (`"EXPIRED_COUPON"`), and gap title/question; multi-token query (`"POST confirm"`).
- `flattenHandbookApis`: flattens and deduplicates APIs across screens/actions, preserving screen/action references and edge cases; empty screens returns `[]`.
- `parseCodeRefLocation`: handles `src/app/a.ts:142`, `@src/app/a.ts#L142-L150`, `src/app/a.ts`, empty/null.
- `handbookToMarkdown`: produces clean Vietnamese Markdown with screens, APIs, fields, edge cases, and gaps (including `Đã chốt` resolution notes).

- [ ] **Step 2: Delete obsolete graph files, implement `src/lib/bizflowHandbook.ts`, and run FE tests**

Run: `export PATH="$HOME/.nvm/versions/node/$(ls "$HOME/.nvm/versions/node" | tail -n 1)/bin:$PATH" && npm --prefix /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs run test`
Expected: All FE tests PASS (note: `BizflowView.svelte` will be rewired in Task 5, so run `npm run test` here and `npm run check` once Tasks 4 & 5 are complete).

---

### Task 4: Build 3 Focused Svelte 5 Components (`HandbookActionDetail`, `HandbookGapsView`, `HandbookApiLookup`)

**Files:**
- Create: `src/lib/components/bizflow/HandbookActionDetail.svelte`
- Create: `src/lib/components/bizflow/HandbookGapsView.svelte`
- Create: `src/lib/components/bizflow/HandbookApiLookup.svelte`

**Interfaces:**
- Consumes: Task 3 types & `parseCodeRefLocation`, `HandbookApiLookupRow`; existing `Button`, `Badge`, `ui.openCodeFile`, `copyText`, `toasts`.
- Produces:
  - `HandbookActionDetail`: props `{ screen: HandbookScreen; action: HandbookAction; hasCodeMap: boolean; onAskAi: (prompt: string, label: string) => void }`.
  - `HandbookGapsView`: props `{ gaps: HandbookGap[]; screens: HandbookScreen[]; savingGapId: string | null; onSaveGap: (gapId: string, resolved: boolean, resolutionNote: string) => Promise<void>; onJumpToAction: (screenId: string, actionId?: string) => void }`.
  - `HandbookApiLookup`: props `{ rows: HandbookApiLookupRow[]; hasCodeMap: boolean; onJumpToAction: (screenId: string, actionId: string) => void }`.

- [ ] **Step 1: Implement all 3 components with LearnHarness flat matte 1px hairline styling**
- Strictly `0 transition-all`, `0` nested ternary operators, `0` `!` non-null assertions, clear everyday Vietnamese copy, timer cleanup on `onDestroy`, empty-state messages when lists are empty.

---

### Task 5: Redesign `BizflowView.svelte`, Rename Tab Labels to `Hiểu nghiệp vụ` & Full Verification Gate

**Files:**
- Modify: `src/lib/stores/tasks.svelte.ts` (replace `runBizflowMap` with `runBizflowSummarize` + `runBizflowMapCode`)
- Modify: `src/lib/views/BizflowView.svelte`
- Modify: `src/lib/components/Sidebar.svelte`, `Header.svelte`, `CommandPalette.svelte`, `AntigravityDrawer.svelte`, `SettingsDialog.svelte`, `src/lib/errorTranslate.ts` (rename `'Sơ đồ nghiệp vụ'` → `'Hiểu nghiệp vụ'`)

**Interfaces:**
- Consumes: Task 2 routes (`GET /bizflow`, `PUT /bizflow/gaps/:gapId`, `POST /bizflow/summarize`, `POST /bizflow/map-code`), Task 3 `bizflowHandbook.ts`, Task 4 3 components.

- [ ] **Step 1: Update `tasks.svelte.ts` and rename visible tab labels to `Hiểu nghiệp vụ`**
- [ ] **Step 2: Rewrite `src/lib/views/BizflowView.svelte`**
  - Top bar: 3 sub-tab pills (`Luồng & Nghiệp vụ`, `Lỗ hổng tài liệu (N)`, `Tra cứu API & Trường`), compact TLNV files chip + `+ Thêm TLNV` (`tasks.addLocalDocPaths('tlnv', paths)`), Feature scope selector, `[ Tóm tắt TLNV ]`, `[ Ghép Code & API ]`, `[ Copy Markdown ]`.
  - Global 5-second instant search bar + `[ Hỏi AI câu này ]` button (sends typed query + matching handbook context + TLNV file refs + scope to Antigravity Chat via `ui.sendToAgentChat`).
  - Clean empty states when no TLNV attached or handbook not generated yet, and 1-line warning if `task.repoPath` is missing.
  - Refresh automatically on `task.bizflowUpdatedAt` and when `task.status` flips out of `'running'`.
- [ ] **Step 3: Run Full Verification Gate**
  ```bash
  export PATH="$HOME/.nvm/versions/node/$(ls "$HOME/.nvm/versions/node" | tail -n 1)/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
  cd /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs
  npm run check
  npm run test
  cargo test --manifest-path src-tauri/Cargo.toml
  grep -rn "transition-all" src --include='*.svelte' | wc -l
  ```
  Expected: `svelte-check` `0 errors and 0 warnings`, all FE tests pass, all Rust lib + `router_smoke` tests pass with `0` warnings, `transition-all` count = `0`, zero references to deleted legacy bizflow files.
