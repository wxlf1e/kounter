<script lang="ts">
  import {
    ArrowUpToLine,
    Check,
    ChevronDown,
    ChevronRight,
    FileCode2,
    GitBranch,
    GitCommitHorizontal,
    GitMerge,
    Minus,
    PackageCheck,
    RefreshCw,
    Sparkles,
    Target,
  } from '@lucide/svelte';
  import type { GitGraphCommit, GitGraphResponse } from '../types';

  export type AutoFollowMode = 'manual' | 'branch' | 'outgoing' | 'head' | 'since-last-pack';

  interface Props {
    graph: GitGraphResponse | null;
    loading: boolean;
    error: string | null;
    baseRef: string;
    selectedShas: string[];
    includeWorkingTree: boolean;
    autoFollow: AutoFollowMode;
    justSynced: boolean;
    onBaseRefChange: (nextBase: string) => void;
    onSelectionChange: (shas: string[], includeWt: boolean, mode: AutoFollowMode) => void;
    onRefresh: () => void;
    onLoadMore: () => void;
  }

  let {
    graph,
    loading,
    error,
    baseRef,
    selectedShas,
    includeWorkingTree,
    autoFollow,
    justSynced,
    onBaseRefChange,
    onSelectionChange,
    onRefresh,
    onLoadMore,
  }: Props = $props();

  let expandedKeys = $state<Record<string, boolean>>({});
  let lastClickedIdx = $state<number | null>(null);
  let dragPickMode = $state<'add' | 'remove' | null>(null);

  const selectedSet = $derived(new Set(selectedShas));
  const commits = $derived(graph?.commits ?? []);
  const wt = $derived(graph?.workingTree ?? { clean: true, dirtyCount: 0, untrackedCount: 0, files: [] });
  const wtCount = $derived(wt.dirtyCount + wt.untrackedCount);

  const branchCommits = $derived(commits.filter((c) => c.inBranch));
  const outgoingCommits = $derived(commits.filter((c) => c.isOutgoing));
  const lastPackedIdx = $derived(commits.findIndex((c) => c.isLastPacked));
  const sinceLastPackCommits = $derived(lastPackedIdx > 0 ? commits.slice(0, lastPackedIdx) : []);

  /** Target list for the master bulk-select checkbox: all branch commits (or all loaded commits if on base). */
  const bulkTargetCommits = $derived(branchCommits.length > 0 ? branchCommits : commits);
  const bulkSelectedCount = $derived(bulkTargetCommits.filter((c) => selectedSet.has(c.sha)).length);
  const bulkTotalCount = $derived(bulkTargetCommits.length + (wtCount > 0 ? 1 : 0));
  const bulkCheckedCount = $derived(bulkSelectedCount + (wtCount > 0 && includeWorkingTree ? 1 : 0));
  const bulkState = $derived<'all' | 'partial' | 'none'>(
    bulkTotalCount > 0 && bulkCheckedCount >= bulkTotalCount
      ? 'all'
      : selectedShas.length > 0 || includeWorkingTree
        ? 'partial'
        : 'none',
  );

  /** Detect whether current selection forms a single contiguous slice or non-contiguous cherry-picks. */
  const selectionInfo = $derived.by(() => {
    const pickedIndices = commits
      .map((c, idx) => (selectedSet.has(c.sha) ? idx : -1))
      .filter((idx) => idx >= 0);

    const uniqueFiles = new Set<string>();
    for (const idx of pickedIndices) {
      for (const f of commits[idx].files) uniqueFiles.add(f.path);
    }
    if (includeWorkingTree) {
      for (const f of wt.files) uniqueFiles.add(f.path);
    }

    if (pickedIndices.length === 0 && !includeWorkingTree) {
      return { empty: true, contiguous: true, segments: 0, fileCount: 0, label: 'Chưa chọn commit nào' };
    }

    if (pickedIndices.length === 0 && includeWorkingTree) {
      return {
        empty: false,
        contiguous: true,
        segments: 1,
        fileCount: uniqueFiles.size || wtCount,
        label: `Chỉ Working Tree (${wtCount} file chưa commit)`,
      };
    }

    let segments = 1;
    for (let i = 1; i < pickedIndices.length; i++) {
      if (pickedIndices[i] !== pickedIndices[i - 1] + 1) segments += 1;
    }
    if (includeWorkingTree && pickedIndices[0] !== 0) {
      segments += 1;
    }

    const newest = commits[pickedIndices[0]];
    const oldest = commits[pickedIndices[pickedIndices.length - 1]];
    const wtPart = includeWorkingTree ? ' + Working Tree' : '';
    let label = '';
    if (segments === 1) {
      if (pickedIndices.length === 1) {
        label = `1 commit (${newest.shortSha})${wtPart}`;
      } else {
        label = `${pickedIndices.length} commit liên tiếp (${oldest.shortSha}..${newest.shortSha})${wtPart}`;
      }
    } else {
      label = `${pickedIndices.length} commit rời rạc (${segments} cụm cherry-pick)${wtPart}`;
    }

    return {
      empty: false,
      contiguous: segments === 1,
      segments,
      fileCount: uniqueFiles.size,
      label,
    };
  });

  function toggleBulkAll(): void {
    lastClickedIdx = null;
    if (bulkState === 'all') {
      onSelectionChange([], false, 'manual');
      return;
    }
    const shas = bulkTargetCommits.map((c) => c.sha);
    onSelectionChange(shas, wtCount > 0, branchCommits.length > 0 ? 'branch' : 'manual');
  }

  function toggleExpand(key: string, e: MouseEvent): void {
    e.stopPropagation();
    expandedKeys = { ...expandedKeys, [key]: !expandedKeys[key] };
  }

  function toggleWorkingTree(): void {
    if (wtCount === 0 && !includeWorkingTree) return;
    onSelectionChange(selectedShas, !includeWorkingTree, 'manual');
  }

  function toggleCommit(commit: GitGraphCommit, idx: number, e: MouseEvent): void {
    if (e.shiftKey && lastClickedIdx !== null && lastClickedIdx !== idx) {
      const start = Math.min(lastClickedIdx, idx);
      const end = Math.max(lastClickedIdx, idx);
      const next = new Set(selectedShas);
      for (let i = start; i <= end; i++) {
        if (commits[i]) next.add(commits[i].sha);
      }
      onSelectionChange(Array.from(next), includeWorkingTree, 'manual');
      lastClickedIdx = idx;
      return;
    }

    const next = new Set(selectedShas);
    if (next.has(commit.sha)) next.delete(commit.sha);
    else next.add(commit.sha);
    lastClickedIdx = idx;
    onSelectionChange(Array.from(next), includeWorkingTree, 'manual');
  }

  /** One-click pick contiguous slice from this commit up to HEAD. */
  function selectFromHereToHead(idx: number, e: MouseEvent): void {
    e.stopPropagation();
    const shas = commits.slice(0, idx + 1).map((c) => c.sha);
    lastClickedIdx = idx;
    onSelectionChange(shas, includeWorkingTree, 'manual');
  }

  function startDragPick(commit: GitGraphCommit, idx: number, e: PointerEvent): void {
    if (e.button !== 0 || e.shiftKey) return;
    e.stopPropagation();
    const adding = !selectedSet.has(commit.sha);
    dragPickMode = adding ? 'add' : 'remove';
    const next = new Set(selectedShas);
    if (adding) next.add(commit.sha);
    else next.delete(commit.sha);
    lastClickedIdx = idx;
    onSelectionChange(Array.from(next), includeWorkingTree, 'manual');
  }

  function hoverDragPick(commit: GitGraphCommit, idx: number): void {
    if (!dragPickMode) return;
    const has = selectedSet.has(commit.sha);
    if (dragPickMode === 'add' && !has) {
      lastClickedIdx = idx;
      onSelectionChange([...selectedShas, commit.sha], includeWorkingTree, 'manual');
    } else if (dragPickMode === 'remove' && has) {
      lastClickedIdx = idx;
      onSelectionChange(
        selectedShas.filter((s) => s !== commit.sha),
        includeWorkingTree,
        'manual',
      );
    }
  }

  function endDragPick(): void {
    dragPickMode = null;
  }

  function pickPreset(mode: AutoFollowMode): void {
    lastClickedIdx = null;
    if (mode === 'outgoing') {
      const shas = outgoingCommits.map((c) => c.sha);
      onSelectionChange(shas, wtCount > 0, 'outgoing');
      return;
    }
    if (mode === 'branch') {
      const shas = branchCommits.map((c) => c.sha);
      onSelectionChange(shas, wtCount > 0, 'branch');
      return;
    }
    if (mode === 'head') {
      const head = commits[0] ? [commits[0].sha] : [];
      onSelectionChange(head, false, 'head');
      return;
    }
    if (mode === 'since-last-pack') {
      const shas = sinceLastPackCommits.map((c) => c.sha);
      onSelectionChange(shas, wtCount > 0, 'since-last-pack');
      return;
    }
    onSelectionChange([], false, 'manual');
  }

  function statusBadgeClass(status: string): string {
    const s = status.toUpperCase();
    if (s === 'A' || s === 'U') return 'border-success/40 bg-success-soft text-success';
    if (s === 'D') return 'border-danger/40 bg-danger-soft text-danger';
    if (s === 'R') return 'border-info/40 bg-info-soft text-info';
    return 'border-warning/40 bg-warning-soft text-warning';
  }

  function compactTime(rel: string): string {
    return rel
      .replace(/\s+seconds?\s+ago/i, 's')
      .replace(/\s+minutes?\s+ago/i, 'm')
      .replace(/\s+hours?\s+ago/i, 'h')
      .replace(/\s+days?\s+ago/i, 'd')
      .replace(/\s+weeks?\s+ago/i, 'w')
      .replace(/\s+months?\s+ago/i, 'mo')
      .replace(/\s+years?\s+ago/i, 'y');
  }
</script>

<svelte:window onpointerup={endDragPick} onpointercancel={endDragPick} />

<div class="flex flex-col gap-2">
  <!-- Top control bar: Live status + Base ref selector + Refresh -->
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-2">
      <span
        class="inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[10px] font-semibold transition-colors {justSynced
          ? 'border-success/60 bg-success-soft text-success'
          : 'border-success/30 bg-success-soft/60 text-success'}"
        title="Tự động đồng bộ realtime khi commit, đổi nhánh hoặc sửa file trong IDE Antigravity"
      >
        <span class="relative flex size-1.5">
          <span class="absolute inline-flex h-full w-full animate-ping rounded-full bg-success opacity-75"></span>
          <span class="relative inline-flex size-1.5 rounded-full bg-success"></span>
        </span>
        {justSynced ? 'Vừa đồng bộ IDE' : 'Live IDE'}
      </span>
      {#if graph?.baseRef}
        <span class="text-[10.5px] text-subtle" title={`Merge-base SHA: ${graph.baseSha}`}>
          Gốc: <code class="font-mono text-muted">{graph.baseRef}</code>
        </span>
      {/if}
    </div>

    <div class="flex items-center gap-1.5">
      <select
        aria-label="Nhánh gốc so sánh"
        value={baseRef}
        onchange={(e) => onBaseRefChange((e.currentTarget as HTMLSelectElement).value)}
        class="h-6.5 rounded-[8px] border border-line bg-surface-2/85 px-2 text-[10.5px] text-fg outline-none transition-colors hover:border-line-strong focus:border-accent"
      >
        <option value="">Base: Tự động</option>
        <option value="origin/master">origin/master</option>
        <option value="master">master</option>
        <option value="origin/develop">origin/develop</option>
        <option value="origin/features">origin/features</option>
      </select>
      <button
        type="button"
        onclick={onRefresh}
        disabled={loading}
        title="Làm mới cây Git ngay"
        class="inline-flex size-6.5 items-center justify-center rounded-[8px] border border-line bg-surface-2/85 text-muted transition-colors hover:border-accent/55 hover:text-fg-strong disabled:opacity-50"
      >
        <RefreshCw size={11.5} class={loading ? 'animate-spin' : ''} />
      </button>
    </div>
  </div>

  <!-- Quick pick preset pills -->
  <div class="flex flex-wrap items-center gap-1.5">
    {#if outgoingCommits.length > 0 || wtCount > 0}
      <button
        type="button"
        onclick={() => pickPreset('outgoing')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {autoFollow ===
        'outgoing'
          ? 'border-[#3b82f6]/70 bg-[#3b82f6]/18 text-[#60a5fa]'
          : 'border-line bg-surface-2/65 text-muted hover:border-[#3b82f6]/50 hover:text-fg-strong'}"
      >
        Outgoing ({outgoingCommits.length}{wtCount > 0 ? '+WT' : ''})
      </button>
    {/if}
    {#if branchCommits.length > 0}
      <button
        type="button"
        onclick={() => pickPreset('branch')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {autoFollow ===
        'branch'
          ? 'border-[#3b82f6]/70 bg-[#3b82f6]/18 text-[#60a5fa]'
          : 'border-line bg-surface-2/65 text-muted hover:border-[#3b82f6]/50 hover:text-fg-strong'}"
      >
        Cả nhánh ({branchCommits.length}{wtCount > 0 ? '+WT' : ''})
      </button>
    {/if}
    {#if commits.length > 0}
      <button
        type="button"
        onclick={() => pickPreset('head')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {autoFollow ===
        'head'
          ? 'border-[#3b82f6]/70 bg-[#3b82f6]/18 text-[#60a5fa]'
          : 'border-line bg-surface-2/65 text-muted hover:border-[#3b82f6]/50 hover:text-fg-strong'}"
      >
        HEAD (1)
      </button>
    {/if}
    {#if sinceLastPackCommits.length > 0}
      <button
        type="button"
        onclick={() => pickPreset('since-last-pack')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {autoFollow ===
        'since-last-pack'
          ? 'border-success/60 bg-success-soft text-success'
          : 'border-line bg-surface-2/65 text-muted hover:border-success/50 hover:text-fg-strong'}"
        title="Chọn toàn bộ commit mới kể từ lần đóng gói VDI gần nhất"
      >
        <Sparkles size={10} /> Sau lần gói trước ({sinceLastPackCommits.length})
      </button>
    {/if}
  </div>

  <!-- VS Code / Antigravity Source Control Git Graph Tree -->
  <div class="clay-well overflow-hidden rounded-[12px] border border-line/85">
    {#if error && !graph}
      <div class="px-3 py-4 text-center text-[11.5px] text-danger">{error}</div>
    {:else if loading && !graph}
      <div class="flex items-center justify-center gap-2 px-3 py-6 text-[11.5px] text-muted">
        <RefreshCw size={13} class="animate-spin text-[#3b82f6]" /> Đang đọc cây Git…
      </div>
    {:else if !graph || commits.length === 0}
      <div class="px-3 py-5 text-center text-[11.5px] text-muted">Chưa có commit nào trong repository.</div>
    {:else}
      <!-- Bulk Select-All / Select-None Sticky Header Bar (aligned with commit checkboxes!) -->
      <div class="flex items-center justify-between gap-2 border-b border-line/85 bg-surface-2/65 px-2.5 py-1.5 select-none">
        <button
          type="button"
          onclick={toggleBulkAll}
          aria-checked={bulkState === 'all' ? 'true' : bulkState === 'partial' ? 'mixed' : 'false'}
          role="checkbox"
          class="group flex min-w-0 items-center gap-2 text-left"
          title={bulkState === 'all'
            ? 'Bỏ chọn tất cả commit'
            : `Chọn toàn bộ ${bulkTargetCommits.length} commit của nhánh`}
        >
          <!-- Spacer matching the left graph rail width (w-4.5) so checkboxes align vertically -->
          <span class="flex w-4.5 shrink-0 items-center justify-center">
            <GitBranch size={12} class="text-[#60a5fa]" />
          </span>
          <span
            class="flex size-4 shrink-0 items-center justify-center rounded-[4.5px] border transition-colors {bulkState !==
            'none'
              ? 'border-[#3b82f6] bg-[#3b82f6] text-white'
              : 'border-line-strong bg-surface/85 text-transparent group-hover:border-[#3b82f6]'}"
          >
            {#if bulkState === 'all'}
              <Check size={10.5} strokeWidth={3} />
            {:else if bulkState === 'partial'}
              <Minus size={10.5} strokeWidth={3} />
            {/if}
          </span>
          <span class="truncate text-[11.5px] font-semibold text-fg-strong">
            {#if bulkState === 'all'}
              Đã chọn tất cả ({selectedShas.length}{includeWorkingTree ? ' + WT' : ''})
            {:else if bulkState === 'partial'}
              Đã chọn {selectedShas.length}/{bulkTargetCommits.length} commit{includeWorkingTree ? ' + WT' : ''}
            {:else}
              Chọn tất cả ({bulkTargetCommits.length} commit{wtCount > 0 ? ' + WT' : ''})
            {/if}
          </span>
        </button>

        <div class="flex shrink-0 items-center gap-1.5">
          {#if selectedShas.length > 0 || includeWorkingTree}
            <button
              type="button"
              onclick={() => pickPreset('manual')}
              class="rounded-full border border-line bg-surface/80 px-2 py-0.5 text-[10px] font-medium text-muted transition-colors hover:border-danger/50 hover:text-danger"
            >
              Bỏ chọn hết
            </button>
          {/if}
        </div>
      </div>

      <div class="max-h-[390px] overflow-y-auto py-1">
        <!-- Row 0: Outgoing Changes / Working Tree (dashed hollow ring, just like VS Code!) -->
        <div
          role="button"
          tabindex="0"
          onclick={() => (wtCount > 0 ? toggleWorkingTree() : pickPreset('outgoing'))}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              if (wtCount > 0) toggleWorkingTree();
              else pickPreset('outgoing');
            }
          }}
          class="group flex min-h-[30px] cursor-pointer items-center gap-2 px-2.5 py-1 text-left transition-colors select-none {includeWorkingTree
            ? 'bg-[#3b82f6]/14'
            : 'hover:bg-surface-2/65'}"
          title={wtCount > 0
            ? 'Bấm để chọn/bỏ chọn các file chưa commit (Working Tree)'
            : 'Working tree sạch — bấm để chọn nhanh toàn bộ commit Outgoing'}
        >
          <!-- Left Git Rail: dashed circle + bottom blue stem -->
          <span class="relative flex h-6 w-4.5 shrink-0 items-center justify-center">
            <span class="absolute top-1/2 bottom-[-8px] left-1/2 w-[1.75px] -translate-x-1/2 bg-[#3b82f6]/75"></span>
            <span
              class="relative z-10 size-[11px] rounded-full border-[1.75px] border-dashed bg-bg transition-colors {includeWorkingTree
                ? 'border-[#3b82f6] shadow-[0_0_0_2px_rgba(59,130,246,0.28)]'
                : wtCount > 0
                  ? 'border-warning'
                  : 'border-subtle/80'}"
            ></span>
          </span>

          <!-- Checkbox (aligned with bulk & commit checkboxes) -->
          <span
            class="flex size-4 shrink-0 items-center justify-center rounded-[4.5px] border transition-colors {wtCount === 0
              ? 'border-line/50 bg-surface/35 opacity-45'
              : includeWorkingTree
                ? 'border-[#3b82f6] bg-[#3b82f6] text-white'
                : 'border-line-strong bg-surface/80 text-transparent group-hover:border-[#3b82f6]/70'}"
          >
            {#if wtCount > 0 && includeWorkingTree}
              <Check size={10.5} strokeWidth={3} />
            {/if}
          </span>

          <span class="min-w-0 flex-1 truncate text-[12px] font-medium {wtCount > 0 ? 'text-fg-strong' : 'text-muted'}">
            {wtCount > 0 ? 'Outgoing Changes (Working Tree)' : 'Outgoing Changes'}
            <span class="ml-1.5 font-mono text-[10.5px] font-normal text-subtle">{graph.currentBranch}</span>
          </span>

          {#if wtCount > 0}
            <button
              type="button"
              onclick={(e) => toggleExpand('__wt__', e)}
              class="inline-flex h-5 shrink-0 items-center gap-0.5 rounded-full border border-warning/45 bg-warning-soft px-1.5 text-[10px] font-semibold text-warning hover:border-warning"
              title="Xem các file chưa commit"
            >
              {wtCount} file
              {#if expandedKeys['__wt__']}
                <ChevronDown size={10} />
              {:else}
                <ChevronRight size={10} />
              {/if}
            </button>
          {:else if outgoingCommits.length > 0}
            <span class="shrink-0 rounded-full border border-[#3b82f6]/35 bg-[#3b82f6]/12 px-1.5 py-0.2 text-[10px] font-medium text-[#60a5fa] tabular-nums">
              {outgoingCommits.length}↑
            </span>
          {/if}
        </div>

        <!-- Expanded Working Tree file list -->
        {#if wtCount > 0 && expandedKeys['__wt__']}
          <div class="relative flex pl-2.5 pr-2.5">
            <span class="relative w-4.5 shrink-0">
              <span class="absolute top-0 bottom-0 left-1/2 w-[1.75px] -translate-x-1/2 bg-[#3b82f6]/75"></span>
            </span>
            <div class="my-1 ml-2 flex-1 rounded-[8px] border border-line/80 bg-surface/75 px-2.5 py-1.5">
              {#each wt.files as f (f.path)}
                <div class="flex items-center gap-1.5 py-0.5 font-mono text-[10.5px]">
                  <span class="inline-flex w-4.5 shrink-0 justify-center rounded border text-[9px] font-bold {statusBadgeClass(f.status)}">
                    {f.status}
                  </span>
                  <span class="min-w-0 truncate text-fg/90" title={f.path}>{f.path}</span>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        <!-- Commit Rows (2-line readable layout: full-width subject on line 1, pills & SHA on line 2!) -->
        {#each commits as c, idx (c.sha)}
          {@const isSelected = selectedSet.has(c.sha)}
          {@const isExpanded = Boolean(expandedKeys[c.sha])}
          {@const isLast = idx === commits.length - 1}
          {@const isActiveBlue = c.isHead || c.inBranch || c.isOutgoing}
          {@const nextIsActiveBlue = !isLast && (commits[idx + 1].inBranch || commits[idx + 1].isOutgoing)}

          <!-- Subtle base branch cut-line divider right before the detected clean base commit -->
          {#if c.isBase && idx > 0}
            <div class="flex items-center gap-2 px-2.5 py-1.5 select-none">
              <span class="relative flex h-4 w-4.5 shrink-0 items-center justify-center">
                <span class="absolute top-[-6px] bottom-[-6px] left-1/2 w-[1.75px] -translate-x-1/2 bg-line-strong/80"></span>
              </span>
              <div class="h-px flex-1 bg-line/80"></div>
              <span class="inline-flex items-center gap-1 rounded-full border border-line bg-surface-2/80 px-2 py-0.2 font-mono text-[9.5px] font-medium text-subtle">
                <GitBranch size={9} /> Nhánh gốc: {graph.baseRef || c.shortSha}
              </span>
              <div class="h-px flex-1 bg-line/80"></div>
            </div>
          {/if}

          <div
            role="button"
            tabindex="0"
            onclick={(e) => toggleCommit(c, idx, e)}
            onpointerenter={() => hoverDragPick(c, idx)}
            onkeydown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                toggleCommit(c, idx, e as unknown as MouseEvent);
              }
            }}
            class="group relative flex cursor-pointer items-stretch gap-2 border-b border-line/30 px-2.5 py-1.5 text-left transition-colors select-none last:border-b-0 {isSelected
              ? 'bg-[#3b82f6]/14 hover:bg-[#3b82f6]/19'
              : 'hover:bg-surface-2/60'} {!isActiveBlue && !isSelected ? 'opacity-70 hover:opacity-100' : ''}"
            title={`${c.shortSha} · ${c.subject}\nTác giả: ${c.author} (${c.relTime})\nClick: chọn/bỏ · Kéo chuột qua ô tick để chọn hàng loạt · Shift+Click: chọn cả dải`}
          >
            <!-- Left Git Graph Rail (continuous vertical blue line spanning full row height) -->
            <span class="relative flex w-4.5 shrink-0 items-start justify-center pt-[5px]">
              <!-- Top connector -->
              <span
                class="absolute top-[-7px] h-[16px] left-1/2 w-[1.75px] -translate-x-1/2 {isActiveBlue || c.isBase
                  ? 'bg-[#3b82f6]/80'
                  : 'bg-line-strong/75'}"
              ></span>
              <!-- Bottom connector -->
              {#if !isLast}
                <span
                  class="absolute top-[11px] bottom-[-7px] left-1/2 w-[1.75px] -translate-x-1/2 {nextIsActiveBlue ||
                  (isActiveBlue && commits[idx + 1]?.isBase)
                    ? 'bg-[#3b82f6]/80'
                    : 'bg-line-strong/75'}"
                ></span>
              {/if}

              <!-- Node circle -->
              {#if c.isHead}
                <span
                  class="relative z-10 size-[11px] rounded-full border-[2.5px] border-[#3b82f6] bg-bg {isSelected
                    ? 'shadow-[0_0_0_2.5px_rgba(59,130,246,0.34)]'
                    : ''}"
                ></span>
              {:else if isActiveBlue}
                <span
                  class="relative z-10 mt-[1px] size-[8.5px] rounded-full bg-[#3b82f6] {isSelected
                    ? 'ring-2 ring-[#60a5fa]/55 ring-offset-1 ring-offset-bg'
                    : ''}"
                ></span>
              {:else}
                <span
                  class="relative z-10 mt-[1px] size-[8px] rounded-full border-[1.75px] bg-bg {isSelected
                    ? 'border-[#3b82f6] bg-[#3b82f6]'
                    : 'border-subtle/80'}"
                ></span>
              {/if}
            </span>

            <!-- Commit pick checkbox (supports press-and-drag bulk ticking!) -->
            <span
              onpointerdown={(e) => startDragPick(c, idx, e)}
              onclick={(e) => {
                if (!e.shiftKey) e.stopPropagation();
              }}
              role="presentation"
              class="mt-[2px] flex size-4 shrink-0 items-center justify-center rounded-[4.5px] border transition-colors {isSelected
                ? 'border-[#3b82f6] bg-[#3b82f6] text-white'
                : 'border-line-strong/90 bg-surface/75 text-transparent group-hover:border-[#3b82f6]/75'}"
            >
              <Check size={10.5} strokeWidth={3} />
            </span>

            <!-- Main 2-line content: Line 1 = Full readable subject, Line 2 = Badges + SHA + Author + Time -->
            <div class="flex min-w-0 flex-1 flex-col gap-1">
              <!-- Line 1: Full-width commit message (wraps cleanly up to 2 lines, zero badge crowding!) -->
              <div class="flex items-start justify-between gap-2">
                <div class="flex min-w-0 flex-1 items-start gap-1.5">
                  {#if c.isMerge}
                    <GitMerge size={11.5} class="mt-0.5 shrink-0 text-orchid" aria-label="Merge commit" />
                  {/if}
                  <span
                    class="line-clamp-2 min-w-0 flex-1 break-words text-[12px] leading-[1.35] {c.isHead
                      ? 'font-semibold text-fg-strong'
                      : isSelected
                        ? 'font-medium text-fg-strong'
                        : 'text-fg/92'}"
                  >
                    {c.subject}
                  </span>
                </div>

                <!-- File count toggle button -->
                <button
                  type="button"
                  onclick={(e) => toggleExpand(c.sha, e)}
                  class="mt-[1px] inline-flex h-5 shrink-0 items-center gap-0.5 rounded-[6px] border px-1.5 font-mono text-[10px] transition-colors {isExpanded
                    ? 'border-[#3b82f6]/55 bg-[#3b82f6]/15 text-[#60a5fa]'
                    : 'border-line bg-surface/75 text-muted hover:border-line-strong hover:text-fg-strong'}"
                  title={`Xem ${c.fileCount} file thay đổi trong commit ${c.shortSha}`}
                >
                  <FileCode2 size={10} />
                  <span class="tabular-nums">{c.fileCount}</span>
                </button>
              </div>

              <!-- Line 2: Branch/tag pills + short SHA + time + author + quick "↑ Đến HEAD" -->
              <div class="flex flex-wrap items-center gap-x-1.5 gap-y-1 text-[10px] text-subtle">
                {#each c.refs.slice(0, 3) as r (r.name)}
                  {#if r.kind === 'head'}
                    <span
                      class="inline-flex max-w-[190px] items-center gap-1 rounded-full bg-[#2563eb] px-2 py-0.2 font-mono text-[9.5px] font-semibold text-white shadow-xs"
                      title={r.name}
                    >
                      <Target size={9.5} class="shrink-0 opacity-90" />
                      <span class="truncate">{r.name}</span>
                    </span>
                  {:else if r.kind === 'remote'}
                    <span
                      class="inline-flex max-w-[165px] items-center rounded-full border border-[#3b82f6]/40 bg-[#3b82f6]/12 px-1.5 py-0.2 font-mono text-[9.5px] font-medium text-[#60a5fa]"
                      title={r.name}
                    >
                      <span class="truncate">{r.name}</span>
                    </span>
                  {:else}
                    <span
                      class="inline-flex max-w-[140px] items-center rounded-full border border-line-strong bg-surface-2 px-1.5 py-0.2 font-mono text-[9.5px] text-muted"
                      title={r.name}
                    >
                      <span class="truncate">{r.name}</span>
                    </span>
                  {/if}
                {/each}

                {#if c.isLastPacked}
                  <span
                    class="inline-flex items-center gap-0.5 rounded-full border border-success/40 bg-success-soft px-1.5 py-0.2 text-[9.5px] font-semibold text-success"
                    title="HEAD tại lần đóng gói VDI gần nhất"
                  >
                    <PackageCheck size={9.5} /> Đã gói
                  </span>
                {/if}

                <span class="font-mono text-subtle/95">{c.shortSha}</span>
                <span aria-hidden="true">·</span>
                <span>{compactTime(c.relTime)}</span>
                {#if c.author}
                  <span aria-hidden="true">·</span>
                  <span class="max-w-[95px] truncate">{c.author}</span>
                {/if}

                {#if idx > 0}
                  <button
                    type="button"
                    onclick={(e) => selectFromHereToHead(idx, e)}
                    class="ml-auto inline-flex items-center gap-0.5 rounded-full border border-transparent px-1.5 py-0.2 text-[9.5px] font-medium text-[#60a5fa] opacity-0 transition-opacity group-hover:opacity-100 hover:border-[#3b82f6]/45 hover:bg-[#3b82f6]/12 focus:opacity-100"
                    title={`Chọn nhanh toàn bộ ${idx + 1} commit từ ${c.shortSha} lên đến HEAD`}
                  >
                    <ArrowUpToLine size={9.5} /> Đến HEAD ({idx + 1})
                  </button>
                {/if}
              </div>
            </div>
          </div>

          <!-- Inline expandable changed files drawer (keeps vertical rail unbroken!) -->
          {#if isExpanded}
            <div class="relative flex pl-2.5 pr-2.5">
              <span class="relative w-4.5 shrink-0">
                {#if !isLast}
                  <span
                    class="absolute top-0 bottom-0 left-1/2 w-[1.75px] -translate-x-1/2 {nextIsActiveBlue ||
                    (isActiveBlue && commits[idx + 1]?.isBase)
                      ? 'bg-[#3b82f6]/80'
                      : 'bg-line-strong/75'}"
                  ></span>
                {/if}
              </span>
              <div class="my-1 ml-2 flex-1 rounded-[8px] border border-line/80 bg-surface/75 px-2.5 py-1.5">
                <div class="mb-1 text-[10.5px] font-medium text-fg-strong break-words">{c.subject}</div>
                {#if c.files.length === 0}
                  <div class="text-[10.5px] text-subtle">Không có thay đổi file.</div>
                {:else}
                  <div class="max-h-[150px] overflow-y-auto">
                    {#each c.files as f (`${c.sha}:${f.path}`)}
                      <div class="flex items-center gap-1.5 py-0.5 font-mono text-[10.5px]">
                        <span
                          class="inline-flex w-4.5 shrink-0 justify-center rounded border text-[9px] font-bold {statusBadgeClass(
                            f.status,
                          )}"
                        >
                          {f.status}
                        </span>
                        <span class="min-w-0 truncate text-fg/90" title={f.path}>{f.path}</span>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>
          {/if}
        {/each}

        {#if graph.hasMore}
          <div class="flex justify-center pt-1.5 pb-1">
            <button
              type="button"
              onclick={onLoadMore}
              disabled={loading}
              class="rounded-full border border-line bg-surface-2/80 px-3 py-1 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/55 hover:text-fg-strong disabled:opacity-50"
            >
              Tải thêm commit cũ hơn…
            </button>
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- Live selection summary strip -->
  <div
    class="flex flex-wrap items-center justify-between gap-2 rounded-[10px] border px-2.5 py-1.5 text-[11px] {selectionInfo.empty
      ? 'border-warning/35 bg-warning-soft/50 text-warning'
      : selectionInfo.contiguous
        ? 'border-[#3b82f6]/35 bg-[#3b82f6]/10 text-fg-strong'
        : 'border-orchid/40 bg-accent-soft/75 text-fg-strong'}"
  >
    <span class="flex min-w-0 items-center gap-1.5">
      <GitCommitHorizontal size={13} class="shrink-0 text-[#60a5fa]" />
      <span class="truncate font-medium" title={selectionInfo.label}>{selectionInfo.label}</span>
    </span>
    <div class="flex shrink-0 items-center gap-2 text-[10px] text-subtle">
      {#if !selectionInfo.empty && selectionInfo.fileCount > 0}
        <span class="rounded-full border border-line bg-surface/80 px-1.5 py-0.2 font-mono font-medium text-fg tabular-nums">
          ~{selectionInfo.fileCount} file
        </span>
      {/if}
      <span class="hidden sm:inline">Kéo ô tick / Shift+Click</span>
    </div>
  </div>
</div>
