<script lang="ts">
  import { AlertTriangle, ArrowRightLeft, GitBranch, X } from '@lucide/svelte';
  import type { Component } from 'svelte';
  import { isBranchMismatch } from '../gitBranchSync';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId, Task } from '../types';
  import Button from './ui/Button.svelte';

  let { task }: { task: Task } = $props();

  const mismatchKey = $derived(`${task.id}:${gitStore.currentBranch}`);
  const showMismatchBanner = $derived(
    isBranchMismatch(task, gitStore.currentBranch) && gitStore.dismissedMismatchKey !== mismatchKey,
  );
  const suggested = $derived(
    gitStore.suggestedFeature && gitStore.suggestedFeature.taskId !== task.id ? gitStore.suggestedFeature : null,
  );

  async function rebindTaskBranch(): Promise<void> {
    if (!gitStore.currentBranch) return;
    await tasks.savePatch({ gitBranch: gitStore.currentBranch }, task.id);
    toasts.success(`Đã gắn Feature "${task.title}" sang nhánh ${gitStore.currentBranch}`);
  }

  type TaskViewComponent = Component<{ task: Task }>;

  const loaders: Record<TabId, () => Promise<{ default: TaskViewComponent }>> = {
    inputs: () => import('../views/InputsView.svelte'),
    live: () => import('../views/LiveAuditView.svelte'),
    bugfix: () => import('../views/BugfixView.svelte'),
    code: () => import('../views/CodeWorkbenchView.svelte'),
    vdi: () => import('../views/VdiView.svelte'),
    tlgp: () => import('../views/TlgpView.svelte'),
    bizflow: () => import('../views/BizflowView.svelte'),
  };

  let loadedViews = $state<Partial<Record<TabId, TaskViewComponent>>>({});
  let loadingTabs = $state<Partial<Record<TabId, boolean>>>({});
  let loadTabError = $state<Partial<Record<TabId, string>>>({});
  const ActiveComp = $derived(loadedViews[ui.activeTab] ?? null);
  const activeTabError = $derived(loadTabError[ui.activeTab] ?? '');

  function loadTab(tab: TabId): void {
    if (loadedViews[tab] || loadingTabs[tab]) return;
    loadTabError = { ...loadTabError, [tab]: '' };
    loadingTabs = { ...loadingTabs, [tab]: true };
    void loaders[tab]()
      .then((mod) => {
        loadedViews = { ...loadedViews, [tab]: mod.default };
      })
      .catch((err) => {
        loadTabError = {
          ...loadTabError,
          [tab]: err instanceof Error ? err.message : 'Không thể nạp tab này.',
        };
      })
      .finally(() => {
        loadingTabs = { ...loadingTabs, [tab]: false };
      });
  }

  // Lazy-load every workspace tab on first visit so initial startup bundle & RAM stay ultra-lean.
  $effect(() => {
    const tab = ui.activeTab;
    if (loadedViews[tab] || loadingTabs[tab] || loadTabError[tab]) return;
    loadTab(tab);
  });
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-bg">
  <!-- Non-intrusive Branch-Aware Banners (Suggested Feature / Branch Mismatch) -->
  {#if suggested}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-info/40 bg-info-soft/55 px-3.5 py-1.5 text-[11.5px]">
      <div class="flex min-w-0 items-center gap-2 text-fg-strong">
        <ArrowRightLeft size={13} class="shrink-0 text-info" />
        <span class="truncate">
          Nhánh <code class="font-mono font-semibold">{suggested.branch}</code> đã gắn với Feature
          <strong>“{suggested.title}”</strong>
        </span>
      </div>
      <div class="flex shrink-0 items-center gap-1.5">
        <Button
          size="xs"
          variant="primary"
          onclick={() => {
            tasks.select(suggested.taskId);
            gitStore.suggestedFeature = null;
          }}
        >
          Chuyển sang Feature này
        </Button>
        <button
          type="button"
          onclick={() => (gitStore.suggestedFeature = null)}
          aria-label="Đóng gợi ý chuyển Feature"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <X size={12} />
        </button>
      </div>
    </div>
  {:else if showMismatchBanner && task.gitBranch}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-warning/40 bg-warning-soft/55 px-3.5 py-1.5 text-[11.5px]">
      <div class="flex min-w-0 items-center gap-2 text-fg">
        <AlertTriangle size={13} class="shrink-0 text-warning" />
        <span class="truncate">
          Feature này gắn nhánh <code class="font-mono text-fg-strong">{task.gitBranch}</code>, nhưng repo đang ở
          <code class="font-mono text-fg-strong">{gitStore.currentBranch}</code>
        </span>
      </div>
      <div class="flex shrink-0 items-center gap-1.5">
        <Button
          size="xs"
          variant="secondary"
          icon={GitBranch}
          loading={gitStore.switching}
          onclick={() => void gitStore.switchBranch(task.gitBranch || '')}
        >
          Quay về {task.gitBranch}
        </Button>
        <Button size="xs" variant="outline" onclick={() => void rebindTaskBranch()}>
          Gắn sang {gitStore.currentBranch}
        </Button>
        <button
          type="button"
          onclick={() => (gitStore.dismissedMismatchKey = mismatchKey)}
          aria-label="Ẩn cảnh báo lệch nhánh"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <X size={12} />
        </button>
      </div>
    </div>
  {/if}

  <!-- Full-bleed Matte LearnHarness Workspace Canvas with native CSS @container queries -->
  <main
    class={`@container min-h-0 flex-1 overflow-y-auto ${
      ui.activeTab === 'tlgp' ||
      ui.activeTab === 'live' ||
      ui.activeTab === 'bizflow' ||
      ui.activeTab === 'bugfix' ||
      ui.activeTab === 'code'
        ? '@min-[900px]:overflow-hidden'
        : '@min-[960px]:overflow-hidden'
    }`}
  >
    {#key `${tasks.selectedId ?? ''}:${ui.activeTab}`}
      <div class="h-full min-h-0 animate-view-in">
        {#if ActiveComp}
          <ActiveComp {task} />
        {:else if activeTabError}
          <div class="flex h-full flex-col items-center justify-center gap-2.5 p-6 text-center">
            <AlertTriangle size={20} class="text-danger" />
            <p class="text-[12.5px] text-fg-strong">Không thể nạp màn hình làm việc</p>
            <p class="max-w-sm text-[11.5px] text-muted">{activeTabError}</p>
            <Button size="xs" variant="primary" onclick={() => loadTab(ui.activeTab)}>Thử lại</Button>
          </div>
        {:else}
          <div class="flex h-full items-center justify-center font-mono text-[12px] text-muted">
            Đang nạp không gian làm việc…
          </div>
        {/if}
      </div>
    {/key}
  </main>
</div>
