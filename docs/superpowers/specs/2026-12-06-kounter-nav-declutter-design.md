# Kounter #4: Navigation Declutter & Daily-First Sidebar — Design Spec

## Context
- After redesigning **Fix Bug**, **Hiểu nghiệp vụ**, and **Đóng gói VDI**, the user uses those 3 tools daily, while `Figma → Code`, `Soi Live CSS`, and `Tài liệu TLGP` are used roughly once a month or per new feature, and `Code` (`CodeWorkbenchView`) is mainly used as an on-demand file/diff viewer jumped to from `Fix Bug` / `Hiểu nghiệp vụ` (`ui.openCodeFile`).

## Approved Design (Hướng A)
1. **Daily-First Tab Ordering & Default:**
   - Reorder primary shortcuts to `⌘1 Fix Bug`, `⌘2 Hiểu nghiệp vụ`, `⌘3 Đóng gói VDI`.
   - Default active tab (`activeTab` & `normalizeTab` fallback & blank Feature creation) becomes `'bugfix'`.
2. **Two-Tier Collapsible Sidebar:**
   - Top section **`Hằng ngày`**: only the 3 daily tabs (`Fix Bug`, `Hiểu nghiệp vụ`, `Đóng gói VDI`).
   - Collapsible group **`Feature mới & TLGP`** (collapsed by default, persisted in `localStorage`, auto-expanded when one of its tabs is active): `⌘4 Figma → Code`, `⌘5 Soi Live CSS`, `⌘6 Tài liệu TLGP`, plus `Import Figma (.json)`.
   - Refresh the empty-state Welcome cards in `App.svelte` to highlight the 3 daily tools.
3. **On-Demand `Code` Viewer with 1-Click Return:**
   - Remove `Code` from Sidebar; keep `CodeWorkbenchView` accessible via all `ui.openCodeFile(rel, line)` links and `⌘K` Command Palette.
   - Track `ui.previousTab` when entering `'code'`, and render a prominent **`← Quay lại {previousTab}`** button in `Header.svelte` and `CodeWorkbenchView.svelte`.
