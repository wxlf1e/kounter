<script lang="ts">
  import { AlertTriangle, ArrowRightLeft, GitBranch, X } from '@lucide/svelte';
  import type { Component } from 'svelte';
  import { isBranchMismatch } from '../gitBranchSync';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId, Task } from '../types';
  import InputsView from '../views/InputsView.svelte';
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

  type LazyTabId = Exclude<TabId, 'inputs'>;
  type TaskViewComponent = Component<{ task: Task }>;

  const loaders: Record<LazyTabId, () => Promise<{ default: TaskViewComponent }>> = {
    live: () => import('../views/LiveAuditView.svelte'),
    bugfix: () => import('../views/BugfixView.svelte'),
    code: () => import('../views/CodeWorkbenchView.svelte'),
    vdi: () => import('../views/VdiView.svelte'),
    tlgp: () => import('../views/TlgpView.svelte'),
    bizflow: () => import('../views/BizflowView.svelte'),
  };

  let loadedViews = $state<Partial<Record<LazyTabId, TaskViewComponent>>>({});
  let loadingTab = $state<LazyTabId | null>(null);

  // Lazy-load non-default tabs (especially CodeMirror 6 in `code`, Bugfix Graph, TLGP, Bizflow)
  // only when the user actually navigates to them so initial startup & RAM stay ultra-lean.
  $effect(() => {
    const tab = ui.activeTab;
    if (tab === 'inputs' || loadedViews[tab]) return;
    let cancelled = false;
    loadingTab = tab;
    void loaders[tab]()
      .then((mod) => {
        if (!cancelled) {
          loadedViews = { ...loadedViews, [tab]: mod.default };
        }
      })
      .finally(() => {
        if (!cancelled && loadingTab === tab) loadingTab = null;
      });
    return () => {
      cancelled = true;
    };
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
        {#if ui.activeTab === 'inputs'}
          <InputsView {task} />
        {:else}
          {@const ActiveComp = loadedViews[ui.activeTab]}
          {#if ActiveComp}
            <ActiveComp {task} />
          {:else}
            <div class="flex h-full items-center justify-center font-mono text-[12px] text-muted">
              Đang nạp không gian làm việc…
            </div>
          {/if}
        {/if}
      </div>
    {/key}
  </main>
</div>
