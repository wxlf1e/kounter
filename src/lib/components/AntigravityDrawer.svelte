<script lang="ts">
  import {
    AlertTriangle,
    ArrowDown,
    Check,
    ClipboardCopy,
    Code2,
    Copy,
    LoaderCircle,
    MessageSquare,
    MessageSquarePlus,
    Send,
    ShieldCheck,
    SlidersHorizontal,
    Square,
    User,
    Wand,
    Wrench,
    X,
  } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { focusTrap } from '../actions/focusTrap';
  import { api } from '../api';
  import { copyText } from '../native';
  import { agent } from '../stores/agent.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { Run, RunMode, Task } from '../types';
  import { cx, errMessage, formatDateTime, isImeComposing, lastRun, runMetaText } from '../utils';
  import ChatMarkdown from './ChatMarkdown.svelte';
  import KounterIcon from './KounterIcon.svelte';
  import Badge from './ui/Badge.svelte';
  import Button from './ui/Button.svelte';
  import IconButton from './ui/IconButton.svelte';

  let { task }: { task: Task | null } = $props();

  let logEl = $state<HTMLDivElement | null>(null);
  let stick = $state(true);
  let followup = $state('');
  let composerMode = $state<RunMode>('accept-edits');
  let viewMode = $state<'chat' | 'raw'>('chat');
  let copyingPrompt = $state(false);
  let copiedRunId = $state<string | null>(null);

  const running = $derived(task?.status === 'running');
  const runs = $derived(task?.runs ?? []);
  const latest = $derived(task ? lastRun(task) : undefined);
  const live = $derived(task ? agent.buffers[task.id] : undefined);
  const activeTool = $derived(task ? (agent.activeTool[task.id] ?? '') : '');
  const toolSteps = $derived(task ? (agent.toolSteps[task.id] ?? []) : []);
  const pendingIntro = $derived(task ? Boolean(agent.pendingIntro[task.id]) : false);

  const rawText = $derived(live !== undefined ? live : latest?.responseText || '');
  const meta = $derived(runMetaText(latest));
  const deniedCount = $derived(latest?.deniedActions?.length ?? 0);
  const runError = $derived(!running ? (latest?.error ?? '') : '');
  const isPermDenied = $derived(!running && (latest?.status === 'PERMISSION_DENIED' || deniedCount > 0));

  const QUICK_PROMPTS: { label: string; mode: RunMode; text: string }[] = [
    {
      label: 'Lập Plan dựng giao diện Figma',
      mode: 'plan',
      text: 'Hãy đọc kỹ màn hình Figma & tài liệu đính kèm rồi lập kế hoạch dựng giao diện chuẩn 100% (chưa sửa file).',
    },
    {
      label: 'Code chuẩn 100% theo Figma',
      mode: 'accept-edits',
      text: 'Dựng giao diện chuẩn 100% theo thiết kế Figma và dùng đúng assets đã xuất trong repo.',
    },
    {
      label: 'Soát spacing, màu sắc & i18n',
      mode: 'accept-edits',
      text: 'Kiểm tra lại toàn bộ spacing, màu sắc, bo góc, trạng thái responsive và đưa toàn bộ text hiển thị vào src/assets/i18n/vi.json.',
    },
    {
      label: 'Audit UI/UX theo ui-ux-pro-max',
      mode: 'plan',
      text: 'Hãy nạp skill `ui-ux-pro-max` (~/.agents/skills/ui-ux-pro-max/SKILL.md) để rà soát WCAG contrast, focus keyboard, animation và đề xuất nâng cấp UI/UX cho tính năng hiện tại (vẫn giữ nguyên token thương hiệu / Figma).',
    },
  ];

  function insertUiUxSkillPrompt(): void {
    const snippet = 'Dùng skill `ui-ux-pro-max` để rà soát & tối ưu UI/UX (tương phản WCAG, keyboard focus, micro-interaction, giữ đúng token thiết kế): ';
    followup = followup.trim() ? `${snippet}\n${followup}` : snippet;
  }

  /** Extracts a clean human-friendly message for the User chat bubble (works for both new & legacy runs). */
  function userBubbleText(r: Run): string {
    if (r.userMessage?.trim()) return r.userMessage.trim();
    const raw = (r.promptPreview ?? '').trim();
    if (!raw) {
      return r.mode === 'plan' ? 'Lập Plan triển khai Feature' : 'Thực thi code theo thiết kế Figma';
    }
    // Detect auto-generated big system prompts vs clean follow-up prompts
    const firstLine = raw.split('\n').find((l) => l.trim().length > 0)?.trim() ?? '';
    if (raw.includes('TLGP') || raw.includes('TAI LIEU GIAI PHAP') || raw.includes('tlgp')) {
      return 'Tạo & cập nhật Tài liệu Giải pháp (TLGP)';
    }
    if (raw.startsWith('Ban la ') || raw.startsWith('Bạn là ') || raw.includes('THIET KE FIGMA') || raw.length > 420) {
      // Strip trailing system hint if this was a follow-up with mode hint appended
      const hintIdx = raw.indexOf('\n\nLuu y');
      if (hintIdx > 0 && hintIdx < 420) return raw.slice(0, hintIdx).trim();
      return firstLine.length > 160 ? `${firstLine.slice(0, 158)}…` : firstLine;
    }
    const hintIdx = raw.indexOf('\n\nLuu y');
    return hintIdx > 0 ? raw.slice(0, hintIdx).trim() : raw;
  }

  function assistantBubbleText(r: Run, isLast: boolean): string {
    if (isLast && running && live !== undefined) {
      return pendingIntro ? '' : live;
    }
    return r.responseText || '';
  }

  function onScroll(): void {
    if (!logEl) return;
    stick = logEl.scrollHeight - logEl.scrollTop - logEl.clientHeight < 48;
  }

  function scrollToBottom(): void {
    if (!logEl) return;
    logEl.scrollTop = logEl.scrollHeight;
    stick = true;
  }

  $effect(() => {
    void live;
    void runs.length;
    void activeTool;
    if (!ui.agentDrawerOpen || !stick) return;
    void tick().then(() => {
      if (logEl) logEl.scrollTop = logEl.scrollHeight;
    });
  });

  $effect(() => {
    void task?.id;
    composerMode = task?.mode === 'plan' ? 'plan' : 'accept-edits';
    stick = true;
  });

  function onKeydown(e: KeyboardEvent): void {
    if (ui.agentDrawerOpen && e.key === 'Escape') {
      e.preventDefault();
      ui.closeAgentDrawer();
    }
  }

  async function send(): Promise<void> {
    const value = followup.trim();
    if (!value || running || !task) return;
    stick = true;
    const ok = await tasks.followUp(value, composerMode);
    if (ok) followup = '';
  }

  async function sendQuick(prompt: { mode: RunMode; text: string }): Promise<void> {
    if (running || !task) return;
    composerMode = prompt.mode;
    stick = true;
    await tasks.followUp(prompt.text, prompt.mode);
  }

  async function enableAutoApprove(): Promise<void> {
    await tasks.savePatch({ autoApprove: true });
    toasts.success('Đã bật Auto-approve — bạn có thể chạy lại ngay.', { category: 'antigravity' });
  }

  function onComposerKey(e: KeyboardEvent): void {
    if (e.key === 'Enter' && !e.shiftKey && !isImeComposing(e)) {
      e.preventDefault();
      void send();
    }
  }

  async function copyMessage(content: string, runId: string): Promise<void> {
    if (!content) return;
    await copyText(content);
    copiedRunId = runId;
    toasts.show('Đã copy nội dung phản hồi', 'success', 1800, { silentLog: true });
    setTimeout(() => {
      if (copiedRunId === runId) copiedRunId = null;
    }, 1500);
  }

  async function copyExternalPrompt(): Promise<void> {
    if (!task) return;
    copyingPrompt = true;
    try {
      const res = await api<{ ok: boolean; prompt: string }>(`/api/tasks/${task.id}/agent-preview-prompt`, {
        method: 'POST',
        body: {
          mode: composerMode,
          followupPrompt: followup.trim(),
          resetConversation: !task.conversationId,
        },
      });
      await copyText(res.prompt);
      toasts.success('Đã copy Context — dán thẳng vào Antigravity Chat để thực thi!', {
        category: 'antigravity',
        title: 'Antigravity Context',
      });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'antigravity' });
    } finally {
      copyingPrompt = false;
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#if ui.agentDrawerOpen}
  <div class="fixed inset-0 z-50 flex justify-end animate-fade-in">
    <button
      type="button"
      aria-label="Đóng Antigravity Chat"
      onclick={() => ui.closeAgentDrawer()}
      class="absolute inset-0 bg-overlay/75 backdrop-blur-[4px]"
    ></button>

    <div
      use:focusTrap={ui.agentDrawerOpen}
      role="dialog"
      aria-modal="true"
      aria-label="Antigravity Chat"
      tabindex="-1"
      class="glass-popover relative z-10 m-3 flex h-[calc(100%-24px)] w-[740px] max-w-[calc(100vw-24px)] animate-drawer-in flex-col overflow-hidden focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/60"
    >
      <!-- Top Header -->
      <header class="flex shrink-0 items-center justify-between gap-3 border-b border-line px-4.5 py-3">
        <div class="flex min-w-0 items-center gap-2.5">
          <span class="glass-orb-active flex size-8.5 shrink-0 items-center justify-center rounded-full">
            <KounterIcon name="antigravity" size={16} active />
          </span>
          <div class="min-w-0">
            <div class="flex items-center gap-2">
              <h3 class="truncate text-[14px] font-semibold tracking-tight text-fg-strong">Antigravity Chat</h3>
              {#if latest?.agentProvider}
                <Badge tone="neutral">{latest.agentProvider}</Badge>
              {/if}
              {#if running}
                <Badge tone="orchid" dot pulse>Đang trả lời</Badge>
              {:else if latest?.status === 'PERMISSION_DENIED'}
                <Badge tone="warning">Cần Auto-approve</Badge>
              {:else if latest?.status === 'FAILED'}
                <Badge tone="danger">Lỗi</Badge>
              {/if}
            </div>
            <p class="mt-0.5 truncate text-[11px] text-muted">
              {#if activeTool && running}
                <span class="inline-flex items-center gap-1 font-mono text-orchid">
                  <Wrench size={10} /> Đang chạy: {activeTool}
                </span>
              {:else if meta}
                <span class="font-mono">{meta}</span>
              {:else}
                Trò chuyện trực tiếp với Antigravity trên Feature hiện tại
              {/if}
            </p>
          </div>
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          <!-- Chat vs Raw Text Toggle -->
          <div class="inline-flex rounded-full border border-line bg-surface-2/80 p-0.5 text-[11px]">
            <button
              type="button"
              onclick={() => (viewMode = 'chat')}
              class={cx(
                'inline-flex h-6 items-center gap-1 rounded-full px-2.5 font-medium transition-colors',
                viewMode === 'chat' ? 'bg-accent text-white shadow-xs' : 'text-muted hover:text-fg-strong',
              )}
            >
              <MessageSquare size={11} /> Chat
            </button>
            <button
              type="button"
              onclick={() => (viewMode = 'raw')}
              class={cx(
                'inline-flex h-6 items-center gap-1 rounded-full px-2.5 font-medium transition-colors',
                viewMode === 'raw' ? 'bg-accent text-white shadow-xs' : 'text-muted hover:text-fg-strong',
              )}
            >
              <Code2 size={11} /> Raw
            </button>
          </div>

          {#if task}
            <Button
              size="xs"
              variant="soft"
              icon={ClipboardCopy}
              loading={copyingPrompt}
              title="Copy Context để dán sang cửa sổ Antigravity bên ngoài"
              onclick={copyExternalPrompt}
            >
              Copy Context
            </Button>
            <IconButton
              icon={MessageSquarePlus}
              label="Phiên hội thoại mới"
              disabled={running}
              onclick={() => tasks.resetConversation()}
            />
          {/if}
          <IconButton icon={X} label="Đóng (Esc)" onclick={() => ui.closeAgentDrawer()} />
        </div>
      </header>

      {#if isPermDenied || runError}
        <div
          class={cx(
            'flex shrink-0 items-center justify-between gap-3 border-b px-4.5 py-2 text-[12px]',
            isPermDenied
              ? 'border-warning/35 bg-warning-soft text-warning'
              : 'border-danger/35 bg-danger-soft text-danger',
          )}
        >
          <div class="flex min-w-0 items-center gap-2">
            <AlertTriangle size={14} class="shrink-0" />
            <span class="truncate">{runError || `Có ${deniedCount} hành động bị từ chối quyền thực thi.`}</span>
          </div>
          {#if isPermDenied && task && !task.autoApprove}
            <Button size="xs" variant="secondary" icon={ShieldCheck} onclick={enableAutoApprove}>
              Bật Auto-approve
            </Button>
          {/if}
        </div>
      {/if}

      <!-- Main Chat Thread or Raw Log -->
      <div class="relative min-h-0 flex-1">
        <div
          bind:this={logEl}
          onscroll={onScroll}
          class="absolute inset-0 overflow-y-auto px-5 py-4"
          role="log"
          aria-live="polite"
          aria-label="Hội thoại Antigravity"
        >
          {#if viewMode === 'raw'}
            {#if rawText}
              <pre class="mono break-words whitespace-pre-wrap text-fg/95" data-selectable>{rawText}{#if running}<span
                    class="ml-0.5 inline-block h-3.5 w-1.5 translate-y-0.5 animate-pulse rounded-xs bg-accent"
                  ></span>{/if}</pre>
            {:else}
              <p class="py-12 text-center text-[12px] text-subtle">Chưa có raw output.</p>
            {/if}
          {:else if runs.length === 0 && !running}
            <!-- Empty Welcome Chat State -->
            <div class="flex h-full flex-col items-center justify-center gap-4 px-6 text-center">
              <span class="glass-orb-active flex size-14 items-center justify-center rounded-full">
                <KounterIcon name="antigravity" size={26} active />
              </span>
              <div class="max-w-md">
                <h4 class="text-[15px] font-semibold tracking-tight text-fg-strong">
                  Trò chuyện trực tiếp với Antigravity
                </h4>
                <p class="mt-1.5 text-[12.5px] leading-relaxed text-muted">
                  Mọi phản hồi sẽ hiển thị dạng chat đầy đủ tiêu đề, bảng, code block có nút copy và link file bấm mở trực tiếp trên máy.
                </p>
              </div>
              {#if task}
                <div class="mt-1 flex flex-wrap justify-center gap-2">
                  {#each QUICK_PROMPTS as qp (qp.label)}
                    <button
                      type="button"
                      onclick={() => void sendQuick(qp)}
                      class="glass-subcard inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-[12px] font-medium text-fg transition-colors hover:border-accent/55 hover:bg-accent-soft hover:text-fg-strong"
                    >
                      <Wand size={12} aria-hidden="true" class="text-orchid" />
                      {qp.label}
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
          {:else}
            <div class="flex flex-col gap-5 pb-2">
              {#each runs as r, idx (r.runId || idx)}
                {@const isLast = idx === runs.length - 1}
                {@const isTurnStreaming = isLast && running}
                {@const answer = assistantBubbleText(r, isLast)}
                {@const turnMeta = runMetaText(r)}

                <!-- User Message Bubble (Right-Aligned) -->
                <div class="flex justify-end gap-2.5">
                  <div class="flex max-w-[82%] flex-col items-end gap-1">
                    <div class="flex items-center gap-1.5 text-[10.5px] text-subtle">
                      <span class="rounded-full border border-accent/30 bg-accent-soft px-2 py-0 text-[9.5px] font-semibold text-lavender uppercase">
                        {r.mode === 'plan' ? 'Plan' : 'Code'}
                      </span>
                      {#if r.startedAt}
                        <span>{formatDateTime(r.startedAt)}</span>
                      {/if}
                    </div>
                    <div
                      class="rounded-[20px] rounded-tr-[6px] border-[1.5px] border-accent/45 bg-gradient-to-br from-accent/26 via-accent/15 to-surface-2 px-4 py-2.5 text-[12.8px] leading-relaxed whitespace-pre-wrap text-fg-strong shadow-[0_10px_24px_-10px_var(--glass-glow),inset_0_1.5px_2px_rgba(255,255,255,0.22),inset_0_-3px_7px_rgba(2,6,23,0.34)]"
                      data-selectable
                    >
                      {userBubbleText(r)}
                    </div>
                  </div>
                  <span class="mt-5 flex size-7 shrink-0 items-center justify-center rounded-full border border-line-strong bg-surface-2 text-muted">
                    <User size={13} />
                  </span>
                </div>

                <!-- Antigravity Assistant Message (Left-Aligned Rich Markdown) -->
                <div class="flex items-start gap-3">
                  <span
                    class={cx(
                      'mt-0.5 flex size-7.5 shrink-0 items-center justify-center rounded-full',
                      isTurnStreaming
                        ? 'glass-orb-active'
                        : 'border border-accent/35 bg-accent-soft text-orchid',
                    )}
                  >
                    <KounterIcon name="antigravity" size={14} active={isTurnStreaming} />
                  </span>

                  <div class="min-w-0 flex-1">
                    <div class="mb-1.5 flex flex-wrap items-center gap-2">
                      <span class="text-[12px] font-semibold text-fg-strong">Antigravity</span>
                      {#if r.agentProvider}
                        <span class="rounded-full border border-line bg-surface-2 px-2 py-0 font-mono text-[10px] text-muted">
                          {r.agentProvider}
                        </span>
                      {/if}
                      {#if isTurnStreaming}
                        <span class="inline-flex items-center gap-1 text-[10.5px] font-medium text-orchid">
                          <LoaderCircle size={11} aria-hidden="true" class="animate-spin" />
                          Đang suy luận…
                        </span>
                      {:else if turnMeta}
                        <span class="font-mono text-[10.5px] text-subtle">{turnMeta}</span>
                      {/if}
                    </div>

                    <!-- Live Tool Activity Chips during streaming -->
                    {#if isTurnStreaming && toolSteps.length > 0}
                      <div class="mb-2.5 flex flex-wrap items-center gap-1.5 rounded-[12px] border border-accent/25 bg-accent-soft/35 px-3 py-2">
                        <Wrench size={11.5} aria-hidden="true" class="shrink-0 text-orchid" />
                        <span class="text-[11px] font-medium text-lavender">Công cụ đang dùng:</span>
                        {#each toolSteps.slice(-6) as st, si (si)}
                          <span
                            class={cx(
                              'rounded-full border px-2 py-0.5 font-mono text-[10px]',
                              si === toolSteps.slice(-6).length - 1
                                ? 'border-accent/55 bg-accent/25 text-fg-strong'
                                : 'border-line bg-surface/65 text-muted',
                            )}
                          >
                            {st}
                          </span>
                        {/each}
                      </div>
                    {/if}

                    <!-- Assistant Sculpted Clay Bubble -->
                    <div class="clay-subcard rounded-[20px] rounded-tl-[6px] px-4 py-3.5">
                      {#if answer}
                        <ChatMarkdown content={answer} streaming={isTurnStreaming} />
                      {:else if isTurnStreaming}
                        <div class="flex items-center gap-2 text-[12px] text-muted">
                          <LoaderCircle size={13} aria-hidden="true" class="shrink-0 animate-spin text-orchid" />
                          <span>{activeTool ? `Đang chạy ${activeTool}…` : 'Antigravity đang đọc ngữ cảnh…'}</span>
                        </div>
                      {:else if r.error}
                        <p class="text-[12.5px] text-danger">{r.error}</p>
                      {:else}
                        <p class="text-[12px] text-subtle">(Không có nội dung văn bản trả về)</p>
                      {/if}

                      {#if r.stderr && !isTurnStreaming}
                        {@const isErrRun = r.status === 'error' || r.status === 'failed' || r.status === 'permission-denied'}
                        <details
                          class={cx(
                            'mt-3 rounded-[10px] border p-2.5',
                            isErrRun
                              ? 'border-danger/30 bg-danger-soft/70'
                              : 'border-line bg-surface-2/60',
                          )}
                        >
                          <summary
                            class={cx(
                              'cursor-pointer font-mono text-[11px] font-medium select-none',
                              isErrRun ? 'text-danger' : 'text-muted hover:text-fg',
                            )}
                          >
                            {isErrRun ? 'Xem chi tiết lỗi (stderr)' : 'Nhật ký hệ thống (stderr)'}
                          </summary>
                          <pre
                            class={cx(
                              'mono mt-2 break-words whitespace-pre-wrap text-[11px]',
                              isErrRun ? 'text-danger/90' : 'text-muted',
                            )}
                          >{r.stderr}</pre>
                        </details>
                      {/if}
                    </div>

                    <!-- Message Actions Footer -->
                    {#if answer && !isTurnStreaming}
                      <div class="mt-1.5 flex items-center gap-2 pl-1">
                        <button
                          type="button"
                          onclick={() => void copyMessage(answer, r.runId || String(idx))}
                          class="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] text-subtle transition-colors hover:bg-surface-2 hover:text-fg-strong"
                        >
                          {#if copiedRunId === (r.runId || String(idx))}
                            <Check size={11} class="text-success" />
                            <span class="text-success">Đã copy</span>
                          {:else}
                            <Copy size={11} />
                            <span>Copy phản hồi</span>
                          {/if}
                        </button>
                      </div>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>

        {#if !stick && (runs.length > 0 || rawText)}
          <button
            type="button"
            onclick={scrollToBottom}
            class="glass-popover absolute right-5 bottom-3 flex items-center gap-1.5 rounded-full px-3 py-1.5 text-2xs font-medium text-fg-strong transition-transform hover:-translate-y-0.5"
          >
            <ArrowDown size={12} class="text-orchid" /> Xuống tin mới nhất
          </button>
        {/if}
      </div>

      <!-- Bottom Chat Composer -->
      {#if task}
        <div class="shrink-0 border-t border-line bg-chrome/75 p-3.5">
          <div
            class="flex items-end gap-2.5 rounded-[16px] border border-line bg-surface-2/85 p-2.5 transition-colors focus-within:border-accent/70 focus-within:ring-2 focus-within:ring-accent/20"
          >
            <textarea
              bind:value={followup}
              onkeydown={onComposerKey}
              data-autofocus
              rows="2"
              spellcheck="false"
              aria-label="Nhắn cho Antigravity"
              placeholder={composerMode === 'plan'
                ? 'Hỏi Antigravity hoặc yêu cầu cập nhật Plan (Enter để gửi, Shift+Enter xuống dòng)…'
                : 'Nhắn tiếp cho Antigravity như đang chat bình thường (Enter để gửi, Shift+Enter xuống dòng)…'}
              class="max-h-36 min-h-[42px] flex-1 resize-none rounded-md bg-transparent px-1.5 py-0.5 text-[12.8px] leading-relaxed text-fg-strong placeholder:text-subtle focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-accent/45"
            ></textarea>

            <div class="flex shrink-0 flex-col items-end gap-1.5">
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  onclick={insertUiUxSkillPrompt}
                  title="Chèn lệnh kích hoạt skill ui-ux-pro-max vào ô nhắn"
                  class="inline-flex h-6.5 items-center gap-1 rounded-full border border-line bg-surface/80 px-2 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/50 hover:bg-accent-soft hover:text-fg-strong"
                >
                  <SlidersHorizontal size={10.5} aria-hidden="true" class="text-orchid" />
                  <span class="hidden sm:inline">ui-ux-pro-max</span>
                </button>
                <div class="inline-flex rounded-full border border-line bg-bg/65 p-0.5 text-[11px]" role="group" aria-label="Chế độ">
                  <button
                    type="button"
                    onclick={() => (composerMode = 'plan')}
                    class={cx(
                      'rounded-full px-2.5 py-0.5 font-medium transition-colors',
                      composerMode === 'plan' ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    Plan
                  </button>
                  <button
                    type="button"
                    onclick={() => (composerMode = 'accept-edits')}
                    class={cx(
                      'rounded-full px-2.5 py-0.5 font-medium transition-colors',
                      composerMode !== 'plan' ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    Code
                  </button>
                </div>

                {#if running}
                  <Button size="sm" variant="danger" icon={Square} onclick={() => tasks.stop()}>Dừng</Button>
                {:else}
                  <Button size="sm" variant="primary" icon={Send} disabled={!followup.trim()} onclick={send}>Gửi</Button>
                {/if}
              </div>
              <span class="hidden pr-0.5 text-[10px] text-subtle sm:inline">
                Enter gửi · Shift+Enter xuống dòng
              </span>
            </div>
          </div>
        </div>
      {/if}
    </div>
  </div>
{/if}
