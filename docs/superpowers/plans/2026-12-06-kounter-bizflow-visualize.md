# Kounter "Sơ đồ trực quan" Implementation Plan

**Goal:** Add a fast, zero-error visual diagram tab (`Sơ đồ trực quan`) inside `Hiểu nghiệp vụ` supporting `Luồng nghiệp vụ` (flowchart) and `Trình tự User ↔ FE ↔ BE` (sequenceDiagram), scope filtering, fullscreen zoom, and 1-click 2x PNG clipboard copy.

**Spec:** `docs/superpowers/specs/2026-12-06-kounter-bizflow-visualize-design.md`

## Tasks
- **Task 1 (`src/lib/bizflowDiagram.ts`, `tests/fe/bizflowDiagram.test.ts`):** TDD build `sanitizeMermaidLabel`, `buildFlowchartMermaid`, `buildSequenceMermaid`.
- **Task 2 (`src-tauri/capabilities/default.json`, `src/lib/native.ts`, `src/lib/components/bizflow/HandbookVisualizeView.svelte`):** Enable `clipboard-manager:allow-write-image`, implement `copyCanvasPng`, and build `HandbookVisualizeView.svelte` (`htmlLabels: false`, 2x PNG export, zoom, fullscreen modal, Copy Mermaid, `Mở chi tiết`).
- **Task 3 (`src/lib/views/BizflowView.svelte`):** Add `'visualize'` (`Sơ đồ trực quan`) sub-tab and render `HandbookVisualizeView`.
- **Verification:** `npm run check` (0 errors/warnings), `npm run test`, `cargo test`, `0 transition-all`, Final `pro` Review `APPROVED`, rebuild & install `/Applications/Kounter.app`.
