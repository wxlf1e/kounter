<script lang="ts">
  import {
    AlertTriangle,
    ChevronRight,
    FileJson,
    FolderGit2,
    GitBranch,
    PanelLeftClose,
    Plus,
    RefreshCw,
    Search,
    Settings,
    Trash2,
    X,
  } from '@lucide/svelte';
  import { isTauri } from '../api';
  import { importNewBundle } from '../commands';
  import { filterTasksByBranch } from '../gitBranchSync';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId } from '../types';
  import { cx, isMac, modKey } from '../utils';
  import KounterIcon, { type KounterIconName } from './KounterIcon.svelte';
  import KounterLogo from './KounterLogo.svelte';
  import ErrorBanner from './ui/ErrorBanner.svelte';

  const selected = $derived(tasks.selected);
  const envMissing = $derived(ui.envCheck?.missingCount ?? 0);

  const liveAuditedCount = $derived(
    (selected?.screens ?? []).filter((s) => typeof s.liveSpecScorePct === 'number').length,
  );

  interface NavPillar {
    id: TabId;
    label: string;
    icon: KounterIconName;
    hint: string;
    badge?: string | number;
  }

  const SECONDARY_SIDEBAR_KEY = 'studio.sidebarSecondaryOpen.v1';

  let secondaryOpen = $state(
    typeof localStorage !== 'undefined' && localStorage.getItem(SECONDARY_SIDEBAR_KEY) === '1',
  );

  const isSecondaryActive = $derived(
    ui.activeTab === 'inputs' || ui.activeTab === 'live' || ui.activeTab === 'tlgp',
  );

  $effect(() => {
    if (isSecondaryActive && !secondaryOpen) {
      secondaryOpen = true;
    }
  });

  function toggleSecondarySection(): void {
    secondaryOpen = !secondaryOpen;
    try {
      localStorage.setItem(SECONDARY_SIDEBAR_KEY, secondaryOpen ? '1' : '0');
    } catch {
      // ignore
    }
  }

  const dailyPillars = $derived<NavPillar[]>([
    {
      id: 'bugfix',
      label: 'Fix Bug',
      icon: 'bugfix',
      hint: `${modKey}1`,
      badge: selected?.bugfixSummary?.activeCount ? `${selected.bugfixSummary.activeCount}` : '',
    },
    {
      id: 'bizflow',
      label: 'Hiểu nghiệp vụ',
      icon: 'bizflow',
      hint: `${modKey}2`,
    },
    {
      id: 'vdi',
      label: 'Đóng gói VDI',
      icon: 'vdi',
      hint: `${modKey}3`,
    },
  ]);

  const secondaryPillars = $derived<NavPillar[]>([
    {
      id: 'inputs',
      label: 'Figma → Code',
      icon: 'figma',
      hint: `${modKey}4`,
      badge: selected?.screens?.length || '',
    },
    {
      id: 'live',
      label: 'Soi Live CSS',
      icon: 'live',
      hint: `${modKey}5`,
      badge: liveAuditedCount > 0 ? `${liveAuditedCount}` : '',
    },
    {
      id: 'tlgp',
      label: 'Tài liệu TLGP',
      icon: 'tlgp',
      hint: `${modKey}6`,
    },
  ]);

  const filteredTasks = $derived(
    filterTasksByBranch(tasks.tasks, gitStore.currentBranch, gitStore.sidebarBranchOnly, ui.featureFilter),
  );

  function dotClass(status?: string): string {
    switch (status) {
      case 'running':
        return 'bg-fg-strong animate-pulse';
      case 'done':
        return 'bg-success';
      case 'error':
        return 'bg-danger';
      default:
        return 'bg-muted/50';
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
    let rafId = 0;
    let latestW = startW;

    function onMove(ev: PointerEvent): void {
      latestW = startW + (ev.clientX - startX);
      if (rafId) return;
      rafId = requestAnimationFrame(() => {
        rafId = 0;
        ui.setSidebarWidth(latestW, false);
      });
    }
    function onUp(): void {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      ui.setSidebarWidth(latestW, true);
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
    aria-hidden={ui.sidebarCollapsed}
    style={`width: ${ui.sidebarCollapsed ? 0 : ui.sidebarWidth}px;`}
    class={cx(
      'flex h-full flex-col overflow-hidden bg-bg transition-[width] duration-200 ease-out',
      !ui.sidebarCollapsed && 'border-r border-line',
    )}
  >
    <div style={`width: ${ui.sidebarWidth}px;`} class="flex h-full flex-col">
      <!-- LearnHarness merged chrome drag header with macOS traffic-lights gutter -->
      <div
        data-tauri-drag-region
        class={cx(
          'flex h-12 shrink-0 items-center justify-between gap-2 border-b border-line/60 pr-2.5',
          isTauri && isMac ? 'pl-[80px]' : 'pl-3',
        )}
      >
        <button
          type="button"
          onclick={() => (tasks.selectedId = null)}
          title="Màn hình chính Kounter"
          class="flex h-8 items-center gap-2 rounded-md px-1.5 text-fg-strong transition-colors hover:bg-surface-2"
        >
          <KounterLogo size={20} class="shrink-0" />
          <span class="font-brand text-[16px] leading-none tracking-tight">Kounter</span>
        </button>

        <button
          type="button"
          onclick={() => ui.toggleSidebar()}
          title={`Ẩn thanh bên (${modKey}B)`}
          aria-label="Ẩn thanh bên"
          class="flex size-8 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <PanelLeftClose size={15} />
        </button>
      </div>

      <!-- Primary Action Door: New Feature -->
      <div class="flex shrink-0 flex-col gap-0.5 px-2.5 pt-2.5 pb-1.5">
        <button
          type="button"
          onclick={() => tasks.create()}
          title={`Tạo Feature mới (${modKey}N)`}
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-[11px] tracking-wider text-muted uppercase transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <Plus size={13} class="shrink-0" />
          <span class="flex-1 truncate text-left">Feature mới</span>
          <span class="text-[10px] opacity-60">{modKey}N</span>
        </button>
      </div>

      <!-- Daily Workspace Navigation + Collapsible Secondary Section -->
      <nav aria-label="Công cụ Kounter" class="flex shrink-0 flex-col gap-0.5 border-t border-line/60 px-2.5 py-2">
        <span class="px-2 pb-1 text-[10.5px] tracking-widest text-muted/70 uppercase">Hằng ngày</span>
        {#each dailyPillars as item (item.id)}
          {@const isActive = ui.activeTab === item.id && !!selected}
          <button
            type="button"
            disabled={!selected}
            onclick={() => ui.setTab(item.id)}
            title={`${item.label} (${item.hint})`}
            aria-current={isActive ? 'page' : undefined}
            class={cx(
              'group flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12px] transition-colors disabled:opacity-40',
              isActive
                ? 'bg-surface-2 font-medium text-fg-strong'
                : 'text-muted hover:bg-surface-2 hover:text-fg-strong',
            )}
          >
            <KounterIcon
              name={item.icon}
              size={14}
              active={isActive}
              class={cx('shrink-0', isActive && ui.customAccentEnabled ? 'text-accent' : 'opacity-85')}
            />
            <span class="min-w-0 flex-1 truncate">{item.label}</span>
            {#if isActive && ui.customAccentEnabled}
              <span class="size-1.5 shrink-0 rounded-full bg-accent" aria-hidden="true"></span>
            {/if}
            {#if item.badge !== undefined && item.badge !== ''}
              <span class="rounded-[4px] border border-line bg-bg px-1.5 text-[10px] text-muted tabular-nums">
                {item.badge}
              </span>
            {:else}
              <span class="text-[10px] text-muted/60 opacity-0 transition-opacity group-hover:opacity-100">
                {item.hint}
              </span>
            {/if}
          </button>
        {/each}

        <div class="mt-1.5 border-t border-line/50 pt-1.5">
          <button
            type="button"
            aria-expanded={secondaryOpen}
            onclick={toggleSecondarySection}
            class="flex w-full items-center gap-1.5 rounded-md px-2 py-1 text-left text-[10.5px] tracking-wider text-muted/80 uppercase transition-colors hover:bg-surface-2/60 hover:text-fg-strong"
          >
            <ChevronRight
              size={12}
              class={cx('shrink-0 transition-transform duration-150', secondaryOpen && 'rotate-90')}
            />
            <span class="min-w-0 flex-1 truncate">Feature mới &amp; TLGP</span>
            {#if !secondaryOpen && selected?.screens?.length}
              <span class="rounded-[4px] border border-line bg-bg px-1 text-[9.5px] font-medium text-muted tabular-nums">
                {selected.screens.length}
              </span>
            {/if}
          </button>

          {#if secondaryOpen}
            <div class="mt-0.5 flex flex-col gap-0.5 pl-1">
              {#each secondaryPillars as item (item.id)}
                {@const isActive = ui.activeTab === item.id && !!selected}
                <button
                  type="button"
                  disabled={!selected}
                  onclick={() => ui.setTab(item.id)}
                  title={`${item.label} (${item.hint})`}
                  aria-current={isActive ? 'page' : undefined}
                  class={cx(
                    'group flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12px] transition-colors disabled:opacity-40',
                    isActive
                      ? 'bg-surface-2 font-medium text-fg-strong'
                      : 'text-muted hover:bg-surface-2 hover:text-fg-strong',
                  )}
                >
                  <KounterIcon
                    name={item.icon}
                    size={14}
                    active={isActive}
                    class={cx('shrink-0', isActive && ui.customAccentEnabled ? 'text-accent' : 'opacity-85')}
                  />
                  <span class="min-w-0 flex-1 truncate">{item.label}</span>
                  {#if isActive && ui.customAccentEnabled}
                    <span class="size-1.5 shrink-0 rounded-full bg-accent" aria-hidden="true"></span>
                  {/if}
                  {#if item.badge !== undefined && item.badge !== ''}
                    <span class="rounded-[4px] border border-line bg-bg px-1.5 text-[10px] text-muted tabular-nums">
                      {item.badge}
                    </span>
                  {:else}
                    <span class="text-[10px] text-muted/60 opacity-0 transition-opacity group-hover:opacity-100">
                      {item.hint}
                    </span>
                  {/if}
                </button>
              {/each}

              <button
                type="button"
                onclick={importNewBundle}
                title="Import màn hình Figma (.json)"
                class="flex w-full items-center gap-2 rounded-md px-2 py-1 text-left text-[11px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
              >
                <FileJson size={12} class="shrink-0 opacity-80" />
                <span class="flex-1 truncate">Import Figma (.json)</span>
              </button>
            </div>
          {/if}
        </div>
      </nav>

      <!-- Features List (LearnHarness Sessions + Inline Search header) -->
      <div class="flex min-h-0 flex-1 flex-col overflow-hidden border-t border-line/60 pt-2.5">
        <div class="mx-3 mb-2 flex shrink-0 flex-col gap-1.5">
          <div class="flex items-center gap-2">
            <span class="shrink-0 text-[10.5px] tracking-widest text-muted/70 uppercase">
              Features ({filteredTasks.length})
            </span>
            <span class="relative min-w-0 flex-1">
              <Search size={11} class="pointer-events-none absolute top-1/2 left-1.5 -translate-y-1/2 text-muted/70" />
              <input
                type="text"
                bind:value={ui.featureFilter}
                aria-label="Lọc danh sách Feature"
                placeholder="Tìm…"
                class="h-6 w-full rounded-[4px] border border-line bg-bg pr-5 pl-6 text-[11px] text-fg placeholder:text-muted/60 transition-colors focus:border-fg/60"
              />
              {#if ui.featureFilter}
                <button
                  type="button"
                  onclick={() => (ui.featureFilter = '')}
                  aria-label="Xóa lọc"
                  class="absolute top-1/2 right-1.5 -translate-y-1/2 text-muted hover:text-fg-strong"
                >
                  <X size={10} />
                </button>
              {/if}
            </span>
          </div>

          {#if gitStore.currentBranch}
            <div class="inline-flex w-full rounded-[5px] border border-line bg-bg p-0.5 font-mono text-[10px]">
              <button
                type="button"
                onclick={() => (gitStore.sidebarBranchOnly = false)}
                class={cx(
                  'flex-1 rounded-[3px] py-0.5 transition-colors',
                  !gitStore.sidebarBranchOnly ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                )}
              >
                Tất cả ({tasks.tasks.length})
              </button>
              <button
                type="button"
                onclick={() => (gitStore.sidebarBranchOnly = true)}
                title={`Chỉ hiện Feature thuộc nhánh ${gitStore.currentBranch} hoặc chưa gắn nhánh`}
                class={cx(
                  'flex-1 truncate rounded-[3px] px-1 py-0.5 transition-colors',
                  gitStore.sidebarBranchOnly ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                )}
              >
                Nhánh này
              </button>
            </div>
          {/if}
        </div>

        <div class="min-h-0 flex-1 space-y-0.5 overflow-y-auto px-2 pb-2">
          {#if tasks.loadError}
            <ErrorBanner compact error={tasks.loadError} area="Danh sách Feature" onretry={() => void tasks.load()} />
          {:else if filteredTasks.length === 0}
            <div class="px-2 py-6 text-center text-[11px] text-muted">
              {tasks.tasks.length === 0 ? 'Chưa có Feature nào.' : 'Không khớp Feature nào.'}
            </div>
          {:else}
            {#each filteredTasks as t (t.id)}
              {@const active = t.id === tasks.selectedId}
              <div
                class={cx(
                  'group/item flex items-center rounded-md px-2 transition-colors',
                  ui.compactList ? 'py-1' : 'py-1.5',
                  active
                    ? 'bg-surface-2 text-fg-strong'
                    : 'text-fg hover:bg-surface-2/70',
                )}
              >
                <button
                  type="button"
                  onclick={() => tasks.select(t.id)}
                  oncontextmenu={(e) => openCtx(e, t.id)}
                  class="flex min-w-0 flex-1 items-center gap-2 text-left"
                >
                  <span class={cx('size-1.5 shrink-0 rounded-full', dotClass(t.status))}></span>
                  <span class="min-w-0 flex-1">
                    <span
                      class={cx(
                        'font-title block truncate leading-snug',
                        ui.compactList ? 'text-[12.5px]' : 'text-[13.5px]',
                        active ? 'text-fg-strong' : 'text-fg/90',
                      )}
                    >
                      {t.title || 'Untitled Feature'}
                    </span>
                    {#if !ui.compactList}
                      <span class="flex items-center gap-1.5 truncate text-[10.5px] text-muted">
                        <span class="shrink-0">
                          {t.screens?.length ?? 0} màn · {(t.tlnvFiles?.length ?? 0) + (t.apiFiles?.length ?? 0)} tài liệu
                        </span>
                        {#if t.gitBranch}
                          <span
                            class={cx(
                              'inline-flex min-w-0 items-center gap-0.5 truncate rounded-[3px] border px-1 font-mono text-[9.5px]',
                              t.gitBranch === gitStore.currentBranch
                                ? 'border-success/45 bg-success-soft/50 text-success'
                                : 'border-line bg-bg text-muted',
                            )}
                            title={`Nhánh gắn kết: ${t.gitBranch}`}
                          >
                            <GitBranch size={8.5} class="shrink-0" aria-hidden="true" />
                            <span class="truncate">{t.gitBranch}</span>
                          </span>
                        {/if}
                      </span>
                    {/if}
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
                  class="ml-1 flex size-5 shrink-0 items-center justify-center rounded-[4px] text-muted opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:bg-danger-soft hover:text-danger"
                >
                  <Trash2 size={11} />
                </button>
              </div>
            {/each}
          {/if}
        </div>
      </div>

      <!-- Bottom Pinned Repo & Settings (LearnHarness flat chrome footer) -->
      <div class="shrink-0 space-y-1 border-t border-line px-2.5 py-2">
        {#if !ui.appInfo.defaultRepoPath && !selected?.repoPath}
          <button
            type="button"
            onclick={() => ui.openSettings('workspace')}
            class="flex w-full items-center gap-2 rounded-md border border-warning/40 bg-warning-soft px-2 py-1.5 text-left text-[11px] text-warning transition-colors hover:bg-warning/20"
          >
            <AlertTriangle size={12} class="shrink-0" />
            <span class="truncate">Chưa chọn Repo mặc định</span>
          </button>
        {:else}
          <button
            type="button"
            onclick={() => ui.openSettings('workspace')}
            title={`${selected?.repoPath || ui.appInfo.defaultRepoPath} — bấm để mở cấu hình Repo / Effort / Model`}
            class="flex w-full items-center gap-2 rounded-md px-2 py-1 text-left text-[11px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
          >
            <FolderGit2 size={12} class="shrink-0" />
            <span class="min-w-0 flex-1 truncate">
              {(selected?.repoPath || ui.appInfo.defaultRepoPath || '').split('/').filter(Boolean).pop()}
            </span>
          </button>
        {/if}

        <button
          type="button"
          onclick={() => ui.openSettings('appearance')}
          title={envMissing > 0 ? `Có ${envMissing} mục môi trường cần kiểm tra` : `Cài đặt (${modKey},)`}
          class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <span class="relative flex shrink-0 items-center justify-center">
            <Settings size={14} />
            {#if envMissing > 0}
              <span class="absolute -top-0.5 -right-0.5 size-1.5 rounded-full bg-warning"></span>
            {/if}
          </span>
          <span class="flex-1 truncate">Cài đặt</span>
          <span class="text-[10.5px] opacity-65">{modKey},</span>
        </button>
      </div>
    </div>
  </aside>

  <!-- Subtle 1px Resize Splitter -->
  {#if !ui.sidebarCollapsed}
    <div
      role="separator"
      aria-orientation="vertical"
      onpointerdown={startResize}
      class={cx(
        'hidden h-full w-1 cursor-col-resize transition-colors lg:block',
        resizing ? 'bg-fg/60' : 'bg-transparent hover:bg-line-strong',
      )}
    ></div>
  {/if}
</div>

{#if ctx}
  {@const menuTaskId = ctx.taskId}
  <div
    style={`left:${ctx.x}px; top:${ctx.y}px;`}
    class="glass-popover fixed z-50 w-48 animate-pop-in p-1 text-[12px]"
  >
    <button
      type="button"
      onclick={() => {
        tasks.select(menuTaskId);
        closeCtx();
      }}
      class="flex w-full items-center gap-2 rounded-[4px] px-2.5 py-1.5 text-left text-fg hover:bg-surface-2"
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
      class="flex w-full items-center gap-2 rounded-[4px] px-2.5 py-1.5 text-left text-danger hover:bg-danger-soft"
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
        class="flex w-full items-center gap-2 rounded-[4px] px-2.5 py-1.5 text-left text-danger hover:bg-danger-soft"
      >
        <Trash2 size={12} /> Xóa toàn bộ Feature
      </button>
    {/if}
  </div>
{/if}
