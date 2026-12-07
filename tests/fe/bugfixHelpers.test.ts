import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  buildFallbackFixBrief,
  chooseBugfixEffort,
  formatBugDescription,
  parseBugDescriptionPatch,
  parseTscErrorLocation,
  shouldResetConversationForFix,
  shouldShowFixBriefCard,
  summarizeNetworkSnippet,
} from '../../src/lib/bugfixHelpers.ts';

describe('chooseBugfixEffort', () => {
  it('happy: fast mode uses low effort for 1-2 UI/i18n bugs', () => {
    assert.equal(chooseBugfixEffort([{ category: 'i18n-text', status: 'open' }], 'fast', 'high'), 'low');
    assert.equal(
      chooseBugfixEffort(
        [
          { category: 'i18n-text', status: 'open' },
          { category: 'ui-style', status: 'open' },
        ],
        'fast',
        'high',
      ),
      'low',
    );
  });

  it('happy: fast mode upgrades to medium for logic/api, 3+ bugs, or re-fix', () => {
    assert.equal(chooseBugfixEffort([{ category: 'logic-state', status: 'open' }], 'fast', 'high'), 'medium');
    assert.equal(chooseBugfixEffort([{ category: 'i18n-text', status: 'failed' }], 'fast', 'high'), 'medium');
    assert.equal(
      chooseBugfixEffort(
        [
          { category: 'i18n-text', status: 'open' },
          { category: 'i18n-text', status: 'open' },
          { category: 'i18n-text', status: 'open' },
        ],
        'fast',
      ),
      'medium',
    );
  });

  it('edge: empty list in fast mode stays low', () => {
    assert.equal(chooseBugfixEffort([], 'fast'), 'low');
  });

  it('happy: smart-waves honors explicit taskEffort or defaults to medium/high', () => {
    assert.equal(chooseBugfixEffort([{ category: 'logic-state', status: 'open' }], 'smart-waves', 'low'), 'low');
    assert.equal(chooseBugfixEffort([{ category: 'logic-state', status: 'open' }], 'smart-waves'), 'medium');
    assert.equal(chooseBugfixEffort([{ category: 'logic-state', status: 'failed' }], 'smart-waves'), 'high');
    assert.equal(chooseBugfixEffort([{ category: 'logic-state', status: 'failed' }], 'plan-only', 'high'), 'medium');
  });
});

describe('shouldResetConversationForFix', () => {
  it('happy: fresh bugs start a clean fast session', () => {
    assert.equal(shouldResetConversationForFix([{ status: 'open' }, { status: 'ready_to_test' }]), true);
  });

  it('happy: failed bug or fail note preserves prior context for re-fix', () => {
    assert.equal(shouldResetConversationForFix([{ status: 'failed' }]), false);
    assert.equal(shouldResetConversationForFix([{ status: 'open', latestFailNote: 'Vẫn sai màu' }]), false);
  });

  it('edge: empty array resets cleanly and blank failNote resets', () => {
    assert.equal(shouldResetConversationForFix([]), true);
    assert.equal(shouldResetConversationForFix([{ status: 'open', latestFailNote: '   ' }]), true);
  });

  it('happy: warmSession keeps context alive across bugs until maxWarmTurns is reached', () => {
    assert.equal(
      shouldResetConversationForFix([{ status: 'open' }], { warmSession: true, warmTurns: 0, maxWarmTurns: 6 }),
      false,
    );
    assert.equal(
      shouldResetConversationForFix([{ status: 'open' }], { warmSession: true, warmTurns: 5, maxWarmTurns: 6 }),
      false,
    );
    assert.equal(
      shouldResetConversationForFix([{ status: 'open' }], { warmSession: true, warmTurns: 6, maxWarmTurns: 6 }),
      true,
    );
  });
});

describe('formatBugDescription', () => {
  it('happy: merges ht + mm + legacy extraContext cleanly', () => {
    assert.equal(
      formatBugDescription({
        title: 'Sai màu nút Lưu',
        ht: 'Nút Lưu hiển thị màu xám',
        mm: 'Nút Lưu hiển thị màu xanh chính',
        extraContext: 'Màn chi tiết đơn hàng',
      }),
      'HT: Nút Lưu hiển thị màu xám\nMM: Nút Lưu hiển thị màu xanh chính\nBối cảnh: Màn chi tiết đơn hàng',
    );
    assert.equal(
      formatBugDescription({
        title: 'Sai màu nút Lưu',
        ht: 'Nút Lưu hiển thị màu xám',
        mm: 'Nút Lưu hiển thị màu xanh chính',
        extraContext: '   ',
      }),
      'HT: Nút Lưu hiển thị màu xám\nMM: Nút Lưu hiển thị màu xanh chính',
    );
  });

  it('happy: returns plain ht when mm and extraContext are empty', () => {
    assert.equal(
      formatBugDescription({
        title: 'Nút Lưu bị lệch',
        ht: 'Nút Lưu bị lệch sang trái',
        mm: '',
        extraContext: '',
      }),
      'Nút Lưu bị lệch sang trái',
    );
  });

  it('edge: handles all empty fields gracefully', () => {
    assert.equal(
      formatBugDescription({
        title: '',
        ht: '   ',
        mm: '',
        extraContext: '',
      }),
      '',
    );
    assert.equal(
      formatBugDescription({
        title: 'Fallback tiêu đề',
        ht: '',
        mm: '',
        extraContext: '',
      }),
      'Fallback tiêu đề',
    );
  });
});

describe('parseBugDescriptionPatch', () => {
  it('happy: round-trips HT:/MM:/Bối cảnh: formatted description', () => {
    const formatted = formatBugDescription({
      title: 'Bất kỳ',
      ht: 'Không hiện tổng tiền\nDòng 2 hiện tại',
      mm: 'Hiển thị đúng tổng tiền VND',
      extraContext: 'Tab thanh toán',
    });
    const parsed = parseBugDescriptionPatch(formatted);
    assert.equal(parsed.ht, 'Không hiện tổng tiền\nDòng 2 hiện tại');
    assert.equal(parsed.mm, 'Hiển thị đúng tổng tiền VND');
    assert.equal(parsed.extraContext, 'Tab thanh toán');
    assert.equal(parsed.title, 'Hiển thị đúng tổng tiền VND');
  });

  it('happy: handles freeform multiline text without prefixes', () => {
    const parsed = parseBugDescriptionPatch('Mở modal tạo mới\nBấm Lưu không gọi API\nKhông báo lỗi');
    assert.equal(parsed.ht, 'Mở modal tạo mới\nBấm Lưu không gọi API\nKhông báo lỗi');
    assert.equal(parsed.mm, '');
    assert.equal(parsed.extraContext, '');
    assert.equal(parsed.title, 'Mở modal tạo mới');
  });

  it('edge: auto-derives title <= 90 chars for long descriptions', () => {
    const longLine = 'A'.repeat(130);
    const parsed = parseBugDescriptionPatch(`HT: ${longLine}`);
    assert.equal(parsed.ht, longLine);
    assert.ok(parsed.title.length <= 90, `Expected title <= 90 chars, got ${parsed.title.length}`);
    assert.ok(parsed.title.endsWith('…'));
  });

  it('edge: handles empty and whitespace-only strings safely', () => {
    assert.deepEqual(parseBugDescriptionPatch(''), { title: '', ht: '', mm: '', extraContext: '' });
    assert.deepEqual(parseBugDescriptionPatch('   \n\t  '), { title: '', ht: '', mm: '', extraContext: '' });
  });
});

describe('summarizeNetworkSnippet', () => {
  it('happy: classifies empty string', () => {
    assert.deepEqual(summarizeNetworkSnippet(''), { kind: 'empty', label: 'Chưa dán log Network' });
    assert.deepEqual(summarizeNetworkSnippet('   \n '), { kind: 'empty', label: 'Chưa dán log Network' });
  });

  it('happy: summarizes valid JSON object and JSON array in Vietnamese', () => {
    assert.deepEqual(summarizeNetworkSnippet('{"code":200,"data":{"id":1},"message":"ok"}'), {
      kind: 'json',
      label: 'JSON · 3 trường',
    });
    assert.deepEqual(summarizeNetworkSnippet('[{"id":1},{"id":2}]'), {
      kind: 'json',
      label: 'JSON · 2 phần tử',
    });
    assert.deepEqual(summarizeNetworkSnippet('[]'), {
      kind: 'json',
      label: 'JSON · 0 phần tử',
    });
  });

  it('happy: detects DevTools curl and fetch snippets', () => {
    const curlRes = summarizeNetworkSnippet(
      "curl 'https://api.viettel.vn/v1/orders/summary?status=1' -H 'accept: application/json'",
    );
    assert.equal(curlRes.kind, 'curl');
    assert.ok(curlRes.label.includes('/v1/orders/summary'));

    const fetchRes = summarizeNetworkSnippet(
      'fetch("https://api.viettel.vn/v2/packages", { "method": "POST" });',
    );
    assert.equal(fetchRes.kind, 'curl');
    assert.ok(fetchRes.label.includes('/v2/packages'));
  });

  it('edge: malformed or truncated JSON falls back to text without throwing', () => {
    const res = summarizeNetworkSnippet('{"code": 200, "data": [1, 2');
    assert.equal(res.kind, 'text');
    assert.ok(res.label.length > 0);
  });
});

describe('shouldShowFixBriefCard', () => {
  it('happy: returns false on fresh open or be_issue without fix data', () => {
    assert.equal(shouldShowFixBriefCard({ status: 'open', changedFiles: [], fixBrief: null }), false);
    assert.equal(shouldShowFixBriefCard({ status: 'be_issue', changedFiles: [], fixBrief: null }), false);
    assert.equal(shouldShowFixBriefCard({ status: 'tracing', changedFiles: [] }), false);
  });

  it('happy: returns true on ready_to_test, done, failed, or when fixBrief/changedFiles present', () => {
    assert.equal(shouldShowFixBriefCard({ status: 'ready_to_test', changedFiles: [] }), true);
    assert.equal(shouldShowFixBriefCard({ status: 'done', changedFiles: [] }), true);
    assert.equal(shouldShowFixBriefCard({ status: 'failed', changedFiles: [] }), true);
    assert.equal(
      shouldShowFixBriefCard({
        status: 'open',
        changedFiles: [],
        fixBrief: {
          whatChanged: ['Sửa màu nút'],
          localTestSteps: ['Mở lại màn hình'],
          testerReply: 'Đã sửa',
          updatedAt: '2026-12-06T00:00:00Z',
        },
      }),
      true,
    );
    assert.equal(
      shouldShowFixBriefCard({ status: 'open', changedFiles: ['src/app/order.component.ts'] }),
      true,
    );
  });
});

describe('buildFallbackFixBrief', () => {
  it('happy: returns bug.fixBrief directly when present', () => {
    const fixBrief = {
      whatChanged: ['Thêm null-check cho order.items'],
      localTestSteps: ['Mở chi tiết đơn hàng rỗng'],
      testerReply: 'Đã fix lỗi crash khi đơn chưa có sản phẩm',
      updatedAt: '2026-12-06T08:00:00Z',
    };
    const res = buildFallbackFixBrief({
      fixBrief,
      rootCause: 'Cũ',
      selfTestHint: 'Cũ',
      attempts: [],
    });
    assert.deepEqual(res, fixBrief);
  });

  it('happy: synthesizes readable Vietnamese fallback from legacy rootCause and selfTestHint', () => {
    const res = buildFallbackFixBrief({
      fixBrief: null,
      rootCause: 'Chưa map trường totalAmount từ response mới',
      selfTestHint: 'Vào màn thanh toán\nKiểm tra lại tổng tiền',
      attempts: [
        {
          attemptNo: 1,
          runId: 'run-1',
          startedAt: '2026-12-06T07:00:00Z',
          finishedAt: '2026-12-06T07:05:00Z',
          outcome: 'ready_to_test',
          rootCause: 'Chưa map trường totalAmount từ response mới',
          summary: 'Cập nhật mapping totalAmount trong OrderService',
          selfTestHint: 'Vào màn thanh toán\nKiểm tra lại tổng tiền',
          changedFiles: ['src/app/order.service.ts'],
          failNote: '',
          failAttachments: [],
        },
      ],
    });
    assert.ok(res !== null);
    assert.ok(res.whatChanged.length >= 1);
    assert.deepEqual(res.localTestSteps, ['Vào màn thanh toán', 'Kiểm tra lại tổng tiền']);
    assert.ok(res.testerReply.length > 0);
    assert.equal(res.updatedAt, '2026-12-06T07:05:00Z');
  });

  it('edge: returns null when nothing exists', () => {
    assert.equal(
      buildFallbackFixBrief({
        fixBrief: null,
        rootCause: '  ',
        selfTestHint: '',
        attempts: [],
      }),
      null,
    );
  });
});

describe('parseTscErrorLocation', () => {
  it('happy: parses tsc parenthesis and colon diagnostics', () => {
    assert.deepEqual(
      parseTscErrorLocation(
        "src/app/orders/order-list.component.ts(88,12): error TS2339: Property 'status' does not exist.",
      ),
      { file: 'src/app/orders/order-list.component.ts', line: 88, col: 12 },
    );
    assert.deepEqual(
      parseTscErrorLocation(
        './src\\app\\orders\\order.service.ts:14:5 - error TS2322: Type string is not assignable.',
      ),
      { file: 'src/app/orders/order.service.ts', line: 14, col: 5 },
    );
  });

  it('happy: parses Angular ngc NG8001/NG8002 template diagnostics', () => {
    assert.deepEqual(
      parseTscErrorLocation(
        'src/app/orders/order-detail.component.html:66:33 - error NG8002: Unknown property ngModel.',
      ),
      { file: 'src/app/orders/order-detail.component.html', line: 66, col: 33 },
    );
  });

  it('edge: returns null for blank or non-diagnostic lines', () => {
    assert.equal(parseTscErrorLocation(''), null);
    assert.equal(parseTscErrorLocation('Build failed with 2 errors'), null);
  });
});
