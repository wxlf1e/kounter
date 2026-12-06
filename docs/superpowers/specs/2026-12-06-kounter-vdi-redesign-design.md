# Kounter #3: Đóng gói VDI Redesign — Design Spec

## Context & Pain Points
- Without Kounter, the developer had to manually prompt AI every time to generate a universal non-destructive `vdi-apply.ps1`, and AI-compressed screenshots frequently turned blurry and caused UI bugs on VDI.
- `vdi-packager` already splits large assets losslessly (100% original bytes verified by SHA-256) into `<= 145 KB` PowerShell chunks, **but** Kounter's previous UI disabled `includePng` by default, buried it in a collapsed section, lost track of packed commits across branches, left half the right pane empty when hiding code, and forced manual tracking when copying multi-chunk packets.

## Approved Design (Hướng A + Vector SVG Commit Graph)
1. **Per-Branch Incremental Checkpoint (`vdi-branch-state.json`):**
   - Persist `headSha`, `packedAt`, and `label` per branch in `<task_dir>/vdi-branch-state.json` (kept separate from `vdi-packager`'s `vdi-state.json` so existing crate tests/CLI contracts remain untouched).
   - Record the newest *selected* commit (not blindly `HEAD`) unless Working Tree was included or `HEAD` was selected.
   - First time on a branch → auto-select full branch (`branch`). Subsequent visits/switches back to that branch → auto-select only new commits since `lastPackedSha` + dirty Working Tree (`since-last-pack`), or show an explicit up-to-date calm banner with a 1-click option to re-pack the whole branch.
2. **Vector SVG Commit Tree (`VdiGitGraph.svelte`):**
   - Full-height panel (removes `max-h-[390px]` and `clay-well`), flat matte 1px hairline tokens.
   - Crisp inline SVG lanes with Bézier fork curve at `isBase`, merge arc on `isMerge` commits, green horizontal `✓ Đã đóng gói VDI tới đây` checkpoint divider between unpacked and packed commits, per-commit image badge (`N ảnh`), plus existing drag-pick, `Shift+Click`, inline file drawer, and `↑ Đến HEAD`.
3. **Lossless Images Default ON:**
   - `includePng = true` by default in `VdiView.svelte`.
   - Backend adds `sizeBytes` for raster image files in `GET /vdi-git-graph`; UI shows pre-pack image count + total bytes (`nguyên gốc 100%, không nén · SHA-256`), or a warning with 1-click re-enable if toggled off.
4. **Right-Pane Transfer Relay (`VdiTransferRelay.svelte`):**
   - Immediately auto-copies chunk 1 (`vdi-apply.ps1`) after a successful pack.
   - Displays ordered numbered step cards (`1`, `2`, ..., `N`) with size limits (`<= 145 KB`), `✓ Đã copy` tracking, active highlight on the next uncopied chunk, and a final highlighted single-line chained PowerShell run+cleanup command (`$LASTEXITCODE`-guarded) plus collapsible script inspector.
