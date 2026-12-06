import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  buildFlowchartMermaid,
  buildSequenceMermaid,
  sanitizeMermaidLabel,
} from '../../src/lib/bizflowDiagram.ts';
import type { BusinessHandbook } from '../../src/lib/bizflowHandbook.ts';

function makeHandbook(): BusinessHandbook {
  return {
    schemaVersion: 2,
    featureName: 'Thanh toán & Xuất hóa đơn [v2]',
    summary: 'Chọn gói, áp mã giảm giá và xác nhận thanh toán.',
    tlnvSources: [{ name: 'tlnv-payment.docx', absPath: '/docs/tlnv-payment.docx' }],
    featureScope: 'src/app/features/payment',
    summarizedAt: '2026-12-06T10:00:00Z',
    mappedAt: '2026-12-06T10:05:00Z',
    screens: [
      {
        id: 'scr-checkout',
        name: 'Màn hình Thanh toán',
        summary: 'Xác nhận đơn hàng',
        route: '/payment/checkout',
        actions: [
          {
            id: 'act-confirm',
            name: 'Bấm "Xác nhận thanh toán"',
            trigger: 'Click nút Xác nhận [Lưu]',
            codeRef: 'src/app/features/payment/checkout.ts:88',
            rules: [
              'Chỉ bật khi đã chọn gói & tick đồng ý điều khoản',
              'Nếu gói mới < gói cũ: hiện popup xác nhận',
            ],
            apis: [
              {
                method: 'POST',
                endpoint: '/api/v1/orders/confirm',
                purpose: 'Gửi đơn thanh toán',
                fields: [
                  { uiLabel: 'Mã giảm giá', apiField: 'voucherCode', direction: 'request', note: 'optional' },
                  { uiLabel: 'Tổng tiền', apiField: 'finalAmt', direction: 'response', note: 'VND' },
                ],
              },
            ],
            edgeCases: [
              {
                scenario: 'API trả 400 EXPIRED_COUPON',
                expectedByTlnv: 'Hiện toast lỗi + xóa mã',
                actualInCode: 'Show toast và clear voucherCode',
                status: 'ok',
              },
              {
                scenario: 'Mất mạng / 500',
                expectedByTlnv: 'Cho phép thử lại',
                actualInCode: 'Hiện nút Thử lại',
                status: 'ok',
              },
            ],
            codeDeviations: [
              {
                description: 'TLNV chuyển trang sau 3s, code giữ nguyên',
                tlnvSays: 'Redirect /success sau 3s',
                codeDoes: 'Ở lại màn kết quả',
                severity: 'medium',
              },
            ],
          },
        ],
      },
      {
        id: 'scr-history',
        name: 'Màn lịch sử',
        summary: 'Xem hóa đơn',
        actions: [
          {
            id: 'act-end',
            name: 'end',
            trigger: 'Tải danh sách',
            rules: [],
            apis: [],
            edgeCases: [],
            codeDeviations: [],
          },
        ],
      },
    ],
    gaps: [
      {
        id: 'gap-1',
        severity: 'high',
        category: 'missing_case',
        title: 'Chưa rõ khi hết lượt mã',
        detail: '',
        screenId: 'scr-checkout',
        actionId: 'act-confirm',
        questionForTeam: 'BE trả mã nào?',
        source: 'tlnv',
        resolved: false,
        resolutionNote: '',
      },
    ],
  };
}

describe('sanitizeMermaidLabel', () => {
  it('happy: preserves Vietnamese diacritics and strips breaking Mermaid characters', () => {
    const out = sanitizeMermaidLabel('Bấm "Lưu" [v2] | <tag>; {ok} (1) --> end\nxong');
    assert.equal(out.includes('"'), false);
    assert.equal(out.includes('['), false);
    assert.equal(out.includes(']'), false);
    assert.equal(out.includes('{'), false);
    assert.equal(out.includes('}'), false);
    assert.equal(out.includes('<'), false);
    assert.equal(out.includes('>'), false);
    assert.equal(out.includes('|'), false);
    assert.equal(out.includes(';'), false);
    assert.equal(out.includes('\n'), false);
    assert.equal(out.includes('Bấm'), true);
  });

  it('edge: escapes bare Mermaid reserved keywords and truncates cleanly', () => {
    const kw = sanitizeMermaidLabel('end');
    assert.notEqual(kw.toLowerCase(), 'end');
    assert.equal(sanitizeMermaidLabel('   '), 'Trống');
    const clipped = sanitizeMermaidLabel('A'.repeat(90), 30);
    assert.equal(clipped.length <= 30, true);
    assert.equal(clipped.endsWith('…'), true);
    // Surrogate-pair safe clipping (no lone UTF-16 surrogates that throw URIError in encodeURIComponent)
    const emojiOut = sanitizeMermaidLabel(`🎯🚀📌🔥 ${'A'.repeat(40)}`, 6);
    assert.doesNotThrow(() => encodeURIComponent(emojiOut));
    const katexSafe = sanitizeMermaidLabel('Giá $$100$$ -> $$200$$');
    assert.equal(katexSafe.includes('$$'), false);
  });
});

describe('buildFlowchartMermaid', () => {
  it('happy: builds full feature overview showing screens, actions, API hint, and warning class', () => {
    const res = buildFlowchartMermaid(makeHandbook());
    assert.equal(res.emptyReason, '');
    assert.equal(res.chart.startsWith('flowchart TD'), true);
    assert.equal(res.chart.includes('Màn hình Thanh toán'), true);
    assert.equal(res.chart.includes('Màn lịch sử'), true);
    assert.equal(res.chart.includes('POST /api/v1/orders/confirm'), true);
    assert.equal(res.chart.includes('classDef warnNode'), true);
    assert.equal(res.hasApis, true);
  });

  it('happy: builds scoped screen/action flowchart with rules, API fields, edge cases, and deviations', () => {
    const res = buildFlowchartMermaid(makeHandbook(), {
      screenId: 'scr-checkout',
      actionId: 'act-confirm',
    });
    assert.equal(res.emptyReason, '');
    assert.equal(res.chart.includes('Điều kiện'), true);
    assert.equal(res.chart.includes('voucherCode'), true);
    assert.equal(res.chart.includes('finalAmt'), true);
    assert.equal(res.chart.includes('400 EXPIRED_COUPON'), true);
    assert.equal(res.chart.includes('Lệch TLNV'), true);
  });

  it('edge: returns calm emptyReason when handbook has no screens', () => {
    const empty = makeHandbook();
    empty.screens = [];
    const res = buildFlowchartMermaid(empty);
    assert.equal(res.chart, '');
    assert.notEqual(res.emptyReason, '');
  });
});

describe('buildSequenceMermaid', () => {
  it('happy: builds 3-participant User-FE-BE sequence diagram with fields and opt edge-case blocks', () => {
    const res = buildSequenceMermaid(makeHandbook(), { screenId: 'scr-checkout' });
    assert.equal(res.emptyReason, '');
    assert.equal(res.hasApis, true);
    assert.equal(res.chart.startsWith('sequenceDiagram'), true);
    assert.equal(res.chart.includes('participant U as Người dùng'), true);
    assert.equal(res.chart.includes('participant FE as'), true);
    assert.equal(res.chart.includes('participant BE as Backend API'), true);
    assert.equal(res.chart.includes('POST /api/v1/orders/confirm'), true);
    assert.equal(res.chart.includes('voucherCode'), true);
    assert.equal(res.chart.includes('opt '), true);
    assert.equal(res.chart.includes('400 EXPIRED_COUPON'), true);
  });

  it('happy: defaults to first screen when omitted, and falls back to 2-participant TLNV sequence when Stage 2 APIs absent', () => {
    const hb = makeHandbook();
    hb.screens[0].actions[0].apis = [];
    const res = buildSequenceMermaid(hb);
    assert.equal(res.emptyReason, '');
    assert.equal(res.hasApis, false);
    assert.equal(res.chart.includes('participant SYS as Hệ thống'), true);
    assert.equal(res.chart.includes('participant BE'), false);
  });

  it('edge: returns emptyReason cleanly when screens array is empty', () => {
    const empty = makeHandbook();
    empty.screens = [];
    const res = buildSequenceMermaid(empty);
    assert.equal(res.chart, '');
    assert.notEqual(res.emptyReason, '');
  });
});
