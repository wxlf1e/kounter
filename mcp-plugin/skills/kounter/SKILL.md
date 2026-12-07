---
name: kounter
description: >-
  Connect Antigravity IDE directly to the local Kounter desktop app (http://127.0.0.1:4789):
  read/manage Figma Design IR screens, Bugfix tickets + code graph, Git checkpoints & time-travel
  revert, ngc/tsc type-check, Live CSS Audit, BizFlow Handbook, TLGP docx/Google Docs, and VDI
  script packaging without spawning nested agents.
---

# Kounter Studio Integration

Use the `kounter_*` MCP tools to collaborate directly with the local **Kounter** app (`http://127.0.0.1:4789`).
Every `taskId` parameter is optional when `repoPath` is provided: the MCP server auto-resolves the matching Kounter Feature for that repository.

## Playbook 1: Fix a Kounter Bug Directly from Antigravity IDE (No Nested Agent)

1. **Inspect active feature & bug**:
   - Call `kounter_bugfix_list` with `repoPath` (and `bugId` if known, e.g. `"BUG-01"`).
   - Call `kounter_bugfix_prompt` with `bugIds: ["BUG-01"]` to get Kounter's graph-localized prompt, candidate file paths, blast-radius nodes, matched i18n keys, and attachment file paths.
   - Read any bug screenshot / Figma screen image at its absolute local path using `read_file` if needed.
2. **Capture pre-edit checkpoint** (preserves Kounter's 1-click time-travel Revert):
   - Call `kounter_checkpoint` with `action: "capture"`, `repoPath`, `mode: "fix"`, `label: "Fix BUG-01 from Antigravity IDE"`.
   - Save returned `runId` and `checkpoint.preTree`.
3. **Edit code in the workspace**:
   - Follow Angular/project conventions and fix the bug directly in the repo.
4. **Record result + run `ngc`/`tsc` Type-Check back to Kounter**:
   - Call `kounter_bugfix_record_fix` with:
     - `bugId`, `repoPath`, `runId`, `preTree`
     - `rootCause`: concise root cause
     - `whatChanged`: array of concrete changes
     - `localTestSteps`: step-by-step tester verification instructions
     - `testerReply`: concise Vietnamese reply ready for the tester
   - Kounter captures the post-edit checkpoint, runs `run_fast_typecheck` (`ngc`/`tsc`), saves `fixBrief` + `typeCheck`, marks the bug `ready_to_test` (unless you passed `status`), and refreshes Kounter UI live via SSE.
   - If `typeCheck.ok === false`, fix the compiler errors and call `kounter_bugfix_record_fix` again.
5. **Commit ONLY if user explicitly asks**:
   - First preview with `kounter_bugfix_commit(bugIds: ["BUG-01"], dryRun: true)`.
   - Only pass `dryRun: false` when the user explicitly confirms committing.

## Playbook 2: Implement / Fix UI from Figma & Live CSS Audit

1. Call `kounter_get_task` (`repoPath`, optional `includePromptMode: "code"`) to get Figma screen metadata, screen `reference.png` / `design-ir.json` paths, TLNV digest, and Kounter's coding prompt.
2. Inspect live CSS mismatches with `kounter_live_audit` (`action: "get"` or `"cluster"` or `"prompt"`).
3. Call `kounter_checkpoint(action: "capture", repoPath, label: "...")` before editing, apply CSS/HTML/TS fixes, then call `kounter_typecheck` + `kounter_checkpoint(action: "finalize", runId, summary)`.

## Playbook 3: BizFlow / TLGP / VDI / Checkpoints / Env Health

- **BizFlow Handbook**: `kounter_bizflow(action: "get" | "visual_map" | "resolve_gap")`
- **TLGP**: `kounter_tlgp(action: "info" | "workspace" | "preview_prompt" | "compile_docx" | "push_gdocs")`
- **VDI Packaging**: `kounter_vdi(action: "git_graph" | "status" | "pack" | "copy")`
- **Checkpoints**: `kounter_checkpoint(action: "list" | "capture" | "finalize" | "preview_revert" | "revert" | "undo")`
- **Environment Preflight**: `kounter_env_health(includeChromeStatus?: true)` checks Repo, Bridge, Git, Node, Angular `ngc`/`tsc`, Agent CLI, Chrome CDP `:9222`, Python TLGP, Google Docs CLI, and MCP plugin sync.

## Error Recovery

- On macOS, `kounter-mcp` automatically launches `/Applications/Kounter.app` in the background if `127.0.0.1:4789` is offline (disable with `KOUNTER_AUTO_LAUNCH=0`). If auto-launch fails, ask the user to open `/Applications/Kounter.app` and retry.
- If `kounter_list_tasks` finds multiple Features pointing to the same repo, ask which `taskId` to target or pick the one matching the branch/title.
