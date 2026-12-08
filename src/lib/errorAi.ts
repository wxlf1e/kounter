import { buildErrorAiPrompt } from './errorTranslate';
import { handoffToIde } from './ideHandoff';
import { copyText } from './native';
import { tasks } from './stores/tasks.svelte';
import { toasts } from './stores/toasts.svelte';
import { ui } from './stores/ui.svelte';

export interface ErrorAiContext {
  area?: string;
  extra?: string;
}

export function composeErrorPrompt(err: unknown, ctx?: ErrorAiContext): string {
  const selected = tasks.selected;
  return buildErrorAiPrompt(err, {
    area: ctx?.area,
    extra: ctx?.extra,
    taskTitle: selected?.title,
    repoPath: selected?.repoPath || ui.appInfo.defaultRepoPath,
    tab: ui.activeTab,
  });
}

export async function copyErrorForAi(err: unknown, ctx?: ErrorAiContext): Promise<void> {
  const prompt = composeErrorPrompt(err, ctx);
  await copyText(prompt);
  toasts.success('Đã copy câu lệnh chẩn đoán lỗi — dán vào AI Chat để được hướng dẫn sửa.', {
    category: 'antigravity',
    title: 'Copy lỗi cho AI',
  });
}

/**
 * Sends the error straight into IDE (MCP) or built-in Antigravity Chat to diagnose & fix.
 * Also copies the prompt to clipboard if no feature is selected or AI is currently busy.
 */
export async function sendErrorToAi(err: unknown, ctx?: ErrorAiContext): Promise<void> {
  const prompt = composeErrorPrompt(err, ctx);

  if (ui.aiMode === 'ide-mcp') {
    const label = ctx?.area ? `Chẩn đoán ${ctx.area}` : 'Chẩn đoán lỗi';
    await handoffToIde(prompt, label);
    return;
  }

  const selected = tasks.selected;
  if (selected && selected.status !== 'running') {
    ui.openAgentDrawer();
    const ok = await tasks.followUp(prompt, 'accept-edits');
    if (ok) {
      toasts.show('Đã gửi lỗi sang Antigravity để phân tích và sửa.', 'neutral', 2800, {
        category: 'antigravity',
        silentLog: true,
      });
      return;
    }
  }

  // Fallback: copy prompt & prefill Antigravity Drawer composer so user can send or paste into IDE
  try {
    await copyText(prompt);
  } catch {
    // ignore clipboard failure
  }
  ui.agentDraftPrompt = prompt;
  ui.openAgentDrawer();
  toasts.show('Đã nạp câu lệnh chẩn đoán lỗi vào Antigravity & copy vào clipboard.', 'neutral', 3800, {
    category: 'antigravity',
    silentLog: true,
  });
}
