import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  filterHandbook,
  flattenHandbookApis,
  handbookToMarkdown,
  parseCodeRefLocation,
  type BusinessHandbook,
} from '../../src/lib/bizflowHandbook.ts';

function makeSampleHandbook(): BusinessHandbook {
  return {
    schemaVersion: 2,
    featureName: 'Thanh toán đơn hàng',
    summary: 'Quy trình xác nhận thanh toán và áp dụng mã giảm giá.',
    tlnvSources: [{ name: 'TLNV_ThanhToan.docx', absPath: '/docs/TLNV_ThanhToan.docx' }],
    featureScope: 'src/app/checkout',
    summarizedAt: '2026-12-06T08:00:00Z',
    mappedAt: '2026-12-06T08:10:00Z',
    repoBranch: 'feat/checkout',
    repoHead: 'abc1234',
    screens: [
      {
        id: 'scr-checkout',
        name: 'Màn hình Thanh toán',
        summary: 'Hiển thị tóm tắt giỏ hàng và nút xác nhận.',
        route: '/checkout',
        componentFile: 'src/app/checkout/checkout.component.ts',
        actions: [
          {
            id: 'act-confirm',
            name: 'Xác nhận thanh toán',
            trigger: 'Click nút Thanh toán ngay',
            codeRef: 'src/app/checkout/checkout.component.ts:142',
            rules: ['Tổng tiền sau giảm giá không được nhỏ hơn 0'],
            apis: [
              {
                method: 'POST',
                endpoint: '/api/v1/orders/confirm',
                purpose: 'Tạo giao dịch thanh toán',
                codeRef: 'src/app/checkout/checkout.service.ts:55',
                fields: [
                  {
                    uiLabel: 'Thành tiền cuối',
                    apiField: 'finalAmt',
                    direction: 'request',
                    note: 'Đơn vị VND',
                  },
                ],
              },
            ],
            edgeCases: [
              {
                scenario: 'Mã giảm giá hết hạn',
                expectedByTlnv: 'Hiển thị mã lỗi EXPIRED_COUPON',
                actualInCode: 'Trả HTTP 400 với code EXPIRED_COUPON',
                status: 'ok',
              },
            ],
            codeDeviations: [
              {
                description: 'Chưa chặn double-click khi đang gọi API',
                tlnvSays: 'Khóa nút trong khi chờ phản hồi',
                codeDoes: 'Không disable nút sau lần bấm đầu',
                codeRef: 'src/app/checkout/checkout.component.ts:150',
                severity: 'high',
              },
            ],
          },
          {
            id: 'act-coupon',
            name: 'Áp dụng voucher',
            trigger: 'Nhập mã và bấm Áp dụng',
            codeRef: 'src/app/checkout/voucher.component.ts:30',
            rules: ['Mỗi đơn chỉ áp dụng tối đa 1 voucher'],
            apis: [
              {
                method: 'POST',
                endpoint: '/api/v1/orders/confirm',
                purpose: 'Kiểm tra và áp dụng voucher cho đơn',
                codeRef: null,
                fields: [],
              },
              {
                method: 'post',
                endpoint: '/api/v1/orders/confirm',
                purpose: 'Bản trùng để test dedupe trong cùng action',
                codeRef: null,
                fields: [],
              },
            ],
            edgeCases: [],
            codeDeviations: [],
          },
        ],
      },
      {
        id: 'scr-history',
        name: 'Lịch sử giao dịch',
        summary: 'Xem lại hóa đơn đã thanh toán.',
        route: '/orders/history',
        componentFile: null,
        actions: [],
      },
    ],
    gaps: [
      {
        id: 'gap-1',
        severity: 'high',
        category: 'missing_case',
        title: 'Thiếu xử lý timeout cổng thanh toán',
        detail: 'TLNV chưa quy định thời gian chờ tối đa khi cổng thanh toán không phản hồi.',
        screenId: 'scr-checkout',
        actionId: 'act-confirm',
        questionForTeam: 'Timeout sau bao nhiêu giây thì hủy giao dịch?',
        source: 'tlnv',
        resolved: true,
        resolutionNote: 'BA chốt timeout 30s và hiện nút Thử lại.',
      },
      {
        id: 'gap-2',
        severity: 'medium',
        category: 'code_deviation',
        title: 'Sai khác trạng thái đơn hàng nháp',
        detail: 'Code đang lưu draft ở localStorage thay vì gọi BE.',
        screenId: 'scr-checkout',
        actionId: null,
        questionForTeam: 'Có cần đồng bộ draft lên server không?',
        source: 'code_diff',
        resolved: false,
        resolutionNote: '',
      },
    ],
  };
}

describe('filterHandbook', () => {
  it('happy: empty or whitespace query returns all screens, gaps, and IDs', () => {
    const hb = makeSampleHandbook();
    const resEmpty = filterHandbook(hb, '');
    const resSpace = filterHandbook(hb, '   \t\n ');

    assert.equal(resEmpty.screens.length, 2);
    assert.equal(resEmpty.gaps.length, 2);
    assert.equal(resEmpty.matchedScreenIds.has('scr-checkout'), true);
    assert.equal(resEmpty.matchedScreenIds.has('scr-history'), true);
    assert.equal(resEmpty.matchedActionIds.has('act-confirm'), true);
    assert.equal(resEmpty.matchedActionIds.has('act-coupon'), true);
    assert.deepEqual(resSpace.screens.length, 2);
    assert.deepEqual(resSpace.gaps.length, 2);
  });

  it('happy: matches Vietnamese text without diacritics ("xac nhan" -> "Xác nhận thanh toán")', () => {
    const hb = makeSampleHandbook();
    const res = filterHandbook(hb, 'xac nhan');

    assert.equal(res.screens.length, 1);
    assert.equal(res.screens[0].id, 'scr-checkout');
    assert.equal(res.screens[0].actions.length, 1);
    assert.equal(res.screens[0].actions[0].id, 'act-confirm');
    assert.equal(res.matchedActionIds.has('act-confirm'), true);
    assert.equal(res.matchedActionIds.has('act-coupon'), false);
    assert.ok(res.totalMatches >= 1);
  });

  it('happy: matches API field ("finalAmt") and error code ("EXPIRED_COUPON")', () => {
    const hb = makeSampleHandbook();

    const byField = filterHandbook(hb, 'finalAmt');
    assert.equal(byField.screens.length, 1);
    assert.equal(byField.screens[0].actions.length, 1);
    assert.equal(byField.screens[0].actions[0].id, 'act-confirm');

    const byError = filterHandbook(hb, 'EXPIRED_COUPON');
    assert.equal(byError.screens.length, 1);
    assert.equal(byError.screens[0].actions.length, 1);
    assert.equal(byError.screens[0].actions[0].id, 'act-confirm');
  });

  it('happy: multi-token AND matching ("POST confirm")', () => {
    const hb = makeSampleHandbook();
    const res = filterHandbook(hb, 'POST confirm');

    assert.equal(res.screens.length, 1);
    assert.equal(res.screens[0].actions.length, 2);
    assert.equal(res.matchedActionIds.has('act-confirm'), true);
    assert.equal(res.matchedActionIds.has('act-coupon'), true);

    const miss = filterHandbook(hb, 'POST nonexistent_token');
    assert.equal(miss.screens.length, 0);
    assert.equal(miss.gaps.length, 0);
    assert.equal(miss.totalMatches, 0);
  });

  it('happy: matches gap questionForTeam and resolutionNote', () => {
    const hb = makeSampleHandbook();

    const byQuestion = filterHandbook(hb, 'bao nhieu giay');
    assert.equal(byQuestion.gaps.length, 1);
    assert.equal(byQuestion.gaps[0].id, 'gap-1');

    const byResolution = filterHandbook(hb, 'chot timeout 30s');
    assert.equal(byResolution.gaps.length, 1);
    assert.equal(byResolution.gaps[0].id, 'gap-1');
  });

  it('happy: when screen matches and no child action matches, includes all screen actions', () => {
    const hb = makeSampleHandbook();
    const res = filterHandbook(hb, 'gio hang');

    assert.equal(res.screens.length, 1);
    assert.equal(res.screens[0].id, 'scr-checkout');
    assert.equal(res.screens[0].actions.length, 2);
    assert.equal(res.matchedScreenIds.has('scr-checkout'), true);
  });

  it('edge: handles empty screens and gaps cleanly', () => {
    const emptyHb: BusinessHandbook = {
      schemaVersion: 2,
      featureName: 'Trống',
      summary: '',
      tlnvSources: [],
      featureScope: '',
      screens: [],
      gaps: [],
    };
    const res1 = filterHandbook(emptyHb, '');
    assert.equal(res1.screens.length, 0);
    assert.equal(res1.gaps.length, 0);
    assert.equal(res1.totalMatches, 0);

    const res2 = filterHandbook(emptyHb, 'abc');
    assert.equal(res2.screens.length, 0);
    assert.equal(res2.gaps.length, 0);
    assert.equal(res2.totalMatches, 0);
  });
});

describe('flattenHandbookApis', () => {
  it('happy: flattens APIs, deduplicates same (method, endpoint, actionId), preserves distinct actions', () => {
    const hb = makeSampleHandbook();
    const rows = flattenHandbookApis(hb);

    assert.equal(rows.length, 2);
    assert.equal(rows[0].screenId, 'scr-checkout');
    assert.equal(rows[0].actionId, 'act-confirm');
    assert.equal(rows[0].method, 'POST');
    assert.equal(rows[0].endpoint, '/api/v1/orders/confirm');
    assert.equal(rows[0].codeRef, 'src/app/checkout/checkout.service.ts:55');
    assert.equal(rows[0].fields.length, 1);
    assert.equal(rows[0].errorCases.length, 1);

    // Distinct action with same method + endpoint is preserved, duplicate inside same action is deduped
    assert.equal(rows[1].actionId, 'act-coupon');
    assert.equal(rows[1].method, 'POST');
    assert.equal(rows[1].codeRef, 'src/app/checkout/voucher.component.ts:30');
  });

  it('edge: preserves APIs when two screens reuse the same action.id and endpoint', () => {
    const hb = makeSampleHandbook();
    hb.screens.push({
      id: 'scr-detail',
      name: 'Chi tiết đơn',
      summary: '',
      actions: [
        {
          id: 'act-confirm',
          name: 'Xác nhận lại',
          trigger: 'Bấm Xác nhận',
          rules: [],
          apis: [
            {
              method: 'POST',
              endpoint: '/api/v1/orders/confirm',
              purpose: 'Xác nhận lại đơn',
              fields: [],
            },
          ],
          edgeCases: [],
          codeDeviations: [],
        },
      ],
    });
    const rows = flattenHandbookApis(hb);
    assert.equal(rows.length, 3);
    assert.equal(rows[2].screenId, 'scr-detail');
  });

  it('edge: handles empty screens or actions without APIs cleanly', () => {
    const hb = makeSampleHandbook();
    hb.screens = [];
    assert.deepEqual(flattenHandbookApis(hb), []);
  });
});

describe('parseCodeRefLocation', () => {
  it('happy: parses :line, #L142-L150, #L45, @ prefix, and bare file path', () => {
    assert.deepEqual(parseCodeRefLocation('src/app/a.ts:142'), { file: 'src/app/a.ts', line: 142 });
    assert.deepEqual(parseCodeRefLocation('@src/app/a.ts#L142-L150'), { file: 'src/app/a.ts', line: 142 });
    assert.deepEqual(parseCodeRefLocation('src/app/a.ts#L45'), { file: 'src/app/a.ts', line: 45 });
    assert.deepEqual(parseCodeRefLocation('src/app/a.ts'), { file: 'src/app/a.ts' });
  });

  it('edge: returns null for empty, null, undefined, or whitespace-only', () => {
    assert.equal(parseCodeRefLocation(undefined), null);
    assert.equal(parseCodeRefLocation(null), null);
    assert.equal(parseCodeRefLocation(''), null);
    assert.equal(parseCodeRefLocation('   \t '), null);
    assert.equal(parseCodeRefLocation('@  '), null);
  });
});

describe('handbookToMarkdown', () => {
  it('happy: renders Vietnamese Markdown with screens, actions, API fields, deviations, and resolved gap notes', () => {
    const hb = makeSampleHandbook();
    const md = handbookToMarkdown(hb);

    assert.ok(md.includes('# Thanh toán đơn hàng'));
    assert.ok(md.includes('Màn hình Thanh toán'));
    assert.ok(md.includes('Xác nhận thanh toán'));
    assert.ok(md.includes('POST /api/v1/orders/confirm'));
    assert.ok(md.includes('finalAmt'));
    assert.ok(md.includes('Thành tiền cuối'));
    assert.ok(md.includes('EXPIRED_COUPON'));
    assert.ok(md.includes('Chưa chặn double-click khi đang gọi API'));
    assert.ok(md.includes('[Đã chốt]'));
    assert.ok(md.includes('BA chốt timeout 30s và hiện nút Thử lại.'));
  });

  it('happy: searches, flattens, and exports 3-source API/Figma fields, uiDisplayRules, and responseBehaviors', () => {
    const hb = makeSampleHandbook();
    hb.apiSources = [{ name: 'payment-api.pdf', absPath: '/docs/payment-api.pdf' }];
    hb.figmaScreens = ['Frame Thanh Toán V2'];
    hb.screens[0].figmaScreenNames = ['Frame Thanh Toán V2'];
    hb.screens[0].uiDisplayRules = ['Ẩn nút Xuất hóa đơn nếu totalAmt === 0'];
    hb.screens[0].actions[0].phase = 'on_load';
    hb.screens[0].actions[0].apis[0].fields[0].uiTarget = 'Ô Tổng thanh toán góc phải';
    hb.screens[0].actions[0].apis[0].responseBehaviors = [
      {
        condition: 'BE trả ERR_BALANCE_LOW',
        uiHandling: 'Hiện banner cảnh báo nạp thêm số dư',
        status: 'spec_only',
      },
    ];

    assert.equal(filterHandbook(hb, 'goc phai').matchedActionIds.has('act-confirm'), true);
    assert.equal(filterHandbook(hb, 'ERR_BALANCE_LOW').matchedActionIds.has('act-confirm'), true);
    assert.equal(filterHandbook(hb, 'Xuat hoa don').matchedScreenIds.has('scr-checkout'), true);

    const rows = flattenHandbookApis(hb);
    assert.equal(rows[0].phase, 'on_load');
    assert.equal(rows[0].responseBehaviors?.length, 1);

    const md = handbookToMarkdown(hb);
    assert.ok(md.includes('payment-api.pdf'));
    assert.ok(md.includes('Frame Thanh Toán V2'));
    assert.ok(md.includes('Ẩn nút Xuất hóa đơn'));
    assert.ok(md.includes('[Vào màn]'));
    assert.ok(md.includes('Ô Tổng thanh toán góc phải'));
    assert.ok(md.includes('ERR_BALANCE_LOW'));
  });
});
