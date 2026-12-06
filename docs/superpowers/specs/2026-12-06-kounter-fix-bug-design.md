# Kounter Fix Bug Redesign — Trace FE/BE & Comprehension-First Fixing

**Date:** 2026-12-06
**Status:** Approved by user
**Target Repo:** `figma-agy-studio-rs` (Kounter desktop app) targeting `viettel-oa-frontend` (Angular 20)

## 1. Intent & Why
When developing Angular 20 features with AI, the developer faces two recurring blind spots every day when testers report bugs:
1. **Pre-fix blind spot (Trace & FE vs BE):** Testers send UI bugs directly to FE without knowing whether the cause is FE or BE. Because AI wrote the UI/service code, the dev does not know which UI element binds to which TS variable, API endpoint, or JSON field — making it hard to tell whether FE mapped it wrong or BE returned a missing/invalid field.
2. **Post-fix blind spot (Comprehension):** After AI edits files, the dev does not clearly understand what changed, why it fixed the bug, or how to explain it to testers or BE devs.

Real-world runtime workflow: the dev runs the Angular app locally in Chrome and inspects the **Network** tab in Chrome DevTools.

## 2. Goals, Non-Goals, and Anti-Goals
### Goals
- **Zero-friction bug intake:** One freeform paste box for 1 or 10 tester messages + Ctrl+V screenshots, removing Jira-form friction.
- **Read-only `Soi FE hay BE` trace:** Never edits files; traces `UI -> Code FE -> API & field`, returns a clear verdict (`fe` | `be` | `need_network` | `mixed`), and provides a 1-click copyable Vietnamese evidence message for BE/Tester.
- **Optional Network payload input:** Collapsed by default to a single compact trigger (`+ Dán JSON / cURL từ Network`) so pure UI bugs stay uncluttered; expands when populated or pasted into.
- **Dedicated `be_issue` ("Lỗi BE") lifecycle status:** Completely isolated from FE fix runs and selective Git commits, with manual switching available via a compact header status dropdown.
- **Plain-Vietnamese post-fix brief (`AI vừa sửa gì?`):** 2–3 everyday-language before→after bullets, 1–2 concrete localhost test steps, and 1-click Copy reply for Tester, placed directly above the existing collapsed `BugInlineDiffCard` (diff + safe per-bug revert).
- **Keep `Bản đồ` (Code Map) and `Nhóm lỗi` dropdown:** Add an offline `API & Trường` sub-tab to `ComponentInspectorCard` alongside `Chữ UI` and `Nút & Sự kiện`.

### Non-Goals
- No Chrome CDP live browser attach or automatic DevTools scraping.
- No Jira/Slack API integrations (1-click clipboard copy is intentional).
- No redesign of other Kounter tabs (`Bizflow`, `VDI`, `Inputs`, etc. — handled in separate specs).

### Anti-Goals
- Feeling like a Jira ticket form (separate mandatory Title / Figma screen / HT / MM boxes cluttering the detail pane).
- `Soi FE hay BE` modifying any file in the target repository.
- Rendering empty Trace or Fix Brief cards before data exists.
- Dumping stacktraces or opaque developer jargon into `AI vừa sửa gì?`.

## 3. Global Constraints
- Stack: Tauri v2, Rust (`axum` on `127.0.0.1:4789`), Svelte 5, Tailwind v4 flat matte 1px hairline design (`0 transition-all`).
- Backward compatibility: Existing `bugs.json` files must deserialize cleanly (`#[serde(default)]` / `Option` on all new fields) and preserve legacy `title`, `ht`, `mm`, `extraContext`, `rootCause`, and `selfTestHint`.
- Concurrency: Respect single-active Antigravity ACP run per Feature (`task.status === 'running'`).
- Quality gates: `npm run check` (`0` errors and `0` warnings), `npm run test` all green, `cargo test` all green (`0` warnings), `shrink-anything` clean (`0 lines can go now`), `0` `transition-all` occurrences.
- Language: All user-facing UI labels, trace explanations, handoff messages, and fix briefs in clear, everyday Vietnamese.

## 4. Approaches Considered & Picked
- **Approach A (Picked):** Two explicit actions — read-only `Soi FE hay BE` (`mode: "plan"`) and `Sửa bug` (with plain-Vietnamese fix brief), silently grounded by Kounter's deterministic Rust `bugfix_graph` + `component_inspector`. Gives full control before editing code on ambiguous FE/BE bugs while keeping 1-click direct fixing for obvious UI bugs.
- **Approach B (Rejected):** Single auto-deciding `Xử lý` button — fewer clicks, but risks misclassifying borderline FE/BE bugs and editing code before user sign-off.
- **Approach C (Rejected):** Offline-only static DTO-vs-JSON diff — instant and free, but only ~60–70% accurate through Angular mappers/stores/pipes and cannot produce plain-Vietnamese post-fix explanations.

## 5. Detailed Design

### 5.1 Data Model & Lifecycle (`src-tauri/src/bugfix.rs`, `src/lib/types.ts`)
- `BugStatus`: `'open' | 'tracing' | 'fixing' | 'ready_to_test' | 'done' | 'failed' | 'be_issue' | 'committed'`.
  - `tracing`: transient status while `Soi FE hay BE` runs; restores previous status (`open` or `failed`) on completion, cancel, or error — never stays stuck.
  - `be_issue` ("Lỗi BE"): excluded from FE batch fixing and selective commit candidates/blockers; can be manually toggled from the header status dropdown or from `Kết quả soi`.
- New fields on `BugItem`:
  - `network_snippet: String` (`networkSnippet`, default empty).
  - `trace: Option<BugTraceResult>`:
    - `verdict: String` (`"fe" | "be" | "need_network" | "mixed"`)
    - `verdict_headline: String`
    - `ui_location: String`
    - `code_path: String`
    - `code_file: Option<String>`
    - `code_line: Option<usize>`
    - `api_endpoint: String`
    - `api_fields: String`
    - `explanation: Vec<String>`
    - `handoff_message: String`
    - `network_needed_hint: Option<String>`
    - `traced_at: String`
  - `fix_brief: Option<BugFixBrief>`:
    - `what_changed: Vec<String>`
    - `local_test_steps: Vec<String>`
    - `tester_reply: String`
    - `updated_at: String`
- Unified description persistence (our call, approved):
  - Hydrate unified textarea from `ht` / `mm` / `extraContext` (`HT: ...\nMM: ...` when both present, appending `extraContext` if non-empty).
  - On debounced save, re-parse `HT:` / `MM:` lines back into `ht` / `mm` (or store freeform text in `ht` with empty `mm`), clear merged `extraContext`, and auto-derive `title` from the first non-empty line (max 90 chars). Preserves commit-message generation, graph localization, and regression invariants.

### 5.2 Read-Only Trace Endpoint (`POST /api/tasks/:id/bugfix/bugs/:bugId/trace`)
- Runs `agy::start_agy_run` in read-only `mode: "plan"`, `persistConversation: false`.
- Prompt packet includes: bug text + category + attached screenshots (ACP `PromptImage`) + optional `network_snippet` (UTF-8-safe bounded to 24 KB) + static grounding from `bugfix_graph` & `component_inspector`.
- Strictly forbids file edits; requests fenced `kounter-bug-trace` JSON block. If `network_snippet` is missing and live API response is needed, returns `verdict: "need_network"` with `networkNeededHint` naming the endpoint to inspect in DevTools Network.
- `on_close` hook parses `kounter-bug-trace` into `bug.trace` (with prose fallback if JSON missing) and restores pre-trace `bug.status`.

### 5.3 Fix Run Upgrade (`POST /api/tasks/:id/bugfix/run`)
- `build_bugfix_packet` injects existing `bug.trace` and `bug.network_snippet` so AI reuses trace findings.
- Extends `kounter-bug-result` schema with `whatChanged`, `localTestSteps`, `testerReply` (parsed into `bug.fix_brief` with fallback to `rootCause` / `summary` / `selfTestHint`).

### 5.4 Offline Component Inspector `API & Trường` Tab (`component_inspector.rs`, `ComponentInspectorCard.svelte`)
- Extend `POST /api/tasks/:id/bugfix/graph/inspect` with `apis: Vec<ComponentInspectApi>` (`method`, `url`, `serviceName`, `serviceFile`, `serviceLine`, `responseType`, `fields`) extracted from component `.ts` and 1-hop injected services/stores in `FeatureCodeGraph`.
- Display as 3rd compact sub-tab `API & Trường` inside `ComponentInspectorCard.svelte`.

### 5.5 UI Layout & Progressive Disclosure (`BugfixView.svelte`)
- Top bar: `[ Danh sách bug | Bản đồ ]`, Feature scope selector, `[ Commit đã xong (N) ]` (only when `done > 0`).
- Left queue: status filters (`Tất cả`, `Chờ`, `Lỗi BE`, `Cần test`, `Xong`, plus conditional `Vẫn lỗi` / `Đã commit`), compact bug cards, dashed `+ Thêm bug` button below list opening quick freeform paste box. Remove left-pane inline Done/Fail strips, fail drawer, and sticky Fix footer.
- Right detail pane:
  1. Header: `BUG-XX`, `Nhóm lỗi` dropdown, interactive status dropdown (`Chờ sửa` / `Lỗi BE` / `Cần test` / `Đã xong` / `Vẫn lỗi`), compact `Xem trên Bản đồ`, `Hỏi Chat`, and Delete buttons.
  2. Input card: single unified description textarea (debounced auto-save), inline screenshot strip (Ctrl+V), collapsible `+ Dán JSON / cURL từ Network` toggle (auto-expanded when populated, with compact summary badge).
  3. Primary action row: `[ Soi FE hay BE ]` and `[ Sửa bug ]` (plus contextual `[ Sửa N bug đã chọn ]` with inline 1-line overlap warning only when selected bugs share files).
  4. `BugTraceCard` (hidden until traced/tracing).
  5. `BugFixBriefCard` (hidden until `fixBrief` exists, `changedFiles.length > 0`, or status is `ready_to_test` / `done` / `failed`, with legacy fallback so OK/Fail + fail-note re-fix always work).
  6. `BugInlineDiffCard` (hidden when `changedFiles.length === 0`).

## 6. Left to the Builder
- Static regex/heuristic details for extracting DTO interface field names in `component_inspector.rs`.
- Exact Tailwind spacing/icons conforming to existing LearnHarness matte tokens.
- Exact test fixtures and Vietnamese prompt prose polish (preserving JSON schemas and non-jargon tone).
