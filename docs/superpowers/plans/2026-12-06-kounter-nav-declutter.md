# Kounter #4: Navigation Declutter & Daily-First Sidebar — Plan

1. **Stores (`ui.svelte.ts`, `tasks.svelte.ts`):** Default tab `'bugfix'`, `previousTab` tracking + `returnFromCodeViewer()`.
2. **Navigation & Shell (`Sidebar.svelte`, `App.svelte`, `CommandPalette.svelte`):** 2-tier collapsible Sidebar (`Hằng ngày` 1–3, `Feature mới & TLGP` 4–6), updated `TAB_KEYS`, updated Welcome cards, reordered `⌘K` entries.
3. **Code Viewer Return Affordance (`Header.svelte`, `CodeWorkbenchView.svelte`):** Add `← Quay lại {tab}` button when viewing `Code`.
4. **Verify & Ship:** `npm run check`, `npm run test`, `cargo test --workspace`, `0 transition-all`, rebuild & install `/Applications/Kounter.app`.
