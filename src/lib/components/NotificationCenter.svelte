<script lang="ts">
  import { Bell, CheckCheck, CircleAlert, CircleCheck, Info, Trash2, X } from '@lucide/svelte';
  import { focusTrap } from '../actions/focusTrap';
  import { notifications, type AppNotification } from '../stores/notifications.svelte';
  import { ui } from '../stores/ui.svelte';
  import { cx } from '../utils';

  let rootEl = $state<HTMLDivElement | null>(null);
  let nowTick = $state(Date.now());

  $effect(() => {
    if (!ui.notificationsOpen) return;
    nowTick = Date.now();
    const timer = setInterval(() => {
      nowTick = Date.now();
    }, 30000);
    return () => clearInterval(timer);
  });

  function relativeTime(ts: number): string {
    const sec = Math.max(0, Math.floor((nowTick - ts) / 1000));
    if (sec < 15) return 'Vừa xong';
    if (sec < 60) return `${sec}s trước`;
    const min = Math.floor(sec / 60);
    if (min < 60) return `${min} phút trước`;
    const hr = Math.floor(min / 60);
    return `${hr} giờ trước`;
  }

  function onWindowClick(e: MouseEvent): void {
    if (!ui.notificationsOpen || !rootEl) return;
    if (!rootEl.contains(e.target as Node)) {
      ui.notificationsOpen = false;
    }
  }

  function onKeydown(e: KeyboardEvent): void {
    if (ui.notificationsOpen && e.key === 'Escape') {
      ui.notificationsOpen = false;
    }
  }

  function openNotif(n: AppNotification): void {
    notifications.markRead(n.id);
    if (n.tab) ui.setTab(n.tab);
    if (n.category === 'antigravity') ui.openAgentDrawer();
    ui.notificationsOpen = false;
  }

  function categoryBadge(cat: AppNotification['category']): string {
    switch (cat) {
      case 'figma':
        return 'Figma';
      case 'vdi':
        return 'VDI';
      case 'tlgp':
        return 'TLGP';
      case 'antigravity':
        return 'Antigravity';
      default:
        return 'Hệ thống';
    }
  }
</script>

<svelte:window onclick={onWindowClick} onkeydown={onKeydown} />

<div class="relative" bind:this={rootEl}>
  <button
    type="button"
    onclick={() => ui.toggleNotifications()}
    title="Trung tâm thông báo"
    aria-label="Thông báo"
    aria-expanded={ui.notificationsOpen}
    class={cx(
      'relative flex size-8 items-center justify-center rounded-full border transition-colors duration-150',
      ui.notificationsOpen
        ? 'border-accent/50 bg-accent-soft text-fg-strong shadow-[0_0_16px_-4px_var(--glass-glow)]'
        : 'border-line bg-surface-2/80 text-muted hover:border-line-strong hover:bg-surface-3/70 hover:text-fg-strong',
    )}
  >
    <Bell size={14} strokeWidth={1.85} />
    {#if notifications.unreadCount > 0}
      <span
        class="absolute -top-0.5 -right-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-accent px-1 text-[9.5px] font-bold text-white shadow-[0_0_12px_var(--glass-glow)] tabular-nums"
      >
        {notifications.unreadCount > 9 ? '9+' : notifications.unreadCount}
      </span>
    {/if}
  </button>

  {#if ui.notificationsOpen}
    <div
      use:focusTrap={ui.notificationsOpen}
      role="dialog"
      aria-label="Trung tâm thông báo"
      tabindex="-1"
      class="glass-popover absolute top-full right-0 z-50 mt-2.5 flex w-[360px] max-w-[90vw] animate-pop-in flex-col overflow-hidden focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/60"
    >
      <header class="flex items-center justify-between border-b border-line px-4 py-3">
        <div class="flex items-center gap-2">
          <span class="text-[13px] font-semibold tracking-tight text-fg-strong">Thông báo</span>
          {#if notifications.unreadCount > 0}
            <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10.5px] font-semibold text-orchid tabular-nums">
              {notifications.unreadCount} mới
            </span>
          {/if}
        </div>
        <div class="flex items-center gap-1">
          {#if notifications.unreadCount > 0}
            <button
              type="button"
              onclick={() => notifications.markAllRead()}
              title="Đánh dấu tất cả đã đọc"
              class="inline-flex h-6.5 items-center gap-1 rounded-full px-2 text-[11px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
            >
              <CheckCheck size={12} /> Đã đọc
            </button>
          {/if}
          {#if notifications.items.length > 0}
            <button
              type="button"
              onclick={() => notifications.clear()}
              title="Xóa toàn bộ thông báo"
              class="flex size-6.5 items-center justify-center rounded-full text-subtle transition-colors hover:bg-danger-soft hover:text-danger"
            >
              <Trash2 size={12} />
            </button>
          {/if}
        </div>
      </header>

      <div class="max-h-[380px] overflow-y-auto p-2">
        {#if notifications.items.length === 0}
          <div class="flex flex-col items-center justify-center gap-2 px-4 py-10 text-center">
            <span class="flex size-10 items-center justify-center rounded-full border border-line bg-surface-2/60 text-subtle">
              <Bell size={16} />
            </span>
            <p class="text-[12.5px] font-medium text-fg">Chưa có thông báo mới</p>
            <p class="text-[11px] text-subtle">
              Sự kiện từ Figma Bridge, Đóng gói VDI, Tài liệu TLGP và Antigravity sẽ hiển thị tại đây.
            </p>
          </div>
        {:else}
          <div class="flex flex-col gap-1">
            {#each notifications.items as item (item.id)}
              <div
                class={cx(
                  'group relative flex items-start gap-2.5 rounded-[12px] border px-3 py-2.5 transition-colors',
                  item.read
                    ? 'border-transparent bg-transparent hover:border-line hover:bg-surface-2/45'
                    : 'border-accent/25 bg-accent-soft/40 hover:border-accent/40',
                )}
              >
                <span
                  class={cx(
                    'mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full border',
                    item.tone === 'success'
                      ? 'border-success/35 bg-success-soft text-success'
                      : item.tone === 'danger'
                        ? 'border-danger/35 bg-danger-soft text-danger'
                        : 'border-accent/35 bg-accent-soft text-orchid',
                  )}
                >
                  {#if item.tone === 'success'}
                    <CircleCheck size={12} />
                  {:else if item.tone === 'danger'}
                    <CircleAlert size={12} />
                  {:else}
                    <Info size={12} />
                  {/if}
                </span>

                <button
                  type="button"
                  onclick={() => openNotif(item)}
                  class="min-w-0 flex-1 text-left"
                >
                  <div class="flex items-center gap-1.5">
                    <span class="truncate text-[12px] font-semibold text-fg-strong">{item.title}</span>
                    <span class="rounded-full border border-line bg-surface-2/70 px-1.5 text-[9.5px] text-muted">
                      {categoryBadge(item.category)}
                    </span>
                    <span class="ml-auto shrink-0 text-[10px] text-subtle">{relativeTime(item.createdAt)}</span>
                  </div>
                  <p class="mt-0.5 line-clamp-2 text-[11.5px] leading-snug text-muted">
                    {item.message}
                  </p>
                </button>

                <button
                  type="button"
                  aria-label="Xóa thông báo"
                  onclick={(e) => {
                    e.stopPropagation();
                    notifications.remove(item.id);
                  }}
                  class="mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full text-subtle opacity-0 transition-opacity group-hover:opacity-100 hover:bg-surface-3 hover:text-fg"
                >
                  <X size={11} />
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  {/if}
</div>
