<script lang="ts">
  import { Archive, Check, History, MessageSquarePlus, RefreshCw, Search, Trash2, X } from '@lucide/svelte';
  import { api } from '../../api';
  import { tasks } from '../../stores/tasks.svelte';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type { AgyConversationItem, AgyConversationsResponse, Task } from '../../types';
  import { cx, errMessage } from '../../utils';
  import Button from '../ui/Button.svelte';

  interface Props {
    open: boolean;
    task: Task;
    disabled?: boolean;
    onClose: () => void;
    onResumed: (conversationId: string) => void;
    onNewChat?: () => void;
  }

  let { open, task, disabled = false, onClose, onResumed, onNewChat }: Props = $props();

  let loading = $state(false);
  let busyId = $state<string | null>(null);
  let bulkBusy = $state(false);
  let sortMode = $state<'age' | 'size'>('age');
  let search = $state('');
  let totalCount = $state(0);
  let totalSize = $state('');
  let conversations = $state<AgyConversationItem[]>([]);
  let loadError = $state('');

  const filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    if (!q) return conversations;
    return conversations.filter(
      (c) => c.title.toLowerCase().includes(q) || c.id.toLowerCase().includes(q),
    );
  });

  async function loadConversations(): Promise<void> {
    loading = true;
    loadError = '';
    try {
      const res = await api<AgyConversationsResponse>(
        `/api/agy/conversations?limit=60&sort=${sortMode}`,
      );
      totalCount = res.totalCount ?? 0;
      totalSize = res.totalSize ?? '';
      conversations = res.conversations ?? [];
    } catch (err) {
      loadError = errMessage(err);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (open) {
      void sortMode;
      void loadConversations();
    }
  });

  async function resumeConversation(item: AgyConversationItem): Promise<void> {
    if (disabled || busyId) return;
    busyId = item.id;
    try {
      const res = await api<{ ok: boolean; task?: Task }>(
        `/api/tasks/${encodeURIComponent(task.id)}/acp-resume`,
        {
          method: 'POST',
          body: { conversationId: item.id },
        },
      );
      if (res.task) tasks.upsert(res.task);
      onResumed(item.id);
      toasts.success(`Đã nối lại phiên ${item.id.slice(0, 8)} — tin nhắn tiếp theo sẽ tiếp tục ngữ cảnh này.`);
      onClose();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Resume thất bại' });
    } finally {
      busyId = null;
    }
  }

  async function compactOne(item: AgyConversationItem, e: MouseEvent): Promise<void> {
    e.stopPropagation();
    if (busyId) return;
    busyId = item.id;
    try {
      await api('/api/agy/conversations/compact', {
        method: 'POST',
        body: { ids: [item.id] },
      });
      toasts.success(`Đã nén (compact) phiên ${item.id.slice(0, 8)}`);
      await loadConversations();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Compact thất bại' });
    } finally {
      busyId = null;
    }
  }

  async function deleteOne(item: AgyConversationItem, e: MouseEvent): Promise<void> {
    e.stopPropagation();
    if (busyId) return;
    const ok = await ui.confirm({
      title: `Xóa phiên ${item.id.slice(0, 8)}?`,
      message: `Phiên "${item.title}" (${item.size}) sẽ bị xóa vĩnh viễn khỏi ổ đĩa của Antigravity CLI.`,
      confirmLabel: 'Xóa phiên',
      danger: true,
    });
    if (!ok) return;
    busyId = item.id;
    try {
      await api('/api/agy/conversations/clean', {
        method: 'POST',
        body: { ids: [item.id] },
      });
      toasts.show(`Đã xóa phiên ${item.id.slice(0, 8)}`);
      await loadConversations();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Xóa phiên thất bại' });
    } finally {
      busyId = null;
    }
  }

  async function compactAllIdle(): Promise<void> {
    if (bulkBusy) return;
    bulkBusy = true;
    try {
      await api('/api/agy/conversations/compact', { method: 'POST', body: { ids: [] } });
      toasts.success('Đã nén toàn bộ phiên nhàn rỗi (giữ bản backup tự động).');
      await loadConversations();
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      bulkBusy = false;
    }
  }

  async function cleanOld(): Promise<void> {
    if (bulkBusy) return;
    const ok = await ui.confirm({
      title: 'Dọn phiên Antigravity cũ?',
      message: 'Xóa các phiên cũ hơn 14 ngày (luôn giữ lại ít nhất 15 phiên gần nhất) để giải phóng dung lượng đĩa.',
      confirmLabel: 'Dọn phiên cũ',
      danger: true,
    });
    if (!ok) return;
    bulkBusy = true;
    try {
      await api('/api/agy/conversations/clean', {
        method: 'POST',
        body: { olderThan: '14d', keepRecent: 15 },
      });
      toasts.success('Đã dọn dẹp các phiên cũ quá 14 ngày.');
      await loadConversations();
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      bulkBusy = false;
    }
  }
</script>

{#if open}
  <div class="absolute top-12 right-4 z-40 flex max-h-[72vh] w-[460px] max-w-[calc(100%-2rem)] flex-col overflow-hidden rounded-xl border border-line-strong bg-surface shadow-xl">
    <!-- Header -->
    <div class="flex items-center justify-between gap-2 border-b border-line px-3.5 py-2.5">
      <div class="flex items-center gap-2">
        <History size={14} class="text-fg-strong" />
        <span class="text-[12.5px] font-semibold text-fg-strong">Lịch sử phiên Antigravity</span>
        {#if totalCount > 0}
          <span class="font-mono text-[10.5px] text-muted">{totalCount} · {totalSize}</span>
        {/if}
      </div>
      <div class="flex items-center gap-1">
        {#if onNewChat}
          <button
            type="button"
            onclick={() => {
              onClose();
              onNewChat();
            }}
            {disabled}
            title="Mở một đoạn chat hoàn toàn mới"
            class="inline-flex h-6 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 font-mono text-[10.5px] font-medium text-fg-strong transition-colors hover:border-line-strong hover:bg-surface-2 disabled:opacity-40"
          >
            <MessageSquarePlus size={11} aria-hidden="true" />
            <span>Chat mới</span>
          </button>
        {/if}
        <button
          type="button"
          onclick={() => void loadConversations()}
          disabled={loading}
          aria-label="Làm mới danh sách phiên"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <RefreshCw size={12} class={loading ? 'animate-spin' : ''} />
        </button>
        <button
          type="button"
          onclick={onClose}
          aria-label="Đóng lịch sử phiên"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <X size={13} />
        </button>
      </div>
    </div>

    <!-- Search & Sort -->
    <div class="flex items-center gap-2 border-b border-line/70 px-3 py-2">
      <div class="relative flex-1">
        <Search size={12} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted" aria-hidden="true" />
        <input
          type="text"
          bind:value={search}
          aria-label="Tìm phiên hội thoại cũ"
          placeholder="Tìm theo tiêu đề hoặc ID…"
          class="h-7 w-full rounded-[5px] border border-line bg-bg pr-6 pl-7 font-mono text-[11px] text-fg-strong placeholder:text-muted/65 focus:border-line-strong"
        />
        {#if search}
          <button
            type="button"
            onclick={() => (search = '')}
            aria-label="Xóa từ khóa tìm phiên"
            class="absolute top-1/2 right-1.5 -translate-y-1/2 text-muted hover:text-fg-strong"
          >
            <X size={11} />
          </button>
        {/if}
      </div>
      <div class="inline-flex rounded-[5px] border border-line bg-bg p-0.5 font-mono text-[10.5px]">
        <button
          type="button"
          onclick={() => (sortMode = 'age')}
          class={cx(
            'rounded-[3px] px-2 py-0.5 transition-colors',
            sortMode === 'age' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          Mới nhất
        </button>
        <button
          type="button"
          onclick={() => (sortMode = 'size')}
          class={cx(
            'rounded-[3px] px-2 py-0.5 transition-colors',
            sortMode === 'size' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          Nặng nhất
        </button>
      </div>
    </div>

    <!-- List -->
    <div class="flex min-h-0 flex-1 flex-col divide-y divide-line/60 overflow-y-auto">
      {#if loadError}
        <div role="alert" class="p-3 text-[11.5px] text-danger">{loadError}</div>
      {:else if loading && conversations.length === 0}
        <div class="p-6 text-center font-mono text-[11.5px] text-muted">Đang tải lịch sử từ `agy`…</div>
      {:else if filtered.length === 0}
        <div class="p-6 text-center font-mono text-[11.5px] text-muted">Không tìm thấy phiên nào.</div>
      {:else}
        {#each filtered as item (item.id)}
          {@const isActive = task.conversationId === item.id}
          <div
            class={cx(
              'group flex items-start justify-between gap-2 px-3.5 py-2.5 transition-colors hover:bg-surface-2/70',
              isActive && 'bg-surface-2/50',
            )}
          >
            <button
              type="button"
              disabled={disabled || busyId === item.id}
              onclick={() => void resumeConversation(item)}
              class="min-w-0 flex-1 text-left"
            >
              <div class="flex items-center gap-1.5 font-mono text-[10.5px] text-muted">
                <span class="text-fg-strong">{item.id.slice(0, 8)}</span>
                <span>·</span>
                <span>{item.size}</span>
                <span>·</span>
                <span>{item.modified}</span>
                {#if isActive}
                  <span class="inline-flex items-center gap-0.5 text-success">
                    <Check size={10} /> Đang nối
                  </span>
                {/if}
              </div>
              <div class="mt-0.5 line-clamp-2 text-[12px] text-fg">
                {item.title}
              </div>
            </button>

            <div class="flex shrink-0 items-center gap-0.5 pt-0.5 opacity-75 group-hover:opacity-100">
              <button
                type="button"
                disabled={busyId === item.id}
                onclick={(e) => void compactOne(item, e)}
                title="Compact (nén giảm dung lượng phiên này)"
                aria-label={`Compact phiên ${item.id}`}
                class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-bg hover:text-fg-strong"
              >
                <Archive size={12} />
              </button>
              <button
                type="button"
                disabled={busyId === item.id}
                onclick={(e) => void deleteOne(item, e)}
                title="Xóa phiên này khỏi đĩa"
                aria-label={`Xóa phiên ${item.id}`}
                class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-danger-soft hover:text-danger"
              >
                <Trash2 size={12} />
              </button>
            </div>
          </div>
        {/each}
      {/if}
    </div>

    <!-- Bulk Actions Footer -->
    <div class="flex items-center justify-between gap-2 border-t border-line bg-bg px-3 py-2">
      <Button size="xs" variant="outline" icon={Archive} loading={bulkBusy} onclick={compactAllIdle}>
        Compact tất cả
      </Button>
      <Button size="xs" variant="ghost" icon={Trash2} disabled={bulkBusy} onclick={cleanOld}>
        Dọn >14 ngày
      </Button>
    </div>
  </div>
{/if}
