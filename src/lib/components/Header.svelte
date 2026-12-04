<script lang="ts">
  import {
    ChevronRight,
    ClipboardCopy,
    Ellipsis,
    FileJson,
    MessageSquarePlus,
    Moon,
    Plus,
    Search,
    SlidersHorizontal,
    Square,
    Sun,
    Trash2,
  } from '@lucide/svelte';
  import { copyAntigravityContext, importScreenIntoTask } from '../commands';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId, Task } from '../types';
  import { cx, isImeComposing, modKey } from '../utils';
  import KounterIcon from './KounterIcon.svelte';
  import NotificationCenter from './NotificationCenter.svelte';
  import ThemeSwitcherPopover from './ThemeSwitcherPopover.svelte';
  import Menu from './ui/Menu.svelte';

  let { task }: { task?: Task | null } = $props();

  const running = $derived(task?.status === 'running');

  const TAB_TITLES: Record<TabId, string> = {
    inputs: 'Figma → Code',
    live: 'Soi Live CSS',
    vdi: 'Đóng gói VDI',
    tlgp: 'Tài liệu TLGP',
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

<!-- Floating Claymorphism Command Bar (z-40 keeps Palette, Notifications & Menu strictly above Workspace cards) -->
<header
  data-tauri-drag-region
  class="glass-chrome relative z-40 flex h-[54px] shrink-0 items-center justify-between gap-2 rounded-[20px] px-3.5 select-none lg:gap-3 lg:px-4"
>
  <!-- Left: Feature Breadcrumb -->
  <div data-tauri-drag-region class="flex min-w-0 flex-1 items-center gap-1.5 overflow-hidden">
    {#if task}
      <input
        value={task.title}
        onchange={commitTitle}
        onkeydown={onTitleKey}
        aria-label="Tên Feature"
        title={task.title}
        spellcheck="false"
        class="w-full max-w-[230px] min-w-[72px] truncate rounded-full border border-transparent px-2.5 py-1 text-[13px] font-semibold tracking-tight text-fg-strong outline-none transition-colors hover:border-line hover:bg-surface-2/60 focus:border-accent/60 focus:bg-surface-2 focus:ring-2 focus:ring-accent/25"
      />
      <ChevronRight size={13} aria-hidden="true" class="hidden shrink-0 text-subtle xl:block" />
      <span class="hidden shrink-0 truncate rounded-full border border-line bg-surface-2/65 px-2.5 py-0.5 text-[11.5px] font-medium whitespace-nowrap text-lavender xl:inline-block">
        {TAB_TITLES[ui.activeTab]}
      </span>
    {:else}
      <span class="truncate text-[13px] font-medium text-muted">
        Antigravity Companion Workspace
      </span>
    {/if}
  </div>

  <!-- Center: Recessed Clay Command Search Pill (fluid width so it never overlaps on 900px or 200% zoom) -->
  <div class="flex min-w-0 shrink items-center justify-center lg:flex-[0_1_300px]">
    <button
      type="button"
      onclick={() => (ui.paletteOpen = true)}
      aria-label={task ? 'Tìm lệnh hoặc Feature' : 'Tìm kiếm nhanh'}
      title={`Tìm kiếm & chạy lệnh nhanh (${modKey}K)`}
      class="clay-well group flex h-8.5 w-8.5 min-w-8.5 items-center justify-center gap-2 rounded-full px-0 text-[12px] text-muted transition-colors hover:border-accent/45 hover:text-fg md:w-[170px] md:justify-start md:px-3 lg:w-full lg:max-w-[300px] lg:px-3.5"
    >
      <Search size={13} aria-hidden="true" class="shrink-0 text-subtle transition-colors group-hover:text-orchid" />
      <span class="hidden min-w-0 flex-1 truncate text-left md:inline">
        {task ? 'Tìm lệnh hoặc Feature…' : 'Tìm kiếm nhanh…'}
      </span>
      <span class="hidden shrink-0 rounded-full border border-line bg-surface-2/80 px-2 py-0.5 font-mono text-[10px] text-subtle lg:inline">
        {modKey}K
      </span>
    </button>
  </div>

  <!-- Right: Antigravity Brain Companion Pill + Notifications + Quick Controls -->
  <div data-tauri-drag-region class="flex shrink-0 items-center justify-end gap-1.5">
    {#if task && running}
      <button
        type="button"
        onclick={() => tasks.stop()}
        class="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border border-danger/45 bg-danger-soft px-2.5 text-[11.5px] font-medium whitespace-nowrap text-danger transition-colors hover:bg-danger/25 lg:px-3"
      >
        <Square size={11} aria-hidden="true" /> <span class="hidden lg:inline">Dừng</span>
      </button>
    {/if}

    <!-- Antigravity Brain Pill (opens live Console Drawer) -->
    <button
      type="button"
      onclick={() => ui.openAgentDrawer()}
      title={`Mở Antigravity Console (${modKey}J)`}
      aria-label="Mở Antigravity Console"
      class={cx(
        'inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-full border px-2 text-[11.5px] font-medium whitespace-nowrap transition-colors duration-200 xl:px-3',
        running
          ? 'glass-orb-active'
          : 'border-accent/35 bg-accent-soft/80 text-fg-strong hover:border-accent/60 hover:bg-accent-soft',
      )}
    >
      <KounterIcon name="antigravity" size={14} active={running} class={running ? 'text-white' : 'text-orchid'} />
      <span class="hidden xl:inline">{running ? 'Antigravity…' : 'Antigravity'}</span>
    </button>

    <ThemeSwitcherPopover />

    <NotificationCenter />

    {#if task}
      <button
        type="button"
        onclick={() => ui.toggleConfig()}
        title={ui.configCollapsed ? 'Mở cấu hình Repo / Model / Effort' : 'Ẩn thanh cấu hình'}
        aria-label="Cấu hình chạy"
        class={cx(
          'flex size-8 items-center justify-center rounded-full border transition-colors',
          !ui.configCollapsed
            ? 'border-accent/50 bg-accent-soft text-orchid'
            : 'border-line bg-surface-2/80 text-muted hover:border-line-strong hover:text-fg-strong',
        )}
      >
        <SlidersHorizontal size={13} />
      </button>
    {/if}

    <button
      type="button"
      onclick={() => ui.toggleTheme()}
      title={ui.theme === 'dark' ? 'Chuyển sang Light Clay' : 'Chuyển sang Dark Fintech'}
      aria-label="Đổi giao diện sáng tối"
      class="flex size-8 items-center justify-center rounded-full border border-line bg-surface-2/80 text-muted transition-colors hover:border-accent/45 hover:bg-surface-3/70 hover:text-fg-strong"
    >
      {#if ui.theme === 'dark'}
        <Moon size={13} />
      {:else}
        <Sun size={13} />
      {/if}
    </button>

    {#if task}
      <Menu
        icon={Ellipsis}
        label="Thao tác Feature"
        items={[
          {
            label: 'Copy Context cho Antigravity',
            icon: ClipboardCopy,
            onselect: () => void copyAntigravityContext(),
          },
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
