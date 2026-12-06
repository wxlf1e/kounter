import { api } from '../api';
import { readFileAsBase64 } from '../native';
import type {
  BundleResponse,
  DocCategory,
  RunMode,
  Screen,
  ScreenPatch,
  StudioEvent,
  Task,
  TaskPatch,
  TaskResponse,
  TasksResponse,
  TlgpConfig,
} from '../types';
import { errMessage } from '../utils';
import { agent, STARTING_TEXT } from './agent.svelte';
import { toasts } from './toasts.svelte';
import { ui } from './ui.svelte';

class TasksStore {
  tasks = $state<Task[]>([]);
  selectedId = $state<string | null>(null);
  selectedScreenId = $state<string | null>(null);
  loading = $state(true);
  loadError = $state<string | null>(null);
  defaultRepoPath = $state('');

  selected = $derived<Task | null>(this.tasks.find((t) => t.id === this.selectedId) ?? null);
  selectedScreen = $derived<Screen | null>(this.pickScreen(this.selected, this.selectedScreenId));
  isRunning = $derived(this.selected?.status === 'running');

  private pickScreen(task: Task | null, screenId: string | null): Screen | null {
    const screens = task?.screens ?? [];
    if (screens.length === 0) return null;
    return screens.find((s) => s.id === screenId) ?? screens[0];
  }

  async load(): Promise<void> {
    this.loading = true;
    this.loadError = null;
    try {
      const data = await api<TasksResponse>('/api/tasks');
      this.tasks = data.tasks ?? [];
      this.defaultRepoPath = data.defaultRepoPath ?? '';
      if (!this.selectedId || !this.tasks.some((t) => t.id === this.selectedId)) {
        const focusedId = data.focus?.taskId;
        const matchedFocus = focusedId && this.tasks.some((t) => t.id === focusedId) ? focusedId : null;
        if (matchedFocus) {
          this.select(matchedFocus);
          if (data.focus?.tab) ui.setTab(data.focus.tab);
        } else {
          this.select(this.tasks[0]?.id ?? null);
        }
      }
    } catch (err) {
      this.loadError = errMessage(err);
    } finally {
      this.loading = false;
    }
  }

  upsert(task: Task): void {
    const idx = this.tasks.findIndex((t) => t.id === task.id);
    if (idx >= 0) this.tasks[idx] = task;
    else this.tasks = [task, ...this.tasks];
  }

  select(taskId: string | null, screenId: string | null = null): void {
    this.selectedId = taskId;
    const t = this.tasks.find((x) => x.id === taskId);
    this.selectedScreenId = screenId ?? t?.screens?.[0]?.id ?? null;
  }

  selectScreen(screenId: string): void {
    this.selectedScreenId = screenId;
  }

  /** Runs an async action and surfaces errors as toasts. Returns undefined on failure. */
  async guard<T>(fn: () => Promise<T>): Promise<T | undefined> {
    try {
      return await fn();
    } catch (err) {
      toasts.error(errMessage(err));
      return undefined;
    }
  }

  async create(title = 'New Feature'): Promise<void> {
    await this.guard(async () => {
      const data = await api<TaskResponse>('/api/tasks', { method: 'POST', body: { title } });
      this.upsert(data.task);
      this.select(data.task.id);
      ui.setTab('bugfix');
    });
  }

  async deleteSelected(): Promise<void> {
    const task = this.selected;
    if (!task) return;
    await this.deleteTask(task.id);
  }

  async deleteTask(taskId: string): Promise<void> {
    const task = this.tasks.find((t) => t.id === taskId);
    if (!task) return;
    const ok = await ui.confirm({
      title: 'Xóa Feature?',
      message: `Feature "${task.title}" cùng toàn bộ màn hình, tài liệu và lịch sử chạy sẽ bị xóa vĩnh viễn.`,
      confirmLabel: 'Xóa Feature',
      danger: true,
    });
    if (!ok) return;
    await this.guard(async () => {
      await api(`/api/tasks/${task.id}`, { method: 'DELETE' });
      this.removeLocal(task.id);
      toasts.success(`Đã xóa "${task.title}"`);
    });
  }

  async deleteAll(): Promise<void> {
    if (this.tasks.length === 0) {
      toasts.show('Không có Feature nào để xóa.');
      return;
    }
    const ok = await ui.confirm({
      title: `Xóa toàn bộ ${this.tasks.length} Feature?`,
      message:
        'Toàn bộ màn hình Figma, tài liệu đính kèm và lịch sử chạy của TẤT CẢ Feature sẽ bị xóa vĩnh viễn. Không thể hoàn tác.',
      confirmLabel: 'Xóa toàn bộ',
      danger: true,
    });
    if (!ok) return;
    await this.guard(async () => {
      const data = await api<{ ok: boolean; deleted: number }>('/api/tasks', { method: 'DELETE' });
      for (const t of this.tasks) agent.clear(t.id);
      this.tasks = [];
      this.select(null);
      toasts.success(`Đã xóa toàn bộ ${data.deleted} Feature`);
    });
  }

  private removeLocal(taskId: string): void {
    this.tasks = this.tasks.filter((t) => t.id !== taskId);
    agent.clear(taskId);
    if (this.selectedId === taskId) this.select(this.tasks[0]?.id ?? null);
  }

  async savePatch(patch: TaskPatch, taskId = this.selectedId): Promise<void> {
    if (!taskId) return;
    await this.guard(async () => {
      const data = await api<TaskResponse>(`/api/tasks/${taskId}`, { method: 'PATCH', body: patch });
      this.upsert(data.task);
    });
  }

  async saveTlgpConfig(cfg: TlgpConfig): Promise<void> {
    await this.savePatch({ tlgpConfig: cfg });
  }

  async saveScreenPatch(screenId: string, patch: ScreenPatch): Promise<void> {
    const task = this.selected;
    if (!task) return;
    await this.guard(async () => {
      const data = await api<TaskResponse>(`/api/tasks/${task.id}/screens/${screenId}`, {
        method: 'PATCH',
        body: patch,
      });
      this.upsert(data.task);
    });
  }

  async deleteScreen(screen: Screen): Promise<void> {
    const task = this.selected;
    if (!task) return;
    const ok = await ui.confirm({
      title: 'Xóa màn hình?',
      message: `Xóa màn hình "${screen.name}" khỏi Feature?`,
      confirmLabel: 'Xóa màn',
      danger: true,
    });
    if (!ok) return;
    await this.guard(async () => {
      const prevIdx = task.screens.findIndex((s) => s.id === screen.id);
      const data = await api<TaskResponse>(`/api/tasks/${task.id}/screens/${screen.id}`, { method: 'DELETE' });
      this.upsert(data.task);
      const remaining = data.task.screens ?? [];
      if (remaining.length === 0) {
        this.selectedScreenId = null;
      } else {
        const nextIdx = Math.min(Math.max(0, prevIdx), remaining.length - 1);
        this.selectedScreenId = remaining[nextIdx].id;
      }
    });
  }

  /** Posts each bundle .json to /api/figma-bundle (into `targetTaskId` or a new task). */
  async importBundles(files: File[], targetTaskId: string | null): Promise<void> {
    if (files.length === 0) return;
    await this.guard(async () => {
      let activeTaskId = targetTaskId;
      let firstScreenId: string | null = null;
      for (const file of files) {
        const bundle: unknown = JSON.parse(await file.text());
        const endpoint = activeTaskId
          ? `/api/figma-bundle?taskId=${encodeURIComponent(activeTaskId)}`
          : '/api/figma-bundle';
        const data = await api<BundleResponse>(endpoint, { method: 'POST', body: bundle });
        activeTaskId = data.taskId;
        if (!firstScreenId) firstScreenId = data.screenId;
        this.upsert(data.task);
      }
      if (activeTaskId) {
        const latest = this.tasks.find((t) => t.id === activeTaskId);
        const startId = targetTaskId ? (firstScreenId ?? latest?.screens?.[0]?.id ?? null) : (latest?.screens?.[0]?.id ?? firstScreenId);
        this.select(activeTaskId, startId);
        ui.setTab('inputs');
      }
      toasts.success(`Đã import ${files.length} màn hình`);
    });
  }

  async uploadDocFiles(category: DocCategory, files: File[]): Promise<void> {
    const task = this.selected;
    if (!task || files.length === 0) return;
    await this.guard(async () => {
      const payload: { name: string; base64: string }[] = [];
      for (const f of files) payload.push({ name: f.name, base64: await readFileAsBase64(f) });
      const data = await api<TaskResponse>(`/api/tasks/${task.id}/docs`, {
        method: 'POST',
        body: { category, files: payload },
      });
      this.upsert(data.task);
      toasts.success(`Đã thêm ${files.length} file`);
    });
  }

  async addLocalDocPaths(category: DocCategory, paths: string[]): Promise<boolean> {
    const task = this.selected;
    const clean = paths.map((p) => p.trim()).filter(Boolean);
    if (!task || clean.length === 0) return false;
    const res = await this.guard(async () => {
      const data = await api<TaskResponse>(`/api/tasks/${task.id}/docs`, {
        method: 'POST',
        body: { category, files: clean.map((localPath) => ({ localPath })) },
      });
      this.upsert(data.task);
      toasts.success(`Đã gắn ${clean.length} file`);
      return true;
    });
    return res ?? false;
  }

  async removeDoc(category: DocCategory, absPath: string): Promise<void> {
    const task = this.selected;
    if (!task) return;
    const baseName = absPath.split('/').filter(Boolean).pop() || absPath;
    const ok = await ui.confirm({
      title: 'Gỡ tài liệu đính kèm?',
      message: `Tài liệu "${baseName}" sẽ được gỡ khỏi ngữ cảnh của Feature này.`,
      confirmLabel: 'Gỡ tài liệu',
      danger: true,
    });
    if (!ok) return;
    await this.guard(async () => {
      const data = await api<TaskResponse>(`/api/tasks/${task.id}/docs`, {
        method: 'DELETE',
        body: { category, absPath },
      });
      this.upsert(data.task);
      toasts.success(`Đã gỡ "${baseName}"`);
    });
  }

  private runOptions(task: Task) {
    return { effort: task.effort || 'high', model: (task.model || '').trim(), autoApprove: !!task.autoApprove };
  }

  async run(
    mode: RunMode,
    followupPrompt = '',
    images?: { mimeType: string; base64: string }[],
    opts?: { directChat?: boolean; resetConversation?: boolean },
  ): Promise<boolean> {
    const task = this.selected;
    if (!task) return false;
    const resetConversation = Boolean(opts?.resetConversation) || agent.consumeReset(task.id);
    agent.set(task.id, `${STARTING_TEXT}\n\n`, true);
    ui.openAgentDrawer();
    const ok = await this.guard(() =>
      api(`/api/tasks/${task.id}/run`, {
        method: 'POST',
        body: {
          mode,
          ...this.runOptions(task),
          followupPrompt,
          resetConversation,
          ...(opts?.directChat ? { directChat: true } : {}),
          ...(images && images.length > 0 ? { images } : {}),
        },
      }),
    );
    if (!ok) {
      agent.clear(task.id);
      return false;
    }
    return true;
  }

  async followUp(
    text: string,
    mode?: RunMode,
    images?: { mimeType: string; base64: string }[],
    directChat = true,
  ): Promise<boolean> {
    const task = this.selected;
    if (!task || (!text.trim() && (!images || images.length === 0))) return false;
    return this.run(mode || task.mode || 'accept-edits', text.trim(), images, { directChat });
  }

  async runBizflowSummarize(): Promise<boolean> {
    const task = this.selected;
    if (!task) return false;
    agent.set(task.id, 'Đang đọc TLNV để tóm tắt nghiệp vụ và soi lỗ hổng tài liệu...\n\n', true);
    ui.openAgentDrawer();
    const ok = await this.guard(() =>
      api(`/api/tasks/${task.id}/bizflow/summarize`, { method: 'POST', body: this.runOptions(task) }),
    );
    if (!ok) {
      agent.clear(task.id);
      return false;
    }
    return true;
  }

  async runBizflowMapCode(scopeDir = ''): Promise<boolean> {
    const task = this.selected;
    if (!task) return false;
    agent.set(task.id, 'Đang quét Code FE để ghép API, trường dữ liệu và đối chiếu TLNV...\n\n', true);
    ui.openAgentDrawer();
    const ok = await this.guard(() =>
      api(`/api/tasks/${task.id}/bizflow/map-code`, {
        method: 'POST',
        body: { ...this.runOptions(task), scopeDir },
      }),
    );
    if (!ok) {
      agent.clear(task.id);
      return false;
    }
    return true;
  }

  async runVisualParityFix(payload: {
    screenId?: string;
    screenIds?: string[];
    feedbackNote?: string;
    notesById?: Record<string, string>;
    scopeLabel?: string;
  }): Promise<boolean> {
    const task = this.selected;
    if (!task) return false;
    agent.set(
      task.id,
      'Đang gửi các điểm lệch đã Self-Check cho Antigravity tự chỉnh sửa trực tiếp trong repo...\n\n',
      true,
    );
    ui.openAgentDrawer();
    const ok = await this.guard(() =>
      api(`/api/tasks/${task.id}/run-visual-parity-fix`, {
        method: 'POST',
        body: { ...this.runOptions(task), ...payload },
      }),
    );
    if (!ok) {
      agent.clear(task.id);
      return false;
    }
    return true;
  }

  async stop(): Promise<void> {
    const task = this.selected;
    if (!task) return;
    await this.guard(async () => {
      await api(`/api/tasks/${task.id}/stop`, { method: 'POST' });
      toasts.show('Đã gửi lệnh dừng Agent');
    });
  }

  async resetConversation(): Promise<void> {
    const task = this.selected;
    if (!task) return;
    agent.clear(task.id);
    agent.clearSessionMeta(task.id);
    agent.markReset(task.id);
    try {
      await api(`/api/tasks/${task.id}/acp-close`, { method: 'POST' });
    } catch {
      // ignore if no warm ACP session exists
    }
    const nextStart = (task.runs ?? []).length;
    await this.savePatch({ conversationId: null, chatSessionStartIdx: nextStart }, task.id);
    toasts.success('Đã mở đoạn chat mới', { category: 'antigravity' });
  }

  async runTlgp(
    action: 'plan' | 'compile',
    cfg: TlgpConfig,
    scope: 'all' | 'single' = 'all',
    preferManual = false,
  ): Promise<void> {
    const task = this.selected;
    if (!task) return;
    let intro = 'Đang chạy AI Agent tự động chụp ảnh, đánh số ≤ 20 đơn vị & xuất Word (.docx)...\n\n';
    if (action === 'plan') intro = 'Đang chạy AI Agent phân tích màn hình + Git branch & lập Plan TLGP...\n\n';
    else if (cfg.targetDocUrl) {
      intro = 'Đang chạy AI Agent tự động đánh số, xuất Word (.docx) & cập nhật Google Docs đích...\n\n';
    }
    agent.set(task.id, intro, true);
    ui.openAgentDrawer();
    const ok = await this.guard(() =>
      api(`/api/tasks/${task.id}/tlgp-run`, {
        method: 'POST',
        body: { action, scope, preferManual, ...cfg, ...this.runOptions(task) },
      }),
    );
    if (!ok) agent.clear(task.id);
  }

  async openPath(absPath: string, reveal: boolean): Promise<void> {
    const task = this.selected;
    if (!task) return;
    await this.guard(() => api(`/api/tasks/${task.id}/open-path`, { method: 'POST', body: { absPath, reveal } }));
  }

  /** Mirrors legacy `handleStudioEvent`. */
  handleEvent(ev: StudioEvent): void {
    switch (ev.event) {
      case 'figma-received': {
        const { task, screen } = ev.data;
        const sameTask = this.selectedId === task.id;
        const currentStillExists =
          sameTask &&
          Boolean(this.selectedScreenId) &&
          (task.screens ?? []).some((s) => s.id === this.selectedScreenId);
        this.upsert(task);
        if (currentStillExists) {
          this.select(task.id, this.selectedScreenId);
        } else {
          this.select(task.id, task.screens?.[0]?.id ?? screen?.id ?? null);
        }
        ui.setTab('inputs');
        toasts.success(`Đã nhận màn hình "${screen?.name ?? 'Figma'}" từ Figma`);
        return;
      }
      case 'task-updated':
        this.upsert(ev.data);
        return;
      case 'task-deleted':
        this.removeLocal(ev.data.taskId);
        return;
      case 'studio-focus': {
        if (ev.data.task) this.upsert(ev.data.task);
        if (ev.data.taskId) this.select(ev.data.taskId);
        if (ev.data.tab) ui.setTab(ev.data.tab);
        ui.refreshTick++;
        return;
      }
      case 'agy-event':
        agent.append(ev.data.taskId, ev.data.payload);
        return;
      case 'agy-permission': {
        agent.setPermission(ev.data);
        ui.openAgentDrawer();
        toasts.show(`Antigravity cần duyệt quyền: ${ev.data.toolTitle}`, 'info', 6000, {
          category: 'antigravity',
          title: 'Duyệt quyền công cụ (ACP)',
        });
        return;
      }
      case 'agy-permission-resolved':
        agent.clearPermission(ev.data.taskId, ev.data.requestId);
        return;
      case 'agy-done': {
        agent.clear(ev.data.taskId);
        const status = ev.data.status ?? '';
        ui.lastAgyDone = {
          taskId: ev.data.taskId,
          runId: ev.data.runId ?? '',
          status,
          code: ev.data.code,
          error: ev.data.error,
          seq: (ui.lastAgyDone?.seq ?? 0) + 1,
        };
        if (ev.data.error || status === 'FAILED') {
          toasts.error(ev.data.error || 'Phiên Antigravity kết thúc với lỗi.', {
            category: 'antigravity',
            title: 'Antigravity',
          });
        } else if (status === 'DONE' || status === 'SUCCESS' || ev.data.code === 0) {
          toasts.success('Antigravity đã hoàn tất tác vụ.', {
            category: 'antigravity',
            title: 'Antigravity',
          });
        }
        if (ev.data.taskId === this.selectedId) {
          ui.refreshTick++;
        }
        return;
      }
      case 'gdocs-auth': {
        if (ev.data.phase === 'url') {
          if (ev.data.authUrl) ui.gdocsAuthUrl = ev.data.authUrl;
        } else if (ev.data.phase === 'authenticated') {
          ui.gdocsAuthUrl = '';
          toasts.success('Đã đăng nhập Google Docs (gdocs) thành công!');
          ui.refreshTick++;
        } else if (ev.data.phase === 'error') {
          ui.gdocsAuthUrl = '';
          toasts.error('Đăng nhập Google Docs chưa hoàn tất hoặc đã hết thời gian chờ.');
          ui.refreshTick++;
        }
        return;
      }
    }
  }
}

export const tasks = new TasksStore();
