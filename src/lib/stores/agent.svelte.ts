import { api } from '../api';
import type {
  AcpConfigOption,
  AcpContextUsage,
  AcpPermissionRequest,
  AcpPlanEntry,
  AcpSlashCommand,
  AcpToolCall,
  AgyCapabilitiesResponse,
  AgyPayload,
} from '../types';

export const STARTING_TEXT = 'Đang khởi chạy Antigravity...';

/** Live text_delta / ACP thought / structured tool / plan / permission / capabilities store. */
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

  /** Live ACP thinking/reasoning stream per task. */
  thoughts = $state<Record<string, string>>({});
  /** Live structured ACP tool calls per task during active turn. */
  acpTools = $state<Record<string, AcpToolCall[]>>({});
  /** Live ACP checklist/plan entries per task. */
  acpPlan = $state<Record<string, AcpPlanEntry[]>>({});
  /** Latest ACP context window usage (`used / size`) per task (kept across warm turns). */
  acpUsage = $state<Record<string, AcpContextUsage>>({});
  /** Latest ACP slash commands available for a task. */
  acpCommands = $state<Record<string, AcpSlashCommand[]>>({});
  /** Latest ACP account tier label (e.g. "Google AI Ultra") per task. */
  acpTier = $state<Record<string, string>>({});
  /** Latest live ACP configOptions per task. */
  acpConfigOptions = $state<Record<string, AcpConfigOption[]>>({});
  /** Active interactive permission request awaiting user approval in Kounter UI (head of FIFO queue). */
  pendingPermissions = $state<Record<string, AcpPermissionRequest>>({});
  /** FIFO queue of concurrent permission requests per task so second requests aren't overwritten. */
  private permissionQueues: Record<string, AcpPermissionRequest[]> = {};

  /** Cached global unmodified `agy` CLI capabilities (`agy --version`, `agy models`, `agy usage`). */
  capabilities = $state<AgyCapabilitiesResponse | null>(null);
  loadingCapabilities = $state(false);

  async loadCapabilities(force = false): Promise<AgyCapabilitiesResponse | null> {
    if (this.loadingCapabilities) return this.capabilities;
    if (!force && this.capabilities) return this.capabilities;
    this.loadingCapabilities = true;
    try {
      const url = force ? '/api/agy/capabilities?refresh=1' : '/api/agy/capabilities';
      const res = await api<AgyCapabilitiesResponse>(url);
      this.capabilities = res;
      return res;
    } catch {
      return this.capabilities;
    } finally {
      this.loadingCapabilities = false;
    }
  }

  get(taskId: string): string | undefined {
    return this.buffers[taskId];
  }

  set(taskId: string, text: string, isIntro = true): void {
    this.buffers[taskId] = text;
    this.pendingIntro[taskId] = isIntro;
    delete this.activeTool[taskId];
    this.toolSteps[taskId] = [];
    this.thoughts[taskId] = '';
    this.acpTools[taskId] = [];
    this.acpPlan[taskId] = [];
    delete this.pendingPermissions[taskId];
    delete this.permissionQueues[taskId];
  }

  clear(taskId: string): void {
    delete this.buffers[taskId];
    delete this.pendingIntro[taskId];
    delete this.activeTool[taskId];
    delete this.toolSteps[taskId];
    delete this.thoughts[taskId];
    delete this.acpTools[taskId];
    delete this.acpPlan[taskId];
    delete this.pendingPermissions[taskId];
    delete this.permissionQueues[taskId];
  }

  clearSessionMeta(taskId: string): void {
    delete this.acpUsage[taskId];
    delete this.acpCommands[taskId];
    delete this.acpConfigOptions[taskId];
  }

  setPermission(req: AcpPermissionRequest): void {
    const queue = this.permissionQueues[req.taskId] ?? [];
    if (!queue.some((q) => q.requestId === req.requestId)) {
      queue.push(req);
    }
    this.permissionQueues[req.taskId] = queue;
    this.pendingPermissions[req.taskId] = queue[0];
  }

  clearPermission(taskId: string, requestId?: string): void {
    const queue = this.permissionQueues[taskId];
    if (!queue || queue.length === 0) {
      delete this.pendingPermissions[taskId];
      return;
    }
    if (!requestId) {
      delete this.permissionQueues[taskId];
      delete this.pendingPermissions[taskId];
      return;
    }
    const nextQueue = queue.filter((q) => q.requestId !== requestId);
    if (nextQueue.length === 0) {
      delete this.permissionQueues[taskId];
      delete this.pendingPermissions[taskId];
    } else {
      this.permissionQueues[taskId] = nextQueue;
      this.pendingPermissions[taskId] = nextQueue[0];
    }
  }

  async respondPermission(
    taskId: string,
    requestId: string,
    optionId?: string,
    cancelled = false,
    enableAutoApprove = false,
  ): Promise<boolean> {
    try {
      await api(`/api/tasks/${taskId}/acp-permission`, {
        method: 'POST',
        body: { requestId, optionId: optionId ?? '', cancelled, enableAutoApprove },
      });
      this.clearPermission(taskId, requestId);
      return true;
    } catch {
      return false;
    }
  }

  append(taskId: string, payload: AgyPayload): void {
    // 1. ACP live thought stream
    if (payload.event === 'acp_thought') {
      const td = payload.text_delta ?? '';
      if (td) {
        this.thoughts[taskId] = (this.thoughts[taskId] ?? '') + td;
      }
      return;
    }

    // 2. ACP structured tool call / update
    if (payload.event === 'acp_tool' && payload.tool) {
      const t = payload.tool;
      const list = [...(this.acpTools[taskId] ?? [])];
      const idx = list.findIndex((x) => x.id === t.id);
      if (idx >= 0) {
        list[idx] = { ...list[idx], ...t };
      } else {
        list.push(t);
        if (list.length > 40) list.shift();
      }
      this.acpTools[taskId] = list;
      const label = t.title || t.kind || 'tool';
      if (t.status === 'completed' || t.status === 'failed') {
        if (this.activeTool[taskId] === label) delete this.activeTool[taskId];
      } else {
        this.activeTool[taskId] = label;
      }
      const cur = this.toolSteps[taskId] ?? [];
      if (cur[cur.length - 1] !== label) {
        this.toolSteps[taskId] = [...cur.slice(-23), label];
      }
      return;
    }

    // 3. ACP live agent plan checklist
    if (payload.event === 'acp_plan' && Array.isArray(payload.entries)) {
      this.acpPlan[taskId] = payload.entries;
      return;
    }

    // 4. ACP context window usage meter
    if (payload.event === 'acp_usage' && typeof payload.size === 'number' && payload.size > 0) {
      this.acpUsage[taskId] = { used: payload.used ?? 0, size: payload.size };
      return;
    }

    // 5. ACP available slash commands
    if (payload.event === 'acp_commands' && Array.isArray(payload.commands)) {
      this.acpCommands[taskId] = payload.commands;
      return;
    }

    // 6. ACP session metadata (tier, live configOptions, commands)
    if (payload.event === 'acp_session') {
      if (payload.tier?.name) this.acpTier[taskId] = payload.tier.name;
      if (Array.isArray(payload.configOptions) && payload.configOptions.length > 0) {
        this.acpConfigOptions[taskId] = payload.configOptions;
      }
      if (Array.isArray(payload.commands) && payload.commands.length > 0) {
        this.acpCommands[taskId] = payload.commands;
      }
      return;
    }

    // 7. Standard streaming text / tool / stderr (shared by ACP + Headless CLI + Claude/Codex/Gemini)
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
    this.clearSessionMeta(taskId);
  }

  consumeReset(taskId: string): boolean {
    const v = !!this.pendingReset[taskId];
    delete this.pendingReset[taskId];
    return v;
  }
}

export const agent = new AgentStore();
