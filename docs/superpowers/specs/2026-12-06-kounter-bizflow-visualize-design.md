# Kounter #2 Addendum — "Sơ đồ trực quan" (Bizflow Handbook Visualization)

**Date:** 2026-12-06
**Status:** Approved by user
**Builds On:** [2026-12-06-kounter-bizflow-handbook-design.md](file:///Users/ait/ViettelOA/viettel-oa-frontend/figma-agy-studio-rs/docs/superpowers/specs/2026-12-06-kounter-bizflow-handbook-design.md)

## Intent & Why
Now that "Hiểu nghiệp vụ" produces structured `handbook.json` (screens, actions, rules, APIs, UI↔API fields, edge cases, code deviations, and gaps), the developer also wants a fast **30-second visual overview** of lengthy TLNV flows and a **3-column User ↔ FE ↔ BE sequence diagram** to screen-share or copy as an image into team chats (Slack/Teams/Zalo/Jira) without reviving the cluttered 44 KB node-link `ArchifyCanvas`.

## Approaches Considered & Picked
- **Approach A (Picked):** Deterministic client-side Mermaid generator (`flowchart` + `sequenceDiagram`) derived directly from `handbook.json`, with screen/action scoping and 1-click **Copy ảnh PNG** (plus Copy Mermaid & fullscreen zoom). Instant (`0s` AI latency), `0%` syntax errors via strict label sanitization, and always 100% synced with Stage 1 & Stage 2.
- **Approach B (Rejected):** Asking AI to emit raw Mermaid strings — adds token cost and risks broken syntax on Vietnamese quotes/brackets.
- **Approach C (Rejected):** Pure HTML/CSS storyboard cards — lacks standard User ↔ FE ↔ BE sequence diagrams and clean PNG image export.

## Design
1. **New sub-tab `Sơ đồ trực quan`** inside `BizflowView.svelte` alongside `Luồng & Nghiệp vụ`, `Lỗ hổng tài liệu`, `Tra cứu API & Trường`.
2. **2 visual views (`src/lib/bizflowDiagram.ts`):**
   - `Luồng nghiệp vụ` (`flowchart TD`): full-feature map (`Feature → Màn hình → Thao tác` with deviation/gap badges) OR scoped Screen/Action flow (`Thao tác → Điều kiện/Rule → API & Trường → Các nhánh lỗi/Edge case → Lệch TLNV`).
   - `Trình tự User ↔ FE ↔ BE` (`sequenceDiagram`): defaults to a single screen for readability; draws `Người dùng → FE → Backend API` with request/response fields and `opt`/`alt` error branches when Stage 2 APIs exist, or cleanly draws `Người dùng ↔ Hệ thống (theo TLNV)` after Stage 1.
3. **Pure SVG Canvas PNG Copy (`htmlLabels: false`):** Ensures macOS WKWebView never taints the `<canvas>` with `<foreignObject>`, copies crisp 2x PNG via Tauri `Image.new` + `@tauri-apps/plugin-clipboard-manager` (`clipboard-manager:allow-write-image`), with PNG download fallback.
4. **Constraints:** Flat matte 1px hairline UI, `0 transition-all`, zero nested ternaries, zero `!` assertions, clear everyday Vietnamese copy.
