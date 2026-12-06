import assert from 'node:assert/strict';
import test from 'node:test';
import {
  buildChainedPowerShellCommand,
  buildCommitGraphLayout,
  buildRelaySteps,
  computeSmartInitialSelection,
  isRasterImagePath,
  summarizeCommitImages,
  summarizeSelectionAssets,
  VDI_CLIPBOARD_LIMIT_BYTES,
} from '../../src/lib/vdiHelpers.ts';
import type { GitGraphCommit, GitGraphResponse } from '../../src/lib/types.ts';

function makeCommit(partial: Partial<GitGraphCommit> & { sha: string }): GitGraphCommit {
  return {
    sha: partial.sha,
    shortSha: partial.shortSha ?? partial.sha.slice(0, 7),
    subject: partial.subject ?? `commit ${partial.sha}`,
    author: partial.author ?? 'An',
    relTime: partial.relTime ?? '5m',
    isoDate: partial.isoDate ?? '2026-12-06T10:00:00Z',
    parents: partial.parents ?? [],
    refs: partial.refs ?? [],
    isHead: partial.isHead ?? false,
    isBase: partial.isBase ?? false,
    isMerge: partial.isMerge ?? false,
    inBranch: partial.inBranch ?? false,
    isOutgoing: partial.isOutgoing ?? false,
    isLastPacked: partial.isLastPacked ?? false,
    fileCount: partial.fileCount ?? (partial.files?.length ?? 1),
    files: partial.files ?? [{ status: 'M', path: 'src/app/app.ts' }],
  };
}

function makeGraph(
  commits: GitGraphCommit[],
  overrides: Partial<GitGraphResponse> = {},
): GitGraphResponse {
  return {
    ok: true,
    currentBranch: 'feat/orders',
    headSha: commits[0]?.sha ?? '',
    headShort: commits[0]?.shortSha ?? '',
    upstreamBranch: '',
    baseRef: 'origin/master',
    baseSha: 'base000',
    baseShort: 'base000',
    outgoingCount: 0,
    branchCommitCount: commits.filter((c) => c.inBranch).length,
    hasMore: false,
    workingTree: { clean: true, dirtyCount: 0, untrackedCount: 0, files: [] },
    commits,
    fingerprint: 'fp-1',
    ...overrides,
  };
}

test('isRasterImagePath and summarizeCommitImages skip deleted files and deduplicate paths', () => {
  assert.equal(isRasterImagePath('src/assets/banner.PNG'), true);
  assert.equal(isRasterImagePath('src/assets/icon.svg'), false);
  assert.equal(isRasterImagePath(''), false);

  assert.deepEqual(summarizeCommitImages([]), { count: 0, totalBytes: 0 });
  const summary = summarizeCommitImages([
    { status: 'A', path: 'src/assets/a.png', sizeBytes: 1200 },
    { status: 'M', path: 'src/assets/a.png', sizeBytes: 1200 },
    { status: 'D', path: 'src/assets/deleted.jpg', sizeBytes: 5000 },
    { status: 'A', path: 'src/assets/b.webp', sizeBytes: 800 },
  ]);
  assert.deepEqual(summary, { count: 2, totalBytes: 2000 });
});

test('summarizeSelectionAssets aggregates selected commits and Working Tree cleanly', () => {
  const c1 = makeCommit({
    sha: 'c1',
    files: [
      { status: 'A', path: 'src/assets/hero.png', sizeBytes: 1000 },
      { status: 'M', path: 'src/app/a.ts' },
    ],
  });
  const c2 = makeCommit({
    sha: 'c2',
    files: [
      { status: 'M', path: 'src/assets/hero.png', sizeBytes: 1500 },
      { status: 'D', path: 'src/assets/old.png', sizeBytes: 300 },
    ],
  });

  const res = summarizeSelectionAssets(
    [c1, c2],
    ['c1', 'c2'],
    true,
    [{ status: '?', path: 'src/assets/wt.jpg', sizeBytes: 400 }],
  );

  assert.equal(res.totalFiles, 4);
  assert.equal(res.imageCount, 2);
  assert.equal(res.imageBytes, 1900);
  assert.deepEqual(res.imagePaths, ['src/assets/hero.png', 'src/assets/wt.jpg']);
});

test('computeSmartInitialSelection handles first pack, incremental, WT-only, up-to-date, and base branch', () => {
  // 1. First pack on branch -> picks full branch + dirty WT
  const firstGraph = makeGraph(
    [
      makeCommit({ sha: 'c2', isHead: true, inBranch: true }),
      makeCommit({ sha: 'c1', inBranch: true }),
      makeCommit({ sha: 'b0', isBase: true }),
    ],
    { workingTree: { clean: false, dirtyCount: 1, untrackedCount: 0, files: [{ status: 'M', path: 'a.ts' }] } },
  );
  assert.deepEqual(computeSmartInitialSelection(firstGraph), {
    shas: ['c2', 'c1'],
    includeWt: true,
    mode: 'branch',
    reason: 'first-pack',
  });

  // 2. Subsequent visit with 1 newer commit above checkpoint
  const incGraph = makeGraph([
    makeCommit({ sha: 'c3', isHead: true, inBranch: true }),
    makeCommit({ sha: 'c2', inBranch: true, isLastPacked: true }),
    makeCommit({ sha: 'c1', inBranch: true }),
    makeCommit({ sha: 'b0', isBase: true }),
  ]);
  assert.deepEqual(computeSmartInitialSelection(incGraph), {
    shas: ['c3'],
    includeWt: false,
    mode: 'since-last-pack',
    reason: 'incremental',
  });

  // 3. Up-to-date (HEAD === lastPacked, clean WT)
  const upToDateGraph = makeGraph([
    makeCommit({ sha: 'c2', isHead: true, inBranch: true, isLastPacked: true }),
    makeCommit({ sha: 'c1', inBranch: true }),
    makeCommit({ sha: 'b0', isBase: true }),
  ]);
  assert.deepEqual(computeSmartInitialSelection(upToDateGraph), {
    shas: [],
    includeWt: false,
    mode: 'since-last-pack',
    reason: 'up-to-date',
  });

  // 4. HEAD === lastPacked, but dirty WT -> incremental WT only
  const wtOnlyGraph = makeGraph(
    [makeCommit({ sha: 'c2', isHead: true, inBranch: true, isLastPacked: true })],
    { workingTree: { clean: false, dirtyCount: 0, untrackedCount: 1, files: [{ status: '?', path: 'x.ts' }] } },
  );
  assert.deepEqual(computeSmartInitialSelection(wtOnlyGraph), {
    shas: [],
    includeWt: true,
    mode: 'since-last-pack',
    reason: 'incremental',
  });

  // 5. Directly on base branch with no inBranch commits -> head fallback
  const baseBranchGraph = makeGraph([
    makeCommit({ sha: 'm1', isHead: true, isBase: true, inBranch: false }),
  ]);
  assert.deepEqual(computeSmartInitialSelection(baseBranchGraph), {
    shas: ['m1'],
    includeWt: false,
    mode: 'head',
    reason: 'first-pack',
  });
});

test('buildCommitGraphLayout computes lanes, zones, checkpoint divider, and fork curve', () => {
  assert.deepEqual(buildCommitGraphLayout(makeGraph([])), {
    hasFork: false,
    lastPackedIdx: -1,
    rows: [],
  });

  const graph = makeGraph([
    makeCommit({
      sha: 'c3',
      isHead: true,
      inBranch: true,
      files: [{ status: 'A', path: 'hero.png', sizeBytes: 2500 }],
    }),
    makeCommit({ sha: 'c2', inBranch: true, isLastPacked: true }),
    makeCommit({ sha: 'c1', inBranch: true }),
    makeCommit({ sha: 'b0', isBase: true, inBranch: false }),
  ]);

  const layout = buildCommitGraphLayout(graph);
  assert.equal(layout.hasFork, true);
  assert.equal(layout.lastPackedIdx, 1);

  assert.equal(layout.rows[0].lane, 1);
  assert.equal(layout.rows[0].zone, 'unpacked');
  assert.equal(layout.rows[0].imageCount, 1);
  assert.equal(layout.rows[0].imageBytes, 2500);

  assert.equal(layout.rows[1].zone, 'packed');
  assert.equal(layout.rows[1].showCheckpointDividerAbove, true);

  assert.equal(layout.rows[2].zone, 'packed');
  assert.equal(layout.rows[2].showCheckpointDividerAbove, false);

  assert.equal(layout.rows[3].lane, 0);
  assert.equal(layout.rows[3].zone, 'base');
  assert.equal(layout.rows[3].showBaseDividerAbove, true);
  assert.equal(layout.rows[3].isForkCurveRow, true);
});

test('buildRelaySteps sorts code, parts, and assets and checks 145 KB limit', () => {
  assert.deepEqual(buildRelaySteps([]), []);

  const steps = buildRelaySteps([
    { fileName: 'vdi-apply-assets-2.ps1', absPath: '/r/a2.ps1', sizeBytes: VDI_CLIPBOARD_LIMIT_BYTES + 10 },
    { fileName: 'vdi-apply-assets-1.ps1', absPath: '/r/a1.ps1', sizeBytes: 90_000 },
    { fileName: 'vdi-apply.ps1', absPath: '/r/main.ps1', sizeBytes: 12_000 },
    { fileName: 'vdi-apply-part-2.ps1', absPath: '/r/p2.ps1', sizeBytes: 40_000 },
  ]);

  assert.deepEqual(
    steps.map((s) => s.fileName),
    ['vdi-apply.ps1', 'vdi-apply-part-2.ps1', 'vdi-apply-assets-1.ps1', 'vdi-apply-assets-2.ps1'],
  );
  assert.equal(steps[0].index, 1);
  assert.equal(steps[0].total, 4);
  assert.equal(steps[0].kind, 'code');
  assert.equal(steps[1].kind, 'code-part');
  assert.equal(steps[2].kind, 'asset');
  assert.match(steps[2].title, /mảnh 1\/2/);
  assert.equal(steps[2].withinLimit, true);
  assert.equal(steps[3].withinLimit, false);
});

test('buildChainedPowerShellCommand formats empty, single, and ordered multi-step commands', () => {
  assert.equal(
    buildChainedPowerShellCommand([]),
    'powershell -ExecutionPolicy Bypass -File .\\vdi-apply.ps1; if ($LASTEXITCODE -eq 0) { Remove-Item .\\vdi-apply.ps1 -Force }',
  );
  assert.equal(
    buildChainedPowerShellCommand(['vdi-apply.ps1']),
    'powershell -ExecutionPolicy Bypass -File .\\vdi-apply.ps1; if ($LASTEXITCODE -eq 0) { Remove-Item .\\vdi-apply.ps1 -Force }',
  );
  assert.equal(
    buildChainedPowerShellCommand(['vdi-apply.ps1', 'vdi-apply-assets-1.ps1']),
    "$ok=$true; @('vdi-apply.ps1','vdi-apply-assets-1.ps1') | ForEach-Object { if ($ok) { powershell -ExecutionPolicy Bypass -File \".\\$_\"; if ($LASTEXITCODE -ne 0) { $ok=$false } } }; if ($ok) { Remove-Item .\\vdi-apply.ps1,.\\vdi-apply-assets-1.ps1 -Force }",
  );
});
