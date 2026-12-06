import { api } from '../api';
import { findMatchingFeatureForBranch } from '../gitBranchSync';
import type { GitSwitchResult, GitWorkspaceStatus, Task } from '../types';
import { errMessage } from '../utils';
import { tasks } from './tasks.svelte';
import { toasts } from './toasts.svelte';
import { readBool } from './ui.svelte';

const AUTO_SWITCH_KEY = 'studio.autoSwitchFeatureOnBranch.v1';

export interface PendingDirtySwitch {
  targetBranch: string;
  createNew: boolean;
  baseRef?: string;
  dirtyCount: number;
  fromBranch: string;
}

class GitStore {
  status = $state<GitWorkspaceStatus | null>(null);
  loading = $state(false);
  switching = $state(false);
  popoverOpen = $state(false);
  popoverTab = $state<'changes' | 'branches'>('changes');
  pendingSwitch = $state<PendingDirtySwitch | null>(null);
  autoSwitchFeature = $state<boolean>(readBool(AUTO_SWITCH_KEY, false));
  sidebarBranchOnly = $state(false);
  branchSwitchTick = $state(0);
  lastBranchSwitch = $state<{
    repoPath: string;
    fromBranch: string;
    toBranch: string;
    headSha: string;
    ts: string;
  } | null>(null);
  /** Non-intrusive 1-click suggestion banner when user switches to a branch that already has a bound Feature. */
  suggestedFeature = $state<{ taskId: string; title: string; branch: string } | null>(null);
  /** True when user explicitly dismissed the branch-mismatch banner for the current (taskId, branch) pair. */
  dismissedMismatchKey = $state('');

  private reqSeq = 0;

  currentBranch = $derived(this.status?.isGitRepo ? this.status.currentBranch : '');
  dirtyCount = $derived(this.status?.isGitRepo ? this.status.dirtyCount : 0);
  whitespaceOnlyCount = $derived(this.status?.isGitRepo ? this.status.whitespaceOnlyCount : 0);
  isGitRepo = $derived(Boolean(this.status?.isGitRepo));

  setAutoSwitchFeature(enabled: boolean): void {
    this.autoSwitchFeature = enabled;
    try {
      localStorage.setItem(AUTO_SWITCH_KEY, enabled ? '1' : '0');
    } catch {
      // ignore
    }
  }

  openPopover(tab: 'changes' | 'branches' = 'changes'): void {
    this.popoverTab = tab;
    this.popoverOpen = true;
    void this.refresh(undefined, undefined, true);
  }

  closePopover(): void {
    this.popoverOpen = false;
    this.pendingSwitch = null;
  }

  private resolveActiveRepo(explicitRepo?: string): string {
    if (explicitRepo?.trim()) return explicitRepo.trim();
    const t = tasks.selected;
    if (t?.repoPath?.trim()) return t.repoPath.trim();
    return tasks.defaultRepoPath?.trim() || '';
  }

  async refresh(explicitRepo?: string, explicitTaskId?: string, silent = false): Promise<GitWorkspaceStatus | null> {
    const repo = this.resolveActiveRepo(explicitRepo);
    const taskId = explicitTaskId ?? tasks.selectedId ?? '';
    if (!repo && !taskId) {
      this.status = null;
      return null;
    }
    const seq = ++this.reqSeq;
    if (!silent) this.loading = true;
    try {
      const qs = new URLSearchParams();
      if (repo) qs.set('repo', repo);
      if (taskId) qs.set('taskId', taskId);
      const res = await api<GitWorkspaceStatus>(`/api/git/status?${qs.toString()}`);
      if (seq !== this.reqSeq) return this.status;
      this.status = res;
      return res;
    } catch {
      return this.status;
    } finally {
      if (seq === this.reqSeq) this.loading = false;
    }
  }

  async switchBranch(
    targetBranch: string,
    opts: { createNew?: boolean; baseRef?: string; dirtyStrategy?: 'block' | 'auto-stash' | 'carry' } = {},
  ): Promise<boolean> {
    const cleanTarget = targetBranch.trim();
    if (!cleanTarget || this.switching) return false;
    const repoPath = this.resolveActiveRepo();
    if (!repoPath) {
      toasts.error('Chưa chọn thư mục Repo hợp lệ.');
      return false;
    }
    this.switching = true;
    try {
      const res = await api<GitSwitchResult>('/api/git/switch', {
        method: 'POST',
        body: {
          repoPath,
          taskId: tasks.selectedId ?? '',
          branch: cleanTarget,
          createNew: Boolean(opts.createNew),
          baseRef: opts.baseRef ?? '',
          dirtyStrategy: opts.dirtyStrategy ?? 'block',
        },
      });
      if (res.needsDirtyAction) {
        this.pendingSwitch = {
          targetBranch: cleanTarget,
          createNew: Boolean(opts.createNew),
          baseRef: opts.baseRef,
          dirtyCount: res.dirtyCount ?? this.dirtyCount,
          fromBranch: res.fromBranch ?? this.currentBranch,
        };
        this.popoverTab = 'branches';
        this.popoverOpen = true;
        return false;
      }
      this.pendingSwitch = null;
      if (!res.switched) {
        toasts.show(`Đang ở sẵn nhánh ${cleanTarget}`);
        return true;
      }
      const stashNote = res.stashedFrom ? ' (đã tự động stash nhánh cũ)' : '';
      toasts.success(`Đã chuyển nhánh ${res.fromBranch} → ${res.toBranch}${stashNote}`, {
        title: 'Git Branch',
      });
      if (res.hasAutoStash && res.autoStashRef) {
        toasts.show(`Nhánh ${res.toBranch} có stash đã tự lưu — mở bảng Git trên thanh trên để khôi phục 1-click.`, 'neutral', 5000);
      }
      this.popoverOpen = false;
      await this.refresh(repoPath, tasks.selectedId ?? '', true);
      return true;
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Chuyển nhánh thất bại' });
      return false;
    } finally {
      this.switching = false;
    }
  }

  async popAutoStash(stashRef: string): Promise<boolean> {
    const repoPath = this.resolveActiveRepo();
    if (!repoPath || !stashRef) return false;
    try {
      await api('/api/git/stash-pop', {
        method: 'POST',
        body: { repoPath, taskId: tasks.selectedId ?? '', stashRef },
      });
      toasts.success(`Đã khôi phục ${stashRef} về nhánh hiện tại`);
      await this.refresh(repoPath, tasks.selectedId ?? '', true);
      return true;
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Khôi phục stash thất bại' });
      return false;
    }
  }

  async discardWhitespaceOnly(): Promise<boolean> {
    const repoPath = this.resolveActiveRepo();
    if (!repoPath) return false;
    try {
      const res = await api<{ ok: boolean; count: number; discarded: string[] }>('/api/git/discard-whitespace', {
        method: 'POST',
        body: { repoPath, taskId: tasks.selectedId ?? '' },
      });
      if (res.count > 0) {
        toasts.success(`Đã hoàn tác ${res.count} file chỉ thay đổi khoảng trắng`);
      } else {
        toasts.show('Không có file nào chỉ đổi khoảng trắng.');
      }
      await this.refresh(repoPath, tasks.selectedId ?? '', true);
      return true;
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Hoàn tác thất bại' });
      return false;
    }
  }

  handleBranchSwitched(ev: {
    repoPath: string;
    fromBranch: string;
    toBranch: string;
    headSha: string;
    ts: string;
  }): void {
    this.lastBranchSwitch = ev;
    this.branchSwitchTick += 1;
    this.dismissedMismatchKey = '';
    void this.refresh(ev.repoPath, tasks.selectedId ?? '', true);

    const matched: Task | null = findMatchingFeatureForBranch(tasks.tasks, ev.repoPath, ev.toBranch);
    if (matched && matched.id !== tasks.selectedId) {
      if (this.autoSwitchFeature) {
        tasks.select(matched.id);
        this.suggestedFeature = null;
        toasts.show(`Tự chuyển sang Feature “${matched.title}” (${ev.toBranch})`);
      } else {
        this.suggestedFeature = { taskId: matched.id, title: matched.title, branch: ev.toBranch };
      }
    } else {
      this.suggestedFeature = null;
    }
  }
}

export const gitStore = new GitStore();
