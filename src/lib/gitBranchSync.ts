import type { GitWorkspaceStatus, Task } from './types';

function normalizeRepoPath(p: string | undefined | null): string {
  return (p ?? '').trim().replace(/\\/g, '/').replace(/\/+$/, '');
}

/** Finds the most recently updated Feature bound to `branch` on the same repository. */
export function findMatchingFeatureForBranch(
  taskList: Task[],
  repoPath: string,
  branch: string,
): Task | null {
  const cleanBranch = branch.trim();
  if (!cleanBranch || cleanBranch === 'HEAD' || cleanBranch.startsWith('detached@')) return null;
  const targetRepo = normalizeRepoPath(repoPath);
  const matches = taskList.filter((t) => {
    const b = (t.gitBranch ?? '').trim();
    if (!b || b !== cleanBranch) return false;
    if (!targetRepo) return true;
    const tr = normalizeRepoPath(t.repoPath);
    return !tr || tr === targetRepo;
  });
  if (matches.length === 0) return null;
  matches.sort((a, b) => (b.updatedAt || '').localeCompare(a.updatedAt || ''));
  return matches[0] ?? null;
}

/** True when a Feature explicitly declares `gitBranch` and the repo is checked out on a different branch. */
export function isBranchMismatch(task: Task | null | undefined, activeBranch: string | undefined | null): boolean {
  const bound = (task?.gitBranch ?? '').trim();
  const cur = (activeBranch ?? '').trim();
  if (!bound || !cur || cur === 'HEAD' || cur.startsWith('detached@')) return false;
  return bound !== cur;
}

/** Filters sidebar Features by search query and optional `onlyCurrentBranch` toggle. */
export function filterTasksByBranch(
  taskList: Task[],
  activeBranch: string,
  onlyCurrentBranch: boolean,
  query: string,
): Task[] {
  const q = query.trim().toLowerCase();
  const cur = activeBranch.trim();
  return taskList.filter((t) => {
    if (onlyCurrentBranch && cur && !cur.startsWith('detached@')) {
      const bound = (t.gitBranch ?? '').trim();
      if (bound && bound !== cur) return false;
    }
    if (!q) return true;
    return (
      (t.title || '').toLowerCase().includes(q) ||
      (t.repoPath || '').toLowerCase().includes(q) ||
      (t.gitBranch || '').toLowerCase().includes(q)
    );
  });
}

/** Compact indicator summary for the persistent Header/StatusBar Git Guard pill. */
export function summarizeDirtyBadge(status: GitWorkspaceStatus | null | undefined): {
  tone: 'clean' | 'whitespace' | 'dirty';
  label: string;
} {
  if (!status || !status.isGitRepo || status.clean || status.dirtyCount === 0) {
    return { tone: 'clean', label: '' };
  }
  if (status.whitespaceOnlyCount > 0 && status.whitespaceOnlyCount === status.dirtyCount) {
    return { tone: 'whitespace', label: `${status.dirtyCount} space` };
  }
  return { tone: 'dirty', label: String(status.dirtyCount) };
}
