<script lang="ts">
  import { onMount } from 'svelte';
  import {
    ArrowLeft,
    ArrowUpCircle,
    Ellipsis,
    FileJson,
    Loader2,
    MessageSquarePlus,
    PanelLeftOpen,
    Plus,
    Search,
    Square,
    Trash2,
  } from '@lucide/svelte';
  import { api, isTauri } from '../api';
  import { importScreenIntoTask } from '../commands';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId, Task } from '../types';
  import { cx, isImeComposing, isMac, modKey } from '../utils';
  import GitBranchPopover from './GitBranchPopover.svelte';
  import KounterIcon from './KounterIcon.svelte';
  import NotificationCenter from './NotificationCenter.svelte';
  import ThemeSwitcherPopover from './ThemeSwitcherPopover.svelte';
  import Menu from './ui/Menu.svelte';

  let { task }: { task?: Task | null } = $props();

  const running = $derived(task?.status === 'running');

  interface AppUpdateInfo {
    currentVersion: string;
    latestVersion: string;
    hasUpdate: boolean;
    releaseUrl?: string;
    releaseNotes?: string;
  }

  let updateInfo = $state<AppUpdateInfo | null>(null);
  let updatingApp = $state(false);

  async function checkForAppUpdate(): Promise<void> {
    try {
      const res = await api<AppUpdateInfo>('/api/app/update-check');
      updateInfo = res?.hasUpdate ? res : null;
    } catch {
      // Offline or GitHub API unreachable — stay silent
    }
  }

  async function runAppUpdate(): Promise<void> {
    if (updatingApp || !updateInfo?.hasUpdate) return;
    updatingApp = true;
    try {
      await api('/api/app/update-install', { method: 'POST' });
      toasts.success(
        `Đang tải & cài Kounter v${updateInfo.latestVersion}… Ứng dụng sẽ tự khởi động lại sau vài giây.`,
        { title: 'Cập nhật Kounter' },
      );
    } catch (err) {
      updatingApp = false;
      toasts.error(err instanceof Error ? err.message : 'Không thể tự động cập nhật Kounter.', {
        title: 'Cập nhật thất bại',
      });
    }
  }

  onMount(() => {
    const initialTimer = setTimeout(() => {
      void checkForAppUpdate();
    }, 2500);
    const pollInterval = setInterval(() => {
      void checkForAppUpdate();
    }, 30 * 60 * 1000);
    return () => {
      clearTimeout(initialTimer);
      clearInterval(pollInterval);
    };
  });

  const TAB_TITLES: Record<TabId, string> = {
    inputs: 'Figma → Code',
    live: 'Soi Live CSS',
    bugfix: 'Fix Bug',
    code: 'Xem nhanh Code & Diff',
    vdi: 'Đóng gói VDI',
    tlgp: 'Tài liệu TLGP',
    bizflow: 'Hiểu nghiệp vụ',
  };

  function commitTitle(e: Event & { currentTarget: HTMLInputElement }): void {
    if (!task) return;
    const value = e.currentTarget.value.trim() || 'Untitled Feature';
    if (value !== task.title) void tasks.savePatch({ title: value });
  }

  function onTitleKey(e: KeyboardEvent & { currentTarget: HTMLInputElement }): void {
    if (!task) return;
    if (e.key === 'Enter' && !isImeComposing(e)) e.currentTarget.blur();
    if (e.key === 'Escape') {
      e.currentTarget.value = task.title;
      e.currentTarget.blur();
    }
  }
</script>

<!-- LearnHarness-style Flush Top Header Bar (1px bottom hairline, zero floating pill chrome) -->
<header
  data-tauri-drag-region
  class={cx(
    'relative z-40 flex h-12 shrink-0 items-center justify-between gap-2 border-b border-line bg-bg pr-3.5 select-none lg:gap-3',
    ui.sidebarCollapsed && isTauri && isMac ? 'pl-[80px]' : 'pl-3.5',
  )}
>
  <!-- Left: Reopen Sidebar (when collapsed) + Feature Title -->
  <div data-tauri-drag-region class="flex min-w-0 flex-1 items-center gap-2 overflow-hidden">
    {#if ui.sidebarCollapsed}
      <button
        type="button"
        onclick={() => ui.toggleSidebar()}
        title={`Mở thanh bên (${modKey}B)`}
        aria-label="Mở thanh bên"
        class="flex size-8 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
      >
        <PanelLeftOpen size={15} />
      </button>
    {/if}

    {#if task}
      <input
        value={task.title}
        onchange={commitTitle}
        onkeydown={onTitleKey}
        aria-label="Tên Feature"
        title={task.title}
        spellcheck="false"
        class="font-title w-full max-w-[260px] min-w-[80px] truncate rounded-[4px] border border-transparent bg-transparent px-1.5 py-0.5 text-[15px] text-fg-strong transition-colors hover:border-line hover:bg-surface focus:border-line-strong focus:bg-surface"
      />
      <span class="hidden shrink-0 text-[11px] text-muted/60 xl:inline">/</span>
      <span class="hidden shrink-0 truncate text-[11.5px] text-muted xl:inline">
        {TAB_TITLES[ui.activeTab]}
      </span>
      {#if ui.activeTab === 'code'}
        <button
          type="button"
          onclick={() => ui.returnFromCodeViewer()}
          title="Quay lại màn hình trước đó"
          class="inline-flex h-7 shrink-0 items-center gap-1 rounded-md border border-line bg-surface px-2 text-[11px] font-medium text-fg-strong transition-colors hover:border-line-strong hover:bg-surface-2"
        >
          <ArrowLeft size={12} aria-hidden="true" />
          <span>Quay lại {TAB_TITLES[ui.previousTab ?? 'bugfix']}</span>
        </button>
      {/if}
    {:else}
      <span class="truncate text-[12px] text-muted">Kounter · Workspace</span>
    {/if}
  </div>

  <!-- Right: Global Git Guard & Branch Switcher, Search, Antigravity Pill, Theme, Notifications, Controls -->
  <div data-tauri-drag-region class="flex shrink-0 items-center justify-end gap-1.5">
    <GitBranchPopover />

    <button
      type="button"
      onclick={() => (ui.paletteOpen = true)}
      aria-label="Tìm lệnh nhanh"
      title={`Tìm kiếm & chạy lệnh nhanh (${modKey}K)`}
      class="inline-flex h-7 items-center gap-1.5 rounded-md border border-line bg-surface px-2 text-[11px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
    >
      <Search size={12} aria-hidden="true" class="shrink-0" />
      <span class="hidden md:inline">Tìm lệnh…</span>
      <span class="hidden text-[10px] opacity-65 lg:inline">{modKey}K</span>
    </button>

    {#if updateInfo?.hasUpdate}
      <button
        type="button"
        disabled={updatingApp}
        onclick={runAppUpdate}
        title={`Có bản mới Kounter v${updateInfo.latestVersion}`}
        class="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-success/50 bg-success-soft px-2.5 text-[11px] text-success transition-colors hover:bg-success/20 disabled:opacity-60"
      >
        {#if updatingApp}
          <Loader2 size={12} aria-hidden="true" class="animate-spin" />
          <span class="hidden sm:inline">Đang cập nhật…</span>
        {:else}
          <ArrowUpCircle size={12} aria-hidden="true" />
          <span class="hidden sm:inline">v{updateInfo.latestVersion}</span>
        {/if}
      </button>
    {/if}

    {#if task && running}
      <button
        type="button"
        onclick={() => tasks.stop()}
        class="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-danger/50 bg-danger-soft px-2.5 text-[11px] text-danger transition-colors hover:bg-danger/20"
      >
        <Square size={10} aria-hidden="true" />
        <span class="hidden lg:inline">Dừng</span>
      </button>
    {/if}

    <!-- LearnHarness signature monochrome pill (matches model pill look) -->
    <button
      type="button"
      onclick={() => ui.openAgentDrawer()}
      title={`Mở Antigravity Console (${modKey}J)`}
      aria-label="Mở Antigravity Console"
      class={cx(
        'inline-flex h-7 shrink-0 items-center justify-center gap-1.5 rounded-full border px-2.5 text-[11px] whitespace-nowrap transition-colors',
        running
          ? 'border-fg-strong bg-fg-strong text-bg'
          : 'border-line bg-surface text-fg hover:border-line-strong hover:bg-surface-2',
      )}
    >
      <KounterIcon name="antigravity" size={12} active={running} />
      <span class="hidden xl:inline">{running ? 'antigravity…' : 'antigravity'}</span>
    </button>

    <ThemeSwitcherPopover />

    <NotificationCenter />

    {#if task}
      <Menu
        icon={Ellipsis}
        label="Thao tác Feature"
        items={[
          {
            label: 'Phiên Antigravity mới',
            icon: MessageSquarePlus,
            disabled: running,
            onselect: () => tasks.resetConversation(),
          },
          { label: 'Thêm màn Figma (.json)', icon: FileJson, onselect: importScreenIntoTask },
          { label: 'Tạo Feature mới', icon: Plus, onselect: () => tasks.create() },
          { label: 'Xóa Feature này', icon: Trash2, danger: true, onselect: () => tasks.deleteSelected() },
          { label: 'Xóa toàn bộ Feature', icon: Trash2, danger: true, onselect: () => tasks.deleteAll() },
        ]}
      />
    {/if}
  </div>
</header>
