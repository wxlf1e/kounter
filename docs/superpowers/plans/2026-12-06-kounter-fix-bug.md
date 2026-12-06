# Kounter Fix Bug Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Redesign Kounter's Fix Bug workspace so developers can run read-only `Soi FE hay BE` traces (UI → Code → API & field with optional DevTools Network payload), mark `Lỗi BE` bugs separately, receive plain-Vietnamese `AI vừa sửa gì?` briefs after fixes, and inspect offline `API & Trường` in Code Map.

**Architecture:** Extend Kounter's Rust backend (`bugfix.rs`, `router.rs`, `component_inspector.rs`) with `BugTraceResult`, `BugFixBrief`, a read-only `plan`-mode trace endpoint, and 1-hop static API inspection; keep `BugfixView.svelte` clean by extracting pure helpers (`bugfixHelpers.ts`) and two focused Svelte 5 cards (`BugTraceCard.svelte`, `BugFixBriefCard.svelte`).

**Tech Stack:** Rust (`axum`, `serde`, `regex`), Tauri v2, Svelte 5 runes (`$state`, `$derived`, `$effect`), TypeScript, Tailwind v4, `node --test`, `cargo test`.

**Spec:** `docs/superpowers/specs/2026-12-06-kounter-fix-bug-design.md`

## Global Constraints
- Flat matte 1px hairline UI tokens only; `0` occurrences of `transition-all` across `src/**/*.svelte`.
- Existing persisted `bugs.json` files must deserialize without errors (`#[serde(default)]` / `Option` on all new Rust fields) and preserve legacy `title`/`ht`/`mm`/`extraContext`/`rootCause`/`selfTestHint`.
- `POST /api/tasks/:id/bugfix/bugs/:bugId/trace` MUST run Antigravity ACP in read-only `mode: "plan"` and MUST NEVER leave a bug stuck in `tracing`.
- All user-facing labels, trace explanations, handoff templates, and fix briefs MUST be in clear everyday Vietnamese.
- Verification gates: `npm run check` (`0` errors, `0` warnings), `npm run test` (all pass), `cargo test` (all pass, `0` warnings), `shrink-anything` (`0 lines can go now`).
- Note on git commits: `figma-agy-studio-rs` has existing uncommitted user work — stage ONLY the exact files touched by each task if committing, or skip commits if user prefers keeping working tree unstaged.

## Review Focus
1. **Huge multi-byte UTF-8 Network JSON (>24 KB)** pasted from DevTools Network must truncate on a valid UTF-8 char boundary without panicking and preserve the opening payload structure -> pinned in Task 1 (`build_bug_trace_packet_truncates_large_utf8_network_snippet_safely`).
2. **Trace run cancelled, errored, or returning plain prose without JSON** must restore the bug's pre-trace status (`open` or `failed`) rather than sticking in `tracing`, and fall back gracefully -> pinned in Task 1 (`apply_bug_trace_result_restores_status_on_cancel_and_error`, `parse_bug_trace_result_falls_back_when_json_missing`).
3. **Legacy `bugs.json` items** lacking `networkSnippet`/`trace`/`fixBrief` (with `extraContext`, `rootCause`, `selfTestHint`) must deserialize cleanly and still display unified description + `Done`/`Fail` controls -> pinned in Task 1 (`deserializes_legacy_bug_item_without_new_fields`) and Task 4 (`formatBugDescription`, `buildFallbackFixBrief`).
4. **Bugs marked `be_issue`** must be accepted by `POST /status` and excluded from `preview_commit_done_bugs` even if dirty files exist -> pinned in Task 2 (`be_issue_status_is_accepted_and_excluded_from_commit_preview`).
5. **Malformed/truncated JSON, multi-line cURL/fetch snippets, and whitespace-only description edits** must never throw in FE helpers -> pinned in Task 4 (`summarizeNetworkSnippet` and `parseBugDescriptionPatch` edge-case tests).

---

## File Structure
- Modify: `src-tauri/src/bugfix.rs` — `BugTraceResult`, `BugFixBrief`, `BugItem` new fields, trace packet builder + parser + applier, upgraded fix packet + `fix_brief` extraction.
- Modify: `src-tauri/src/router.rs` — `PATCH /bugfix/bugs/:bugId` (`networkSnippet`), `POST /bugfix/bugs/:bugId/status` (`be_issue`), `POST /bugfix/bugs/:bugId/trace` (read-only `plan` run).
- Modify: `src-tauri/src/component_inspector.rs` — 1-hop component/service HTTP API + DTO field extraction in `inspect_component`.
- Modify: `src/lib/types.ts` — TS types matching all new Rust JSON fields (`BugStatus`, `BugTraceResult`, `BugFixBrief`, `ComponentInspectApi`).
- Modify: `src/lib/bugfixHelpers.ts` + `tests/fe/bugfixHelpers.test.ts` — pure formatting, parsing, Network snippet summarization, and fix-brief visibility/fallback helpers.
- Create: `src/lib/components/bugfix/BugTraceCard.svelte` — `Kết quả soi (UI → Code → API)` card.
- Create: `src/lib/components/bugfix/BugFixBriefCard.svelte` — `AI vừa sửa gì?` card with Copy Tester reply, `Đã test OK`, and inline `Vẫn lỗi` feedback.
- Modify: `src/lib/components/bugfix/ComponentInspectorCard.svelte` — add 3rd sub-tab `API & Trường`.
- Modify: `src/lib/views/BugfixView.svelte` — decluttered layout, unified description card, collapsible Network box, `Soi FE hay BE` + `Sửa bug` actions, interactive status dropdown, progressive disclosure.

---

### Task 1: Backend Bug Data Model, Read-Only Trace Engine & Fix Brief Extraction

**Files:**
- Modify: `src-tauri/src/bugfix.rs:35-150`, `src-tauri/src/bugfix.rs:637-1160`, `src-tauri/src/bugfix.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `crate::bugfix_graph::{FeatureCodeGraph, BugCandidateFile}`, `crate::component_inspector::inspect_component`, `crate::acp::PromptImage`.
- Produces (in `crate::bugfix`):
  - `pub struct BugTraceResult` (`verdict`, `verdict_headline`, `ui_location`, `code_path`, `code_file: Option<String>`, `code_line: Option<usize>`, `api_endpoint`, `api_fields`, `explanation: Vec<String>`, `handoff_message`, `network_needed_hint: Option<String>`, `traced_at`) with `#[serde(rename_all = "camelCase")]`.
  - `pub struct BugFixBrief` (`what_changed: Vec<String>`, `local_test_steps: Vec<String>`, `tester_reply: String`, `updated_at: String`) with `#[serde(rename_all = "camelCase")]`.
  - New `#[serde(default)]` fields on `BugItem`: `pub network_snippet: String`, `pub trace: Option<BugTraceResult>`, `pub fix_brief: Option<BugFixBrief>`.
  - `pub fn build_bug_trace_packet(tasks_dir: &Path, task: &Value, repo_root: &Path, ws: &BugfixWorkspace, graph: &FeatureCodeGraph, bug_id: &str) -> Result<(String, Vec<PromptImage>)>`.
  - `pub fn parse_bug_trace_result(response_text: &str, traced_at: &str) -> BugTraceResult`.
  - `pub fn apply_bug_trace_result(tasks_dir: &Path, task: &mut Value, bug_id: &str, run_status: &str, response_text: &str, prev_status: &str) -> Result<()>`.
  - Updated `build_bugfix_packet` (includes `bug.trace` + `bug.network_snippet` and asks for `whatChanged`, `localTestSteps`, `testerReply`).
  - Updated `apply_bugfix_run_results` (populates `bug.fix_brief` with fallback to `root_cause`/`summary`/`self_test_hint`).

- [ ] **Step 1: Write failing Rust unit tests in `src-tauri/src/bugfix.rs`**

Add these 6 unit tests to `#[cfg(test)] mod tests` in `src-tauri/src/bugfix.rs`:
```rust
#[test]
fn deserializes_legacy_bug_item_without_new_fields() {
    let raw = json!({
        "id": "BUG-01",
        "title": "Legacy",
        "ht": "Sai chữ",
        "mm": "Đúng chữ",
        "category": "i18n-text",
        "status": "ready_to_test",
        "extraContext": "Màn thanh toán",
        "attachments": [],
        "candidates": [],
        "matchedNodeIds": [],
        "blastRadiusNodeIds": [],
        "matchedI18nKeys": [],
        "attempts": [],
        "changedFiles": [],
        "failAttachments": [],
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-01T00:00:00Z"
    });
    let item: BugItem = serde_json::from_value(raw).unwrap();
    assert_eq!(item.network_snippet, "");
    assert!(item.trace.is_none());
    assert!(item.fix_brief.is_none());
}

#[test]
fn parse_bug_trace_result_extracts_structured_json_and_need_network() {
    let md = "Kết quả:\n```kounter-bug-trace\n{\"verdict\":\"be\",\"verdictHeadline\":\"API thiếu trường cardPermission\",\"uiLocation\":\"Dropdown Quyền\",\"codePath\":\"filter.ts:84\",\"codeFile\":\"src/app/filter.ts\",\"codeLine\":84,\"apiEndpoint\":\"GET /v1/cards\",\"apiFields\":\"FE đọc data.cardPermission\",\"explanation\":[\"JSON thiếu key\"],\"handoffMessage\":\"Nhờ BE bổ sung cardPermission\"}\n```";
    let res = parse_bug_trace_result(md, "2026-12-06T00:00:00Z");
    assert_eq!(res.verdict, "be");
    assert_eq!(res.code_file.as_deref(), Some("src/app/filter.ts"));
    assert_eq!(res.code_line, Some(84));
    assert_eq!(res.handoff_message, "Nhờ BE bổ sung cardPermission");
}

#[test]
fn parse_bug_trace_result_falls_back_when_json_missing() {
    let res = parse_bug_trace_result("Đang nghi ngờ API GET /v1/cards trả null.", "2026-12-06T00:00:00Z");
    assert_eq!(res.verdict, "need_network");
    assert!(!res.verdict_headline.is_empty());
    assert!(!res.explanation.is_empty());
}

#[test]
fn build_bug_trace_packet_truncates_large_utf8_network_snippet_safely() {
    // Construct a BugItem with a >30KB Vietnamese UTF-8 JSON network_snippet and verify packet builds without panic,
    // enforces read-only rule, and truncates snippet under 26_000 bytes cleanly.
}

#[test]
fn apply_bug_trace_result_restores_status_on_cancel_and_error() {
    // Save workspace with BUG-01 in status "tracing", call apply_bug_trace_result with "CANCELLED" and prev_status "failed" -> restores "failed" without overwriting trace.
    // Call with "SUCCESS" and valid kounter-bug-trace JSON + prev_status "open" -> restores "open" and saves bug.trace.
}

#[test]
fn apply_bugfix_run_results_populates_fix_brief_and_legacy_fallback() {
    // Verify kounter-bug-result with whatChanged/localTestSteps/testerReply populates bug.fix_brief,
    // and older result with only rootCause/summary/selfTestHint synthesizes a non-empty bug.fix_brief.
}
```

- [ ] **Step 2: Run targeted Rust tests to verify they fail**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml --lib bugfix::tests`
Expected: FAIL (missing `BugTraceResult`, `BugFixBrief`, `parse_bug_trace_result`, `apply_bug_trace_result`, `build_bug_trace_packet`).

- [ ] **Step 3: Implement structs, trace packet/parser/applier, and fix-brief extraction in `src-tauri/src/bugfix.rs`**

- Add `RE_TRACE_BLOCK` matching fenced ```` ```kounter-bug-trace ... ``` ```` (and fallback ```` ```json ... ``` ```` containing `"verdict"`).
- Add `BugTraceResult`, `BugFixBrief`, and the 3 `#[serde(default)]` fields on `BugItem`.
- Implement `truncate_utf8_bytes(s: &str, max_bytes: usize) -> String` using `is_char_boundary` so 24 KB clipping never panics on Vietnamese characters.
- Implement `build_bug_trace_packet`: injects bug text/category, bounded `network_snippet`, `bugfix_graph` candidate files & `vi.json` keys, and HTTP endpoints in scope; strictly forbids editing files; asks for `kounter-bug-trace` JSON in everyday Vietnamese.
- Implement `parse_bug_trace_result` & `apply_bug_trace_result` (restoring `prev_status` cleanly on `SUCCESS`, `CANCELLED`, or error; normalizing unknown verdict strings to `"need_network"`).
- Update `build_bugfix_packet` to include `bug.trace` & bounded `bug.network_snippet` when present, and request `whatChanged`, `localTestSteps`, `testerReply` in `kounter-bug-result`.
- Extend `AgentBugOutcome` and `apply_bugfix_run_results` to populate `bug.fix_brief` (falling back to `[summary, root_cause]` + `[self_test_hint]` if AI only emitted legacy keys).
- Update `sync_task_bugfix_summary` to track `beIssueCount` alongside existing counters.

- [ ] **Step 4: Run Rust unit tests to verify they pass**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml --lib bugfix::tests`
Expected: PASS (`0` warnings).

---

### Task 2: Backend Routes for Read-Only Trace, Network Snippet Patch & `be_issue` Status

**Files:**
- Modify: `src-tauri/src/router.rs:3869-4031`
- Modify: `src-tauri/src/bugfix.rs:1157-1253` (`preview_commit_done_bugs` — confirm `be_issue` never blocks commits)
- Test: `src-tauri/src/bugfix.rs` (`be_issue_status_is_accepted_and_excluded_from_commit_preview`) and `src-tauri/tests/router_smoke.rs`

**Interfaces:**
- Consumes: Task 1's `build_bug_trace_packet`, `apply_bug_trace_result`, `BugItem.network_snippet`, `BugItem.trace`.
- Produces (HTTP routes under `/api/tasks/:id`):
  - `PATCH /bugfix/bugs/:bugId` accepts optional `networkSnippet: string` and `clearTrace: boolean`.
  - `POST /bugfix/bugs/:bugId/status` accepts `"open" | "ready_to_test" | "done" | "failed" | "be_issue"`.
  - `POST /bugfix/bugs/:bugId/trace` launches read-only `mode: "plan"` ACP run (`persistConversation: false`), sets `bug.status = "tracing"`, returns `{ ok: true, runId, workspace }`, and invokes `apply_bug_trace_result` in `on_close`.

- [ ] **Step 1: Write failing test for `be_issue` exclusion in `preview_commit_done_bugs` + route validation**

Add `be_issue_status_is_accepted_and_excluded_from_commit_preview` in `src-tauri/src/bugfix.rs` verifying that a bug with `status == "be_issue"` sharing a dirty file does NOT appear in `overlapping_files` blocking a `done` bug commit, and add a `router_smoke.rs` test hitting `PATCH /bugfix/bugs/:id` (`networkSnippet`) and `POST /bugfix/bugs/:id/status` (`be_issue`).

- [ ] **Step 2: Run tests to verify they fail**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml be_issue`
Expected: FAIL (`Trang thai bug khong hop le: be_issue`).

- [ ] **Step 3: Implement route extensions in `src-tauri/src/router.rs` and `be_issue` check in `bugfix.rs`**

- In `PATCH /bugfix/bugs/:bugId` (`router.rs:3869`): handle `body.get("networkSnippet").and_then(Value::as_str)` and `body.get("clearTrace").and_then(Value::as_bool)`.
- In `POST /bugfix/bugs/:bugId/status` (`router.rs:3960`): allow `"be_issue"` in the status match arm.
- Add `if method == "POST" && tail == "/trace"` inside the `/bugfix/bugs/` block:
  - Validate `repo_path` exists and bug exists.
  - Record `prev_status = if bug.status == "tracing" { "open" } else { bug.status }` before setting `bug.status = "tracing"`.
  - Call `build_bug_trace_packet`, save workspace, broadcast `task-updated`.
  - Launch `agy::start_agy_run` with `mode: "plan"`, `persistConversation: false`, `resetConversation: true`, `images`, and `on_close` calling `apply_bug_trace_result(&hook_td, t_ref, &hook_bid, &run_status, &resp_txt, &prev_status)` + `write_task` + `broadcast("task-updated", ...)`.
- Confirm `preview_commit_done_bugs` only treats `failed | ready_to_test | fixing` as blocking overlaps (explicitly ignoring `be_issue`).

- [ ] **Step 4: Run Rust lib + router smoke tests**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml`
Expected: All lib & `router_smoke` tests PASS, `0` warnings.

---

### Task 3: Offline Component Inspector `API & Trường` Extraction

**Files:**
- Modify: `src-tauri/src/component_inspector.rs:1-480`
- Test: `src-tauri/src/component_inspector.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `FeatureCodeGraph` (`nodes`, `edges`, `all_scoped_files`).
- Produces: Extends `inspect_component(&Path, &FeatureCodeGraph, &str) -> Result<Value>` JSON output with:
  - `"apis": Vec<{ method: string, url: string, serviceName: string, serviceFile: string, serviceLine: number, responseType: string, fields: string[] }>`

- [ ] **Step 1: Write failing Rust test in `src-tauri/src/component_inspector.rs`**

Add `inspects_component_injected_service_apis_and_dto_fields`:
- Creates a temp Angular feature with `payment-info.ts` injecting `PaymentService` (`private paymentService = inject(PaymentService)`), `payment.service.ts` calling `this.http.get<PaymentResp>('/api/v1/payment/info')` and `this.http.post('/api/v1/payment/submit', body)`, plus `export interface PaymentResp { totalAmount: number; cardPermission: string; status: string; }`.
- Asserts `res["apis"]` has 2 entries:
  - `GET /api/v1/payment/info` with `serviceName == "PaymentService"`, `responseType == "PaymentResp"`, and `fields` containing `"totalAmount"`, `"cardPermission"`, `"status"`.
  - `POST /api/v1/payment/submit` with `serviceLine > 0`.
- Also verifies existing `inspects_component_texts_and_actions` returns `"apis": []`.

- [ ] **Step 2: Run test to verify it fails**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml --lib component_inspector::tests`
Expected: FAIL (`apis` key missing / test fails).

- [ ] **Step 3: Implement `extract_component_apis` in `src-tauri/src/component_inspector.rs`**

- Collect candidate TS files: the component's own `.ts` file + 1-hop `injects` / `imports` service/store nodes from `graph.edges` (`e.from == node.id`).
- Scan each file line-by-line for HTTP calls (`.get`, `.post`, `.put`, `.patch`, `.delete` with optional generic `<ResponseType>` and string/template URL).
- When `responseType` is a named interface/type (unwrap `ApiResponse<T>` / `BaseResponse<T>` / `T[]` cleanly), search scoped `.ts` files in `graph.all_scoped_files` for `interface <Name>` / `type <Name> = {` and extract up to 16 property names.
- Deduplicate by `(method, url, serviceFile, serviceLine)` and include `"apis": apis` in `inspect_component`'s return JSON.

- [ ] **Step 4: Run tests to verify they pass**

Run: `export PATH="$HOME/.cargo/bin:$PATH" && cargo test --manifest-path /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src-tauri/Cargo.toml --lib component_inspector::tests`
Expected: PASS (`0` warnings).

---

### Task 4: Frontend Types & Pure Bugfix Helpers

**Files:**
- Modify: `src/lib/types.ts:1380-1645`
- Modify: `src/lib/bugfixHelpers.ts`
- Modify: `tests/fe/bugfixHelpers.test.ts`

**Interfaces:**
- Produces in `src/lib/types.ts`:
  - `BugStatus = 'open' | 'tracing' | 'fixing' | 'ready_to_test' | 'done' | 'failed' | 'be_issue' | 'committed'`
  - `BugTraceVerdict = 'fe' | 'be' | 'need_network' | 'mixed'`
  - `BugTraceResult`, `BugFixBrief`, `ComponentInspectApi`
  - Extended `BugItem` (`networkSnippet?: string`, `trace?: BugTraceResult | null`, `fixBrief?: BugFixBrief | null`) and `ComponentInspectResponse` (`apis: ComponentInspectApi[]`).
- Produces in `src/lib/bugfixHelpers.ts`:
  - `formatBugDescription(bug: Pick<BugItem, 'title' | 'ht' | 'mm' | 'extraContext'>): string`
  - `parseBugDescriptionPatch(raw: string): { title: string; ht: string; mm: string; extraContext: string }`
  - `summarizeNetworkSnippet(raw: string): { kind: 'empty' | 'json' | 'curl' | 'text'; label: string }`
  - `shouldShowFixBriefCard(bug: Pick<BugItem, 'fixBrief' | 'changedFiles' | 'status'>): boolean`
  - `buildFallbackFixBrief(bug: Pick<BugItem, 'fixBrief' | 'rootCause' | 'selfTestHint' | 'attempts'>): BugFixBrief | null`

- [ ] **Step 1: Write failing FE tests in `tests/fe/bugfixHelpers.test.ts`**

Add tests covering:
- `formatBugDescription` merging `ht` + `mm` + legacy `extraContext`, and returning plain `ht` when `mm` is empty.
- `parseBugDescriptionPatch` round-tripping `HT: ...\nMM: ...`, handling freeform multiline text without prefixes, auto-deriving `title` (<= 90 chars), and handling empty/whitespace-only strings safely.
- `summarizeNetworkSnippet` for empty string, valid JSON object (`JSON · N trường`), JSON array (`JSON · N phần tử`), DevTools `curl 'https://...'` / `fetch("...")`, and malformed truncated JSON (falls back to `text` without throwing).
- `shouldShowFixBriefCard` returning `false` on fresh `open` / `be_issue` bug and `true` on `ready_to_test` / `done` / `failed` or when `fixBrief` or `changedFiles` present.
- `buildFallbackFixBrief` returning `bug.fixBrief` when present, synthesizing readable Vietnamese fallback from legacy `rootCause` / `selfTestHint`, and returning `null` when nothing exists.

- [ ] **Step 2: Run FE tests to verify they fail**

Run: `export PATH="$HOME/.nvm/versions/node/$(ls "$HOME/.nvm/versions/node" | tail -n 1)/bin:$PATH" && npm --prefix /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs run test`
Expected: FAIL (exported helpers not defined).

- [ ] **Step 3: Add types in `src/lib/types.ts` and implement pure helpers in `src/lib/bugfixHelpers.ts`**

Implement all 5 helpers cleanly (avoid nested ternaries, handle empty arrays/strings, zero non-null assertions).

- [ ] **Step 4: Run FE tests & type-check**

Run: `export PATH="$HOME/.nvm/versions/node/$(ls "$HOME/.nvm/versions/node" | tail -n 1)/bin:$PATH" && npm --prefix /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs run test && npm --prefix /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs run check`
Expected: All FE tests PASS, `0 errors and 0 warnings`.

---

### Task 5: New Focused UI Cards (`BugTraceCard`, `BugFixBriefCard`, `ComponentInspectorCard`)

**Files:**
- Create: `src/lib/components/bugfix/BugTraceCard.svelte`
- Create: `src/lib/components/bugfix/BugFixBriefCard.svelte`
- Modify: `src/lib/components/bugfix/ComponentInspectorCard.svelte`

**Interfaces:**
- Consumes: Task 4 types (`BugItem`, `BugTraceResult`, `BugFixBrief`, `ComponentInspectApi`) & `buildFallbackFixBrief`; existing `Button`, `Badge`, `ui.openCodeFile`, `ui.sendToAgentChat`, `toasts`.
- Produces:
  - `BugTraceCard` props: `{ bug: BugItem; busy: boolean; onMarkBe: () => void; onReopen: () => void; onFixFromTrace: () => void; onFocusNetwork: () => void }`.
  - `BugFixBriefCard` props: `{ bug: BugItem; busy: boolean; onMarkDone: () => void; onSubmitFail: (note: string, images: { mimeType: string; base64: string; label: string }[]) => Promise<void>; onRefix: () => void }`.
  - `ComponentInspectorCard`: adds `'apis'` sub-tab (`API & Trường`) alongside `'texts'` and `'actions'`.

- [ ] **Step 1: Create `src/lib/components/bugfix/BugTraceCard.svelte`**

- When `bug.status === 'tracing'`: compact matte loading row (`Đang soi luồng UI → Code → API (chỉ đọc, không sửa file)…`).
- When `bug.trace` exists:
  - Header verdict badge (`Lỗi FE` / `Lỗi BE` / `Cần JSON Network` / `Cả FE & BE`) + `verdictHeadline`.
  - 3-row lineage grid (`UI`, `Code FE` clickable to `ui.openCodeFile(trace.codeFile, trace.codeLine)`, `API & Trường`).
  - Optional 2–3 short explanation bullets.
  - When `verdict === 'need_network'`: highlighted hint showing `networkNeededHint` + 1-click button **`Dán JSON Network ngay`** (`onFocusNetwork`).
  - Contextual action footer:
    - `be` / `mixed`: `[ Copy báo BE / Tester ]` (copies `handoffMessage` + toast) + `[ Đánh dấu Lỗi BE ]` (or `[ Mở lại để sửa FE ]` when `bug.status === 'be_issue'`).
    - `fe` / `mixed`: `[ Sửa luôn theo phân tích này ]` (`onFixFromTrace`, disabled when `busy`).
- Zero `transition-all`.

- [ ] **Step 2: Create `src/lib/components/bugfix/BugFixBriefCard.svelte`**

- Resolves `brief = buildFallbackFixBrief(bug)`.
- Displays plain-Vietnamese `Nguyên nhân & đã sửa` bullets + `Test nhanh trên local` numbered steps (or a clean 1-line note when AI changed files without a summary).
- Footer:
  - `[ Copy báo Tester ]` (copies `brief.testerReply` when non-empty).
  - `[ Đã test OK ]` (when `bug.status !== 'done' && bug.status !== 'committed'`).
  - `[ Vẫn lỗi ]` toggle opening an inline fail-note textarea + Ctrl+V fail screenshot strip + `[ Lưu & Sửa lại ]` button calling `onSubmitFail` / `onRefix`.
- Zero `transition-all`.

- [ ] **Step 3: Add `API & Trường` sub-tab to `src/lib/components/bugfix/ComponentInspectorCard.svelte`**

- Extend `subTab` union to `'texts' | 'actions' | 'apis'`.
- Render 3rd sub-tab pill `API & Trường ({info.apis.length})`.
- Each row shows HTTP method badge (`GET`/`POST`/`PUT`/`PATCH`/`DELETE`), URL, `serviceName`, up to 8 extracted field pills (`+N` if more), 1-click open `serviceFile:serviceLine`, and 1-click ask AI in chat.

- [ ] **Step 4: Run `svelte-check` & `transition-all` hygiene check**

Run: `export PATH="$HOME/.nvm/versions/node/$(ls "$HOME/.nvm/versions/node" | tail -n 1)/bin:$PATH" && npm --prefix /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs run check && grep -rn "transition-all" /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/src --include='*.svelte' | wc -l`
Expected: `0 errors and 0 warnings`, `0` `transition-all`.

---

### Task 6: Redesign `BugfixView.svelte` + Full End-to-End Verification Gate

**Files:**
- Modify: `src/lib/views/BugfixView.svelte`

**Interfaces:**
- Consumes: Task 2 routes (`POST /bugfix/bugs/:bugId/trace`, `PATCH /bugfix/bugs/:bugId` with `networkSnippet`, `POST /bugfix/bugs/:bugId/status` with `be_issue`), Task 4 helpers, Task 5 `BugTraceCard` & `BugFixBriefCard`, existing `BugInlineDiffCard`, `BugCommitDialog`, `FeatureGraphCanvas`.

- [ ] **Step 1: Refactor `BugfixView.svelte` to the approved progressive-disclosure design**

- **Top bar:** `[ Danh sách bug | Bản đồ ]`, Feature scope selector, `[ Commit đã xong (N) ]` (only when `doneBugs.length > 0`).
- **Left queue:**
  - Status filters: `Tất cả`, `Chờ`, `Lỗi BE`, `Cần test`, `Xong`, plus conditional `Vẫn lỗi` (when `counts.failed > 0`) and `Đã commit` (when `counts.committed > 0`).
  - Compact bug cards (checkbox, ID, 1-line summary, status badge, category badge, delete on hover). Remove left-pane inline `Done`/`Fail` strips, left-pane fail drawer, sticky left Fix footer, and permanent conflict banner.
  - Keep full-width dashed `+ Thêm bug` button directly below the list opening the freeform quick-paste composer.
- **Right detail pane:**
  1. Header row: `BUG-XX`, **`Nhóm lỗi`** dropdown, interactive status dropdown (`Chờ sửa` · `Lỗi BE` · `Cần test` · `Đã xong` · `Vẫn lỗi`, disabled while `tracing`/`fixing`/`committed`), compact icon buttons for **`Xem trên Bản đồ`**, **`Hỏi Chat`**, and Delete.
  2. Unified Input card:
     - Single auto-resizing description textarea hydrated via `formatBugDescription` and debounced auto-saved via `parseBugDescriptionPatch` (no separate Title box, no Figma screen dropdown).
     - Inline screenshot strip with Ctrl+V paste + `+ Ảnh`.
     - Collapsible 1-line toggle **`+ Dán JSON / cURL từ Network`** (auto-expanded when `networkSnippet` is non-empty or when user clicks `Dán JSON Network ngay` from `BugTraceCard`); shows compact `summarizeNetworkSnippet` chip + Clear button and debounced auto-save to `PATCH /bugfix/bugs/:bugId`.
  3. Primary action row:
     - **`Soi FE hay BE`** (`POST /bugfix/bugs/:bugId/trace`) + **`Sửa bug`** (`POST /bugfix/run` for selected bug).
     - When `checkedBugIds.length > 1` (excluding `be_issue` & `committed`), show contextual **`Sửa N bug đã chọn`** button (and a 1-line inline overlap warning ONLY if `conflicts.conflicts` matches the checked set).
  4. Progressive disclosure cards (only rendered when relevant):
     - `BugTraceCard` (when `bug.status === 'tracing' || bug.trace`)
     - `BugFixBriefCard` (when `shouldShowFixBriefCard(bug)`)
     - `BugInlineDiffCard` (when `bug.changedFiles.length > 0`)

- [ ] **Step 2: Run full verification gate (FE check, FE tests, Rust tests, dead code scan, matte CSS check)**

Run:
```bash
export PATH="$HOME/.nvm/versions/node/$(ls "$HOME/.nvm/versions/node" | tail -n 1)/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
cd /Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs
npm run check
npm run test
cargo test --manifest-path src-tauri/Cargo.toml
grep -rn "transition-all" src --include='*.svelte' | wc -l
```
Expected:
- `svelte-check`: `0 errors and 0 warnings`
- `npm run test`: all tests PASS
- `cargo test`: all lib + `router_smoke` tests PASS, `0` warnings
- `transition-all` count: `0`

- [ ] **Step 3: Run `shrink-anything` check for dead code introduced during `BugfixView.svelte` cleanup**

Verify zero unused imports, dead helper functions, or orphaned state in `BugfixView.svelte` and new components (`0 lines can go now`).
