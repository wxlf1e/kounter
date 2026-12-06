import { api } from './api';
import { isBranchMismatch } from './gitBranchSync';
import { chooseBrowserFiles, copyText, JSON_ACCEPT } from './native';
import { gitStore } from './stores/git.svelte';
import { tasks } from './stores/tasks.svelte';
import { toasts } from './stores/toasts.svelte';
import { ui } from './stores/ui.svelte';
import { errMessage } from './utils';

/** Shared commands used by the sidebar, topbar, shortcuts, views, and command palette. */
export async function importNewBundle(): Promise<void> {
  const files = await chooseBrowserFiles(JSON_ACCEPT, true);
  await tasks.importBundles(files, null);
}

export async function importScreenIntoTask(): Promise<void> {
  const task = tasks.selected;
  if (!task) return;
  const files = await chooseBrowserFiles(JSON_ACCEPT, true);
  await tasks.importBundles(files, task.id);
}

export function packVdi(): void {
  if (!tasks.selected) return;
  ui.setTab('vdi');
  ui.pendingAction = 'vdi-pack';
}

export function openAnnotator(): void {
  if (!tasks.selected) return;
  ui.setTab('tlgp');
  ui.pendingAction = 'tlgp-annotator';
}

export function runPlan(): void {
  if (tasks.selected && !tasks.isRunning) void tasks.run('plan');
}

export async function runCode(): Promise<void> {
  const task = tasks.selected;
  if (!task || tasks.isRunning) return;
  if (isBranchMismatch(task, gitStore.currentBranch)) {
    const ok = await ui.confirm({
      title: 'Đang đứng khác nhánh của Feature',
      message: `Feature "${task.title}" gắn với nhánh "${task.gitBranch}", nhưng repo hiện đang ở nhánh "${gitStore.currentBranch}". Bạn vẫn muốn Antigravity sửa code trên nhánh "${gitStore.currentBranch}"?`,
      confirmLabel: `Code trên ${gitStore.currentBranch}`,
      danger: true,
    });
    if (!ok) return;
  }
  void tasks.run('accept-edits');
}

/** Builds & copies complete Figma IR + Assets + Spec prompt ready to paste directly into Antigravity. */
export async function copyAntigravityContext(mode: 'plan' | 'accept-edits' = 'accept-edits'): Promise<boolean> {
  const task = tasks.selected;
  if (!task) return false;
  try {
    const res = await api<{ ok: boolean; prompt: string }>(`/api/tasks/${task.id}/agent-preview-prompt`, {
      method: 'POST',
      body: {
        mode,
        followupPrompt: '',
        resetConversation: true,
      },
    });
    await copyText(res.prompt);
    toasts.success('Đã copy trọn bộ Context Figma → dán trực tiếp vào Antigravity để code chuẩn 100%!', {
      category: 'antigravity',
      title: 'Antigravity Context',
    });
    return true;
  } catch (err) {
    toasts.error(errMessage(err), { category: 'antigravity' });
    return false;
  }
}
