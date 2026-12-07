#!/usr/bin/env node
/**
 * Kounter Studio MCP Server (Zero-Dependency Stdio JSON-RPC 2.0)
 *
 * Connects Antigravity IDE directly to the local Kounter desktop HTTP bridge
 * (`http://127.0.0.1:4789` by default, override via KOUNTER_URL).
 */

import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";

const BASE_URL = (process.env.KOUNTER_URL || "http://127.0.0.1:4789").replace(/\/+$/, "");
const MAX_TOOL_TEXT_CHARS = 60_000;
const DEFAULT_PROTOCOL_VERSION = "2024-11-05";
const SERVER_INFO = { name: "kounter-mcp", version: "1.1.0" };
const MAC_KOUNTER_APP = "/Applications/Kounter.app";

// ---------------------------------------------------------------------------
// Stdio JSON-RPC 2.0 Transport (supports both NDJSON & Content-Length framing)
// ---------------------------------------------------------------------------

/** @type {"ndjson" | "lsp"} */
let wireMode = "ndjson";
let rxBuffer = Buffer.alloc(0);

function writeMessage(msg) {
  const json = JSON.stringify(msg);
  if (wireMode === "lsp") {
    const byteLen = Buffer.byteLength(json, "utf8");
    process.stdout.write(`Content-Length: ${byteLen}\r\n\r\n${json}`);
  } else {
    process.stdout.write(`${json}\n`);
  }
}

function sendResult(id, result) {
  if (id === undefined || id === null) return;
  writeMessage({ jsonrpc: "2.0", id, result });
}

function sendError(id, code, message, data) {
  if (id === undefined || id === null) return;
  const error = data === undefined ? { code, message } : { code, message, data };
  writeMessage({ jsonrpc: "2.0", id, error });
}

function drainMessages() {
  while (rxBuffer.length > 0) {
    // Skip leading whitespace before inspecting framing style
    let start = 0;
    while (start < rxBuffer.length && (rxBuffer[start] === 0x0d || rxBuffer[start] === 0x0a || rxBuffer[start] === 0x20 || rxBuffer[start] === 0x09)) {
      start++;
    }
    if (start > 0) {
      rxBuffer = rxBuffer.subarray(start);
      if (rxBuffer.length === 0) break;
    }

    const headAscii = rxBuffer.subarray(0, Math.min(32, rxBuffer.length)).toString("ascii");
    if (/^Content-Length:/i.test(headAscii)) {
      wireMode = "lsp";
      const sepIdx = rxBuffer.indexOf("\r\n\r\n");
      const sepLfIdx = sepIdx === -1 ? rxBuffer.indexOf("\n\n") : sepIdx;
      const headerEnd = sepIdx !== -1 ? sepIdx : sepLfIdx;
      const delimLen = sepIdx !== -1 ? 4 : 2;
      if (headerEnd === -1) break;

      const headerStr = rxBuffer.subarray(0, headerEnd).toString("ascii");
      const m = /Content-Length:\s*(\d+)/i.exec(headerStr);
      if (!m) {
        rxBuffer = rxBuffer.subarray(headerEnd + delimLen);
        continue;
      }
      const contentLen = Number.parseInt(m[1], 10);
      const bodyStart = headerEnd + delimLen;
      if (rxBuffer.length < bodyStart + contentLen) break;

      const bodyBytes = rxBuffer.subarray(bodyStart, bodyStart + contentLen);
      rxBuffer = rxBuffer.subarray(bodyStart + contentLen);
      dispatchRawJson(bodyBytes.toString("utf8"));
      continue;
    }

    const nlIdx = rxBuffer.indexOf(0x0a);
    if (nlIdx === -1) break;
    const line = rxBuffer.subarray(0, nlIdx).toString("utf8").trim();
    rxBuffer = rxBuffer.subarray(nlIdx + 1);
    if (line) {
      wireMode = "ndjson";
      dispatchRawJson(line);
    }
  }
}

let inFlightRpcCount = 0;
let stdinEnded = false;

function dispatchRawJson(raw) {
  let msg;
  try {
    msg = JSON.parse(raw);
  } catch (err) {
    process.stderr.write(`[kounter-mcp] JSON parse error: ${err?.message || err}\n`);
    return;
  }
  inFlightRpcCount++;
  handleRpcMessage(msg)
    .catch((err) => {
      process.stderr.write(`[kounter-mcp] Unhandled RPC error: ${err?.stack || err}\n`);
      if (msg && msg.id !== undefined && msg.id !== null) {
        sendError(msg.id, -32603, err?.message || "Internal error");
      }
    })
    .finally(() => {
      inFlightRpcCount--;
      if (stdinEnded && inFlightRpcCount === 0) {
        process.exit(0);
      }
    });
}

// ---------------------------------------------------------------------------
// Kounter HTTP Helpers
// ---------------------------------------------------------------------------

function normalizeRepoPath(p) {
  if (!p || typeof p !== "string") return "";
  const expanded = p.startsWith("~/") ? path.join(os.homedir(), p.slice(2)) : p;
  return path.resolve(expanded).replace(/\/+$/, "");
}

function buildQuery(params) {
  const sp = new URLSearchParams();
  for (const [k, v] of Object.entries(params || {})) {
    if (v !== undefined && v !== null && String(v).trim() !== "") {
      sp.set(k, String(v));
    }
  }
  const q = sp.toString();
  return q ? `?${q}` : "";
}

let launchInFlight = null;

function isLoopbackBaseUrl(urlStr) {
  try {
    const u = new URL(urlStr);
    const host = (u.hostname || "").toLowerCase();
    return host === "127.0.0.1" || host === "localhost" || host === "::1";
  } catch {
    return false;
  }
}

function isConnRefusedError(err) {
  const code = err?.cause?.code || err?.code || "";
  return code === "ECONNREFUSED" || code === "ENOTFOUND" || String(err?.message || "").includes("fetch failed");
}

async function tryAutoLaunchKounter() {
  if (
    process.env.KOUNTER_AUTO_LAUNCH === "0" ||
    process.platform !== "darwin" ||
    !isLoopbackBaseUrl(BASE_URL) ||
    !fs.existsSync(MAC_KOUNTER_APP)
  ) {
    return false;
  }
  if (launchInFlight) {
    return launchInFlight;
  }
  launchInFlight = (async () => {
    try {
      const child = spawn("open", ["-g", "-a", MAC_KOUNTER_APP], {
        detached: true,
        stdio: "ignore",
      });
      child.unref();
    } catch {
      return false;
    }
    const deadline = Date.now() + 8_000;
    while (Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 350));
      try {
        const res = await fetch(`${BASE_URL}/api/health`, { headers: { Accept: "application/json" } });
        if (res.ok) return true;
      } catch {
        // Wait for HTTP bridge to finish binding
      }
    }
    return false;
  })();
  try {
    return await launchInFlight;
  } finally {
    launchInFlight = null;
  }
}

async function kounterFetch(apiPath, { method = "GET", body, timeoutMs = 45_000, _retried = false } = {}) {
  const url = `${BASE_URL}${apiPath.startsWith("/") ? apiPath : `/${apiPath}`}`;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const init = {
      method,
      headers: { Accept: "application/json" },
      signal: controller.signal,
    };
    if (body !== undefined && method !== "GET" && method !== "HEAD") {
      init.headers["Content-Type"] = "application/json";
      init.body = JSON.stringify(body);
    }
    const res = await fetch(url, init);
    const text = await res.text();
    let parsed = null;
    try {
      parsed = text ? JSON.parse(text) : {};
    } catch {
      parsed = { ok: res.ok, rawText: text };
    }
    if (!res.ok) {
      const msg = parsed?.error || parsed?.message || `HTTP ${res.status} on ${method} ${apiPath}`;
      const err = new Error(msg);
      err.status = res.status;
      err.payload = parsed;
      throw err;
    }
    return parsed;
  } catch (err) {
    if (err?.name === "AbortError") {
      throw new Error(`Kounter request timed out (${timeoutMs}ms): ${method} ${apiPath}`);
    }
    if (isConnRefusedError(err)) {
      if (!_retried && (await tryAutoLaunchKounter())) {
        clearTimeout(timer);
        return kounterFetch(apiPath, { method, body, timeoutMs, _retried: true });
      }
      throw new Error(
        `Không kết nối được Kounter tại ${BASE_URL}. Hãy mở ứng dụng ${MAC_KOUNTER_APP} rồi thử lại.`
      );
    }
    throw err;
  } finally {
    clearTimeout(timer);
  }
}

const IMAGE_DATA_KEYS = new Set([
  "base64",
  "referencePngBase64",
  "dataUrl",
  "previewDataUrl",
  "imageBase64",
  "screenshotBase64",
  "pngBase64",
]);

function stripLargeBlobs(value) {
  if (Array.isArray(value)) {
    return value.map(stripLargeBlobs);
  }
  if (value && typeof value === "object") {
    const out = {};
    for (const [k, v] of Object.entries(value)) {
      if (typeof v === "string" && v.length > 500 && (IMAGE_DATA_KEYS.has(k) || v.startsWith("data:image/"))) {
        out[k] = `[omitted inline image/base64 (${v.length} chars)]`;
      } else {
        out[k] = stripLargeBlobs(v);
      }
    }
    return out;
  }
  return value;
}

function compactTask(task) {
  if (!task || typeof task !== "object") return task;
  const cleaned = stripLargeBlobs(task);
  if (Array.isArray(cleaned.screens)) {
    cleaned.screens = cleaned.screens.map((s) => {
      if (!s || typeof s !== "object") return s;
      const copy = { ...s };
      if (typeof copy.rawHtml === "string" && copy.rawHtml.length > 400) {
        copy.rawHtml = `[omitted ${copy.rawHtml.length} chars; inspect design-ir.json via includeDesignIr]`;
      }
      if (typeof copy.rawCss === "string" && copy.rawCss.length > 400) {
        copy.rawCss = `[omitted ${copy.rawCss.length} chars]`;
      }
      return copy;
    });
  }
  if (Array.isArray(cleaned.runs)) {
    const total = cleaned.runs.length;
    cleaned.runs = cleaned.runs.slice(-10).map((r) => {
      if (!r || typeof r !== "object") return r;
      const copy = { ...r };
      if (typeof copy.responseText === "string" && copy.responseText.length > 600) {
        copy.responseText = `${copy.responseText.slice(0, 600)}... [truncated ${copy.responseText.length} chars]`;
      }
      if (typeof copy.prompt === "string" && copy.prompt.length > 400) {
        copy.prompt = `${copy.prompt.slice(0, 400)}... [truncated ${copy.prompt.length} chars]`;
      }
      return copy;
    });
    if (total > 10) {
      cleaned.omittedOlderRunsCount = total - 10;
    }
  }
  return cleaned;
}

function summarizeTaskRow(t, focusTaskId) {
  const screens = Array.isArray(t?.screens) ? t.screens : [];
  return {
    id: t.id,
    title: t.title || "(Untitled)",
    focused: focusTaskId ? t.id === focusTaskId : false,
    status: t.status || "idle",
    repoPath: t.repoPath || "",
    gitBranch: t.gitBranch || "",
    targetFeatureDir: t.targetFeatureDir || "",
    screenCount: screens.length,
    docCount: Array.isArray(t?.docs) ? t.docs.length : 0,
    bugfixSummary: t.bugfixSummary || null,
    bizflowUpdatedAt: t.bizflowUpdatedAt || null,
    updatedAt: t.updatedAt || t.createdAt || null,
  };
}

function summarizeBugItem(b) {
  return {
    id: b.id,
    title: b.title || "",
    status: b.status || "open",
    category: b.category || "",
    ht: b.ht || "",
    mm: b.mm || "",
    linkedScreenId: b.linkedScreenId || null,
    changedFiles: Array.isArray(b.changedFiles) ? b.changedFiles : [],
    candidateFiles: Array.isArray(b.candidates)
      ? b.candidates.slice(0, 6).map((c) => c.relPath)
      : [],
    hasTrace: Boolean(b.trace),
    hasFixBrief: Boolean(b.fixBrief),
    typeCheckOk: b.typeCheck ? Boolean(b.typeCheck.ok) : null,
    attemptCount: Array.isArray(b.attempts) ? b.attempts.length : 0,
    updatedAt: b.updatedAt || null,
  };
}

function repoMatches(taskRepo, wantedRepo) {
  const a = normalizeRepoPath(taskRepo);
  const b = normalizeRepoPath(wantedRepo);
  if (!a || !b) return false;
  return a === b || b.startsWith(`${a}/`) || a.startsWith(`${b}/`);
}

async function resolveTaskId(args) {
  const explicit = typeof args?.taskId === "string" ? args.taskId.trim() : "";
  if (explicit) return explicit;

  const listing = await kounterFetch("/api/tasks");
  const tasks = Array.isArray(listing?.tasks) ? listing.tasks : [];
  if (tasks.length === 0) {
    throw new Error("Kounter chưa có Feature nào. Hãy tạo hoặc mở một Feature trong Kounter.");
  }

  const wantedRepo = typeof args?.repoPath === "string" ? args.repoPath.trim() : "";
  const focusId = listing?.focus?.taskId || "";

  // Prefer the focused task if it exists and matches wantedRepo (when provided)
  if (focusId) {
    const focusedTask = tasks.find((t) => t.id === focusId);
    if (focusedTask && (!wantedRepo || repoMatches(focusedTask.repoPath, wantedRepo))) {
      return focusedTask.id;
    }
  }

  const candidates = wantedRepo ? tasks.filter((t) => repoMatches(t.repoPath, wantedRepo)) : tasks;
  if (candidates.length === 0) {
    const available = tasks.map((t) => `${t.id} ("${t.title}" -> ${t.repoPath || "no repo"})`).join("; ");
    throw new Error(`Không tìm thấy Feature Kounter nào khớp repo "${wantedRepo}". Các Feature hiện có: ${available}`);
  }
  if (candidates.length === 1) {
    return candidates[0].id;
  }

  // Try matching current git branch if repoPath is provided
  if (wantedRepo) {
    try {
      const gitSt = await kounterFetch(`/api/git/status${buildQuery({ repoPath: wantedRepo })}`);
      const branch = (gitSt?.branch || gitSt?.currentBranch || "").trim();
      if (branch) {
        const branchMatches = candidates.filter((t) => (t.gitBranch || "").trim() === branch);
        if (branchMatches.length === 1) {
          return branchMatches[0].id;
        }
      }
    } catch {
      // Ignore git lookup error and fall through to disambiguation message
    }
  }

  const sorted = [...candidates].sort((a, b) =>
    String(b.updatedAt || b.createdAt || "").localeCompare(String(a.updatedAt || a.createdAt || ""))
  );
  const summary = sorted
    .map((t) => `- ${t.id}: "${t.title}" (branch: ${t.gitBranch || "—"}, updatedAt: ${t.updatedAt || "—"})`)
    .join("\n");
  throw new Error(
    `Có ${sorted.length} Feature Kounter cùng trỏ tới repo này và chưa xác định được Feature đang chọn:\n${summary}\nHãy truyền rõ taskId vào lần gọi tiếp theo.`
  );
}

// ---------------------------------------------------------------------------
// Tool Definitions (14 Tools)
// ---------------------------------------------------------------------------

const TOOLS = [
  {
    name: "kounter_health",
    description:
      "Check Kounter desktop app bridge status (127.0.0.1:4789), focused feature, task summary, and optional git branch status for a repo.",
    inputSchema: {
      type: "object",
      properties: {
        repoPath: { type: "string", description: "Optional repository path to also query git status." },
      },
      additionalProperties: false,
    },
  },
  {
    name: "kounter_list_tasks",
    description:
      "List Kounter Features/Tasks with screen counts, bugfix summary, focused state, git branch, and repoPath.",
    inputSchema: {
      type: "object",
      properties: {
        repoPath: { type: "string", description: "Optional filter to tasks matching this repo path." },
        branch: { type: "string", description: "Optional filter by gitBranch substring." },
      },
      additionalProperties: false,
    },
  },
  {
    name: "kounter_get_task",
    description:
      "Inspect a Kounter Feature in detail: metadata, Figma screens (with reference image & design-ir paths), TLNV docs, recent runs/checkpoints, optional Figma Design IR JSON, and optional Kounter agent prompt preview.",
    inputSchema: {
      type: "object",
      properties: {
        taskId: { type: "string", description: "Kounter Feature ID (auto-resolved from focus/repoPath if omitted)." },
        repoPath: { type: "string", description: "Repository path used to auto-resolve taskId when omitted." },
        includePromptMode: {
          type: "string",
          enum: ["code", "plan", "fix", "wave"],
          description: "If set, calls /agent-preview-prompt for this mode and includes the generated prompt.",
        },
        screenId: { type: "string", description: "Optional specific screen ID (used with includeDesignIr or state-diff)." },
        includeDesignIr: {
          type: "boolean",
          description: "When true alongside screenId, fetches screens/<screenId>/design-ir.json via Kounter file endpoint.",
        },
      },
      additionalProperties: false,
    },
  },
  {
    name: "kounter_bugfix_list",
    description:
      "List bugs, invariants, scopeDir, and graph summary for a Kounter Feature; or inspect a single bug in full detail (HT, MM, networkSnippet, trace, candidates, fixBrief, typeCheck, attachments, and optional live git diff).",
    inputSchema: {
      type: "object",
      properties: {
        taskId: { type: "string" },
        repoPath: { type: "string" },
        bugId: { type: "string", description: "Optional bug ID (e.g. BUG-01) to fetch full bug details." },
        includeDiff: {
          type: "boolean",
          description: "When bugId is specified and true, also fetches inline git diff for that bug's changedFiles.",
        },
      },
      additionalProperties: false,
    },
  },
  {
    name: "kounter_bugfix_manage",
    description:
      "Create, update, change status, trace FE/BE root cause, revert, search code graph, or add an invariant rule in Kounter Bugfix workspace.",
    inputSchema: {
      type: "object",
      properties: {
        action: {
          type: "string",
          enum: ["create", "update", "status", "trace", "revert", "add_invariant", "graph_search"],
        },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        bugId: { type: "string", description: "Required for update, status, trace, and revert." },
        payload: {
          type: "object",
          description:
            "Action payload. create: {rawText|ht,mm,title,extraContext}; update: {title,ht,mm,category,extraContext,pinFile,excludeFile,networkSnippet}; status: {status:'open'|'ready_to_test'|'done'|'failed'|'be_issue', failNote?, invariantRule?}; trace: {mode?}; revert: {mode?:'unique_only'|'all'}; add_invariant: {rule,bugId?,files?}; graph_search: {query,limit?}.",
        },
      },
      required: ["action"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_bugfix_prompt",
    description:
      "Build Kounter's full graph-localized bugfix prompt, packet path, and attachment count for specific bugIds so Antigravity IDE can fix the bug directly.",
    inputSchema: {
      type: "object",
      properties: {
        bugIds: {
          type: "array",
          items: { type: "string" },
          minItems: 1,
          description: "List of bug IDs (e.g. ['BUG-01']).",
        },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        mode: { type: "string", description: "Optional mode hint." },
        strategy: {
          type: "string",
          description: "Optional localization strategy (default: 'smart-waves'; also supports 'fast', 'plan-only').",
        },
      },
      required: ["bugIds"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_bugfix_record_fix",
    description:
      "Record an IDE bug fix back into Kounter: captures post-edit checkpoint (if preTree/runId provided), runs fast ngc/tsc type-check, saves structured BugFixBrief (rootCause, whatChanged, localTestSteps, testerReply), updates bug status, and refreshes Kounter UI live.",
    inputSchema: {
      type: "object",
      properties: {
        bugId: { type: "string", description: "Bug ID to update (e.g. BUG-01)." },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        runId: { type: "string", description: "runId returned earlier by kounter_checkpoint(capture)." },
        preTree: { type: "string", description: "Optional preTree SHA if not stored on runId." },
        rootCause: { type: "string", description: "Concise root cause explanation." },
        whatChanged: {
          type: "array",
          items: { type: "string" },
          description: "Bullet list of concrete code changes made.",
        },
        localTestSteps: {
          type: "array",
          items: { type: "string" },
          description: "Step-by-step instructions to verify the fix locally.",
        },
        testerReply: { type: "string", description: "Ready-to-paste Vietnamese reply for the tester." },
        changedFiles: {
          type: "array",
          items: { type: "string" },
          description: "Optional explicit repo-relative paths changed for this bug.",
        },
        runTypeCheck: {
          type: "boolean",
          description: "Whether to run ngc/tsc fast type-check on changed files (default: true).",
        },
        status: {
          type: "string",
          enum: ["ready_to_test", "done", "failed", "open"],
          description: "Next bug status (default: 'ready_to_test').",
        },
      },
      required: ["bugId"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_bugfix_commit",
    description:
      "Preview or execute a selective Git commit for 'done' Kounter bugs. ALWAYS defaults to dryRun=true preview; ONLY set dryRun=false when the user explicitly requests committing.",
    inputSchema: {
      type: "object",
      properties: {
        bugIds: { type: "array", items: { type: "string" }, minItems: 1 },
        dryRun: { type: "boolean", description: "Default true (preview only). Pass false ONLY when user explicitly confirmed commit." },
        files: { type: "array", items: { type: "string" }, description: "Selected files when dryRun=false." },
        message: { type: "string", description: "Commit message when dryRun=false." },
        taskId: { type: "string" },
        repoPath: { type: "string" },
      },
      required: ["bugIds"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_checkpoint",
    description:
      "Manage Kounter non-destructive Git checkpoints for IDE edits: list recent checkpoints, capture pre-edit tree, finalize post-edit tree, preview revert diff, revert workspace, or undo last revert.",
    inputSchema: {
      type: "object",
      properties: {
        action: {
          type: "string",
          enum: ["list", "capture", "finalize", "preview_revert", "revert", "undo"],
        },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        limit: { type: "number", description: "Max checkpoints to return for 'list' (default 20, max 50)." },
        runId: { type: "string", description: "Checkpoint runId (optional for capture; recommended for finalize)." },
        preTree: { type: "string", description: "Pre-edit tree SHA (optional for finalize if runId exists on task)." },
        targetTree: { type: "string", description: "Required for preview_revert and revert." },
        checkpointBranch: { type: "string", description: "Optional branch safety guard for preview_revert." },
        label: { type: "string", description: "Short description for capture (stored in task run history)." },
        summary: { type: "string", description: "Optional completion summary for finalize." },
        mode: { type: "string", description: "Optional mode label for capture (e.g. 'code', 'fix')." },
        rewindChat: { type: "boolean", description: "Optional flag for revert." },
      },
      required: ["action"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_typecheck",
    description:
      "Run Kounter fast Angular/TypeScript type-check (default) or project verify command (build, lint, test) on the feature repo.",
    inputSchema: {
      type: "object",
      properties: {
        taskId: { type: "string" },
        repoPath: { type: "string" },
        changedFiles: {
          type: "array",
          items: { type: "string" },
          description: "Optional repo-relative files to scope ngc/tsc errors; defaults to current git dirty files.",
        },
        verifyKind: {
          type: "string",
          enum: ["typecheck", "build", "lint", "test"],
          description: "Defaults to fast 'typecheck'; pass 'build', 'lint', or 'test' to run npm verify.",
        },
      },
      additionalProperties: false,
    },
  },
  {
    name: "kounter_live_audit",
    description:
      "Read saved Live CSS Audit reports (single screen or cluster), generate visual parity fix prompt, or trigger live DOM capture via Chrome.",
    inputSchema: {
      type: "object",
      properties: {
        action: {
          type: "string",
          enum: ["get", "cluster", "prompt", "capture_active", "capture_screen"],
        },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        screenId: { type: "string", description: "Required for get, prompt, capture_screen." },
        screenIds: { type: "array", items: { type: "string" }, description: "Optional screenIds for cluster audit." },
        feedbackNote: { type: "string", description: "Optional developer feedback note for prompt." },
        url: { type: "string", description: "Optional URL override for capture_active or capture_screen." },
      },
      required: ["action"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_bizflow",
    description:
      "Inspect Kounter BizFlow Handbook, visual screen-to-code mapping, or mark a BizFlow clarification gap resolved/unresolved.",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["get", "visual_map", "resolve_gap"] },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        gapId: { type: "string", description: "Required for resolve_gap." },
        resolved: { type: "boolean", description: "Resolution state for resolve_gap (default true)." },
        resolutionNote: { type: "string", description: "Resolution note for resolve_gap." },
      },
      required: ["action"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_tlgp",
    description:
      "Inspect TLGP files/workspaces in Kounter, preview TLGP generation prompt, compile Word .docx, or push to Google Docs.",
    inputSchema: {
      type: "object",
      properties: {
        action: {
          type: "string",
          enum: ["info", "workspace", "preview_prompt", "compile_docx", "push_gdocs"],
        },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        screenId: { type: "string", description: "Optional screenId for workspace." },
        imagePath: { type: "string", description: "Optional imagePath for workspace." },
        payload: { type: "object", description: "Optional body parameters for preview_prompt, compile_docx, or push_gdocs." },
      },
      required: ["action"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_vdi",
    description:
      "Inspect VDI script files & git graph checkpoints in Kounter, pack vdi-apply.ps1 scripts, or copy a generated .ps1 script to macOS clipboard.",
    inputSchema: {
      type: "object",
      properties: {
        action: { type: "string", enum: ["status", "git_graph", "pack", "copy"] },
        taskId: { type: "string" },
        repoPath: { type: "string" },
        baseRef: { type: "string", description: "Optional base branch for git_graph or pack (e.g. master)." },
        limit: { type: "number", description: "Optional commit limit (10..150) for git_graph." },
        payload: {
          type: "object",
          description:
            "For pack: {scope?:'branch'|'commits'|'custom', baseRef?, customRange?, selectedCommits?, includeWorkingTree?, includePng?, excludeDocs?, extraExcludes?}. For copy: {fileName}.",
        },
      },
      required: ["action"],
      additionalProperties: false,
    },
  },
  {
    name: "kounter_env_health",
    description:
      "Run Kounter environment preflight diagnostics (Repo, Bridge, Git, Node, Angular ngc/tsc, Agent CLI, Chrome/CDP :9222, Python TLGP, Google Docs CLI, Antigravity MCP plugin sync).",
    inputSchema: {
      type: "object",
      properties: {
        includeChromeStatus: {
          type: "boolean",
          description: "When true, also probes running Chrome/CDP tabs via /api/live-chrome/status?probeMain=1.",
        },
      },
      additionalProperties: false,
    },
  },
];

// ---------------------------------------------------------------------------
// Tool Handlers
// ---------------------------------------------------------------------------

async function handleTool(name, args) {
  switch (name) {
    case "kounter_health": {
      const health = await kounterFetch("/api/health");
      const tasksRes = await kounterFetch("/api/tasks");
      const tasks = Array.isArray(tasksRes?.tasks) ? tasksRes.tasks : [];
      const focusId = tasksRes?.focus?.taskId || null;
      let gitStatus = null;
      if (args?.repoPath) {
        try {
          gitStatus = await kounterFetch(`/api/git/status${buildQuery({ repoPath: normalizeRepoPath(args.repoPath) })}`);
        } catch (err) {
          gitStatus = { ok: false, error: err.message };
        }
      }
      return {
        ok: true,
        bridgeUrl: BASE_URL,
        health,
        focus: tasksRes?.focus || null,
        taskCount: tasks.length,
        tasks: tasks.map((t) => summarizeTaskRow(t, focusId)),
        gitStatus,
      };
    }

    case "kounter_list_tasks": {
      const listing = await kounterFetch("/api/tasks");
      const focusId = listing?.focus?.taskId || null;
      let tasks = Array.isArray(listing?.tasks) ? listing.tasks : [];
      if (args?.repoPath) {
        tasks = tasks.filter((t) => repoMatches(t.repoPath, args.repoPath));
      }
      if (args?.branch) {
        const needle = String(args.branch).trim().toLowerCase();
        tasks = tasks.filter((t) => String(t.gitBranch || "").toLowerCase().includes(needle));
      }
      return {
        ok: true,
        focus: listing?.focus || null,
        defaultRepoPath: listing?.defaultRepoPath || "",
        tasks: tasks.map((t) => summarizeTaskRow(t, focusId)),
      };
    }

    case "kounter_get_task": {
      const taskId = await resolveTaskId(args);
      const res = await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}`);
      const task = res?.task || res;
      const out = {
        ok: true,
        task: compactTask(task),
      };
      if (args?.screenId) {
        const sid = String(args.screenId).trim();
        if (args.includeDesignIr) {
          try {
            out.designIr = await kounterFetch(
              `/api/tasks/${encodeURIComponent(taskId)}/files/screens/${encodeURIComponent(sid)}/design-ir.json`
            );
          } catch (err) {
            out.designIrError = err.message;
          }
        }
      }
      if (args?.includePromptMode) {
        const p = await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/agent-preview-prompt`, {
          method: "POST",
          body: {
            mode: args.includePromptMode,
            screenIds: args.screenId ? [args.screenId] : undefined,
          },
        });
        out.agentPrompt = p;
      }
      return out;
    }

    case "kounter_bugfix_list": {
      const taskId = await resolveTaskId(args);
      const res = await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/bugfix`);
      const ws = res?.workspace || {};
      const bugs = Array.isArray(ws?.bugs) ? ws.bugs : [];
      if (args?.bugId) {
        const bug = bugs.find((b) => b.id === args.bugId);
        if (!bug) {
          throw new Error(`Không tìm thấy bug "${args.bugId}" trong Feature ${taskId}.`);
        }
        const out = {
          ok: true,
          taskId,
          scopeDir: ws.scopeDir || "",
          bug: stripLargeBlobs(bug),
          invariants: Array.isArray(ws.invariants) ? ws.invariants : [],
        };
        if (args.includeDiff) {
          out.diff = await kounterFetch(
            `/api/tasks/${encodeURIComponent(taskId)}/bugfix/bugs/${encodeURIComponent(args.bugId)}/diff`,
            { method: "POST", body: {} }
          );
        }
        return out;
      }
      return {
        ok: true,
        taskId,
        scopeDir: ws.scopeDir || "",
        strategy: ws.strategy || "fast",
        bugs: bugs.map(summarizeBugItem),
        invariants: Array.isArray(ws.invariants) ? ws.invariants : [],
        graphSummary: res?.graphSummary || null,
      };
    }

    case "kounter_bugfix_manage": {
      const taskId = await resolveTaskId(args);
      const action = args?.action;
      const payload = args?.payload && typeof args.payload === "object" ? args.payload : {};
      const base = `/api/tasks/${encodeURIComponent(taskId)}/bugfix`;
      const bugId = args?.bugId ? String(args.bugId).trim() : "";

      switch (action) {
        case "create":
          return stripLargeBlobs(await kounterFetch(`${base}/bugs`, { method: "POST", body: payload }));
        case "update":
          if (!bugId) throw new Error("Cần bugId cho action 'update'.");
          return stripLargeBlobs(await kounterFetch(`${base}/bugs/${encodeURIComponent(bugId)}`, { method: "PATCH", body: payload }));
        case "status":
          if (!bugId) throw new Error("Cần bugId cho action 'status'.");
          return stripLargeBlobs(await kounterFetch(`${base}/bugs/${encodeURIComponent(bugId)}/status`, { method: "POST", body: payload }));
        case "trace":
          if (!bugId) throw new Error("Cần bugId cho action 'trace'.");
          return stripLargeBlobs(await kounterFetch(`${base}/bugs/${encodeURIComponent(bugId)}/trace`, { method: "POST", body: payload }));
        case "revert":
          if (!bugId) throw new Error("Cần bugId cho action 'revert'.");
          return stripLargeBlobs(await kounterFetch(`${base}/bugs/${encodeURIComponent(bugId)}/revert`, { method: "POST", body: payload }));
        case "add_invariant":
          return stripLargeBlobs(await kounterFetch(`${base}/invariants`, { method: "POST", body: payload }));
        case "graph_search":
          return stripLargeBlobs(await kounterFetch(`${base}/graph/search`, { method: "POST", body: payload }));
        default:
          throw new Error(`Unsupported kounter_bugfix_manage action: ${action}`);
      }
    }

    case "kounter_bugfix_prompt": {
      const taskId = await resolveTaskId(args);
      return await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/preview-prompt`, {
        method: "POST",
        body: {
          bugIds: args.bugIds,
          mode: args.mode,
          strategy: args.strategy || "smart-waves",
        },
      });
    }

    case "kounter_bugfix_record_fix": {
      const taskId = await resolveTaskId(args);
      if (!args?.bugId) throw new Error("Cần bugId để ghi nhận kết quả sửa bug.");
      const body = {
        runId: args.runId,
        preTree: args.preTree,
        rootCause: args.rootCause,
        whatChanged: args.whatChanged,
        localTestSteps: args.localTestSteps,
        testerReply: args.testerReply,
        changedFiles: args.changedFiles,
        runTypeCheck: args.runTypeCheck !== false,
        status: args.status || "ready_to_test",
      };
      return stripLargeBlobs(
        await kounterFetch(
          `/api/tasks/${encodeURIComponent(taskId)}/bugfix/bugs/${encodeURIComponent(args.bugId)}/record-fix`,
          { method: "POST", body, timeoutMs: 120_000 }
        )
      );
    }

    case "kounter_bugfix_commit": {
      const taskId = await resolveTaskId(args);
      if (args?.dryRun === false) {
        return await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/commit`, {
          method: "POST",
          body: {
            bugIds: args.bugIds,
            files: args.files || [],
            message: args.message || "",
          },
        });
      }
      return await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/commit-preview`, {
        method: "POST",
        body: { bugIds: args.bugIds },
      });
    }

    case "kounter_checkpoint": {
      const taskId = await resolveTaskId(args);
      const base = `/api/tasks/${encodeURIComponent(taskId)}/checkpoints`;
      switch (args?.action) {
        case "list":
          return await kounterFetch(`${base}${buildQuery({ limit: args.limit })}`);
        case "capture":
          return await kounterFetch(`${base}/capture`, {
            method: "POST",
            body: { runId: args.runId, label: args.label, mode: args.mode },
          });
        case "finalize":
          return await kounterFetch(`${base}/finalize`, {
            method: "POST",
            body: { runId: args.runId, preTree: args.preTree, summary: args.summary },
          });
        case "preview_revert":
          return await kounterFetch(`${base}/preview`, {
            method: "POST",
            body: { targetTree: args.targetTree, checkpointBranch: args.checkpointBranch },
          });
        case "revert":
          return await kounterFetch(`${base}/revert`, {
            method: "POST",
            body: { targetTree: args.targetTree, runId: args.runId, rewindChat: Boolean(args.rewindChat) },
          });
        case "undo":
          return await kounterFetch(`${base}/undo`, { method: "POST", body: {} });
        default:
          throw new Error(`Unsupported checkpoint action: ${args?.action}`);
      }
    }

    case "kounter_typecheck": {
      const taskId = await resolveTaskId(args);
      const kind = args?.verifyKind || "typecheck";
      if (kind === "typecheck") {
        return await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/typecheck`, {
          method: "POST",
          body: { changedFiles: args?.changedFiles || [] },
          timeoutMs: 120_000,
        });
      }
      return await kounterFetch(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/verify`, {
        method: "POST",
        body: { kind },
        timeoutMs: 180_000,
      });
    }

    case "kounter_live_audit": {
      const taskId = await resolveTaskId(args);
      const base = `/api/tasks/${encodeURIComponent(taskId)}`;
      switch (args?.action) {
        case "get": {
          if (!args?.screenId) throw new Error("Cần screenId cho action 'get'.");
          return stripLargeBlobs(
            await kounterFetch(`${base}/live-audit${buildQuery({ screenId: args.screenId })}`)
          );
        }
        case "cluster": {
          const ids = Array.isArray(args?.screenIds) ? args.screenIds.join(",") : "";
          return stripLargeBlobs(
            await kounterFetch(`${base}/live-audit-cluster${buildQuery({ screenIds: ids })}`)
          );
        }
        case "prompt": {
          if (!args?.screenId) throw new Error("Cần screenId cho action 'prompt'.");
          return await kounterFetch(`${base}/visual-parity-prompt`, {
            method: "POST",
            body: { screenId: args.screenId, feedbackNote: args.feedbackNote || "" },
          });
        }
        case "capture_active":
          return stripLargeBlobs(
            await kounterFetch(`${base}/capture-live-active`, {
              method: "POST",
              body: { url: args.url || "" },
              timeoutMs: 120_000,
            })
          );
        case "capture_screen":
          if (!args?.screenId) throw new Error("Cần screenId cho action 'capture_screen'.");
          return stripLargeBlobs(
            await kounterFetch(`${base}/capture-live-screen`, {
              method: "POST",
              body: { screenId: args.screenId, url: args.url || "" },
              timeoutMs: 120_000,
            })
          );
        default:
          throw new Error(`Unsupported kounter_live_audit action: ${args?.action}`);
      }
    }

    case "kounter_bizflow": {
      const taskId = await resolveTaskId(args);
      const base = `/api/tasks/${encodeURIComponent(taskId)}/bizflow`;
      switch (args?.action) {
        case "get":
          return stripLargeBlobs(await kounterFetch(base));
        case "visual_map":
          return stripLargeBlobs(await kounterFetch(`${base}/visual-map`));
        case "resolve_gap":
          if (!args?.gapId) throw new Error("Cần gapId cho action 'resolve_gap'.");
          return stripLargeBlobs(
            await kounterFetch(`${base}/gaps/${encodeURIComponent(args.gapId)}`, {
              method: "PUT",
              body: {
                resolved: args.resolved !== false,
                resolutionNote: args.resolutionNote || "",
              },
            })
          );
        default:
          throw new Error(`Unsupported kounter_bizflow action: ${args?.action}`);
      }
    }

    case "kounter_tlgp": {
      const taskId = await resolveTaskId(args);
      const base = `/api/tasks/${encodeURIComponent(taskId)}`;
      const payload = args?.payload && typeof args.payload === "object" ? args.payload : {};
      switch (args?.action) {
        case "info":
          return stripLargeBlobs(await kounterFetch(`${base}/tlgp-info`));
        case "workspace":
          return stripLargeBlobs(
            await kounterFetch(
              `${base}/tlgp-workspace${buildQuery({ screenId: args.screenId, imagePath: args.imagePath })}`
            )
          );
        case "preview_prompt":
          return await kounterFetch(`${base}/tlgp-preview-prompt`, { method: "POST", body: payload });
        case "compile_docx":
          return await kounterFetch(`${base}/tlgp-compile-docx`, {
            method: "POST",
            body: payload,
            timeoutMs: 180_000,
          });
        case "push_gdocs":
          return await kounterFetch(`${base}/tlgp-push-gdocs`, {
            method: "POST",
            body: payload,
            timeoutMs: 180_000,
          });
        default:
          throw new Error(`Unsupported kounter_tlgp action: ${args?.action}`);
      }
    }

    case "kounter_vdi": {
      const taskId = await resolveTaskId(args);
      const base = `/api/tasks/${encodeURIComponent(taskId)}`;
      const payload = args?.payload && typeof args.payload === "object" ? args.payload : {};
      switch (args?.action) {
        case "status":
          return stripLargeBlobs(await kounterFetch(`${base}/vdi-files`));
        case "git_graph":
          return stripLargeBlobs(
            await kounterFetch(
              `${base}/vdi-git-graph${buildQuery({ baseRef: args.baseRef, limit: args.limit })}`
            )
          );
        case "pack":
          return stripLargeBlobs(await kounterFetch(`${base}/vdi-pack`, { method: "POST", body: payload }));
        case "copy":
          return await kounterFetch(`${base}/vdi-copy`, { method: "POST", body: payload });
        default:
          throw new Error(`Unsupported kounter_vdi action: ${args?.action}`);
      }
    }

    case "kounter_env_health": {
      const report = await kounterFetch("/api/env-check");
      if (args?.includeChromeStatus === true) {
        let chromeStatus = null;
        try {
          chromeStatus = await kounterFetch("/api/live-chrome/status?probeMain=1");
        } catch (err) {
          chromeStatus = { ok: false, error: err.message };
        }
        return { ...report, chromeStatus };
      }
      return report;
    }

    default: {
      const err = new Error(`Unknown tool: ${name}`);
      err.isUnknownTool = true;
      throw err;
    }
  }
}

function formatToolText(data) {
  let text = typeof data === "string" ? data : JSON.stringify(data, null, 2);
  if (text.length > MAX_TOOL_TEXT_CHARS) {
    if (typeof data === "string") {
      const notice = `\n\n...[truncated output at ${MAX_TOOL_TEXT_CHARS} chars; total ${text.length} chars]`;
      return `${text.slice(0, MAX_TOOL_TEXT_CHARS - notice.length)}${notice}`;
    }
    return JSON.stringify(
      {
        ok: Boolean(data?.ok ?? true),
        truncated: true,
        totalChars: text.length,
        preview: text.slice(0, MAX_TOOL_TEXT_CHARS - 512),
      },
      null,
      2
    );
  }
  return text;
}

// ---------------------------------------------------------------------------
// JSON-RPC Dispatcher
// ---------------------------------------------------------------------------

async function handleRpcMessage(msg) {
  if (!msg || typeof msg !== "object") return;
  const { id, method, params } = msg;

  // Notifications without id require no response
  if (method === "notifications/initialized" || method === "notifications/cancelled") {
    return;
  }

  switch (method) {
    case "initialize": {
      const clientProto = typeof params?.protocolVersion === "string" ? params.protocolVersion : DEFAULT_PROTOCOL_VERSION;
      sendResult(id, {
        protocolVersion: clientProto,
        capabilities: { tools: {} },
        serverInfo: SERVER_INFO,
      });
      return;
    }

    case "ping": {
      sendResult(id, {});
      return;
    }

    case "tools/list": {
      sendResult(id, { tools: TOOLS });
      return;
    }

    case "tools/call": {
      const toolName = params?.name;
      const toolArgs = params?.arguments && typeof params.arguments === "object" ? params.arguments : {};
      try {
        const result = await handleTool(toolName, toolArgs);
        sendResult(id, {
          content: [{ type: "text", text: formatToolText(result) }],
        });
      } catch (err) {
        if (err?.isUnknownTool) {
          sendError(id, -32602, err.message);
          return;
        }
        sendResult(id, {
          isError: true,
          content: [{ type: "text", text: err?.message || String(err) }],
        });
      }
      return;
    }

    default: {
      if (id !== undefined && id !== null) {
        sendError(id, -32601, `Method not found: ${method}`);
      }
    }
  }
}

process.stdin.on("data", (chunk) => {
  rxBuffer = Buffer.concat([rxBuffer, chunk]);
  drainMessages();
});

process.stdin.on("end", () => {
  stdinEnded = true;
  if (inFlightRpcCount === 0) {
    process.exit(0);
  }
});
