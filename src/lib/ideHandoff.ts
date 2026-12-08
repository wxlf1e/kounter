import { api } from './api';
import { copyText } from './native';
import { toasts } from './stores/toasts.svelte';

export {
  buildBizflowMcpPrompt,
  buildBugfixMcpPrompt,
  buildChatMcpPrompt,
  buildFigmaCodeMcpPrompt,
  buildLiveAuditMcpPrompt,
  buildTlgpMcpPrompt,
  type TaskSummary,
} from './ideHandoffPrompts';

export interface IdeHandoffResult {
  copied: boolean;
  opened: boolean;
  app: string;
}

/**
 * Copy a concise MCP handoff instruction to the clipboard and bring the user's IDE
 * (Antigravity IDE / Antigravity / Cursor / Claude / VS Code) to the front so the user only hits Cmd+V + Enter.
 */
export async function handoffToIde(prompt: string, actionLabel = 'tác vụ AI'): Promise<IdeHandoffResult> {
  let copied = false;
  try {
    await copyText(prompt);
    copied = true;
  } catch {
    copied = false;
  }
  let opened = false;
  let app = '';
  try {
    const res = await api<{ ok: boolean; opened?: boolean; app?: string }>('/api/open-ide', {
      method: 'POST',
      body: {},
    });
    opened = res?.opened === true;
    app = res?.app || '';
  } catch {
    // Non-fatal: clipboard already holds the MCP command.
  }

  if (!copied) {
    toasts.error(`Không copy được lệnh ${actionLabel} vào clipboard — hãy thử lại.`);
    return { copied: false, opened, app };
  }

  const shortcut =
    typeof navigator !== 'undefined' && /mac/i.test(navigator.platform || navigator.userAgent)
      ? '⌘V + Enter'
      : 'Ctrl+V + Enter';
  if (opened && app) {
    toasts.success(`Đã chuyển ${actionLabel} sang ${app} — bấm ${shortcut} trong khung chat IDE!`, {
      title: 'IDE (MCP)',
    });
  } else {
    toasts.success(`Đã copy lệnh MCP (${actionLabel}) — dán (${shortcut}) vào khung chat IDE của bạn!`, {
      title: 'IDE (MCP)',
    });
  }
  return { copied: true, opened, app };
}
