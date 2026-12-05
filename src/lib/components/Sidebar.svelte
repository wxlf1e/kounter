<script lang="ts">
  import {
    AlertTriangle,
    FileJson,
    FolderGit2,
    PanelLeftClose,
    PanelLeftOpen,
    Plus,
    RefreshCw,
    Search,
    Settings,
    Trash2,
    X,
  } from '@lucide/svelte';
  import { isTauri } from '../api';
  import { importNewBundle } from '../commands';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId } from '../types';
  import { cx, isMac, modKey } from '../utils';
  import KounterIcon, { type KounterIconName } from './KounterIcon.svelte';
  import KounterLogo from './KounterLogo.svelte';

  const selected = $derived(tasks.selected);
  const envMissing = $derived(ui.envCheck?.missingCount ?? 0);

  const liveAuditedCount = $derived(
    (selected?.screens ?? []).filter((s) => typeof s.liveSpecScorePct === 'number').length,
  );

  const pillars = $derived<
    {
      id: TabId;
      label: string;
      caption: string;
      icon: KounterIconName;
      hint: string;
      badge?: string | number;
    }[]
  >([
    {
      id: 'inputs',
      label: 'Figma → Code',
      caption: 'Giao diện 100% Figma',
      icon: 'figma',
      hint: `${modKey}1`,
      badge: selected?.screens?.length || '',
    },
    {
      id: 'live',
      label: 'Soi Live CSS',
      caption: 'Kết quả từng màn & AI Fix',
      icon: 'live',
      hint: `${modKey}2`,
      badge: liveAuditedCount > 0 ? `${liveAuditedCount}` : '',
    },
    {
      id: 'vdi',
      label: 'Đóng gói VDI',
      caption: 'Universal .ps1 an toàn',
      icon: 'vdi',
      hint: `${modKey}3`,
    },
    {
      id: 'tlgp',
      label: 'Tài liệu TLGP',
      caption: 'Đánh số, .docx & Docs',
      icon: 'tlgp',
      hint: `${modKey}4`,
    },
    {
      id: 'bizflow',
      label: 'Sơ đồ nghiệp vụ',
      caption: 'TLNV ↔ code, rule & gap',
      icon: 'bizflow',
      hint: `${modKey}5`,
    },
  ]);

  const filteredTasks = $derived.by(() => {
    const q = ui.featureFilter.trim().toLowerCase();
    if (!q) return tasks.tasks;
    return tasks.tasks.filter(
      (t) =>
        (t.title || '').toLowerCase().includes(q) ||
        (t.repoPath || '').toLowerCase().includes(q),
    );
  });

  function dotClass(status?: string): string {
    switch (status) {
      case 'running':
        return 'bg-orchid shadow-[0_0_8px_var(--accent)] animate-pulse';
      case 'done':
        return 'bg-success';
      case 'error':
        return 'bg-danger';
      default:
        return 'bg-subtle/70';
    }
  }

  let ctx = $state<{ x: number; y: number; taskId: string } | null>(null);
  let resizing = $state(false);

  function openCtx(e: MouseEvent, taskId: string): void {
    e.preventDefault();
    e.stopPropagation();
    const w = 216;
    const h = 132;
    ctx = {
      x: Math.min(e.clientX, window.innerWidth - w - 8),
      y: Math.min(e.clientY, window.innerHeight - h - 8),
      taskId,
    };
  }

  function closeCtx(): void {
    ctx = null;
  }

  function startResize(e: PointerEvent): void {
    e.preventDefault();
    resizing = true;
    const startX = e.clientX;
    const startW = ui.sidebarWidth;

    function onMove(ev: PointerEvent): void {
      ui.setSidebarWidth(startW + (ev.clientX - startX));
    }
    function onUp(): void {
      resizing = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  }
</script>

<svelte:window onclick={closeCtx} onkeydown={(e) => e.key === 'Escape' && closeCtx()} />

<div class="relative z-30 flex h-full shrink-0 select-none">
  <aside
    aria-label="Điều hướng chính Kounter"
    style={`width: ${ui.sidebarCollapsed ? 74 : ui.sidebarWidth}px;`}
    class="glass-sidebar flex h-full flex-col overflow-hidden rounded-[24px] transition-[width] duration-200 ease-out"
  >
    <!-- Brand Header (macOS traffic-light safe padding when native Tauri) -->
    <div
      data-tauri-drag-region
      class={cx(
        'flex shrink-0 items-center justify-between gap-2 px-3.5 pb-3',
        isTauri && isMac ? 'pt-8' : 'pt-4',
        ui.sidebarCollapsed && 'flex-col justify-center px-2',
      )}
    >
      <div data-tauri-drag-region class="flex min-w-0 items-center gap-2.5">
        <KounterLogo size={32} glow class="shrink-0" />
        {#if !ui.sidebarCollapsed}
          <div class="min-w-0">
            <span class="block truncate text-[15px] leading-tight font-semibold tracking-tight text-fg-strong">
              Kounter
            </span>
            <span class="block truncate text-[10px] font-medium tracking-wide text-orchid/90 uppercase">
              Antigravity Helper
            </span>
          </div>
        {/if}
      </div>

      <button
        type="button"
        onclick={() => ui.toggleSidebar()}
        title={ui.sidebarCollapsed ? `Mở rộng thanh bên (${modKey}B)` : `Thu gọn thành icon rail (${modKey}B)`}
        aria-label="Thu gọn hoặc mở rộng thanh bên"
        class="flex size-7 shrink-0 items-center justify-center rounded-full border border-line bg-surface-2/60 text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
      >
        {#if ui.sidebarCollapsed}
          <PanelLeftOpen size={13} />
        {:else}
          <PanelLeftClose size={13} />
        {/if}
      </button>
    </div>

    <!-- 3 Core Pillars Navigation (G.TAKE Luminous Circular Orb style) -->
    <nav aria-label="3 tính năng cốt lõi" class="flex shrink-0 flex-col gap-1.5 px-3 py-2">
      {#if !ui.sidebarCollapsed}
        <span class="px-1.5 pb-0.5 text-[11px] font-semibold text-subtle">
          Công cụ chính
        </span>
      {/if}
      {#each pillars as item (item.id)}
        {@const isActive = ui.activeTab === item.id && !!selected}
        <button
          type="button"
          disabled={!selected}
          onclick={() => ui.setTab(item.id)}
          title={`${item.label} (${item.hint})`}
          aria-current={isActive ? 'page' : undefined}
          class={cx(
            'group relative flex items-center gap-3 rounded-[16px] transition-colors duration-200 disabled:opacity-40',
            ui.sidebarCollapsed ? 'justify-center p-1.5' : 'px-2.5 py-2.5 text-left',
            isActive && !ui.sidebarCollapsed
              ? 'lunor-nav-active text-fg-strong'
              : !ui.sidebarCollapsed && 'border border-transparent text-muted hover:border-line hover:bg-surface-2/60 hover:text-fg-strong',
          )}
        >
          <span
            class={cx(
              'relative flex size-9 shrink-0 items-center justify-center rounded-full transition-colors duration-200',
              isActive ? 'glass-orb-active' : 'glass-orb-idle',
            )}
          >
            <KounterIcon name={item.icon} size={17} active={isActive} />
            {#if ui.sidebarCollapsed && item.badge !== undefined && item.badge !== ''}
              <span class="absolute -top-0.5 -right-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-accent px-1 text-[9px] font-bold text-white tabular-nums">
                {item.badge}
              </span>
            {/if}
          </span>

          {#if !ui.sidebarCollapsed}
            <span class="min-w-0 flex-1">
              <span class={cx('block truncate text-[12.5px] leading-tight', isActive ? 'font-semibold text-fg-strong' : 'font-medium')}>
                {item.label}
              </span>
              <span class="mt-0.5 block truncate text-[10.5px] text-subtle">
                {item.caption}
              </span>
            </span>
            {#if item.badge !== undefined && item.badge !== ''}
              <span class="rounded-full border border-accent/35 bg-accent-soft px-2 py-0.5 font-mono text-[10px] font-semibold text-lavender tabular-nums">
                {item.badge}
              </span>
            {:else}
              <span class="font-mono text-[10px] text-subtle/75 opacity-0 transition-opacity group-hover:opacity-100">
                {item.hint}
              </span>
            {/if}
          {/if}
        </button>
      {/each}
    </nav>

    <!-- Feature Workspace Switcher -->
    {#if !ui.sidebarCollapsed}
      <div class="mx-3 my-1.5 h-px bg-line"></div>

      <div class="flex min-h-0 flex-1 flex-col overflow-hidden px-3">
        <div class="flex shrink-0 items-center justify-between py-1.5">
          <span class="px-1 text-[11px] font-semibold text-subtle">
            Features ({tasks.tasks.length})
          </span>
          <div class="flex items-center gap-1">
            <button
              type="button"
              onclick={() => tasks.create()}
              title={`Tạo Feature mới (${modKey}N)`}
              class="flex size-6 items-center justify-center rounded-full border border-line bg-surface-2/60 text-muted transition-colors hover:border-accent/45 hover:bg-accent-soft hover:text-fg-strong"
            >
              <Plus size={12} />
            </button>
            <button
              type="button"
              onclick={importNewBundle}
              title="Import màn Figma (.json)"
              class="flex size-6 items-center justify-center rounded-full border border-line bg-surface-2/60 text-muted transition-colors hover:border-accent/45 hover:bg-accent-soft hover:text-fg-strong"
            >
              <FileJson size={11} />
            </button>
          </div>
        </div>

        {#if tasks.tasks.length > 3}
          <div class="relative mb-2 shrink-0">
            <Search size={11} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-subtle" />
            <input
              type="text"
              bind:value={ui.featureFilter}
              aria-label="Lọc danh sách Feature"
              placeholder="Lọc Feature…"
              class="h-7.5 w-full rounded-full border border-line bg-surface-2/70 pr-7 pl-7 text-[11.5px] text-fg placeholder:text-subtle outline-none transition-colors focus:border-accent/65 focus:ring-2 focus:ring-accent/25"
            />
            {#if ui.featureFilter}
              <button
                type="button"
                onclick={() => (ui.featureFilter = '')}
                aria-label="Xóa lọc"
                class="absolute top-1/2 right-2 -translate-y-1/2 text-subtle hover:text-fg"
              >
                <X size={11} />
              </button>
            {/if}
          </div>
        {/if}

        <div class="min-h-0 flex-1 space-y-1 overflow-y-auto pr-0.5 pb-2">
          {#if tasks.loadError}
            <div role="alert" class="flex flex-col gap-2 rounded-subcard border border-danger/40 bg-danger-soft/80 p-3 text-[11px] text-danger">
              <span class="flex items-start gap-1.5 font-medium">
                <AlertTriangle size={13} aria-hidden="true" class="mt-0.5 shrink-0" />
                <span class="break-words">{tasks.loadError}</span>
              </span>
              <button
                type="button"
                onclick={() => void tasks.load()}
                class="inline-flex h-7 items-center justify-center gap-1.5 rounded-[9px] border border-danger/45 bg-surface px-2.5 text-[11px] font-semibold text-fg-strong transition-colors hover:border-danger"
              >
                <RefreshCw size={11} aria-hidden="true" /> Thử lại
              </button>
            </div>
          {:else if filteredTasks.length === 0}
            <div class="rounded-subcard border border-dashed border-line px-3 py-6 text-center text-[11px] text-subtle">
              {tasks.tasks.length === 0 ? 'Chưa có Feature. Bấm + hoặc gửi từ Figma.' : 'Không khớp Feature nào.'}
            </div>
          {:else}
            {#each filteredTasks as t (t.id)}
              {@const active = t.id === tasks.selectedId}
              <div
                class={cx(
                  'group/item relative flex items-center rounded-[13px] border px-2.5 py-2 transition-colors',
                  active
                    ? 'glass-seg-active'
                    : 'border-transparent text-fg hover:border-line hover:bg-surface-2/55',
                )}
              >
                <button
                  type="button"
                  onclick={() => tasks.select(t.id)}
                  oncontextmenu={(e) => openCtx(e, t.id)}
                  class="flex min-w-0 flex-1 items-center gap-2 text-left"
                >
                  <span class={cx('size-2 shrink-0 rounded-full', dotClass(t.status))}></span>
                  <span class="min-w-0 flex-1">
                    <span class={cx('block truncate text-[12px] leading-snug', active ? 'font-semibold text-fg-strong' : 'text-fg')}>
                      {t.title || 'Untitled Feature'}
                    </span>
                    <span class="block truncate text-[10px] text-subtle">
                      {t.screens?.length ?? 0} màn · {(t.tlnvFiles?.length ?? 0) + (t.apiFiles?.length ?? 0)} tài liệu
                    </span>
                  </span>
                </button>

                <button
                  type="button"
                  title={`Xóa Feature "${t.title || 'Untitled Feature'}"`}
                  aria-label={`Xóa Feature ${t.title || 'Untitled Feature'}`}
                  onclick={(e) => {
                    e.stopPropagation();
                    void tasks.deleteTask(t.id);
                  }}
                  class="ml-1 flex size-5.5 shrink-0 items-center justify-center rounded-full text-subtle opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:bg-danger-soft hover:text-danger"
                >
                  <Trash2 size={11} />
                </button>
              </div>
            {/each}
          {/if}
        </div>
      </div>
    {:else}
      <div class="flex flex-1 flex-col items-center gap-2 pt-3">
        <button
          type="button"
          onclick={() => tasks.create()}
          title={`Tạo Feature mới (${modKey}N)`}
          class="glass-orb-idle flex size-9 items-center justify-center rounded-full"
        >
          <Plus size={15} />
        </button>
      </div>
    {/if}

    <!-- Bottom Pinned Repo & Settings (G.TAKE / Metric Flow style) -->
    <div class="shrink-0 space-y-1.5 border-t border-line p-3">
      {#if !ui.sidebarCollapsed}
        {#if !ui.appInfo.defaultRepoPath && !selected?.repoPath}
          <button
            type="button"
            onclick={() => (ui.settingsOpen = true)}
            class="flex w-full items-center gap-2 rounded-[12px] border border-warning/40 bg-warning-soft px-2.5 py-2 text-left text-warning transition-colors hover:bg-warning/20"
          >
            <AlertTriangle size={14} class="shrink-0" />
            <span class="min-w-0 flex-1 leading-tight">
              <strong class="block text-[11px] font-semibold">Chưa chọn Repo</strong>
              <span class="text-[10px] opacity-85">Bấm để trỏ thư mục dự án</span>
            </span>
          </button>
        {:else}
          <button
            type="button"
            onclick={() => (ui.settingsOpen = true)}
            title={selected?.repoPath || ui.appInfo.defaultRepoPath}
            class="flex w-full items-center gap-2 rounded-[12px] border border-line bg-surface-2/60 px-2.5 py-1.5 text-left transition-colors hover:border-line-strong hover:bg-surface-2"
          >
            <FolderGit2 size={13} class="shrink-0 text-orchid" />
            <span class="min-w-0 flex-1">
              <span class="block text-[10px] font-medium text-subtle">Repo hiện tại</span>
              <span class="block truncate font-mono text-[11px] text-fg">
                {(selected?.repoPath || ui.appInfo.defaultRepoPath || '').split('/').filter(Boolean).pop()}
              </span>
            </span>
          </button>
        {/if}
      {/if}

      <button
        type="button"
        onclick={() => (ui.settingsOpen = true)}
        title={envMissing > 0 ? `Có ${envMissing} mục môi trường cần kiểm tra` : `Cài đặt (${modKey},)`}
        class={cx(
          'relative flex w-full items-center gap-2.5 rounded-[12px] border border-transparent text-muted transition-colors hover:border-line hover:bg-surface-2/65 hover:text-fg-strong',
          ui.sidebarCollapsed ? 'justify-center p-2' : 'px-2.5 py-2 text-left text-[12px] font-medium',
        )}
      >
        <span class="relative flex size-7 shrink-0 items-center justify-center rounded-full border border-line bg-surface-2/70">
          <Settings size={14} />
          {#if envMissing > 0}
            <span class="absolute -top-0.5 -right-0.5 size-2 rounded-full bg-warning ring-2 ring-bg"></span>
          {/if}
        </span>
        {#if !ui.sidebarCollapsed}
          <span class="flex-1 truncate">Cài đặt</span>
          <span class="font-mono text-[10px] text-subtle">{modKey},</span>
        {/if}
      </button>
    </div>
  </aside>

  <!-- Desktop Resize Splitter -->
  {#if !ui.sidebarCollapsed}
    <div
      role="separator"
      aria-orientation="vertical"
      onpointerdown={startResize}
      class={cx(
        'hidden h-full w-1 cursor-col-resize transition-colors lg:block',
        resizing ? 'bg-accent' : 'bg-transparent hover:bg-accent/55',
      )}
    ></div>
  {/if}
</div>

{#if ctx}
  {@const menuTaskId = ctx.taskId}
  <div
    style={`left:${ctx.x}px; top:${ctx.y}px;`}
    class="glass-popover fixed z-50 w-52 animate-pop-in p-1.5 text-[12px]"
  >
    <button
      type="button"
      onclick={() => {
        tasks.select(menuTaskId);
        closeCtx();
      }}
      class="flex w-full items-center gap-2 rounded-[9px] px-2.5 py-1.5 text-left text-fg hover:bg-surface-2"
    >
      Mở Feature
    </button>
    <div class="my-1 h-px bg-line"></div>
    <button
      type="button"
      onclick={() => {
        closeCtx();
        void tasks.deleteTask(menuTaskId);
      }}
      class="flex w-full items-center gap-2 rounded-[9px] px-2.5 py-1.5 text-left text-danger hover:bg-danger-soft"
    >
      <Trash2 size={12} /> Xóa Feature này
    </button>
    {#if tasks.tasks.length > 1}
      <button
        type="button"
        onclick={() => {
          closeCtx();
          void tasks.deleteAll();
        }}
        class="flex w-full items-center gap-2 rounded-[9px] px-2.5 py-1.5 text-left text-danger hover:bg-danger-soft"
      >
        <Trash2 size={12} /> Xóa toàn bộ Feature
      </button>
    {/if}
  </div>
{/if}
