'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const zlib = require('zlib');
const crypto = require('crypto');
const { execFileSync } = require('child_process');

const payloadB64Path = process.argv[2];
if (!payloadB64Path || !fs.existsSync(payloadB64Path)) {
  console.error('Missing payload file.');
  process.exit(1);
}

const cwd = fs.realpathSync(process.cwd());
const skipPreflight = process.env.VDI_SKIP_PREFLIGHT === '1';
if (!skipPreflight) {
  if (!fs.existsSync(path.join(cwd, 'package.json')) || !fs.existsSync(path.join(cwd, 'angular.json'))) {
    console.error('[ERROR] Please run this script from the repository root (containing package.json & angular.json).');
    process.exit(1);
  }
}

const b64 = fs.readFileSync(payloadB64Path, 'utf8').replace(/\s+/g, '');
const gz = Buffer.from(b64, 'base64');
const manifest = JSON.parse(zlib.gunzipSync(gz).toString('utf8'));

const PROTECTED_DELETE_PATTERNS = [
  /^src\/app\/app\.routes\.ts$/i,
  /^src\/app\/app\.config\.ts$/i,
  /^src\/app\/layouts\//i,
  /^src\/app\/shared\//i,
  /^src\/app\/core\//i,
  /^src\/environments?\//i,
  /^src\/styles/i,
  /permission\.(guard|constants)\.ts$/i,
  /get-menus\.utils\.ts$/i,
  /\/index\.ts$/i,
  /\.service\.ts$/i,
  /^src\/assets\/i18n\/.+\.json$/i,
  /^package(-lock)?\.json$/i,
  /^angular\.json$/i,
  /^tsconfig.*\.json$/i,
];

function safeResolve(relPath) {
  if (typeof relPath !== 'string' || !relPath.trim()) {
    throw new Error('[SAFETY ABORT] Empty or invalid relative path in manifest.');
  }
  const norm = relPath.replace(/\\/g, '/');
  if (norm.startsWith('/') || /^[A-Za-z]:/.test(norm)) {
    throw new Error('[SAFETY ABORT] Absolute path rejected: ' + relPath);
  }
  const segs = norm.split('/');
  if (segs.some((s) => s === '..' || s === '.git')) {
    throw new Error('[SAFETY ABORT] Unsafe path segment rejected: ' + relPath);
  }
  const abs = path.resolve(cwd, norm);
  if (abs !== cwd && !abs.startsWith(cwd + path.sep)) {
    throw new Error('[SAFETY ABORT] Path escapes repository root: ' + relPath);
  }
  return abs;
}

function isProtectedDeletePath(relPath) {
  const norm = String(relPath || '').replace(/\\/g, '/');
  return PROTECTED_DELETE_PATTERNS.some((rx) => rx.test(norm));
}

function detectFileEol(raw, fallback) {
  const crlfCount = (raw.match(/\r\n/g) || []).length;
  const totalLf = (raw.match(/\n/g) || []).length;
  const bareLf = totalLf - crlfCount;
  if (crlfCount === 0 && bareLf === 0) return fallback;
  return crlfCount >= bareLf ? '\r\n' : '\n';
}

function probeDefaultEol() {
  // Probe canonical repo-standard files first (never app.routes.ts) so new files
  // inherit the repo's real EOL instead of accidental CRLF drift in app.routes.ts.
  for (const probe of [
    'package.json',
    'src/assets/i18n/vi.json',
    'src/main.ts',
    'src/app/app.config.ts',
  ]) {
    const p = path.join(cwd, probe);
    if (fs.existsSync(p)) {
      const txt = fs.readFileSync(p, 'utf8');
      const eol = detectFileEol(txt, null);
      if (eol) return eol;
    }
  }
  return process.platform === 'win32' ? '\r\n' : '\n';
}

const defaultEol = probeDefaultEol();

function normLf(s) {
  return s.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
}

function ensureParent(absPath) {
  fs.mkdirSync(path.dirname(absPath), { recursive: true });
}

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function findSubarrayAll(haystack, needle, useTrim) {
  if (!needle.length) return [];
  const out = [];
  const max = haystack.length - needle.length;
  for (let i = 0; i <= max; i++) {
    let match = true;
    for (let j = 0; j < needle.length; j++) {
      const a = useTrim ? haystack[i + j].trim() : haystack[i + j];
      const b = useTrim ? needle[j].trim() : needle[j];
      if (a !== b) {
        match = false;
        break;
      }
    }
    if (match) out.push(i);
  }
  return out;
}

function multisetCount(lines, useTrim) {
  const map = new Map();
  for (const l of lines) {
    const key = useTrim ? l.trim() : l;
    if (!key.trim()) continue;
    map.set(key, (map.get(key) || 0) + 1);
  }
  return map;
}

function nonEmptyLines(arr) {
  return (arr || []).filter((l) => l.trim().length > 0);
}

function isDistinctiveAnchorLine(line) {
  const trimmed = String(line || '').trim();
  if (trimmed.length < 20) return false;
  return !/^(\{|\}|\};|\)\s*;?|return;?|else\s*\{?|\/\/.*)$/.test(trimmed);
}

function trimLeadingBlanks(arr) {
  let i = 0;
  while (i < arr.length && arr[i].trim() === '') i++;
  return { slice: arr.slice(i), trimmedCount: i };
}

function trimTrailingBlanks(arr) {
  let end = arr.length;
  while (end > 0 && arr[end - 1].trim() === '') end--;
  return { slice: arr.slice(0, end), trimmedCount: arr.length - end };
}

function isHunkAlreadyApplied(lines, h, useTrim) {
  const pre = h.preContext || [];
  const add = h.addedLines || [];
  const rem = h.removedLines || [];
  const post = h.postContext || [];

  // Pure-deletion hunks must never short-circuit via [...pre, ...add, ...post] alone
  // if `rem` itself is still present in the file (e.g. when rem's tail matches pre's tail).
  if (rem.length > 0 && add.length === 0) {
    if (findSubarrayAll(lines, [...pre, ...rem, ...post], useTrim).length > 0) {
      return false;
    }
    const remDistinct = nonEmptyLines(rem).length >= 2 || rem.some(isDistinctiveAnchorLine);
    if (remDistinct && findSubarrayAll(lines, rem, useTrim).length > 0) {
      return false;
    }
    if ((pre.length > 0 || post.length > 0) && findSubarrayAll(lines, [...pre, ...post], useTrim).length > 0) {
      return true;
    }
    if (remDistinct && findSubarrayAll(lines, rem, useTrim).length === 0) {
      return true;
    }
    const addNonEmpty = nonEmptyLines(add);
    if (
      (addNonEmpty.length >= 4 || (addNonEmpty.length >= 3 && addNonEmpty.some(isDistinctiveAnchorLine))) &&
      findSubarrayAll(lines, add, useTrim).length > 0
    ) {
      return true;
    }
    return false;
  }

  if (findSubarrayAll(lines, [...pre, ...add, ...post], useTrim).length > 0) {
    return true;
  }

  if (rem.length === 0 && add.length > 0) {
    // If the exact unpatched [pre, post] slot is still intact, this hunk has NOT been applied yet.
    if (pre.length > 0 && post.length > 0 && findSubarrayAll(lines, [...pre, ...post], useTrim).length > 0) {
      return false;
    }
    const preClean = trimLeadingBlanks(pre).slice;
    const postClean = trimTrailingBlanks(post).slice;
    const preAnchorOk = nonEmptyLines(preClean).length >= 2;
    const postAnchorOk = nonEmptyLines(postClean).length >= 2;
    if (preAnchorOk && findSubarrayAll(lines, [...preClean, ...add], useTrim).length > 0) {
      return true;
    }
    if (postAnchorOk && findSubarrayAll(lines, [...add, ...postClean], useTrim).length > 0) {
      return true;
    }
    const preTail = trimLeadingBlanks(pre.slice(-3)).slice;
    if (nonEmptyLines(preTail).length >= 2 && findSubarrayAll(lines, [...preTail, ...add], useTrim).length > 0) {
      return true;
    }
    const postHead = trimTrailingBlanks(post.slice(0, 3)).slice;
    if (nonEmptyLines(postHead).length >= 2 && findSubarrayAll(lines, [...add, ...postHead], useTrim).length > 0) {
      return true;
    }
    // Single distinctive immediate anchor check
    for (let i = pre.length - 1; i >= 0 && pre.length - 1 - i <= 1; i--) {
      if (pre[i].trim() !== '') {
        if (isDistinctiveAnchorLine(pre[i])) {
          const anchorPlusBlanks = pre.slice(i);
          if (findSubarrayAll(lines, [...anchorPlusBlanks, ...add], useTrim).length > 0) {
            return true;
          }
        }
        break;
      }
    }
    for (let i = 0; i < post.length && i <= 1; i++) {
      if (post[i].trim() !== '') {
        if (isDistinctiveAnchorLine(post[i])) {
          const blanksPlusAnchor = post.slice(0, i + 1);
          if (findSubarrayAll(lines, [...add, ...blanksPlusAnchor], useTrim).length > 0) {
            return true;
          }
        }
        break;
      }
    }
    if (h.atEof && (nonEmptyLines(add).length >= 2 || add.some(isDistinctiveAnchorLine))) {
      if (findSubarrayAll(lines, add, useTrim).length > 0) {
        return true;
      }
    }
    const hasDistinctiveAdd = add.some((l) => l.trim().length >= 10);
    if (hasDistinctiveAdd && preAnchorOk && postAnchorOk) {
      const preHits = findSubarrayAll(lines, preClean, useTrim);
      const postHits = findSubarrayAll(lines, postClean, useTrim);
      for (const pIdx of preHits) {
        const spanStart = pIdx + preClean.length;
        for (const qIdx of postHits) {
          if (qIdx >= spanStart + add.length && qIdx - spanStart <= add.length + 25) {
            if (findSubarrayAll(lines.slice(spanStart, qIdx), add, useTrim).length > 0) return true;
          }
        }
      }
    }
    const addNonEmpty = nonEmptyLines(add);
    if (
      (addNonEmpty.length >= 4 || (addNonEmpty.length >= 3 && addNonEmpty.some(isDistinctiveAnchorLine))) &&
      findSubarrayAll(lines, add, useTrim).length > 0
    ) {
      return true;
    }
    return false;
  }

  // Replacement hunk (rem.length > 0 && add.length > 0)
  if (findSubarrayAll(lines, [...pre, ...rem, ...post], useTrim).length > 0) {
    const addNonEmpty = nonEmptyLines(add);
    if (
      (addNonEmpty.length >= 4 || (addNonEmpty.length >= 3 && addNonEmpty.some(isDistinctiveAnchorLine))) &&
      findSubarrayAll(lines, add, useTrim).length > 0
    ) {
      return true;
    }
    return false;
  }
  if (findSubarrayAll(lines, [...pre, ...rem], useTrim).length === 0) {
    if (pre.length && findSubarrayAll(lines, [...pre, ...add], useTrim).length === 1) return true;
    if (post.length && findSubarrayAll(lines, [...add, ...post], useTrim).length === 1) return true;
    if (
      findSubarrayAll(lines, rem, useTrim).length === 0 &&
      (nonEmptyLines(add).length >= 2 || add.some(isDistinctiveAnchorLine)) &&
      findSubarrayAll(lines, add, useTrim).length === 1
    ) {
      return true;
    }
  }
  return false;
}

function locateHunkSlot(lines, h, useTrim) {
  const pre = h.preContext || [];
  const rem = h.removedLines || [];
  const post = h.postContext || [];

  const strict = findSubarrayAll(lines, [...pre, ...rem, ...post], useTrim);
  if (strict.length === 1) {
    const s = strict[0] + pre.length;
    return { start: s, deleteCount: rem.length };
  }

  if (rem.length === 0) {
    const preClean = trimLeadingBlanks(pre).slice;
    if (nonEmptyLines(preClean).length >= 2) {
      const preHits = findSubarrayAll(lines, preClean, useTrim);
      if (preHits.length === 1) {
        return { start: preHits[0] + preClean.length, deleteCount: 0 };
      }
    }
    const postClean = trimTrailingBlanks(post).slice;
    if (nonEmptyLines(postClean).length >= 2) {
      const postHits = findSubarrayAll(lines, postClean, useTrim);
      if (postHits.length === 1) {
        return { start: postHits[0], deleteCount: 0 };
      }
    }
    // Shrinking suffix of pre (resilient across blank lines and edited outer context)
    for (let k = pre.length; k >= 2; k--) {
      const { slice } = trimLeadingBlanks(pre.slice(-k));
      const ne = nonEmptyLines(slice);
      if (ne.length < 2) continue;
      if (slice.length < preClean.length && ne.filter(isDistinctiveAnchorLine).length < 2) continue;
      const tailHits = findSubarrayAll(lines, slice, useTrim);
      if (tailHits.length === 1) {
        return { start: tailHits[0] + slice.length, deleteCount: 0 };
      }
    }
    // Shrinking prefix of post
    for (let k = post.length; k >= 2; k--) {
      const { slice } = trimTrailingBlanks(post.slice(0, k));
      const ne = nonEmptyLines(slice);
      if (ne.length < 2) continue;
      if (slice.length < postClean.length && ne.filter(isDistinctiveAnchorLine).length < 2) continue;
      const headHits = findSubarrayAll(lines, slice, useTrim);
      if (headHits.length === 1) {
        return { start: headHits[0], deleteCount: 0 };
      }
    }
    // Immediate single distinctive anchor line in pre (across at most 1 trailing blank line)
    for (let i = pre.length - 1; i >= 0 && pre.length - 1 - i <= 1; i--) {
      if (pre[i].trim() !== '') {
        const trailingBlanks = pre.length - 1 - i;
        if (isDistinctiveAnchorLine(pre[i])) {
          const aHits = findSubarrayAll(lines, [pre[i]], useTrim);
          if (aHits.length === 1) {
            let insertPos = aHits[0] + 1;
            if (trailingBlanks === 1 && lines[insertPos] !== undefined && lines[insertPos].trim() === '') {
              insertPos += 1;
            }
            return { start: insertPos, deleteCount: 0 };
          }
        }
        break;
      }
    }
    // Immediate single distinctive anchor line in post (across at most 1 leading blank line)
    for (let i = 0; i < post.length && i <= 1; i++) {
      if (post[i].trim() !== '') {
        const leadingBlanks = i;
        if (isDistinctiveAnchorLine(post[i])) {
          const aHits = findSubarrayAll(lines, [post[i]], useTrim);
          if (aHits.length === 1) {
            let insertPos = aHits[0];
            if (leadingBlanks === 1 && insertPos > 0 && lines[insertPos - 1].trim() === '') {
              insertPos -= 1;
            }
            return { start: insertPos, deleteCount: 0 };
          }
        }
        break;
      }
    }
    // EOF append fallback when hunk originally appended at end of file
    if (h.atEof === true && nonEmptyLines(post).length === 0) {
      const eofIdx = lines.length > 0 && lines[lines.length - 1] === '' ? lines.length - 1 : lines.length;
      return { start: eofIdx, deleteCount: 0 };
    }
  } else {
    const remHits = findSubarrayAll(lines, rem, useTrim);
    if (remHits.length === 1) {
      return { start: remHits[0], deleteCount: rem.length };
    }
    if (remHits.length > 1) {
      const preNonEmpty = nonEmptyLines(pre).slice(-2);
      const preTail = pre.slice(-2);
      const anchorPre = nonEmptyLines(preTail).length >= 2 ? preTail : preNonEmpty;
      if (anchorPre.length > 0) {
        const boundedPre = remHits.filter((idx) => {
          const aboveAll = nonEmptyLines(preTail).length >= 2
            ? lines.slice(Math.max(0, idx - anchorPre.length), idx)
            : nonEmptyLines(lines.slice(Math.max(0, idx - 6), idx)).slice(-anchorPre.length);
          if (aboveAll.length !== anchorPre.length) return false;
          return aboveAll.every((l, j) => (useTrim ? l.trim() === anchorPre[j].trim() : l === anchorPre[j]));
        });
        if (boundedPre.length === 1) {
          return { start: boundedPre[0], deleteCount: rem.length };
        }
      }
      const postHead = post.slice(0, 2);
      const anchorPost = nonEmptyLines(postHead).length >= 2 ? postHead : nonEmptyLines(post).slice(0, 2);
      if (anchorPost.length > 0) {
        const boundedPost = remHits.filter((idx) => {
          const belowAll = nonEmptyLines(postHead).length >= 2
            ? lines.slice(idx + rem.length, idx + rem.length + anchorPost.length)
            : nonEmptyLines(lines.slice(idx + rem.length, idx + rem.length + 6)).slice(0, anchorPost.length);
          if (belowAll.length !== anchorPost.length) return false;
          return belowAll.every((l, j) => (useTrim ? l.trim() === anchorPost[j].trim() : l === anchorPost[j]));
        });
        if (boundedPost.length === 1) {
          return { start: boundedPost[0], deleteCount: rem.length };
        }
      }
    }
  }
  return null;
}

function previewHunkSide(arr, fromEnd) {
  const ne = nonEmptyLines(arr);
  if (!ne.length) return '(empty)';
  const s = (fromEnd ? ne[ne.length - 1] : ne[0]).trim();
  return s.length > 72 ? s.slice(0, 69) + '...' : s;
}

function applyHunksToLines(origLines, hunks, relPath) {
  const lines = origLines.slice();
  let applied = 0;
  let usedTrim = false;
  const skippedHunks = [];
  const expectedRemovedExact = new Map();
  const expectedRemovedTrim = new Map();

  for (let hi = 0; hi < hunks.length; hi++) {
    const h = hunks[hi];
    if (isHunkAlreadyApplied(lines, h, false) || isHunkAlreadyApplied(lines, h, true)) {
      continue;
    }
    let slot = locateHunkSlot(lines, h, false);
    if (!slot) {
      slot = locateHunkSlot(lines, h, true);
      if (slot) usedTrim = true;
    }
    if (!slot) {
      const anchorPreview = previewHunkSide(h.preContext, true) !== '(empty)'
        ? previewHunkSide(h.preContext, true)
        : previewHunkSide(h.postContext, false);
      const changePreview = previewHunkSide(h.addedLines, false) !== '(empty)'
        ? '+ ' + previewHunkSide(h.addedLines, false)
        : '- ' + previewHunkSide(h.removedLines, false);
      const detail = 'Unmatched hunk #' + (hi + 1) + ' in ' + relPath + ' (anchor: "' + anchorPreview + '", change: "' + changePreview + '")';
      if (process.env.VDI_SKIP_UNMATCHED === '1') {
        skippedHunks.push(detail);
        continue;
      }
      throw new Error(
        '[SAFETY ABORT] ' +
          detail +
          '. Target branch may lack the surrounding code block; rebase/update branch first or set $env:VDI_SKIP_UNMATCHED="1" to skip unmatched branch-only hunks.'
      );
    }
    for (const rl of h.removedLines || []) {
      const trimmed = rl.trim();
      if (!trimmed) continue;
      expectedRemovedExact.set(rl, (expectedRemovedExact.get(rl) || 0) + 1);
      expectedRemovedTrim.set(trimmed, (expectedRemovedTrim.get(trimmed) || 0) + 1);
    }
    lines.splice(slot.start, slot.deleteCount, ...(h.addedLines || []));
    applied++;
  }

  if (applied > 0) {
    const beforeMap = multisetCount(origLines, usedTrim);
    const afterMap = multisetCount(lines, usedTrim);
    const expectedRemoved = usedTrim ? expectedRemovedTrim : expectedRemovedExact;
    for (const [k, count] of beforeMap.entries()) {
      const allowedLoss = expectedRemoved.get(k) || 0;
      const afterCount = afterMap.get(k) || 0;
      if (afterCount + allowedLoss < count) {
        throw new Error('[SAFETY ABORT] Unexpected line deletion detected in ' + relPath + ': ' + k);
      }
    }
  }

  return { lines, applied, skippedHunks };
}

function isObj(v) {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

function deepEq(a, b) {
  if (a === b) return true;
  if (typeof a !== typeof b || a === null || b === null) return false;
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    return a.every((v, i) => deepEq(v, b[i]));
  }
  if (isObj(a) && isObj(b)) {
    const ka = Object.keys(a);
    const kb = Object.keys(b);
    if (ka.length !== kb.length) return false;
    return ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && deepEq(a[k], b[k]));
  }
  return false;
}

function countLeaves(obj) {
  if (!isObj(obj)) return 1;
  let sum = 0;
  for (const k of Object.keys(obj)) sum += countLeaves(obj[k]);
  return sum;
}

function mergeDelta(target, delta) {
  let changed = 0;
  for (const key of Object.keys(delta)) {
    const dVal = delta[key];
    if (isObj(dVal) && isObj(target[key])) {
      changed += mergeDelta(target[key], dVal);
    } else if (!Object.prototype.hasOwnProperty.call(target, key) || !deepEq(target[key], dVal)) {
      target[key] = dVal;
      changed++;
    }
  }
  return changed;
}

function detectJsonIndent(raw) {
  const m = raw.match(/\n([ \t]+)"/);
  return m ? m[1] : '  ';
}

function chunkStageDir() {
  const repoTag = sha256Hex(Buffer.from(cwd, 'utf8')).slice(0, 12);
  return path.join(os.tmpdir(), 'vdi-chunks-' + repoTag);
}

// ===========================================================================
// PRE-FLIGHT DIRTY WORKING TREE CHECK (VDI safety guard)
// ===========================================================================
const allTargetPaths = new Set();
for (const item of manifest.tier1A || []) allTargetPaths.add(String(item.path || '').replace(/\\/g, '/'));
for (const item of manifest.tier1AChunks || []) allTargetPaths.add(String(item.path || '').replace(/\\/g, '/'));
for (const item of manifest.tier1B || []) allTargetPaths.add(String(item.path || '').replace(/\\/g, '/'));
for (const item of manifest.tier2 || []) allTargetPaths.add(String(item.path || '').replace(/\\/g, '/'));
for (const item of manifest.tier3 || []) allTargetPaths.add(String(item.path || '').replace(/\\/g, '/'));
for (const rel of manifest.deletes || []) allTargetPaths.add(String(rel || '').replace(/\\/g, '/'));

if (!skipPreflight && process.env.VDI_ALLOW_DIRTY !== '1') {
  try {
    const porcelain = execFileSync('git', ['status', '--porcelain', '-z'], { cwd, encoding: 'utf8' });
    if (porcelain) {
      const dirtyConflicts = [];
      const dirtyOther = [];
      const entries = porcelain.split('\0').filter(Boolean);
      for (let i = 0; i < entries.length; i++) {
        const rec = entries[i];
        if (rec.length < 4) continue;
        const st = rec.slice(0, 2);
        const rel = rec.slice(3).replace(/\\/g, '/');
        if (st.includes('R') || st.includes('C')) i++;
        if (/^vdi-apply.*\.ps1$/i.test(path.posix.basename(rel))) continue;
        if (allTargetPaths.has(rel)) {
          dirtyConflicts.push(rel);
        } else {
          dirtyOther.push(rel);
        }
      }
      if (dirtyConflicts.length > 0) {
        throw new Error(
          '[SAFETY ABORT] Target files have uncommitted local edits on VDI (' +
            dirtyConflicts.slice(0, 5).join(', ') +
            (dirtyConflicts.length > 5 ? ', ...' : '') +
            '). Commit/stash them first, or set $env:VDI_ALLOW_DIRTY="1" to force apply.'
        );
      }
      if (dirtyOther.length > 0) {
        console.log('[WARN] Working tree has ' + dirtyOther.length + ' unrelated uncommitted file(s) (untouched by this script).');
      }
    }
  } catch (err) {
    if (err && String(err.message || '').startsWith('[SAFETY ABORT]')) {
      throw err;
    }
  }
}

// ===========================================================================
// PHASE 1: VALIDATE & COMPUTE ALL OPERATIONS IN MEMORY (0 BYTES TOUCHED!)
// ===========================================================================
const stats = { created: [], updated: [], patched: [], already: [], deleted: [], stagedChunks: [], skippedHunks: [] };
const plannedWrites = [];
const plannedDeletes = [];
const plannedChunkWrites = [];
const plannedChunkCleanups = [];

// Tier 1A: Complete binary assets
for (const item of manifest.tier1A || []) {
  const abs = safeResolve(item.path);
  const targetBuf = Buffer.from(item.b64, 'base64');
  if (item.sha256 && sha256Hex(targetBuf) !== item.sha256) {
    throw new Error('[SAFETY ABORT] SHA-256 checksum mismatch for binary ' + item.path);
  }
  if (!fs.existsSync(abs)) {
    plannedWrites.push({ abs, data: targetBuf, encoding: null });
    stats.created.push(item.path);
  } else {
    const curBuf = fs.readFileSync(abs);
    if (curBuf.equals(targetBuf)) {
      stats.already.push(item.path);
    } else {
      plannedWrites.push({ abs, data: targetBuf, encoding: null });
      stats.updated.push(item.path);
    }
  }
}

// Tier 1A Chunks: Lossless multi-part binary reassembly for single large assets (>145KB)
for (const item of manifest.tier1AChunks || []) {
  const abs = safeResolve(item.path);
  const partIdx = Number(item.partIndex);
  const totalParts = Number(item.totalParts);
  const expectedSha = String(item.sha256 || '');
  if (!Number.isInteger(partIdx) || !Number.isInteger(totalParts) || partIdx < 1 || partIdx > totalParts || !expectedSha) {
    throw new Error('[SAFETY ABORT] Invalid binary chunk metadata for ' + item.path);
  }
  if (fs.existsSync(abs) && sha256Hex(fs.readFileSync(abs)) === expectedSha) {
    stats.already.push(item.path);
    continue;
  }
  const chunkBuf = Buffer.from(item.chunkB64, 'base64');
  const stageDir = chunkStageDir();
  const partPath = (idx) => path.join(stageDir, expectedSha + '.part.' + idx);

  const partBuffers = new Map();
  partBuffers.set(partIdx, chunkBuf);
  for (let i = 1; i <= totalParts; i++) {
    if (i === partIdx) continue;
    const p = partPath(i);
    if (fs.existsSync(p)) {
      partBuffers.set(i, fs.readFileSync(p));
    }
  }

  if (partBuffers.size < totalParts) {
    plannedChunkWrites.push({ stageDir, abs: partPath(partIdx), data: chunkBuf });
    stats.stagedChunks.push(item.path + ' (part ' + partIdx + '/' + totalParts + ')');
  } else {
    const ordered = [];
    for (let i = 1; i <= totalParts; i++) ordered.push(partBuffers.get(i));
    const fullBuf = Buffer.concat(ordered);
    if (sha256Hex(fullBuf) !== expectedSha) {
      throw new Error('[SAFETY ABORT] Reassembled binary SHA-256 mismatch for ' + item.path);
    }
    const existed = fs.existsSync(abs);
    plannedWrites.push({ abs, data: fullBuf, encoding: null });
    if (existed) stats.updated.push(item.path);
    else stats.created.push(item.path);
    for (let i = 1; i <= totalParts; i++) plannedChunkCleanups.push(partPath(i));
  }
}

// Tier 1B: Module-owned & new text files
for (const item of manifest.tier1B || []) {
  const abs = safeResolve(item.path);
  const targetLf = Buffer.from(item.contentB64, 'base64').toString('utf8');
  if (item.sha256 && sha256Hex(Buffer.from(targetLf, 'utf8')) !== item.sha256) {
    throw new Error('[SAFETY ABORT] SHA-256 checksum mismatch for text file ' + item.path);
  }
  const targetHasBom = targetLf.startsWith('\uFEFF');
  const targetBody = targetHasBom ? targetLf.slice(1) : targetLf;
  if (!fs.existsSync(abs)) {
    const outBody = defaultEol === '\n' ? targetBody : targetBody.replace(/\n/g, defaultEol);
    const out = targetHasBom ? '\uFEFF' + outBody : outBody;
    plannedWrites.push({ abs, data: out, encoding: 'utf8' });
    stats.created.push(item.path);
  } else {
    const raw = fs.readFileSync(abs, 'utf8');
    const curHasBom = raw.startsWith('\uFEFF');
    const curBody = curHasBom ? raw.slice(1) : raw;
    if (normLf(curBody) === targetBody) {
      stats.already.push(item.path);
    } else {
      const fileEol = detectFileEol(curBody, defaultEol);
      const outBody = fileEol === '\n' ? targetBody : targetBody.replace(/\n/g, fileEol);
      const out = (curHasBom || targetHasBom) ? '\uFEFF' + outBody : outBody;
      plannedWrites.push({ abs, data: out, encoding: 'utf8' });
      stats.updated.push(item.path);
    }
  }
}

// Tier 2: Context-aware surgical hunk patches (validated completely in memory!)
for (const item of manifest.tier2 || []) {
  const abs = safeResolve(item.path);
  if (!fs.existsSync(abs)) {
    throw new Error('[SAFETY ABORT] Shared target file missing on VDI: ' + item.path);
  }
  const raw = fs.readFileSync(abs, 'utf8');
  const hasBom = raw.startsWith('\uFEFF');
  const body = hasBom ? raw.slice(1) : raw;
  const fileEol = detectFileEol(body, defaultEol);
  const origLines = normLf(body).split('\n');
  const { lines: nextLines, applied, skippedHunks } = applyHunksToLines(origLines, item.hunks, item.path);
  if (skippedHunks && skippedHunks.length > 0) {
    stats.skippedHunks.push(...skippedHunks);
  }
  if (applied === 0) {
    stats.already.push(item.path);
  } else {
    const out = (hasBom ? '\uFEFF' : '') + nextLines.join(fileEol);
    plannedWrites.push({ abs, data: out, encoding: 'utf8' });
    stats.patched.push(item.path);
  }
}

// Tier 3: Structured JSON deep-merge (zero key loss, validated completely in memory!)
for (const item of manifest.tier3 || []) {
  const abs = safeResolve(item.path);
  if (!fs.existsSync(abs)) {
    throw new Error('[SAFETY ABORT] JSON target file missing on VDI: ' + item.path);
  }
  const raw = fs.readFileSync(abs, 'utf8');
  const hasBom = raw.startsWith('\uFEFF');
  const body = hasBom ? raw.slice(1) : raw;
  const fileEol = detectFileEol(body, defaultEol);
  const indent = detectJsonIndent(body);
  const trailingNl = body.endsWith('\n');
  const obj = JSON.parse(body);
  const leavesBefore = countLeaves(obj);
  const changed = mergeDelta(obj, item.delta);
  const leavesAfter = countLeaves(obj);
  if (leavesAfter < leavesBefore) {
    throw new Error('[SAFETY ABORT] JSON leaves dropped in ' + item.path);
  }
  if (changed === 0) {
    stats.already.push(item.path);
  } else {
    let out = JSON.stringify(obj, null, indent);
    if (trailingNl) out += '\n';
    if (fileEol !== '\n') out = out.replace(/\n/g, fileEol);
    if (hasBom) out = '\uFEFF' + out;
    plannedWrites.push({ abs, data: out, encoding: 'utf8' });
    stats.patched.push(item.path);
  }
}

// Deletions (non-shared files only, double-checked in engine)
for (const rel of manifest.deletes || []) {
  if (isProtectedDeletePath(rel)) {
    throw new Error('[SAFETY ABORT] Refusing to delete protected/shared path on VDI: ' + rel);
  }
  const abs = safeResolve(rel);
  if (fs.existsSync(abs)) {
    plannedDeletes.push(abs);
    stats.deleted.push(rel);
  } else {
    stats.already.push(rel);
  }
}

// ===========================================================================
// PHASE 2: ATOMIC COMMIT (all validations passed 100%)
// ===========================================================================
for (const cw of plannedChunkWrites) {
  fs.mkdirSync(cw.stageDir, { recursive: true });
  fs.writeFileSync(cw.abs, cw.data);
}
for (const w of plannedWrites) {
  ensureParent(w.abs);
  if (w.encoding) fs.writeFileSync(w.abs, w.data, w.encoding);
  else fs.writeFileSync(w.abs, w.data);
}
for (const delAbs of plannedDeletes) {
  if (fs.existsSync(delAbs)) fs.unlinkSync(delAbs);
}
for (const p of plannedChunkCleanups) {
  try {
    if (fs.existsSync(p)) fs.unlinkSync(p);
  } catch (_) {}
}

// Protect VDI repo from accidentally committing vdi-apply*.ps1 to GitLab
if (!skipPreflight) {
  try {
    const excludeFile = path.join(cwd, '.git', 'info', 'exclude');
    if (fs.existsSync(excludeFile)) {
      const cur = fs.readFileSync(excludeFile, 'utf8');
      if (!cur.includes('vdi-apply*.ps1')) {
        fs.appendFileSync(excludeFile, '\nvdi-apply*.ps1\nvdi-apply-assets-*.ps1\nvdi-apply-part-*.ps1\n', 'utf8');
      }
    }
  } catch (_) {}
}

console.log('=== VDI POST-APPLY AUDIT ===');
console.log('[+] Created new files   :', stats.created.length, stats.created);
console.log('[~] Updated files       :', stats.updated.length, stats.updated);
console.log('[*] Surgically patched  :', stats.patched.length, stats.patched);
console.log('[=] Already up-to-date  :', stats.already.length);
console.log('[-] Deleted files       :', stats.deleted.length, stats.deleted);
if (stats.stagedChunks.length > 0) {
  console.log('[>] Staged binary parts :', stats.stagedChunks.length, stats.stagedChunks);
}
if (stats.skippedHunks.length > 0) {
  console.log('[!] Skipped branch hunks:', stats.skippedHunks.length, stats.skippedHunks);
}
if (!skipPreflight) {
  try {
    const sharedPaths = [...(manifest.tier2 || []), ...(manifest.tier3 || [])].map((x) => x.path);
    if (sharedPaths.length) {
      const ns = execFileSync('git', ['diff', '--numstat', '--', ...sharedPaths], { cwd, encoding: 'utf8' }).trim();
      if (ns) console.log('--- Shared files git diff --numstat ---\n' + ns);
    }
  } catch (_) {}
}
