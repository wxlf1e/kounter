import type { AgyPayload } from '../types';

export const STARTING_TEXT = 'Đang khởi chạy Antigravity...';

/** Live text_delta / tool timeline / stderr buffer per task. */
class AgentStore {
  buffers = $state<Record<string, string>>({});
  /** Tracks whether the current buffer still contains only an intro banner waiting for first real output. */
  pendingIntro = $state<Record<string, boolean>>({});
  /** Live tool activity label while streaming (cleared on done). */
  activeTool = $state<Record<string, string>>({});
  /** Ordered list of recent tools called during the active turn (max 24). */
  toolSteps = $state<Record<string, string[]>>({});
  /** Tasks whose next run must start a fresh conversation (after "Phiên hội thoại mới"). */
  pendingReset = $state<Record<string, boolean>>({});

  get(taskId: string): string | undefined {
    return this.buffers[taskId];
  }

  set(taskId: string, text: string, isIntro = true): void {
    this.buffers[taskId] = text;
    this.pendingIntro[taskId] = isIntro;
    delete this.activeTool[taskId];
    this.toolSteps[taskId] = [];
  }

  clear(taskId: string): void {
    delete this.buffers[taskId];
    delete this.pendingIntro[taskId];
    delete this.activeTool[taskId];
    delete this.toolSteps[taskId];
  }

  append(taskId: string, payload: AgyPayload): void {
    let buf = this.buffers[taskId] ?? '';
    const su = payload.event === 'step_update' ? payload.step_update : undefined;
    const delta = su?.text_delta;
    if (delta) {
      if (this.pendingIntro[taskId] || buf.startsWith(STARTING_TEXT)) {
        buf = '';
        this.pendingIntro[taskId] = false;
      }
      buf += delta;
      this.buffers[taskId] = buf;
      return;
    }
    if (su && (su.step_type === 'tool' || su.tool_name || typeof su.tool === 'string')) {
      const toolLabel = String(su.tool_name ?? su.tool ?? su.step_type ?? 'tool');
      this.activeTool[taskId] = toolLabel;
      const cur = this.toolSteps[taskId] ?? [];
      if (cur[cur.length - 1] !== toolLabel) {
        this.toolSteps[taskId] = [...cur.slice(-23), toolLabel];
      }
      return;
    }
    if (payload.event === 'stderr') {
      const txt = payload.text ?? '';
      if (txt) {
        if (this.pendingIntro[taskId]) {
          buf = '';
          this.pendingIntro[taskId] = false;
        }
        buf += `\n\`\`\`text\n[stderr] ${txt.trim()}\n\`\`\`\n`;
        this.buffers[taskId] = buf;
      }
    }
  }

  markReset(taskId: string): void {
    this.pendingReset[taskId] = true;
    this.clear(taskId);
  }

  consumeReset(taskId: string): boolean {
    const v = !!this.pendingReset[taskId];
    delete this.pendingReset[taskId];
    return v;
  }
}

export const agent = new AgentStore();
