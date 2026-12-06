import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  filterTasksByBranch,
  findMatchingFeatureForBranch,
  isBranchMismatch,
  summarizeDirtyBadge,
} from '../../src/lib/gitBranchSync.ts';
import type { GitWorkspaceStatus, Task } from '../../src/lib/types.ts';

function task(p: Partial<Task>): Task {
  return { id: 'x', title: '', repoPath: '/repo', updatedAt: '', ...p } as Task;
}

function status(p: Partial<GitWorkspaceStatus>): GitWorkspaceStatus {
  return {
    ok: true,
    isGitRepo: true,
    repoPath: '/repo',
    currentBranch: 'main',
    detached: false,
    headShort: 'abc',
    upstream: '',
    ahead: 0,
    behind: 0,
    clean: false,
    dirtyCount: 0,
    whitespaceOnlyCount: 0,
    files: [],
    branches: [],
    autoStashForBranch: null,
    ...p,
  };
}

describe('findMatchingFeatureForBranch', () => {
  const list = [
    task({ id: 'old', gitBranch: 'feat/a', updatedAt: '2026-01-01' }),
    task({ id: 'new', gitBranch: 'feat/a', updatedAt: '2026-02-01' }),
    task({ id: 'other-repo', gitBranch: 'feat/a', repoPath: '/elsewhere', updatedAt: '2026-03-01' }),
    task({ id: 'b', gitBranch: 'feat/b' }),
  ];

  it('happy: picks most recently updated Feature on same repo', () => {
    assert.equal(findMatchingFeatureForBranch(list, '/repo/', 'feat/a')?.id, 'new');
  });

  it('edge: empty list returns null', () => {
    assert.equal(findMatchingFeatureForBranch([], '/repo', 'feat/a'), null);
  });

  it('edge: detached HEAD / blank branch returns null', () => {
    assert.equal(findMatchingFeatureForBranch(list, '/repo', 'HEAD'), null);
    assert.equal(findMatchingFeatureForBranch(list, '/repo', 'detached@abc'), null);
    assert.equal(findMatchingFeatureForBranch(list, '/repo', '  '), null);
  });

  it('edge: Windows backslash paths are normalized', () => {
    const win = [task({ id: 'w', gitBranch: 'dev', repoPath: 'C:\\repo\\' })];
    assert.equal(findMatchingFeatureForBranch(win, 'C:/repo', 'dev')?.id, 'w');
  });
});

describe('isBranchMismatch', () => {
  it('happy: different branch is a mismatch', () => {
    assert.equal(isBranchMismatch(task({ gitBranch: 'feat/a' }), 'main'), true);
  });
  it('happy: same branch is not a mismatch', () => {
    assert.equal(isBranchMismatch(task({ gitBranch: 'main' }), ' main '), false);
  });
  it('edge: unbound Feature / null task / detached never mismatch', () => {
    assert.equal(isBranchMismatch(task({}), 'main'), false);
    assert.equal(isBranchMismatch(null, 'main'), false);
    assert.equal(isBranchMismatch(task({ gitBranch: 'a' }), 'detached@123'), false);
    assert.equal(isBranchMismatch(task({ gitBranch: 'a' }), undefined), false);
  });
});

describe('filterTasksByBranch', () => {
  const list = [
    task({ id: '1', title: 'Đăng nhập', gitBranch: 'feat/login' }),
    task({ id: '2', title: 'Unbound' }),
    task({ id: '3', title: 'Report', gitBranch: 'feat/report' }),
  ];

  it('happy: "Nhánh này" keeps current-branch + unbound Features', () => {
    const ids = filterTasksByBranch(list, 'feat/login', true, '').map((t) => t.id);
    assert.deepEqual(ids, ['1', '2']);
  });
  it('happy: all-branches mode keeps everything', () => {
    assert.equal(filterTasksByBranch(list, 'feat/login', false, '').length, 3);
  });
  it('happy: search matches branch name', () => {
    assert.deepEqual(filterTasksByBranch(list, '', false, 'REPORT').map((t) => t.id), ['3']);
  });
  it('edge: empty list stays empty', () => {
    assert.deepEqual(filterTasksByBranch([], 'main', true, 'x'), []);
  });
  it('edge: detached branch disables branch filter', () => {
    assert.equal(filterTasksByBranch(list, 'detached@abc', true, '').length, 3);
  });
});

describe('summarizeDirtyBadge', () => {
  it('happy: clean repo', () => {
    assert.equal(summarizeDirtyBadge(status({ clean: true })).tone, 'clean');
  });
  it('edge: a single whitespace-only edit is flagged, never hidden', () => {
    const b = summarizeDirtyBadge(status({ dirtyCount: 1, whitespaceOnlyCount: 1 }));
    assert.deepEqual(b, { tone: 'whitespace', label: '1 space' });
  });
  it('happy: mixed real + whitespace changes are dirty', () => {
    assert.deepEqual(summarizeDirtyBadge(status({ dirtyCount: 3, whitespaceOnlyCount: 1 })), {
      tone: 'dirty',
      label: '3',
    });
  });
  it('edge: null / non-git status is clean', () => {
    assert.equal(summarizeDirtyBadge(null).tone, 'clean');
    assert.equal(summarizeDirtyBadge(status({ isGitRepo: false, dirtyCount: 4 })).tone, 'clean');
  });
});
