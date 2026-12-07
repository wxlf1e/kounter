import assert from 'node:assert/strict';
import test from 'node:test';
import {
  clusterAuditIssues,
  computeAuditDelta,
  filterChecksByTolerance,
  isPropWithinPixelTolerance,
} from '../../src/lib/liveAuditGrouping.ts';
import type { LiveAuditCheck } from '../../src/lib/types.ts';

function mkCheck(id: string, overrides: Partial<LiveAuditCheck> = {}): LiveAuditCheck {
  return {
    id,
    status: 'mismatch',
    category: 'spacing',
    label: `Element ${id}`,
    detail: 'spacing mismatch',
    props: [],
    ...overrides,
  };
}

test('isPropWithinPixelTolerance filters subpixel/1px jitter but preserves colors & large deltas', () => {
  assert.equal(
    isPropWithinPixelTolerance({ prop: 'padding', figma: '8px 16px', live: '8px 15px', ok: false }, 1),
    true,
  );
  assert.equal(
    isPropWithinPixelTolerance({ prop: 'padding', figma: '8px 16px', live: '8px 15px', ok: false }, 0),
    false,
  );
  assert.equal(
    isPropWithinPixelTolerance({ prop: 'border-radius', figma: '8px', live: '4px', ok: false }, 2),
    false,
  );
  assert.equal(
    isPropWithinPixelTolerance(
      { prop: 'color', figma: '#111827', live: '#1F2937', ok: false, swatchFigma: '#111827', swatchLive: '#1F2937' },
      2,
    ),
    false,
  );
});

test('filterChecksByTolerance suppresses minor pixel issues and keeps missing/text/color issues', () => {
  const checks: LiveAuditCheck[] = [
    mkCheck('minor', {
      props: [{ prop: 'height', figma: '36px', live: '35.5px', ok: false }],
    }),
    mkCheck('major', {
      props: [{ prop: 'border-radius', figma: '8px', live: '4px', ok: false }],
    }),
    mkCheck('miss', { status: 'missing', category: 'missing', props: [] }),
  ];

  const strict = filterChecksByTolerance(checks, 0);
  assert.equal(strict.visible.length, 3);
  assert.equal(strict.suppressedCount, 0);

  const std = filterChecksByTolerance(checks, 1);
  assert.deepEqual(
    std.visible.map((c) => c.id),
    ['major', 'miss'],
  );
  assert.equal(std.suppressedCount, 1);

  assert.deepEqual(filterChecksByTolerance([], 1), { visible: [], suppressedCount: 0 });
});

test('clusterAuditIssues groups identical repeated CSS mismatches and sorts biggest clusters first', () => {
  const checks: LiveAuditCheck[] = [
    mkCheck('btn1', {
      category: 'surface',
      props: [{ prop: 'border-radius', figma: '8px', live: '4px', ok: false, cssFix: 'border-radius: 8px;' }],
    }),
    mkCheck('btn2', {
      category: 'surface',
      props: [{ prop: 'border-radius', figma: '8px', live: '4px', ok: false, cssFix: 'border-radius: 8px;' }],
    }),
    mkCheck('hdr', {
      category: 'typography',
      props: [{ prop: 'font-size', figma: '18px', live: '16px', ok: false, cssFix: 'font-size: 18px;' }],
    }),
  ];

  const clusters = clusterAuditIssues(checks);
  assert.equal(clusters.length, 2);
  assert.equal(clusters[0].items.length, 2);
  assert.equal(clusters[0].combinedCssFix, 'border-radius: 8px;');
  assert.equal(clusters[1].items.length, 1);
});

test('computeAuditDelta tracks before/after improvement', () => {
  const d = computeAuditDelta(9, 3, 82.5, 96.0);
  assert.equal(d.diff, -6);
  assert.equal(d.prevIssues, 9);
  assert.equal(d.currIssues, 3);
});
