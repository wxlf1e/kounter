import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buildProofIndex,
  clampRectPct,
  computeCropRegion,
  detectSharedComponent,
  formatCssFixSnippet,
  matchKindLabel,
  summarizePropCounts,
} from '../../src/lib/liveProof.ts';
import type { LiveAuditCheck } from '../../src/lib/types.ts';

test('buildProofIndex handles empty lists and numbers issues sequentially while separating ok overlays', () => {
  const empty = buildProofIndex([]);
  assert.deepEqual(empty.badgeById, {});
  assert.equal(empty.issueOverlays.length, 0);
  assert.equal(empty.okOverlays.length, 0);

  const checks: LiveAuditCheck[] = [
    {
      id: 'typ-1',
      status: 'mismatch',
      category: 'typography',
      label: '"Họ tên"',
      selector: 'td.emp-name',
      detail: 'font-size: Figma 14px ≠ Live 12px',
      figmaRect: { x: 0.1, y: 0.2, w: 0.15, h: 0.03 },
      liveRect: { x: 0.11, y: 0.21, w: 0.16, h: 0.03 },
    },
    {
      id: 'mis-2',
      status: 'missing',
      category: 'missing',
      label: 'Chưa thấy: "Ghi chú"',
      detail: 'Có trong Figma nhưng chưa thấy trên DOM Live',
      figmaRect: { x: 0.5, y: 0.4, w: 0.1, h: 0.02 },
      liveRect: null,
    },
    {
      id: 'ok-3',
      status: 'ok',
      category: 'match',
      label: 'Quản lý nhân sự',
      selector: 'h1.title',
      detail: 'Khớp chuẩn',
      figmaRect: { x: 0.05, y: 0.05, w: 0.2, h: 0.04 },
      liveRect: { x: 0.05, y: 0.05, w: 0.2, h: 0.04 },
    },
    {
      id: 'ok-no-rect',
      status: 'ok',
      category: 'match',
      label: 'Legacy ok',
      detail: 'No rects',
    },
  ];

  const indexed = buildProofIndex(checks);
  assert.equal(indexed.badgeById['typ-1'], 1);
  assert.equal(indexed.badgeById['mis-2'], 2);
  assert.equal(indexed.badgeById['ok-3'], undefined);
  assert.equal(indexed.issueOverlays.length, 2);
  assert.equal(indexed.issueOverlays[0].kind, 'error');
  assert.equal(indexed.issueOverlays[1].kind, 'missing');
  assert.equal(indexed.okOverlays.length, 1);
  assert.equal(indexed.okOverlays[0].check.id, 'ok-3');
});

test('clampRectPct enforces minimum clickable size and stays within 0..100%', () => {
  const tiny = clampRectPct({ x: 0.001, y: 0.002, w: 0.002, h: 0.003 });
  assert.equal(tiny.width, 1.4);
  assert.equal(tiny.height, 1.8);

  const edge = clampRectPct({ x: 0.99, y: 0.99, w: 0.1, h: 0.1 });
  assert.ok(edge.left + edge.width <= 100.01);
  assert.ok(edge.top + edge.height <= 100.01);
});

test('formatCssFixSnippet & summarizePropCounts handle precomputed and fallback CSS blocks', () => {
  const checkWithBlock: LiveAuditCheck = {
    id: 'c1',
    status: 'mismatch',
    category: 'typography',
    label: 'A',
    selector: 'td.emp-name',
    detail: 'diff',
    cssFixBlock: 'td.emp-name {\n  color: #1D1D1D;\n}',
    props: [
      { prop: 'font-size', figma: '14px', live: '14px', ok: true },
      { prop: 'color', figma: '#1D1D1D', live: '#EE0033', ok: false, cssFix: 'color: #1D1D1D;' },
    ],
  };
  assert.equal(formatCssFixSnippet(checkWithBlock), 'td.emp-name {\n  color: #1D1D1D;\n}');
  assert.deepEqual(summarizePropCounts(checkWithBlock), { passed: 1, failed: 1 });

  const checkFallback: LiveAuditCheck = {
    id: 'c2',
    status: 'mismatch',
    category: 'spacing',
    label: 'Btn',
    selector: 'button.save',
    detail: 'padding diff',
    props: [
      { prop: 'padding', figma: '8px 16px', live: '4px 8px', ok: false, cssFix: 'padding: 8px 16px;' },
      { prop: 'gap', figma: '8px', live: '8px', ok: true },
    ],
  };
  assert.equal(formatCssFixSnippet(checkFallback), 'button.save {\n  padding: 8px 16px;\n}');
  assert.equal(matchKindLabel('spatial'), 'Data động · Khớp vị trí');
  assert.equal(matchKindLabel('exact'), 'Khớp chính xác');
});

test('computeCropRegion returns null for invalid inputs and clamps edges cleanly', () => {
  assert.equal(computeCropRegion(0, 900, { x: 0.1, y: 0.1, w: 0.1, h: 0.1 }), null);
  assert.equal(computeCropRegion(1440, 900, null), null);
  assert.equal(computeCropRegion(1440, 900, { x: 0.1, y: 0.1, w: 0, h: 0.1 }), null);

  const center = computeCropRegion(2880, 1800, { x: 0.4, y: 0.5, w: 0.1, h: 0.03 });
  assert.ok(center !== null);
  assert.ok(center.sx >= 0 && center.sy >= 0);
  assert.ok(center.sx + center.sw <= 2880);
  assert.ok(center.sy + center.sh <= 1800);
  assert.ok(center.boxX >= 0 && center.boxX + center.boxW <= center.sw);
  assert.ok(center.boxY >= 0 && center.boxY + center.boxH <= center.sh);

  const topLeft = computeCropRegion(1440, 900, { x: 0, y: 0, w: 0.04, h: 0.02 });
  assert.ok(topLeft !== null);
  assert.equal(topLeft.sx, 0);
  assert.equal(topLeft.sy, 0);

  const bottomRight = computeCropRegion(1440, 900, { x: 0.96, y: 0.95, w: 0.04, h: 0.05 });
  assert.ok(bottomRight !== null);
  assert.ok(bottomRight.sx + bottomRight.sw <= 1440);
  assert.ok(bottomRight.sy + bottomRight.sh <= 900);
});

test('detectSharedComponent identifies explicit runtime tags, multi-screen checks, shared classes, and bare tags', () => {
  const fromRuntime = detectSharedComponent({
    id: '1',
    status: 'mismatch',
    category: 'surface',
    label: 'Table',
    selector: 'th.creator-col',
    sharedComponent: 'app-base-table',
    detail: 'border',
  });
  assert.ok(fromRuntime !== null);
  assert.equal(fromRuntime.source, 'app-base-table');

  const multiScreen = detectSharedComponent({
    id: '2',
    status: 'mismatch',
    category: 'typography',
    label: 'Header',
    selector: 'h2.title',
    screenNames: ['Screen A', 'Screen B'],
    detail: 'font',
  });
  assert.ok(multiScreen !== null);
  assert.equal(multiScreen.source, '2 màn hình');

  const sharedStatus = detectSharedComponent({
    id: '3',
    status: 'mismatch',
    category: 'surface',
    label: 'Status',
    selector: 'span.oa-status',
    detail: 'bg',
  });
  assert.ok(sharedStatus !== null);
  assert.equal(sharedStatus.source, '.oa-status');

  const antBtn = detectSharedComponent({
    id: '4',
    status: 'mismatch',
    category: 'spacing',
    label: 'Save',
    selector: 'button.ant-btn.save-btn',
    detail: 'padding',
  });
  assert.ok(antBtn !== null);
  assert.equal(antBtn.source, '.ant-btn');

  const bareTd = detectSharedComponent({
    id: '5',
    status: 'mismatch',
    category: 'surface',
    label: 'Cell',
    selector: 'td',
    detail: 'bg',
  });
  assert.ok(bareTd !== null);
  assert.equal(bareTd.source, 'td');

  const localFeature = detectSharedComponent({
    id: '6',
    status: 'mismatch',
    category: 'surface',
    label: 'Card',
    selector: 'div.employee-detail-card',
    screenNames: ['Single Screen'],
    detail: 'border',
  });
  assert.equal(localFeature, null);

  const localCol = detectSharedComponent({
    id: '7',
    status: 'mismatch',
    category: 'surface',
    label: 'Col',
    selector: 'th.creator-col',
    detail: 'border-radius',
  });
  assert.equal(localCol, null);
});
