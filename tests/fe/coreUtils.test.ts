import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { parseMarkdown } from '../../src/lib/markdown.ts';
import { cx, formatKb, fuzzyScore, normalize, runMetaText, splitLines, statusLabel } from '../../src/lib/utils.ts';
import type { Run } from '../../src/lib/types.ts';

describe('utils', () => {
  it('formatKb: rounds and never shows 0 KB', () => {
    assert.equal(formatKb(0), '1 KB');
    assert.equal(formatKb(undefined), '1 KB');
    assert.equal(formatKb(10 * 1024), '10 KB');
  });

  it('normalize: strips Vietnamese diacritics', () => {
    assert.equal(normalize('Đóng gói'), 'dong goi');
  });

  it('fuzzyScore: substring beats subsequence, miss is -1, empty query 0', () => {
    const sub = fuzzyScore('dong', 'Đóng gói VDI');
    const seq = fuzzyScore('dgv', 'Đóng gói VDI');
    assert.ok(sub > seq && seq > 0);
    assert.equal(fuzzyScore('xyz', 'abc'), -1);
    assert.equal(fuzzyScore('', 'abc'), 0);
  });

  it('cx: drops falsy parts', () => {
    assert.equal(cx('a', false, null, undefined, '', 'b'), 'a b');
  });

  it('splitLines: trims and drops blank lines incl. CRLF', () => {
    assert.deepEqual(splitLines(' a \r\n\r\n b\n'), ['a', 'b']);
    assert.deepEqual(splitLines(''), []);
  });

  it('statusLabel: empty/undefined map to Chờ', () => {
    assert.equal(statusLabel(undefined), 'Chờ');
    assert.equal(statusLabel(''), 'Chờ');
    assert.equal(statusLabel('custom'), 'custom');
  });

  it('runMetaText: joins only present parts', () => {
    assert.equal(runMetaText(undefined), '');
    const r = { mode: 'code', status: 'done', durationSeconds: 2.345 } as Run;
    assert.equal(runMetaText(r), 'code · done · 2.3s');
  });
});

describe('parseMarkdown (streaming safety)', () => {
  it('happy: closed fence is complete', () => {
    const blocks = parseMarkdown('```ts\nconst a = 1;\n```');
    const code = blocks.find((b) => b.kind === 'code');
    assert.ok(code && code.kind === 'code');
    if (code?.kind !== 'code') return;
    assert.equal(code.incomplete, false);
    assert.equal(code.lang, 'ts');
  });

  it('edge: unclosed fence while streaming is flagged incomplete', () => {
    const code = parseMarkdown('Text\n```ts\nconst a').find((b) => b.kind === 'code');
    assert.ok(code && code.kind === 'code' && code.incomplete === true);
  });

  it('edge: empty input yields no blocks', () => {
    assert.deepEqual(parseMarkdown(''), []);
  });
});
