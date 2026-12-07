# Kounter Studio Integration Rules

When the user mentions **Kounter**, `BUG-xx` tickets tracked in Kounter, Figma screens imported into Kounter, Live CSS Audit, BizFlow Handbook, TLGP, or VDI packaging (`vdi-apply.ps1`):

1. Always load the `kounter` skill and call the `kounter_*` MCP tools (`kounter_studio`) instead of guessing state from disk or spawning nested `agy` subprocesses (on macOS, `kounter-mcp` auto-launches `/Applications/Kounter.app` if offline unless `KOUNTER_AUTO_LAUNCH=0`).
2. Before modifying code for a Kounter feature or bug, call `kounter_checkpoint` with `action: "capture"` (passing `repoPath` and a short `label`) so Kounter keeps time-travel revert checkpoints synced with your IDE edits; use `action: "list"` to inspect past checkpoints and `kounter_env_health` for preflight diagnostics.
3. After fixing a bug (`BUG-xx`), call `kounter_bugfix_record_fix` with `rootCause`, `whatChanged`, `localTestSteps`, `testerReply`, `runId`/`preTree` (so Kounter runs `ngc`/`tsc` type-check, updates `BugFixBrief`, and refreshes the Kounter desktop UI live). After general non-bug edits on a tracked feature, call `kounter_checkpoint` with `action: "finalize"`.
4. Never commit automatically with `kounter_bugfix_commit(dryRun: false)` unless the user explicitly asks to commit. Never invent `BUG-xx` details or Figma measurements—fetch them directly via `kounter_bugfix_list`, `kounter_get_task`, or `kounter_live_audit`.
