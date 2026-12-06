export type LineDiffKind = 'added' | 'modified' | 'deleted';

export interface DiffHunk {
  startLine: number;
  endLine: number;
  kind: LineDiffKind;
}

export interface LineDiffResult {
  markers: Map<number, LineDiffKind>;
  hunks: DiffHunk[];
  added: number;
  modified: number;
  deleted: number;
  unchanged: boolean;
}

export interface UnifiedDiffLine {
  kind: 'ctx' | 'add' | 'del' | 'hunk';
  oldLine?: number;
  newLine?: number;
  text: string;
}

export interface SplitDiffRow {
  leftLine?: number;
  left: string;
  leftKind: 'ctx' | 'del' | 'hunk' | 'empty';
  rightLine?: number;
  right: string;
  rightKind: 'ctx' | 'add' | 'hunk' | 'empty';
}

interface EditOp {
  kind: 'eq' | 'del' | 'add';
  oldStart: number; // 0-based
  newStart: number; // 0-based
  count: number;
}

const MAX_MYERS_D = 500;

function splitNormalizedLines(text: string): string[] {
  if (!text) return [];
  return text.replace(/\r\n/g, '\n').split('\n');
}

/**
 * Fast Myers O((N+M)D) line diff with common prefix/suffix trimming.
 * Falls back to a single replacement block if the edit distance exceeds `MAX_MYERS_D`
 * so huge minified or rewritten files never block the UI thread.
 */
function computeEditOps(oldLines: string[], newLines: string[]): EditOp[] {
  const nTotal = oldLines.length;
  const mTotal = newLines.length;

  let prefix = 0;
  const minLen = Math.min(nTotal, mTotal);
  while (prefix < minLen && oldLines[prefix] === newLines[prefix]) {
    prefix += 1;
  }

  let suffix = 0;
  while (
    suffix < minLen - prefix &&
    oldLines[nTotal - 1 - suffix] === newLines[mTotal - 1 - suffix]
  ) {
    suffix += 1;
  }

  const ops: EditOp[] = [];
  if (prefix > 0) {
    ops.push({ kind: 'eq', oldStart: 0, newStart: 0, count: prefix });
  }

  const n = nTotal - prefix - suffix;
  const m = mTotal - prefix - suffix;

  if (n === 0 && m > 0) {
    ops.push({ kind: 'add', oldStart: prefix, newStart: prefix, count: m });
  } else if (m === 0 && n > 0) {
    ops.push({ kind: 'del', oldStart: prefix, newStart: prefix, count: n });
  } else if (n > 0 && m > 0) {
    const midOps = myersDiffSlice(oldLines, newLines, prefix, n, m);
    for (const op of midOps) {
      ops.push(op);
    }
  }

  if (suffix > 0) {
    ops.push({
      kind: 'eq',
      oldStart: nTotal - suffix,
      newStart: mTotal - suffix,
      count: suffix,
    });
  }

  return ops;
}

function myersDiffSlice(
  oldLines: string[],
  newLines: string[],
  offset: number,
  n: number,
  m: number,
): EditOp[] {
  const maxD = Math.min(n + m, MAX_MYERS_D);
  const vSize = 2 * maxD + 1;
  const vOffset = maxD;
  const v = new Int32Array(vSize);
  const trace: Int32Array[] = [];

  let foundD = -1;
  for (let d = 0; d <= maxD; d += 1) {
    trace.push(v.slice());
    for (let k = -d; k <= d; k += 2) {
      const idx = k + vOffset;
      let x: number;
      if (k === -d || (k !== d && v[idx - 1] < v[idx + 1])) {
        x = v[idx + 1];
      } else {
        x = v[idx - 1] + 1;
      }
      let y = x - k;
      while (x < n && y < m && oldLines[offset + x] === newLines[offset + y]) {
        x += 1;
        y += 1;
      }
      v[idx] = x;
      if (x >= n && y >= m) {
        foundD = d;
        break;
      }
    }
    if (foundD >= 0) break;
  }

  if (foundD < 0) {
    // Graceful cap for huge rewrites
    return [
      { kind: 'del', oldStart: offset, newStart: offset, count: n },
      { kind: 'add', oldStart: offset + n, newStart: offset, count: m },
    ];
  }

  // Backtrack edit steps in reverse
  const revSteps: ('eq' | 'del' | 'add')[] = [];
  let x = n;
  let y = m;
  for (let d = foundD; d > 0; d -= 1) {
    const prevV = trace[d];
    const k = x - y;
    const idx = k + vOffset;
    let prevK: number;
    if (k === -d || (k !== d && prevV[idx - 1] < prevV[idx + 1])) {
      prevK = k + 1;
    } else {
      prevK = k - 1;
    }
    const prevX = prevV[prevK + vOffset];
    const prevY = prevX - prevK;

    while (x > prevX && y > prevY) {
      revSteps.push('eq');
      x -= 1;
      y -= 1;
    }
    if (x === prevX) {
      revSteps.push('add');
      y -= 1;
    } else {
      revSteps.push('del');
      x -= 1;
    }
  }
  while (x > 0 && y > 0) {
    revSteps.push('eq');
    x -= 1;
    y -= 1;
  }
  while (x > 0) {
    revSteps.push('del');
    x -= 1;
  }
  while (y > 0) {
    revSteps.push('add');
    y -= 1;
  }

  revSteps.reverse();
  const out: EditOp[] = [];
  let ox = offset;
  let ny = offset;
  for (const st of revSteps) {
    const last = out[out.length - 1];
    if (last && last.kind === st) {
      last.count += 1;
    } else {
      out.push({ kind: st, oldStart: ox, newStart: ny, count: 1 });
    }
    if (st === 'eq') {
      ox += 1;
      ny += 1;
    } else if (st === 'del') {
      ox += 1;
    } else {
      ny += 1;
    }
  }
  return out;
}

/**
 * Computes per-line Git gutter markers (`added` / `modified` / `deleted`) and navigable hunks.
 */
export function computeLineDiff(baseText: string, currText: string): LineDiffResult {
  const markers = new Map<number, LineDiffKind>();
  const hunks: DiffHunk[] = [];

  if (baseText.replace(/\r\n/g, '\n') === currText.replace(/\r\n/g, '\n')) {
    return { markers, hunks, added: 0, modified: 0, deleted: 0, unchanged: true };
  }

  const oldLines = splitNormalizedLines(baseText);
  const newLines = splitNormalizedLines(currText);
  const ops = computeEditOps(oldLines, newLines);

  let added = 0;
  let modified = 0;
  let deleted = 0;

  let i = 0;
  while (i < ops.length) {
    const op = ops[i];
    if (op.kind === 'eq') {
      i += 1;
      continue;
    }

    // Group adjacent del + add blocks into a single hunk (del+add = modified lines + excess add/del)
    let delCount = 0;
    let addCount = 0;
    let hunkNewStart = op.newStart;
    while (i < ops.length && ops[i].kind !== 'eq') {
      const cur = ops[i];
      if (cur.kind === 'del') delCount += cur.count;
      else addCount += cur.count;
      i += 1;
    }

    if (delCount > 0 && addCount > 0) {
      const modCount = Math.min(delCount, addCount);
      const extraAdd = addCount - modCount;
      const extraDel = delCount - modCount;
      modified += modCount;
      added += extraAdd;
      deleted += extraDel;

      const startLine = hunkNewStart + 1;
      for (let k = 0; k < modCount; k += 1) {
        markers.set(startLine + k, 'modified');
      }
      for (let k = modCount; k < addCount; k += 1) {
        markers.set(startLine + k, 'added');
      }
      hunks.push({
        startLine,
        endLine: startLine + addCount - 1,
        kind: 'modified',
      });
    } else if (addCount > 0) {
      added += addCount;
      const startLine = hunkNewStart + 1;
      for (let k = 0; k < addCount; k += 1) {
        markers.set(startLine + k, 'added');
      }
      hunks.push({
        startLine,
        endLine: startLine + addCount - 1,
        kind: 'added',
      });
    } else if (delCount > 0) {
      deleted += delCount;
      const anchor = Math.max(1, Math.min(newLines.length || 1, hunkNewStart));
      if (!markers.has(anchor)) {
        markers.set(anchor, 'deleted');
      }
      hunks.push({ startLine: anchor, endLine: anchor, kind: 'deleted' });
    }
  }

  return {
    markers,
    hunks,
    added,
    modified,
    deleted,
    unchanged: hunks.length === 0,
  };
}

/**
 * Builds crisp Unified and Side-by-side Split Diff views directly in memory (with real line numbers)
 * so switching `Code | Diff` in Code Workbench is instant and reflects unsaved edits live.
 */
export function buildInlineDiffViews(
  baseText: string,
  currText: string,
  contextLines = 3,
): { unified: UnifiedDiffLine[]; split: SplitDiffRow[] } {
  const oldLines = splitNormalizedLines(baseText);
  const newLines = splitNormalizedLines(currText);
  if (
    oldLines.length === newLines.length &&
    oldLines.every((l, idx) => l === newLines[idx])
  ) {
    return { unified: [], split: [] };
  }

  const ops = computeEditOps(oldLines, newLines);
  const unified: UnifiedDiffLine[] = [];
  const split: SplitDiffRow[] = [];

  // Collect change-block indices so we only render `contextLines` around real edits
  const hasChange = ops.some((o) => o.kind !== 'eq');
  if (!hasChange) return { unified, split };

  for (let i = 0; i < ops.length; i += 1) {
    const op = ops[i];
    if (op.kind === 'eq') {
      const isFirst = i === 0;
      const isLast = i === ops.length - 1;
      if (isFirst) {
        const start = Math.max(0, op.count - contextLines);
        if (start > 0) {
          const hdr = `@@ -${op.oldStart + start + 1} +${op.newStart + start + 1} @@`;
          unified.push({ kind: 'hunk', text: hdr });
          split.push({ left: hdr, leftKind: 'hunk', right: hdr, rightKind: 'hunk' });
        }
        for (let k = start; k < op.count; k += 1) {
          const txt = newLines[op.newStart + k] ?? '';
          unified.push({
            kind: 'ctx',
            oldLine: op.oldStart + k + 1,
            newLine: op.newStart + k + 1,
            text: txt,
          });
          split.push({
            leftLine: op.oldStart + k + 1,
            left: txt,
            leftKind: 'ctx',
            rightLine: op.newStart + k + 1,
            right: txt,
            rightKind: 'ctx',
          });
        }
      } else if (isLast) {
        const end = Math.min(op.count, contextLines);
        for (let k = 0; k < end; k += 1) {
          const txt = newLines[op.newStart + k] ?? '';
          unified.push({
            kind: 'ctx',
            oldLine: op.oldStart + k + 1,
            newLine: op.newStart + k + 1,
            text: txt,
          });
          split.push({
            leftLine: op.oldStart + k + 1,
            left: txt,
            leftKind: 'ctx',
            rightLine: op.newStart + k + 1,
            right: txt,
            rightKind: 'ctx',
          });
        }
      } else if (op.count <= contextLines * 2) {
        for (let k = 0; k < op.count; k += 1) {
          const txt = newLines[op.newStart + k] ?? '';
          unified.push({
            kind: 'ctx',
            oldLine: op.oldStart + k + 1,
            newLine: op.newStart + k + 1,
            text: txt,
          });
          split.push({
            leftLine: op.oldStart + k + 1,
            left: txt,
            leftKind: 'ctx',
            rightLine: op.newStart + k + 1,
            right: txt,
            rightKind: 'ctx',
          });
        }
      } else {
        for (let k = 0; k < contextLines; k += 1) {
          const txt = newLines[op.newStart + k] ?? '';
          unified.push({
            kind: 'ctx',
            oldLine: op.oldStart + k + 1,
            newLine: op.newStart + k + 1,
            text: txt,
          });
          split.push({
            leftLine: op.oldStart + k + 1,
            left: txt,
            leftKind: 'ctx',
            rightLine: op.newStart + k + 1,
            right: txt,
            rightKind: 'ctx',
          });
        }
        const nextStart = op.count - contextLines;
        const hdr = `@@ -${op.oldStart + nextStart + 1} +${op.newStart + nextStart + 1} @@`;
        unified.push({ kind: 'hunk', text: hdr });
        split.push({ left: hdr, leftKind: 'hunk', right: hdr, rightKind: 'hunk' });
        for (let k = nextStart; k < op.count; k += 1) {
          const txt = newLines[op.newStart + k] ?? '';
          unified.push({
            kind: 'ctx',
            oldLine: op.oldStart + k + 1,
            newLine: op.newStart + k + 1,
            text: txt,
          });
          split.push({
            leftLine: op.oldStart + k + 1,
            left: txt,
            leftKind: 'ctx',
            rightLine: op.newStart + k + 1,
            right: txt,
            rightKind: 'ctx',
          });
        }
      }
      continue;
    }

    // Merge consecutive del/add ops to align side-by-side rows cleanly
    const dels: { line: number; text: string }[] = [];
    const adds: { line: number; text: string }[] = [];
    let j = i;
    while (j < ops.length && ops[j].kind !== 'eq') {
      const cur = ops[j];
      if (cur.kind === 'del') {
        for (let k = 0; k < cur.count; k += 1) {
          const txt = oldLines[cur.oldStart + k] ?? '';
          dels.push({ line: cur.oldStart + k + 1, text: txt });
          unified.push({ kind: 'del', oldLine: cur.oldStart + k + 1, text: txt });
        }
      } else {
        for (let k = 0; k < cur.count; k += 1) {
          const txt = newLines[cur.newStart + k] ?? '';
          adds.push({ line: cur.newStart + k + 1, text: txt });
          unified.push({ kind: 'add', newLine: cur.newStart + k + 1, text: txt });
        }
      }
      j += 1;
    }
    i = j - 1;

    const rows = Math.max(dels.length, adds.length);
    for (let r = 0; r < rows; r += 1) {
      const dl = dels[r];
      const al = adds[r];
      split.push({
        leftLine: dl?.line,
        left: dl?.text ?? '',
        leftKind: dl ? 'del' : 'empty',
        rightLine: al?.line,
        right: al?.text ?? '',
        rightKind: al ? 'add' : 'empty',
      });
    }
  }

  return { unified, split };
}
