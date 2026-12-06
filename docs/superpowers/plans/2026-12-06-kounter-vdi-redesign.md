# Kounter #3: Đóng gói VDI Redesign — Implementation Plan

## Tasks
1. **Backend Per-Branch Checkpoint & Asset Metadata** (`src-tauri/src/git.rs`, `src-tauri/src/router.rs`, `src-tauri/tests/router_smoke.rs`)
   - Add `get_git_graph_info_with_meta`, `current_branch_name`, `is_ancestor_of_head`, `resolve_newest_selected_commit`, and raster image `sizeBytes`.
   - Persist per-branch checkpoints in `<task_dir>/vdi-branch-state.json` (with fallback migration from `vdi-state.json` if ancestor of `HEAD`).
   - Add unit & smoke tests covering multi-branch checkpoint isolation and image `sizeBytes`.
2. **Types & Pure FE Helpers + Unit Tests** (`src/lib/types.ts`, `src/lib/vdiHelpers.ts`, `tests/fe/vdiHelpers.test.ts`)
   - Implement & unit test `isRasterImagePath`, `summarizeCommitImages`, `summarizeSelectionAssets`, `computeSmartInitialSelection`, `buildCommitGraphLayout`, `buildRelaySteps`, and `buildChainedPowerShellCommand`.
3. **Vector SVG Commit Tree** (`src/lib/components/VdiGitGraph.svelte`)
   - Render SVG branch/fork/merge rails, green VDI checkpoint divider, image badges, up-to-date calm banner, semantic tokens, full-height stretch, zero nested ternaries or `transition-all`.
4. **Transfer Relay & Streamlined `VdiView.svelte`** (`src/lib/components/VdiTransferRelay.svelte`, `src/lib/views/VdiView.svelte`)
   - Turn `includePng` ON by default, wire smart initial selection, pre-pack asset bar, auto-copy chunk 1, numbered step relay, chained PowerShell command sync, and full verification + `/Applications/Kounter.app` rebuild.
