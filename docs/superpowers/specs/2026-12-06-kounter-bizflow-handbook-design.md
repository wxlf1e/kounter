# Kounter #2 "Hiểu nghiệp vụ" — 2-Stage Business Handbook & 5-Second Meeting Lookup

**Date:** 2026-12-06
**Status:** Approved by user
**Target Repo:** `figma-agy-studio-rs` (Kounter desktop app) targeting `viettel-oa-frontend` (Angular 20)

## 1. Intent & Why
Every feature begins with a lengthy Vietnamese Business Requirement Document (TLNV `.docx`/`.md`), followed by AI-assisted Angular 20 FE coding. When collaborating with BE developers and testers during meetings, bug reviews, or flow sign-offs, the developer is repeatedly asked 5 concrete questions:
1. Which API does this UI section/button call?
2. Which request/response field maps to this UI element?
3. What is the business rule / display condition here?
4. What happens if the API returns an error / empty / edge-case payload?
5. Where are the documentation gaps (missing cases, ambiguities) or places where FE code deviates from TLNV?

The previous `Sơ đồ nghiệp vụ` tab required rigid `UC:`/`BR_01:` regex headings and rendered a 44 KB node-link graph (`ArchifyCanvas`) that was hard to read and unusable for 5-second lookups during calls.

## 2. Goals, Non-Goals, and Anti-Goals
### Goals
- **2-stage natural workflow:**
  - **Stage 1 (`Tóm tắt TLNV` — before coding):** Reads attached `.docx`/`.md`/`.txt` TLNV files (any freeform layout, zero `UC:` regex dependency) and distills them into a screen/action handbook + prioritized **Lỗ hổng tài liệu** with 1-click copyable questions for BA/BE.
  - **Stage 2 (`Ghép Code & API` — after coding):** Reads the scoped Angular feature code (grounded by Kounter's offline `bugfix_graph` + `component_inspector` API extraction) and attaches real API endpoints, UI↔API field mapping tables, actual FE error/edge-case handling, clickable `file:line` refs to Code Workbench, and explicit Code-vs-TLNV deviations onto the handbook.
- **5-second instant search during calls:** Single top search bar filters instantly (Vietnamese diacritic-insensitive) across screens, actions, rules, UI labels, API fields, endpoints, error codes, and gaps without waiting for AI. Includes a 1-click **`Hỏi AI câu này`** button sending the typed query + TLNV/handbook + scoped code context to Antigravity Chat.
- **Persistent team decisions (`Đã chốt`):** On each gap in `Lỗ hổng tài liệu`, the user can record a 1-line resolution note (what BA/BE confirmed) and toggle `Đã chốt`; all resolved/annotated gaps MUST survive re-runs of Stage 1 or Stage 2.
- **3 focused sub-views only:** `Luồng & Nghiệp vụ`, `Lỗ hổng tài liệu (N)`, `Tra cứu API & Trường`.
- **Clean declutter:** Rename visible tab label `Sơ đồ nghiệp vụ` → `Hiểu nghiệp vụ` (keeping internal `TabId = 'bizflow'`), delete `ArchifyCanvas` and the legacy graph components/SVG/HTML export clutter, and offer a lightweight 1-click **Copy Markdown** handbook button.

### Non-Goals
- No interactive node-link / swimlane / Mermaid diagram canvas.
- No automatic editing of target repo source files (both Stage 1 and Stage 2 run strictly read-only `mode: "plan"`).
- No integration with external Jira/Confluence/Slack APIs (1-click clipboard copy only).

### Anti-Goals
- Failing to summarize a TLNV document because it does not follow `UC:` / `BR_01:` headings.
- Overwriting or wiping the user's saved `Đã chốt` resolution notes when re-running Stage 1 or Stage 2.
- Modifying any source file in `viettel-oa-frontend` during handbook generation.

## 3. Global Constraints
- Stack: Tauri v2, Rust (`axum` on `127.0.0.1:4789`), Svelte 5, Tailwind v4 flat matte 1px hairline design (`0 transition-all`).
- Concurrency & repo context: Both Stage 1 (`POST /bizflow/summarize`) and Stage 2 (`POST /bizflow/map-code`) run `agy::start_agy_run` in read-only `mode: "plan"`, `persistConversation: false`, using `task.repoPath` (defaulting from `defaultRepoPath`; UI prompts to pick Repo if unset). Never touches `agy.rs` / `acp.rs`.
- All user-facing UI labels, summaries, rules, edge-case descriptions, and BA/BE questions MUST be in clear everyday Vietnamese.
- Verification gates: `npm run check` (`0` errors, `0` warnings), `npm run test` all green, `cargo test` all green (`0` warnings), `shrink-anything` clean, `0` `transition-all`.

## 4. Approaches Considered & Picked
- **Approach A (Picked):** 2-Stage Business Handbook + 5-second instant search + 1-click Ask AI escape hatch. Covers both pre-code TLNV distillation/gap hunting and in-meeting 5-second lookups without graph clutter.
- **Approach B (Rejected):** Mermaid overview diagram + lookup tables below — diagrams still crowd on multi-branch flows and force scrolling between diagram and tables.
- **Approach C (Rejected):** Pure Q&A chat without a compiled handbook — costs 15–25s per question during calls and leaves no structured brief to study beforehand.

## 5. Detailed Design

### 5.1 Data Model (`<taskDir>/bizflow/handbook.json`, `schemaVersion: 2`)
Rust structs (`#[serde(rename_all = "camelCase")]`, `#[serde(default)]`) mirrored in `src/lib/bizflowHandbook.ts`:
- `BusinessHandbook`: `{ schemaVersion: 2, featureName, summary, tlnvSources: [{ name, absPath }], featureScope, summarizedAt?, mappedAt?, repoBranch?, repoHead?, screens: HandbookScreen[], gaps: HandbookGap[] }`
- `HandbookScreen`: `{ id, name, summary, route?, componentFile?, actions: HandbookAction[] }`
- `HandbookAction`: `{ id, name, trigger, codeRef?, rules: string[], apis: HandbookActionApi[], edgeCases: HandbookEdgeCase[], codeDeviations: HandbookDeviation[] }`
- `HandbookActionApi`: `{ method, endpoint, purpose, codeRef?, fields: HandbookFieldMapping[] }`
- `HandbookFieldMapping`: `{ uiLabel, apiField, direction: "request" | "response" | "both", note }`
- `HandbookEdgeCase`: `{ scenario, expectedByTlnv, actualInCode?, status: "tlnv_only" | "ok" | "missing" | "mismatch" }`
- `HandbookDeviation`: `{ description, tlnvSays, codeDoes, codeRef?, severity: "high" | "medium" }`
- `HandbookGap`: `{ id, severity: "high" | "medium", category: "missing_case" | "ambiguous" | "conflict" | "api_mismatch" | "code_deviation", title, detail, screenId?, actionId?, questionForTeam, source: "tlnv" | "code_diff", resolved: bool, resolutionNote: string }`

### 5.2 Backend Endpoints & Engine (`src-tauri/src/bizflow.rs`, `src-tauri/src/router.rs`)
- Storage: `<taskDir>/bizflow/handbook.json` (independent of legacy `bizflow.json`; if only legacy `bizflow.json` exists, `exists: false` cleanly invites Stage 1).
- `GET /api/tasks/:id/bizflow`: returns `{ ok, exists, handbook, tlnvFiles, featureDirs, defaultScope }`.
- `PUT /api/tasks/:id/bizflow/gaps/:gapId`: persists `{ resolved, resolutionNote }`, bumps `bizflowUpdatedAt`, writes task, broadcasts `task-updated`.
- `POST /api/tasks/:id/bizflow/summarize` (Stage 1): requires valid `repoPath` and >=1 `task.tlnvFiles`. Reads TLNV text via `prompts::read_tlnv_source` (UTF-8-safe bounded to 48 KB total + absolute file paths for overflow). Runs `agy::start_agy_run` in `mode: "plan"`, `resetConversation: true`, `persistConversation: false`. On `SUCCESS` + valid ```` ```kounter-handbook ... ``` ```` JSON: clears stale `mappedAt` (since TLNV updated), merges & carries forward ALL prior `resolved` or non-empty `resolutionNote` gaps (both `tlnv` and `code_diff`), stamps `summarizedAt`, saves `handbook.json`, bumps `bizflowUpdatedAt`, broadcasts `task-updated`. On error/cancel/invalid JSON: leaves existing `handbook.json` untouched.
- `POST /api/tasks/:id/bizflow/map-code` (Stage 2): accepts `{ scopeDir? }`. Requires valid `repoPath` and (existing `handbook.json` OR >=1 `task.tlnvFiles`). Injects existing Stage 1 `handbook.json` (or TLNV text if Stage 1 wasn't run yet) + static grounding from `bugfix_graph::build_feature_code_graph` & `component_inspector::inspect_component` (UI texts, events, HTTP calls, DTO fields). Runs `mode: "plan"`. On `SUCCESS` + valid JSON: preserves `summarizedAt` and all `resolved`/`resolutionNote` gaps, stamps `mappedAt`, `repoBranch`, `repoHead`, `featureScope`, saves `handbook.json`, bumps `bizflowUpdatedAt`, broadcasts `task-updated`.
- Remove legacy routes (`bizflow-parse`, `bizflow-map`, `bizflow-preview-prompt`, `bizflow-export`, `bizflow-snippet`, `bizflow-open`, `PUT /bizflow`). Keep existing TLNV file attach flow (`tasks.addLocalDocPaths('tlnv', paths)`).

### 5.3 Frontend Architecture & UI (`BizflowView.svelte`, `bizflowHandbook.ts`, 3 components)
- Delete obsolete files: `src/lib/bizflow.ts`, `src/lib/bizflowHtmlExport.ts`, `src/lib/components/bizflow/{ArchifyCanvas,DetailPanel,ApiErrorMap,RuleMatrix,GapList,NodeFinderModal,StatusPill}.svelte`.
- Create `src/lib/bizflowHandbook.ts` (+ `tests/fe/bizflowHandbook.test.ts`): types + `filterHandbook`, `flattenHandbookApis`, `parseCodeRefLocation`, `handbookToMarkdown`.
- Create 3 components in `src/lib/components/bizflow/`:
  1. `HandbookActionDetail.svelte`: 4 numbered sections (`1. Nghiệp vụ & Điều kiện`, `2. API & Bảng ghép trường`, `3. Xử lý lỗi / rỗng / Edge case`, `4. Lệch giữa Code & TLNV`) + clickable `file:line` (`ui.openCodeFile`) + `Hỏi AI về thao tác này`.
  2. `HandbookGapsView.svelte`: `Chưa chốt / Đã chốt / Tất cả` filter, severity & source badges, jump to screen/action, 1-click `Copy câu hỏi gửi BA / BE`, inline 1-line resolution note + `Đã chốt` toggle (`PUT /bizflow/gaps/:gapId`).
  3. `HandbookApiLookup.svelte`: flat searchable table of all APIs (`Method & Endpoint`, `Màn hình / Thao tác`, `Trường gửi / nhận`, `Xử lý lỗi / Edge case`) with clickable `file:line`.
- Redesign `src/lib/views/BizflowView.svelte`: top bar (3 sub-tabs, TLNV chip + `+ Thêm TLNV`, Feature scope selector, `Tóm tắt TLNV`, `Ghép Code & API`, `Copy Markdown`), 5-second global instant search bar + `Hỏi AI câu này`, clean empty states, and update `tasks.svelte.ts` (`runBizflowSummarize`, `runBizflowMapCode`).
- Rename display label `'Sơ đồ nghiệp vụ'` → `'Hiểu nghiệp vụ'` across `Sidebar.svelte`, `Header.svelte`, `CommandPalette.svelte`, `AntigravityDrawer.svelte`, `errorTranslate.ts`, `SettingsDialog.svelte`.

## 6. Left to the Builder
- Exact Vietnamese prompt wording & defensive JSON normalization edge cases in `bizflow.rs`.
- Exact Tailwind matte spacing/icons matching Kounter's LearnHarness tokens.
- Exact test fixtures for Rust & FE.
