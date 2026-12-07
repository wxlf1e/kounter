# Bizflow 3-Source Overview (TLNV + API Docs `.md`/`.pdf` + Figma) + Connection Map

**Date:** 2026-12-07
**Status:** Approved

## 1. Goal & Scope
Upgrade Kounter's **Hiểu nghiệp vụ** (`Bizflow`) to combine **3 input sources** — **TLNV** (`.md/.txt/.docx/.pdf`), **API Documentation** (`.md/.pdf`, plus `.txt/.docx/.json/.yaml/.yml` shared via `task.apiFiles` & `task.apiNote`), and **Figma screens** already imported on the Feature (`task.screens`: `design-summary.md`, `displayCondition`, `notes`, `routeHint`, `reference.png`) — so users get a holistic pre-code picture before Stage 2 (`Ghép Code FE`):
- Which APIs run on screen load (`phase: "on_load"`) vs user action (`phase: "user_action"`).
- UI display logic defined in TLNV mapped onto Figma screens (`figmaScreenNames`, `uiDisplayRules`).
- Exact data-to-UI mapping (`fields[].uiTarget`) and BE response handling (`responseBehaviors[]`: condition → uiHandling + Stage 2 verification status).
- 3-way ambiguity/mismatch detection (`tlnv`, `api_vs_tlnv`, `figma_vs_tlnv`, `api_vs_figma`, plus Stage 2 `code_diff`).
- A new Mermaid diagram mode **`connection`** (`Liên kết UI ↔ API ↔ BE`) in `HandbookVisualizeView.svelte` drawing `Màn hình (Figma) → Vào màn / Thao tác → API → Ghép vùng UI → Nhánh xử lý phản hồi BE → Cờ mơ hồ/lệch`.

## 2. Backend Design (Rust)
- **`src-tauri/src/prompts.rs`**:
  - `DocReadResult { Text(String), ScannedEmpty, Unreadable }`.
  - `extract_pdf_as_text(path)` using macOS built-in `PDFKit` via `osascript -l JavaScript` (capped at 200 pages, UTF-8 stdout) and `pdftotext` fallback on non-macOS.
  - `read_doc_source(p, allow_structured_api)` for TLNV & API files, updating `read_tlnv_source` and `compile_tlnv_digest` to support `.pdf`.
- **`src-tauri/src/bizflow.rs` & `src-tauri/src/router.rs`**:
  - Backward-compatible schema additions (`apiSources`, `figmaScreens`, `figmaScreenNames`, `uiDisplayRules`, `phase`, `uiTarget`, `responseBehaviors`, 5-way `gaps[].source`).
  - `load_response` returns `apiFiles`, `apiNote`, and `figmaScreens`.
  - `build_summarize_prompt(tasks_dir, task, include_figma)` combines TLNV (36 KB budget), API (36 KB budget), and Figma UI Manifest (16 KB budget, prioritizing included primary screens while indexing all remaining frames).
  - `build_map_code_prompt` and `apply_map_code_result` preserve Stage 1 fields and verify `responseBehaviors[].actualInCode` / `status`.
  - `extract_relevant_handbook_context` includes `[Vào màn]`, `ui_display_rules`, `ui_target`, and `response_behaviors` in Fix Bug packets.

## 3. Frontend Design (Svelte 5 + TypeScript)
- **`src/lib/bizflowHandbook.ts`**: backward-compatible optional fields, search indexing, `flattenHandbookApis`, and `handbookToMarkdown` updates.
- **`src/lib/bizflowDiagram.ts`**: new `'connection'` (`flowchart LR`) diagram generator with feature overview mode and full screen/action detail mode.
- **`src/lib/views/BizflowView.svelte` & `src/lib/views/InputsView.svelte`**: shared `apiFiles` chip bar + `.pdf` file filters, `Figma (N màn)` toggle, remove-doc action, and unified `Tổng hợp TLNV + API` CTA (no auto-trigger on first TLNV attach).
- **Subcomponents** (`HandbookActionDetail.svelte`, `HandbookVisualizeView.svelte`, `HandbookGapsView.svelte`, `HandbookApiLookup.svelte`): display Figma & UI display logic, `Vào màn` badges, `uiTarget` column, `BE trả về → UI xử lý` tables, 5-source gap filters/badges, and default `Liên kết UI ↔ API ↔ BE` diagram tab with legend.
