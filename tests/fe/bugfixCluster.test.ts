import assert from 'node:assert/strict';
import test from 'node:test';
import { clusterBugsByRootCause, formatBugRepliesAsTsv } from '../../src/lib/bugfixCluster.ts';
import type { BugItem } from '../../src/lib/types.ts';

function mkBug(id: string, overrides: Partial<BugItem> = {}): BugItem {
  return {
    id,
    title: `Bug ${id}`,
    ht: `HT ${id}`,
    mm: `MM ${id}`,
    category: 'logic-state',
    status: 'open',
    extraContext: '',
    attachments: [],
    candidates: [],
    matchedNodeIds: [],
    blastRadiusNodeIds: [],
    matchedI18nKeys: [],
    attempts: [],
    changedFiles: [],
    failAttachments: [],
    createdAt: '2026-12-07T00:00:00Z',
    updatedAt: '2026-12-07T00:00:00Z',
    ...overrides,
  };
}

test('clusterBugsByRootCause groups bugs sharing localized or changed files via union-find', () => {
  const b1 = mkBug('BUG-01', {
    candidates: [
      {
        relPath: 'src/app/cart/cart.component.ts',
        score: 0.9,
        reasons: [],
        matchedLines: [],
        matchedSymbols: [],
        pinned: false,
        excluded: false,
      },
    ],
  });
  const b2 = mkBug('BUG-02', {
    status: 'be_issue',
    changedFiles: ['src/app/cart/cart.component.ts', 'src/app/cart/cart.store.ts'],
  });
  const b3 = mkBug('BUG-03', {
    status: 'done',
    candidates: [
      {
        relPath: 'src/app/cart/cart.store.ts',
        score: 0.8,
        reasons: [],
        matchedLines: [],
        matchedSymbols: [],
        pinned: false,
        excluded: false,
      },
    ],
  });
  const isolated = mkBug('BUG-04', {
    candidates: [
      {
        relPath: 'src/app/header/header.component.ts',
        score: 0.85,
        reasons: [],
        matchedLines: [],
        matchedSymbols: [],
        pinned: false,
        excluded: false,
      },
    ],
  });

  const clusters = clusterBugsByRootCause([b1, b2, b3, isolated]);
  assert.equal(clusters.length, 1);
  assert.deepEqual(
    clusters[0].bugs.map((b) => b.id),
    ['BUG-01', 'BUG-02', 'BUG-03'],
  );
  assert.deepEqual(clusters[0].fixableIds, ['BUG-01']);
  assert.equal(clusters[0].sharedFiles.length, 2);

  assert.deepEqual(clusterBugsByRootCause([]), []);
  assert.deepEqual(clusterBugsByRootCause([b1]), []);
});

test('formatBugRepliesAsTsv produces clean escaped TSV for Excel and Jira', () => {
  const b1 = mkBug('BUG-01', {
    status: 'done',
    title: 'Nút lưu bị lỗi\tkhi bấm nhanh',
    rootCause: 'Thiếu guard double-click\ntrên nút Lưu',
    commitHash: 'abc1234',
    fixBrief: {
      whatChanged: ['Thêm cờ saving()', 'Disable button khi đang gọi API'],
      localTestSteps: ['Bấm đúp nút Lưu'],
      testerReply: 'Đã sửa lỗi bấm đúp nút Lưu.\nNhờ tester kiểm tra lại.',
      updatedAt: '2026-12-07T01:00:00Z',
    },
  });
  const b2 = mkBug('BUG-02', {
    status: 'be_issue',
    title: 'API trả sai mã lỗi',
    trace: {
      verdict: 'be_issue',
      verdictHeadline: 'BE trả HTTP 200 với payload rỗng',
      uiLocation: 'Trang chi tiết',
      codePath: 'src/api.ts',
      apiEndpoint: 'POST /orders',
      apiFields: 'data',
      explanation: [],
      handoffMessage: 'Nhờ BE kiểm tra API POST /orders trả data=null.',
      tracedAt: '2026-12-07T01:05:00Z',
    },
  });

  const tsv = formatBugRepliesAsTsv([b1, b2]);
  const lines = tsv.split('\n');
  assert.equal(lines.length, 3);
  assert.ok(lines[0].startsWith('Mã bug\tTrạng thái\t'));
  const cols1 = lines[1].split('\t');
  assert.equal(cols1.length, 7);
  assert.equal(cols1[0], 'BUG-01');
  assert.equal(cols1[1], 'Đã sửa xong');
  assert.ok(!cols1[2].includes('\t'));
  assert.equal(cols1[5], 'Đã sửa lỗi bấm đúp nút Lưu. | Nhờ tester kiểm tra lại.');
  assert.equal(cols1[6], '#abc1234');

  const cols2 = lines[2].split('\t');
  assert.equal(cols2[1], 'Lỗi BE');
  assert.equal(cols2[5], 'Nhờ BE kiểm tra API POST /orders trả data=null.');

  // Spreadsheet formula injection & leading quote safety
  const bFormula = mkBug('BUG-03', {
    status: 'open',
    title: '=HYPERLINK("http://evil")',
    rootCause: '- gạch đầu dòng',
    fixBrief: {
      whatChanged: ['@Component decorator'],
      localTestSteps: [],
      testerReply: '"quoted" reply',
      updatedAt: '2026-12-07T02:00:00Z',
    },
  });
  const fCols = formatBugRepliesAsTsv([bFormula], { includeHeader: false }).split('\t');
  assert.equal(fCols[2], `'=HYPERLINK("http://evil")`);
  assert.equal(fCols[3], `'- gạch đầu dòng`);
  assert.equal(fCols[4], `'@Component decorator`);
  assert.equal(fCols[5], `'"quoted" reply`);

  assert.equal(formatBugRepliesAsTsv([]), '');
});
