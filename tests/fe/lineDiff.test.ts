import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { buildInlineDiffViews, computeLineDiff } from '../../src/lib/lineDiff.ts';

describe('computeLineDiff', () => {
  it('happy: identical text is unchanged', () => {
    const r = computeLineDiff('a\nb\nc', 'a\nb\nc');
    assert.equal(r.unchanged, true);
    assert.equal(r.hunks.length, 0);
  });

  it('edge: both empty is unchanged', () => {
    assert.equal(computeLineDiff('', '').unchanged, true);
  });

  it('edge: CRLF vs LF is treated as unchanged', () => {
    assert.equal(computeLineDiff('a\r\nb\r\n', 'a\nb\n').unchanged, true);
  });

  it('edge: a single added space is detected as modified line', () => {
    const r = computeLineDiff('const a = 1;\nconst b = 2;', 'const a = 1; \nconst b = 2;');
    assert.equal(r.unchanged, false);
    assert.equal(r.modified, 1);
    assert.equal(r.markers.get(1), 'modified');
    assert.equal(r.markers.has(2), false);
  });

  it('happy: appended lines are added', () => {
    const r = computeLineDiff('a\nb', 'a\nb\nc\nd');
    assert.equal(r.added, 2);
    assert.equal(r.modified, 0);
    assert.deepEqual(r.hunks, [{ startLine: 3, endLine: 4, kind: 'added' }]);
  });

  it('happy: removed lines produce a deleted anchor', () => {
    const r = computeLineDiff('a\nb\nc', 'a\nc');
    assert.equal(r.deleted, 1);
    assert.equal(r.hunks[0].kind, 'deleted');
    assert.ok(r.hunks[0].startLine >= 1);
  });

  it('edge: empty base -> everything added', () => {
    const r = computeLineDiff('', 'x\ny');
    assert.equal(r.added, 2);
  });

  it('edge: empty current -> deleted anchored at line 1', () => {
    const r = computeLineDiff('x\ny', '');
    assert.equal(r.deleted, 2);
    assert.equal(r.hunks[0].startLine, 1);
  });

  it('edge: trailing newline difference is still a change', () => {
    assert.equal(computeLineDiff('a\nb', 'a\nb\n').unchanged, false);
  });

  it('edge: huge rewritten file finishes quickly', () => {
    const base = Array.from({ length: 6000 }, (_, i) => `line-${i}`).join('\n');
    const curr = Array.from({ length: 6000 }, (_, i) => `other-${i}`).join('\n');
    const t0 = performance.now();
    const r = computeLineDiff(base, curr);
    assert.equal(r.unchanged, false);
    assert.ok(performance.now() - t0 < 2000, 'diff must not block the UI thread');
  });
});

describe('buildInlineDiffViews', () => {
  it('happy: identical returns empty views', () => {
    assert.deepEqual(buildInlineDiffViews('a\nb', 'a\nb'), { unified: [], split: [] });
  });

  it('happy: unified view contains add + del with real line numbers', () => {
    const { unified, split } = buildInlineDiffViews('a\nb\nc', 'a\nB\nc');
    const del = unified.find((l) => l.kind === 'del');
    const add = unified.find((l) => l.kind === 'add');
    assert.equal(del?.text, 'b');
    assert.equal(del?.oldLine, 2);
    assert.equal(add?.text, 'B');
    assert.equal(add?.newLine, 2);
    assert.ok(split.some((r) => r.leftKind === 'del' && r.rightKind === 'add'));
  });

  it('edge: context is limited around far-away edits', () => {
    const base = Array.from({ length: 50 }, (_, i) => `l${i}`).join('\n');
    const curr = base.replace('l25', 'changed');
    const { unified } = buildInlineDiffViews(base, curr, 3);
    assert.ok(unified.length < 15, `expected trimmed context, got ${unified.length} lines`);
    assert.ok(unified.some((l) => l.kind === 'hunk'));
  });
});
