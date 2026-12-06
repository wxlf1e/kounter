<script lang="ts">
  import {
    AlertTriangle,
    ArchiveRestore,
    Check,
    ChevronDown,
    FileCode2,
    GitBranch,
    Plus,
    RefreshCw,
    RotateCcw,
    Search,
    Sparkles,
    X,
  } from '@lucide/svelte';
  import { api } from '../api';
  import { summarizeDirtyBadge } from '../gitBranchSync';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import { cx, errMessage, isImeComposing } from '../utils';
  import Button from './ui/Button.svelte';

  let branchSearch = $state('');
  let createOpen = $state(false);
  let newBranchName = $state('');
  let revertingPath = $state<string | null>(null);
  let discardingWs = $state(false);
  let poppingStash = $state(false);
  let rootEl = $state<HTMLDivElement | null>(null);

  const status = $derived(gitStore.status);
  const badge = $derived(summarizeDirtyBadge(status));
  const files = $derived(status?.files ?? []);
  const branches = $derived(status?.branches ?? []);
  const autoStash = $derived(status?.autoStashForBranch ?? null);

  const filteredBranches = $derived.by(() => {
    const q = branchSearch.trim().toLowerCase();
    if (!q) return branches;
    return branches.filter((b) => b.name.toLowerCase().includes(q) || b.headShort.toLowerCase().includes(q));
  });

  const featureCountByBranch = $derived.by(() => {
    const map = new Map<string, number>();
    for (const t of tasks.tasks) {
      const b = (t.gitBranch ?? '').trim();
      if (!b) continue;
      map.set(b, (map.get(b) ?? 0) + 1);
    }
    return map;
  });

  function onWindowClick(e: MouseEvent): void {
    if (!gitStore.popoverOpen || !rootEl) return;
    if (!rootEl.contains(e.target as Node)) {
      gitStore.closePopover();
    }
  }

  function onWindowKey(e: KeyboardEvent): void {
    if (gitStore.popoverOpen && e.key === 'Escape') {
      e.preventDefault();
      gitStore.closePopover();
    }
  }

  function statusCharCls(st: string): string {
    if (st === 'D') return 'text-danger';
    if (st === 'A' || st === '?') return 'text-success';
    if (st === 'R') return 'text-info';
    return 'text-warning';
  }

  function openDiffInCode(relPath: string): void {
    gitStore.closePopover();
    ui.openCodeFile(relPath);
  }

  async function revertOneFile(relPath: string, e: MouseEvent): Promise<void> {
    e.stopPropagation();
    const tid = tasks.selectedId;
    if (!tid || revertingPath) return;
    const ok = await ui.confirm({
      title: `Hoàn tác "${relPath.split('/').pop()}"?`,
      message: `Hủy toàn bộ thay đổi chưa commit của "${relPath}" về bản Git HEAD (hoặc xóa nếu là file mới chưa tracked).`,
      confirmLabel: 'Hoàn tác file',
      danger: true,
    });
    if (!ok) return;
    revertingPath = relPath;
    try {
      await api(`/api/tasks/${encodeURIComponent(tid)}/revert-file`, {
        method: 'POST',
        body: { path: relPath },
      });
      toasts.success(`Đã hoàn tác ${relPath.split('/').pop()}`);
      await gitStore.refresh(undefined, undefined, true);
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Hoàn tác thất bại' });
    } finally {
      revertingPath = null;
    }
  }

  async function runDiscardWhitespace(): Promise<void> {
    if (discardingWs) return;
    discardingWs = true;
    try {
      await gitStore.discardWhitespaceOnly();
    } finally {
      discardingWs = false;
    }
  }

  async function runPopStash(): Promise<void> {
    if (!autoStash || poppingStash) return;
    poppingStash = true;
    try {
      await gitStore.popAutoStash(autoStash.ref);
    } finally {
      poppingStash = false;
    }
  }

  async function submitCreateBranch(): Promise<void> {
    const clean = newBranchName.trim();
    if (!clean) return;
    const ok = await gitStore.switchBranch(clean, { createNew: true, dirtyStrategy: 'block' });
    if (ok) {
      newBranchName = '';
      createOpen = false;
    }
  }
</script>

<svelte:window onclick={onWindowClick} onkeydown={onWindowKey} />

{#if status?.isGitRepo}
  <div bind:this={rootEl} class="relative shrink-0">
    <!-- Persistent Always-On Git Guard & Branch Pill -->
    <button
      type="button"
      onclick={() => {
        if (gitStore.popoverOpen) {
          gitStore.closePopover();
        } else {
          gitStore.openPopover(gitStore.dirtyCount > 0 ? 'changes' : 'branches');
        }
      }}
      aria-expanded={gitStore.popoverOpen}
      aria-label="Trạng thái Git và chuyển nhánh"
      title={`Nhánh hiện tại: ${status.currentBranch}${status.dirtyCount > 0 ? ` · ${status.dirtyCount} file đang sửa` : ' · Working tree sạch'}${status.whitespaceOnlyCount > 0 ? ` (${status.whitespaceOnlyCount} chỉ khoảng trắng)` : ''}`}
      class={cx(
        'inline-flex h-7 max-w-[230px] items-center gap-1.5 rounded-md border px-2 font-mono text-[11px] transition-colors',
        badge.tone === 'dirty'
          ? 'border-warning/50 bg-warning-soft/75 text-fg-strong hover:border-warning'
          : badge.tone === 'whitespace'
            ? 'border-warning/40 bg-surface text-fg-strong hover:border-warning/70'
            : 'border-line bg-surface text-fg hover:border-line-strong hover:bg-surface-2',
      )}
    >
      <GitBranch size={12} aria-hidden="true" class="shrink-0 text-muted" />
      <span class="min-w-0 truncate">{status.currentBranch || 'HEAD'}</span>
      {#if status.ahead > 0 || status.behind > 0}
        <span class="hidden shrink-0 text-[10px] text-muted sm:inline tabular-nums">
          {#if status.ahead > 0}↑{status.ahead}{/if}{#if status.behind > 0}↓{status.behind}{/if}
        </span>
      {/if}
      {#if badge.label}
        <span
          class={cx(
            'inline-flex shrink-0 items-center gap-1 rounded-[4px] px-1.5 py-0 text-[10px] font-medium tabular-nums',
            badge.tone === 'whitespace' ? 'bg-warning-soft text-warning' : 'bg-warning text-bg',
          )}
        >
          ● {badge.label}
        </span>
      {/if}
      <ChevronDown size={11} aria-hidden="true" class="shrink-0 text-muted opacity-75" />
    </button>

    {#if gitStore.popoverOpen}
      <div
        role="dialog"
        aria-label="Git Guard & Chuyển nhánh"
        class="absolute top-9 right-0 z-50 flex max-h-[75vh] w-[420px] max-w-[calc(100vw-1.5rem)] flex-col overflow-hidden rounded-xl border border-line-strong bg-surface shadow-xl"
      >
        <!-- Header Tabs -->
        <div class="flex items-center justify-between gap-2 border-b border-line px-3 py-2">
          <div class="inline-flex rounded-[6px] border border-line bg-bg p-0.5 font-mono text-[11px]">
            <button
              type="button"
              onclick={() => (gitStore.popoverTab = 'changes')}
              class={cx(
                'rounded-[4px] px-2.5 py-0.5 transition-colors',
                gitStore.popoverTab === 'changes' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
              )}
            >
              Thay đổi ({status.dirtyCount})
            </button>
            <button
              type="button"
              onclick={() => (gitStore.popoverTab = 'branches')}
              class={cx(
                'rounded-[4px] px-2.5 py-0.5 transition-colors',
                gitStore.popoverTab === 'branches' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
              )}
            >
              Nhánh ({branches.length})
            </button>
          </div>

          <div class="flex items-center gap-1">
            <button
              type="button"
              onclick={() => void gitStore.refresh(undefined, undefined, false)}
              disabled={gitStore.loading}
              aria-label="Làm mới trạng thái Git"
              title="Làm mới trạng thái Git"
              class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
            >
              <RefreshCw size={12} class={gitStore.loading ? 'animate-spin' : ''} />
            </button>
            <button
              type="button"
              onclick={() => gitStore.closePopover()}
              aria-label="Đóng bảng Git"
              class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
            >
              <X size={13} />
            </button>
          </div>
        </div>

        <!-- Auto-Stash Restore Strip -->
        {#if autoStash}
          <div class="flex items-center justify-between gap-2 border-b border-info/40 bg-info-soft/50 px-3 py-2 text-[11px]">
            <div class="flex min-w-0 items-center gap-1.5 text-fg-strong">
              <ArchiveRestore size={13} class="shrink-0 text-info" />
              <span class="truncate" title={autoStash.message}>Có stash tự lưu cho nhánh này</span>
            </div>
            <Button size="xs" variant="secondary" loading={poppingStash} onclick={runPopStash}>
              Khôi phục
            </Button>
          </div>
        {/if}

        <!-- Pending Dirty Branch Switch 3-Choice Guard -->
        {#if gitStore.pendingSwitch}
          {@const ps = gitStore.pendingSwitch}
          <div class="flex flex-col gap-2 border-b border-warning/50 bg-warning-soft/65 p-3 text-[11.5px]">
            <div class="flex items-start gap-2 text-warning">
              <AlertTriangle size={14} class="mt-0.5 shrink-0" />
              <div class="min-w-0 flex-1">
                <div class="font-medium text-fg-strong">
                  Có {ps.dirtyCount} file chưa commit trên <code class="font-mono">{ps.fromBranch}</code>
                </div>
                <p class="mt-0.5 text-[11px] text-muted">
                  Chọn cách xử lý trước khi chuyển sang <strong class="text-fg-strong">{ps.targetBranch}</strong>:
                </p>
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-1.5">
              <Button
                size="xs"
                variant="primary"
                loading={gitStore.switching}
                onclick={() =>
                  void gitStore.switchBranch(ps.targetBranch, {
                    createNew: ps.createNew,
                    baseRef: ps.baseRef,
                    dirtyStrategy: 'auto-stash',
                  })}
              >
                Tự động Stash & chuyển
              </Button>
              <Button
                size="xs"
                variant="secondary"
                loading={gitStore.switching}
                onclick={() =>
                  void gitStore.switchBranch(ps.targetBranch, {
                    createNew: ps.createNew,
                    baseRef: ps.baseRef,
                    dirtyStrategy: 'carry',
                  })}
              >
                Mang sang nhánh mới
              </Button>
              <Button
                size="xs"
                variant="ghost"
                onclick={() => {
                  gitStore.pendingSwitch = null;
                  gitStore.popoverTab = 'changes';
                }}
              >
                Hủy & xem file
              </Button>
            </div>
          </div>
        {/if}

        {#if gitStore.popoverTab === 'changes'}
          <!-- Whitespace-only Guard Banner -->
          {#if status.whitespaceOnlyCount > 0}
            <div class="flex items-center justify-between gap-2 border-b border-warning/40 bg-warning-soft/50 px-3 py-2 text-[11px]">
              <div class="flex min-w-0 items-center gap-1.5 text-warning">
                <Sparkles size={12.5} class="shrink-0" />
                <span class="truncate">
                  {status.whitespaceOnlyCount} file chỉ thay đổi khoảng trắng (space/indent)
                </span>
              </div>
              <Button size="xs" variant="outline" loading={discardingWs} onclick={runDiscardWhitespace}>
                Hoàn tác space
              </Button>
            </div>
          {/if}

          <!-- Dirty Files List -->
          <div class="flex min-h-0 flex-1 flex-col divide-y divide-line/60 overflow-y-auto">
            {#if files.length === 0}
              <div class="flex flex-col items-center gap-1.5 px-4 py-8 text-center">
                <Check size={18} class="text-success" />
                <p class="text-[12px] font-medium text-fg-strong">Working tree sạch 100%</p>
                <p class="text-[11px] text-muted">Không có thay đổi nào (kể cả dấu khoảng trắng).</p>
              </div>
            {:else}
              {#each files as f (f.path)}
                <div class="group flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-surface-2/65">
                  <button
                    type="button"
                    onclick={() => openDiffInCode(f.path)}
                    title={`Mở diff cho ${f.path}`}
                    class="flex min-w-0 flex-1 items-center gap-2 text-left"
                  >
                    <span class={cx('w-3 shrink-0 font-mono text-[11px] font-semibold', statusCharCls(f.status))}>
                      {f.status}
                    </span>
                    <FileCode2 size={12} class="shrink-0 text-muted" aria-hidden="true" />
                    <span class="min-w-0 flex-1 truncate font-mono text-[11px] text-fg-strong">{f.path}</span>
                  </button>
                  <div class="flex shrink-0 items-center gap-1.5 font-mono text-[10px]">
                    {#if f.whitespaceOnly}
                      <span class="rounded-[3px] border border-warning/45 bg-warning-soft px-1 text-warning">
                        space
                      </span>
                    {:else if f.additions > 0 || f.deletions > 0}
                      <span class="text-success">+{f.additions}</span>
                      <span class="text-danger">-{f.deletions}</span>
                    {/if}
                    {#if tasks.selectedId}
                      <button
                        type="button"
                        disabled={revertingPath === f.path}
                        onclick={(e) => void revertOneFile(f.path, e)}
                        aria-label={`Hoàn tác file ${f.path}`}
                        title="Hoàn tác file này về Git HEAD"
                        class="flex size-5 items-center justify-center rounded-[4px] text-muted opacity-75 transition-opacity hover:bg-danger-soft hover:text-danger group-hover:opacity-100"
                      >
                        <RotateCcw size={11} />
                      </button>
                    {/if}
                  </div>
                </div>
              {/each}
            {/if}
          </div>
        {:else}
          <!-- Branch Search & Create Bar -->
          <div class="flex flex-col gap-2 border-b border-line/70 px-3 py-2">
            <div class="flex items-center gap-1.5">
              <div class="relative flex-1">
                <Search size={12} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted" aria-hidden="true" />
                <input
                  type="text"
                  bind:value={branchSearch}
                  aria-label="Tìm nhánh Git"
                  placeholder="Tìm nhánh local / origin…"
                  class="h-7 w-full rounded-[5px] border border-line bg-bg pr-6 pl-7 font-mono text-[11px] text-fg-strong placeholder:text-muted/65 focus:border-line-strong"
                />
                {#if branchSearch}
                  <button
                    type="button"
                    onclick={() => (branchSearch = '')}
                    aria-label="Xóa từ khóa tìm nhánh"
                    class="absolute top-1/2 right-1.5 -translate-y-1/2 text-muted hover:text-fg-strong"
                  >
                    <X size={11} />
                  </button>
                {/if}
              </div>
              <Button
                size="xs"
                variant={createOpen ? 'secondary' : 'outline'}
                icon={Plus}
                onclick={() => (createOpen = !createOpen)}
                title="Tạo nhánh mới từ nhánh hiện tại"
              >
                Tạo mới
              </Button>
            </div>

            {#if createOpen}
              <form
                class="flex items-center gap-1.5"
                onsubmit={(e) => {
                  e.preventDefault();
                  void submitCreateBranch();
                }}
              >
                <input
                  type="text"
                  bind:value={newBranchName}
                  aria-label="Tên nhánh mới"
                  placeholder="feat/ten-tinh-nang-moi"
                  onkeydown={(e) => {
                    if (e.key === 'Escape' && !isImeComposing(e)) createOpen = false;
                  }}
                  class="h-7 min-w-0 flex-1 rounded-[5px] border border-line bg-bg px-2 font-mono text-[11px] text-fg-strong placeholder:text-muted/65 focus:border-line-strong"
                />
                <Button size="xs" variant="primary" loading={gitStore.switching} disabled={!newBranchName.trim()} type="submit">
                  Tạo & chuyển
                </Button>
              </form>
            {/if}
          </div>

          <!-- Branches List -->
          <div class="flex min-h-0 flex-1 flex-col divide-y divide-line/60 overflow-y-auto">
            {#if filteredBranches.length === 0}
              <div class="px-4 py-6 text-center font-mono text-[11px] text-muted">Không tìm thấy nhánh khớp.</div>
            {:else}
              {#each filteredBranches as b (b.name)}
                {@const featCount = featureCountByBranch.get(b.name.replace(/^origin\//, '')) ?? 0}
                <button
                  type="button"
                  disabled={gitStore.switching}
                  onclick={() => void gitStore.switchBranch(b.name)}
                  class={cx(
                    'flex w-full items-center justify-between gap-2 px-3 py-2 text-left transition-colors hover:bg-surface-2/75 disabled:opacity-50',
                    b.isCurrent && 'bg-surface-2/60',
                  )}
                >
                  <div class="flex min-w-0 flex-1 items-center gap-2">
                    <span class="flex w-3.5 shrink-0 items-center justify-center">
                      {#if b.isCurrent}
                        <Check size={12} class="text-success" />
                      {:else}
                        <GitBranch size={11} class="text-muted/75" />
                      {/if}
                    </span>
                    <span class={cx('truncate font-mono text-[11.5px]', b.isCurrent ? 'font-semibold text-fg-strong' : 'text-fg')}>
                      {b.name}
                    </span>
                    {#if b.isRemote}
                      <span class="shrink-0 rounded-[3px] border border-line bg-bg px-1 font-mono text-[9.5px] text-muted">
                        remote
                      </span>
                    {/if}
                    {#if featCount > 0}
                      <span class="shrink-0 rounded-[3px] bg-surface-2 px-1.5 font-mono text-[9.5px] text-fg">
                        {featCount} feature
                      </span>
                    {/if}
                  </div>
                  <div class="flex shrink-0 items-center gap-1.5 font-mono text-[10px] text-muted">
                    <span>{b.headShort}</span>
                    <span class="hidden sm:inline opacity-70">· {b.relTime}</span>
                  </div>
                </button>
              {/each}
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>
{/if}
