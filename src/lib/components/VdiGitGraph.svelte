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
    Image as ImageIcon,
    Minus,
    PackageCheck,
    RefreshCw,
    Sparkles,
    Target,
  } from '@lucide/svelte';
  import type { GitGraphCommit, GitGraphResponse, VdiAutoFollowMode } from '../types';
  import { formatKb } from '../utils';
  import { buildCommitGraphLayout, type CommitGraphRowMeta } from '../vdiHelpers';
  import ErrorBanner from './ui/ErrorBanner.svelte';
  import Select, { type SelectOption } from './ui/Select.svelte';

  export type AutoFollowMode = VdiAutoFollowMode;

  const BASE_REF_OPTIONS: SelectOption[] = [
    { value: '', label: 'Base: Tự động' },
    { value: 'origin/master', label: 'origin/master' },
    { value: 'master', label: 'master' },
    { value: 'origin/main', label: 'origin/main' },
    { value: 'main', label: 'main' },
    { value: 'origin/develop', label: 'origin/develop' },
  ];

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
  const showOutgoingPill = $derived(
    outgoingCommits.length > 0 && outgoingCommits.length !== branchCommits.length,
  );

  const layout = $derived.by(() => {
    if (!graph) return { hasFork: false, lastPackedIdx: -1, rows: [] as CommitGraphRowMeta[] };
    return buildCommitGraphLayout(graph);
  });

  const lastPackedIdx = $derived(layout.lastPackedIdx);
  const sinceLastPackCommits = $derived(lastPackedIdx > 0 ? commits.slice(0, lastPackedIdx) : []);
  const isUpToDate = $derived(lastPackedIdx === 0 && wtCount === 0);

  const railWidth = $derived(layout.hasFork ? 34 : 22);
  const baseLaneX = $derived(layout.hasFork ? 10 : 11);
  const branchLaneX = 24;
  const topLane = $derived<0 | 1>(layout.rows[0]?.lane ?? 0);

  /** Target list for the master bulk-select checkbox: all branch commits (or all loaded commits if on base). */
  const bulkTargetCommits = $derived(branchCommits.length > 0 ? branchCommits : commits);
  const bulkSelectedCount = $derived(bulkTargetCommits.filter((c) => selectedSet.has(c.sha)).length);
  const bulkTotalCount = $derived(bulkTargetCommits.length + (wtCount > 0 ? 1 : 0));
  const bulkCheckedCount = $derived(bulkSelectedCount + (wtCount > 0 && includeWorkingTree ? 1 : 0));

  const bulkState = $derived.by<'all' | 'partial' | 'none'>(() => {
    if (bulkTotalCount > 0 && bulkCheckedCount >= bulkTotalCount) return 'all';
    if (selectedShas.length > 0 || includeWorkingTree) return 'partial';
    return 'none';
  });

  const bulkAriaChecked = $derived.by<'true' | 'mixed' | 'false'>(() => {
    if (bulkState === 'all') return 'true';
    if (bulkState === 'partial') return 'mixed';
    return 'false';
  });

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

  function laneX(lane: 0 | 1): number {
    if (layout.hasFork && lane === 1) return branchLaneX;
    return baseLaneX;
  }

  function zoneRailColor(zone: CommitGraphRowMeta['zone']): { stroke: string; opacity: number } {
    if (zone === 'unpacked') return { stroke: 'var(--fg-strong)', opacity: 0.85 };
    if (zone === 'packed') return { stroke: 'var(--line-strong)', opacity: 0.85 };
    return { stroke: 'var(--line)', opacity: 0.9 };
  }

  function rowContainerClass(isSelected: boolean, zone: CommitGraphRowMeta['zone']): string {
    if (isSelected) return 'bg-surface-2/85 hover:bg-surface-2';
    if (zone === 'unpacked') return 'hover:bg-surface-2/60';
    return 'opacity-75 hover:bg-surface-2/50 hover:opacity-100';
  }

  function wtCircleStroke(): string {
    if (includeWorkingTree) return 'var(--fg-strong)';
    if (wtCount > 0) return 'var(--warning)';
    return 'var(--fg-subtle)';
  }

  function wtCheckboxClass(): string {
    if (wtCount === 0) return 'border-line/50 bg-surface/35 opacity-45';
    if (includeWorkingTree) return 'border-primary-bg bg-primary-bg text-primary-fg';
    return 'border-line-strong bg-surface/80 text-transparent group-hover:border-fg-strong/70';
  }

  function wtCountBadgeClass(isOpen: boolean): string {
    if (isOpen) return 'border-warning bg-warning-soft text-warning';
    return 'border-warning/45 bg-warning-soft text-warning hover:border-warning';
  }

  function presetButtonClass(active: boolean, tone: 'neutral' | 'success'): string {
    if (active && tone === 'success') return 'border-success/60 bg-success-soft text-success';
    if (active) return 'border-fg-strong/70 bg-surface-2 text-fg-strong';
    return 'border-line bg-surface text-muted hover:border-line-strong hover:text-fg-strong';
  }

  function formatCheckpointStamp(iso?: string): string {
    if (!iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    const hh = String(d.getHours()).padStart(2, '0');
    const mm = String(d.getMinutes()).padStart(2, '0');
    const dd = String(d.getDate()).padStart(2, '0');
    const mo = String(d.getMonth() + 1).padStart(2, '0');
    const now = new Date();
    const isToday =
      d.getFullYear() === now.getFullYear() &&
      d.getMonth() === now.getMonth() &&
      d.getDate() === now.getDate();
    if (isToday) return `${hh}:${mm}`;
    return `${dd}/${mo} ${hh}:${mm}`;
  }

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

  // Keep a previously chosen / repo-specific base (e.g. a team branch) visible even if it is not a generic preset.
  const baseRefOptions = $derived.by<SelectOption[]>(() => {
    const extra = [baseRef.trim(), (graph?.baseRef ?? '').trim()].filter(
      (v, i, arr) => v && arr.indexOf(v) === i && !BASE_REF_OPTIONS.some((o) => o.value === v),
    );
    return [...BASE_REF_OPTIONS, ...extra.map((v) => ({ value: v, label: v }))];
  });
</script>

<svelte:window onpointerup={endDragPick} onpointercancel={endDragPick} />

<div class="flex min-h-0 flex-1 flex-col gap-2">
  <!-- Top control bar: Live sync badge + Base ref selector + Refresh -->
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-2">
      <span
        class="inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[10px] font-semibold transition-colors {justSynced
          ? 'border-success/60 bg-success-soft text-success'
          : 'border-success/35 bg-success-soft/60 text-success'}"
        title="Tự động đồng bộ khi commit, đổi nhánh hoặc sửa file trong IDE"
      >
        <span class="size-1.5 rounded-full bg-success"></span>
        {justSynced ? 'Vừa đồng bộ IDE' : 'Live IDE'}
      </span>
      {#if graph?.baseRef}
        <span class="text-[10.5px] text-subtle" title={`Merge-base SHA: ${graph.baseSha}`}>
          Gốc: <code class="font-mono text-muted">{graph.baseRef}</code>
        </span>
      {/if}
    </div>

    <div class="flex items-center gap-1.5">
      <Select
        inputSize="xs"
        mono
        align="right"
        minMenuWidth={160}
        class="w-[144px]"
        ariaLabel="Nhánh gốc so sánh"
        options={baseRefOptions}
        value={baseRef}
        onvaluechange={(val) => onBaseRefChange(val)}
      />
      <button
        type="button"
        onclick={onRefresh}
        disabled={loading}
        title="Làm mới cây Git ngay"
        class="inline-flex size-6.5 items-center justify-center rounded-md border border-line bg-bg text-muted transition-colors hover:border-line-strong hover:bg-surface-2 hover:text-fg-strong disabled:opacity-50"
      >
        <RefreshCw size={11.5} class={loading ? 'animate-spin' : ''} />
      </button>
    </div>
  </div>

  <!-- Quick pick preset pills -->
  <div class="flex shrink-0 flex-wrap items-center gap-1.5">
    {#if lastPackedIdx >= 0}
      <button
        type="button"
        onclick={() => pickPreset('since-last-pack')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {presetButtonClass(
          autoFollow === 'since-last-pack',
          'success',
        )}"
        title="Chỉ chọn các commit mới kể từ lần đóng gói VDI gần nhất trên nhánh này"
      >
        <Sparkles size={10} /> Mới từ lần trước ({sinceLastPackCommits.length}{wtCount > 0 ? ' + chưa commit' : ''})
      </button>
    {/if}
    {#if branchCommits.length > 0}
      <button
        type="button"
        onclick={() => pickPreset('branch')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {presetButtonClass(
          autoFollow === 'branch',
          'neutral',
        )}"
      >
        Cả nhánh ({branchCommits.length}{wtCount > 0 ? ' + chưa commit' : ''})
      </button>
    {/if}
    {#if showOutgoingPill}
      <button
        type="button"
        onclick={() => pickPreset('outgoing')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {presetButtonClass(
          autoFollow === 'outgoing',
          'neutral',
        )}"
      >
        Chưa push ({outgoingCommits.length}{wtCount > 0 ? ' + chưa commit' : ''})
      </button>
    {/if}
    {#if commits.length > 0}
      <button
        type="button"
        onclick={() => pickPreset('head')}
        class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors {presetButtonClass(
          autoFollow === 'head',
          'neutral',
        )}"
      >
        HEAD (1)
      </button>
    {/if}
  </div>

  <!-- Full-height Flat Matte Vector SVG Commit Graph -->
  <div class="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[8px] border border-line bg-bg">
    {#if error && !graph}
      <div class="p-3">
        <ErrorBanner compact {error} area="Cây Git VDI" onretry={onRefresh} />
      </div>
    {:else if loading && !graph}
      <div class="flex flex-1 items-center justify-center gap-2 px-3 py-8 text-[11.5px] text-muted">
        <RefreshCw size={13} class="animate-spin text-fg-strong" /> Đang đọc cây commit…
      </div>
    {:else if !graph || commits.length === 0}
      <div class="flex flex-1 items-center justify-center px-3 py-8 text-center text-[11.5px] text-muted">
        Chưa có commit nào trong repository.
      </div>
    {:else}
      <!-- Bulk Select-All / Select-None Sticky Header -->
      <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line bg-surface px-2.5 py-1.5 select-none">
        <button
          type="button"
          onclick={toggleBulkAll}
          aria-checked={bulkAriaChecked}
          role="checkbox"
          class="group flex min-w-0 items-center gap-2 text-left"
          title={bulkState === 'all'
            ? 'Bỏ chọn tất cả commit'
            : `Chọn toàn bộ ${bulkTargetCommits.length} commit của nhánh`}
        >
          <span class="flex shrink-0 items-center justify-center" style={`width: ${railWidth}px`}>
            <GitBranch size={12} class="text-fg-strong" />
          </span>
          <span
            class="flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors {bulkState !==
            'none'
              ? 'border-primary-bg bg-primary-bg text-primary-fg'
              : 'border-line-strong bg-bg text-transparent group-hover:border-fg-strong'}"
          >
            {#if bulkState === 'all'}
              <Check size={10.5} strokeWidth={3} />
            {:else if bulkState === 'partial'}
              <Minus size={10.5} strokeWidth={3} />
            {/if}
          </span>
          <span class="truncate text-[11.5px] font-semibold text-fg-strong">
            {#if bulkState === 'all'}
              Đã chọn tất cả ({selectedShas.length}{includeWorkingTree ? ' + chưa commit' : ''})
            {:else if bulkState === 'partial'}
              Đã chọn {selectedShas.length}/{bulkTargetCommits.length} commit{includeWorkingTree ? ' + chưa commit' : ''}
            {:else}
              Chọn tất cả ({bulkTargetCommits.length} commit{wtCount > 0 ? ' + chưa commit' : ''})
            {/if}
          </span>
        </button>

        {#if selectedShas.length > 0 || includeWorkingTree}
          <button
            type="button"
            onclick={() => pickPreset('manual')}
            class="shrink-0 rounded-full border border-line bg-bg px-2 py-0.5 text-[10px] font-medium text-muted transition-colors hover:border-danger/50 hover:text-danger"
          >
            Bỏ chọn hết
          </button>
        {/if}
      </div>

      <!-- Single Scroll Container for Graph Rows -->
      <div class="min-h-0 flex-1 overflow-y-auto py-1">
        <!-- Row 0: Working Tree -->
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
            ? 'bg-surface-2/85'
            : 'hover:bg-surface-2/55'}"
          title={wtCount > 0
            ? 'Bấm để chọn/bỏ chọn các file chưa commit (Working Tree)'
            : 'Working tree sạch'}
        >
          <!-- Vector SVG Rail for Working Tree -->
          <span class="relative flex h-7 shrink-0 items-center justify-center" style={`width: ${railWidth}px`}>
            <svg class="pointer-events-none absolute inset-0 h-full w-full" aria-hidden="true">
              <line
                x1={laneX(topLane)}
                y1="14"
                x2={laneX(topLane)}
                y2="100%"
                stroke={wtCount > 0 ? 'var(--fg-strong)' : 'var(--line-strong)'}
                stroke-width="2"
                stroke-opacity={wtCount > 0 ? 0.85 : 0.7}
              />
              <circle
                cx={laneX(topLane)}
                cy="14"
                r="5.25"
                fill="var(--bg)"
                stroke={wtCircleStroke()}
                stroke-width="1.75"
                stroke-dasharray="2.5 2"
              />
            </svg>
          </span>

          <span
            class="flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors {wtCheckboxClass()}"
          >
            {#if wtCount > 0 && includeWorkingTree}
              <Check size={10.5} strokeWidth={3} />
            {/if}
          </span>

          <span class="min-w-0 flex-1 truncate text-[12px] font-medium {wtCount > 0 ? 'text-fg-strong' : 'text-muted'}">
            {wtCount > 0 ? 'Thay đổi chưa commit (Working Tree)' : 'Working Tree sạch'}
            <span class="ml-1.5 font-mono text-[10.5px] font-normal text-subtle">{graph.currentBranch}</span>
          </span>

          {#if wtCount > 0}
            <button
              type="button"
              onclick={(e) => toggleExpand('__wt__', e)}
              class="inline-flex h-5 shrink-0 items-center gap-0.5 rounded-full border px-1.5 text-[10px] font-semibold transition-colors {wtCountBadgeClass(
                Boolean(expandedKeys['__wt__']),
              )}"
              title="Xem các file chưa commit"
            >
              {wtCount} file
              {#if expandedKeys['__wt__']}
                <ChevronDown size={10} />
              {:else}
                <ChevronRight size={10} />
              {/if}
            </button>
          {/if}
        </div>

        <!-- Expanded Working Tree file list -->
        {#if wtCount > 0 && expandedKeys['__wt__']}
          <div class="relative flex px-2.5">
            <span class="relative shrink-0" style={`width: ${railWidth}px`}>
              <svg class="pointer-events-none absolute inset-0 h-full w-full" aria-hidden="true">
                <line
                  x1={laneX(topLane)}
                  y1="0"
                  x2={laneX(topLane)}
                  y2="100%"
                  stroke="var(--fg-strong)"
                  stroke-width="2"
                  stroke-opacity="0.7"
                />
              </svg>
            </span>
            <div class="my-1 ml-2 flex-1 rounded-[6px] border border-line bg-surface px-2.5 py-1.5">
              {#each wt.files as f (f.path)}
                <div class="flex items-center gap-1.5 py-0.5 font-mono text-[10.5px]">
                  <span class="inline-flex w-4.5 shrink-0 justify-center rounded border text-[9px] font-bold {statusBadgeClass(f.status)}">
                    {f.status}
                  </span>
                  <span class="min-w-0 flex-1 truncate text-fg" title={f.path}>{f.path}</span>
                  {#if typeof f.sizeBytes === 'number' && f.sizeBytes > 0}
                    <span class="shrink-0 text-[9.5px] text-success tabular-nums">{formatKb(f.sizeBytes)}</span>
                  {/if}
                </div>
              {/each}
            </div>
          </div>
        {/if}

        <!-- Calm up-to-date banner when HEAD equals last packed checkpoint and Working Tree is clean -->
        {#if isUpToDate}
          <div class="flex items-center gap-2 px-2.5 py-1.5 select-none">
            <span class="relative flex h-6 shrink-0 items-center justify-center" style={`width: ${railWidth}px`}>
              <svg class="pointer-events-none absolute inset-0 h-full w-full" aria-hidden="true">
                <line
                  x1={laneX(layout.rows[0]?.lane ?? 0)}
                  y1="0"
                  x2={laneX(layout.rows[0]?.lane ?? 0)}
                  y2="100%"
                  stroke="var(--success)"
                  stroke-width="2"
                  stroke-opacity="0.65"
                />
              </svg>
            </span>
            <div class="flex min-w-0 flex-1 items-center justify-between gap-2 rounded-[6px] border border-success/35 bg-success-soft/60 px-2.5 py-1.5">
              <span class="truncate text-[11px] font-medium text-success">
                Nhánh này đã khớp với lần đóng gói VDI gần nhất
                {#if formatCheckpointStamp(graph.lastPackedAt)}
                  ({formatCheckpointStamp(graph.lastPackedAt)})
                {/if}
              </span>
              {#if branchCommits.length > 0}
                <button
                  type="button"
                  onclick={() => pickPreset('branch')}
                  class="shrink-0 rounded-[4px] border border-success/45 bg-bg px-2 py-0.5 text-[10.5px] font-medium text-fg-strong transition-colors hover:border-success"
                >
                  Chọn lại cả nhánh
                </button>
              {/if}
            </div>
          </div>
        {/if}

        <!-- Commit Rows -->
        {#each commits as c, idx (c.sha)}
          {@const rowMeta = layout.rows[idx]}
          {@const isSelected = selectedSet.has(c.sha)}
          {@const isExpanded = Boolean(expandedKeys[c.sha])}
          {@const isLast = idx === commits.length - 1}
          {@const myX = laneX(rowMeta.lane)}
          {@const railStyle = zoneRailColor(rowMeta.zone)}
          {@const nextZone = !isLast ? layout.rows[idx + 1].zone : rowMeta.zone}
          {@const nextRailStyle = zoneRailColor(nextZone)}

          <!-- Fork Bézier Curve / Base Branch Divider -->
          {#if rowMeta.showBaseDividerAbove}
            <div class="flex h-[26px] items-center gap-2 px-2.5 select-none">
              <span class="relative h-full shrink-0" style={`width: ${railWidth}px`}>
                <svg class="pointer-events-none block h-full w-full" aria-hidden="true">
                  {#if rowMeta.isForkCurveRow}
                    <path
                      d={`M ${branchLaneX} 0 C ${branchLaneX} 13, ${baseLaneX} 13, ${baseLaneX} 26`}
                      fill="none"
                      stroke="var(--line-strong)"
                      stroke-width="2"
                    />
                  {:else}
                    <line
                      x1={baseLaneX}
                      y1="0"
                      x2={baseLaneX}
                      y2="26"
                      stroke="var(--line)"
                      stroke-width="2"
                    />
                  {/if}
                </svg>
              </span>
              <div class="h-px flex-1 bg-line"></div>
              <span class="inline-flex items-center gap-1 rounded-full border border-line bg-surface px-2 py-0.5 font-mono text-[9.5px] font-medium text-subtle">
                <GitBranch size={9} /> Nhánh gốc: {graph.baseRef || c.shortSha}
              </span>
              <div class="h-px flex-1 bg-line"></div>
            </div>
          {/if}

          <!-- Green Horizontal VDI Checkpoint Divider (splits unpacked above from already-packed below) -->
          {#if rowMeta.showCheckpointDividerAbove}
            <div class="flex h-[24px] items-center gap-2 px-2.5 select-none">
              <span class="relative h-full shrink-0" style={`width: ${railWidth}px`}>
                <svg class="pointer-events-none block h-full w-full" aria-hidden="true">
                  <line
                    x1={myX}
                    y1="0"
                    x2={myX}
                    y2="24"
                    stroke="var(--success)"
                    stroke-width="2"
                    stroke-opacity="0.75"
                  />
                </svg>
              </span>
              <div class="h-px flex-1 border-t border-dashed border-success/55"></div>
              <span class="inline-flex items-center gap-1 rounded-full border border-success/45 bg-success-soft px-2 py-0.5 text-[10px] font-semibold text-success">
                <PackageCheck size={10} />
                Đã đóng gói VDI tới đây · <code class="font-mono">{c.shortSha}</code>
                {#if formatCheckpointStamp(graph.lastPackedAt)}
                  <span class="opacity-80">· {formatCheckpointStamp(graph.lastPackedAt)}</span>
                {/if}
              </span>
              <div class="h-px flex-1 border-t border-dashed border-success/55"></div>
            </div>
          {/if}

          <!-- Commit Row -->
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
            class="group relative flex cursor-pointer items-stretch gap-2 border-b border-line/35 px-2.5 py-1.5 text-left transition-colors select-none last:border-b-0 {rowContainerClass(
              isSelected,
              rowMeta.zone,
            )}"
            title={`${c.shortSha} · ${c.subject}\nTác giả: ${c.author} (${c.relTime})\nClick: chọn/bỏ · Kéo chuột qua ô tick để chọn hàng loạt · Shift+Click: chọn cả dải`}
          >
            <!-- Vector SVG Rail Column (unbroken top-to-bottom trunk + top-aligned crisp node) -->
            <span class="relative shrink-0" style={`width: ${railWidth}px`}>
              <!-- Continuous Vertical Trunk Lines -->
              <svg class="pointer-events-none absolute inset-0 h-full w-full" aria-hidden="true">
                <line
                  x1={myX}
                  y1="0"
                  x2={myX}
                  y2="14"
                  stroke={railStyle.stroke}
                  stroke-width="2"
                  stroke-opacity={railStyle.opacity}
                />
                {#if !isLast}
                  <line
                    x1={myX}
                    y1="14"
                    x2={myX}
                    y2="100%"
                    stroke={nextRailStyle.stroke}
                    stroke-width="2"
                    stroke-opacity={nextRailStyle.opacity}
                  />
                {/if}
              </svg>

              <!-- Fixed-aspect Node Circle + Merge Arc at y=14 -->
              <svg
                width={railWidth}
                height="28"
                viewBox={`0 0 ${railWidth} 28`}
                class="pointer-events-none relative z-10 block"
                aria-hidden="true"
              >
                {#if c.isMerge}
                  <path
                    d={`M ${myX + 7} 3 C ${myX + 7} 11, ${myX} 11, ${myX} 14`}
                    fill="none"
                    stroke="var(--fg-muted)"
                    stroke-width="1.5"
                    stroke-linecap="round"
                  />
                {/if}

                {#if c.isHead}
                  <circle
                    cx={myX}
                    cy="14"
                    r="5.75"
                    fill="var(--bg)"
                    stroke="var(--fg-strong)"
                    stroke-width="2"
                  />
                  <circle cx={myX} cy="14" r="2.5" fill="var(--fg-strong)" />
                {:else if rowMeta.zone === 'unpacked'}
                  <circle
                    cx={myX}
                    cy="14"
                    r="4.25"
                    fill="var(--fg-strong)"
                    stroke="var(--bg)"
                    stroke-width="1.5"
                  />
                {:else if rowMeta.zone === 'packed'}
                  <circle
                    cx={myX}
                    cy="14"
                    r="4"
                    fill="var(--bg)"
                    stroke={c.isLastPacked ? 'var(--success)' : 'var(--line-strong)'}
                    stroke-width="2"
                  />
                {:else}
                  <circle
                    cx={myX}
                    cy="14"
                    r="3.75"
                    fill="var(--bg)"
                    stroke="var(--line-strong)"
                    stroke-width="1.75"
                  />
                {/if}
              </svg>
            </span>

            <!-- Commit pick checkbox (supports press-and-drag bulk ticking) -->
            <span
              onpointerdown={(e) => startDragPick(c, idx, e)}
              onclick={(e) => {
                if (!e.shiftKey) e.stopPropagation();
              }}
              role="presentation"
              class="mt-[4px] flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors {isSelected
                ? 'border-primary-bg bg-primary-bg text-primary-fg'
                : 'border-line-strong bg-bg text-transparent group-hover:border-fg-strong/80'}"
            >
              <Check size={10.5} strokeWidth={3} />
            </span>

            <!-- Main 2-line content: Line 1 = subject + image/file badges; Line 2 = refs + SHA + time + author -->
            <div class="flex min-w-0 flex-1 flex-col gap-1 pt-[1px]">
              <div class="flex items-start justify-between gap-2">
                <div class="flex min-w-0 flex-1 items-start gap-1.5">
                  {#if c.isMerge}
                    <GitMerge size={11.5} class="mt-0.5 shrink-0 text-muted" aria-label="Merge commit" />
                  {/if}
                  <span
                    class="line-clamp-2 min-w-0 flex-1 break-words text-[12px] leading-[1.35] {c.isHead || isSelected
                      ? 'font-semibold text-fg-strong'
                      : 'text-fg'}"
                  >
                    {c.subject}
                  </span>
                </div>

                <div class="flex shrink-0 items-center gap-1 pt-[1px]">
                  {#if rowMeta.imageCount > 0}
                    <span
                      class="inline-flex h-5 items-center gap-1 rounded-[5px] border border-success/40 bg-success-soft px-1.5 text-[10px] font-medium text-success"
                      title={`Commit có ${rowMeta.imageCount} ảnh${rowMeta.imageBytes > 0 ? ` (${formatKb(rowMeta.imageBytes)})` : ''} — giữ nguyên gốc 100% SHA-256`}
                    >
                      <ImageIcon size={10} />
                      <span class="tabular-nums">{rowMeta.imageCount}</span>
                    </span>
                  {/if}

                  <button
                    type="button"
                    onclick={(e) => toggleExpand(c.sha, e)}
                    class="inline-flex h-5 shrink-0 items-center gap-0.5 rounded-[5px] border px-1.5 font-mono text-[10px] transition-colors {isExpanded
                      ? 'border-fg-strong/60 bg-surface-2 text-fg-strong'
                      : 'border-line bg-surface text-muted hover:border-line-strong hover:text-fg-strong'}"
                    title={`Xem ${c.fileCount} file thay đổi trong commit ${c.shortSha}`}
                  >
                    <FileCode2 size={10} />
                    <span class="tabular-nums">{c.fileCount}</span>
                  </button>
                </div>
              </div>

              <!-- Line 2: Branch/tag pills + short SHA + time + author + quick "↑ Đến HEAD" -->
              <div class="flex flex-wrap items-center gap-x-1.5 gap-y-1 text-[10px] text-subtle">
                {#each c.refs.slice(0, 3) as r (r.name)}
                  {#if r.kind === 'head'}
                    <span
                      class="inline-flex max-w-[190px] items-center gap-1 rounded-full bg-primary-bg px-2 py-0.2 font-mono text-[9.5px] font-semibold text-primary-fg"
                      title={r.name}
                    >
                      <Target size={9.5} class="shrink-0" />
                      <span class="truncate">{r.name}</span>
                    </span>
                  {:else if r.kind === 'remote'}
                    <span
                      class="inline-flex max-w-[165px] items-center rounded-full border border-line-strong bg-surface-2 px-1.5 py-0.2 font-mono text-[9.5px] font-medium text-fg"
                      title={r.name}
                    >
                      <span class="truncate">{r.name}</span>
                    </span>
                  {:else}
                    <span
                      class="inline-flex max-w-[140px] items-center rounded-full border border-line bg-surface px-1.5 py-0.2 font-mono text-[9.5px] text-muted"
                      title={r.name}
                    >
                      <span class="truncate">{r.name}</span>
                    </span>
                  {/if}
                {/each}

                {#if c.isLastPacked && !rowMeta.showCheckpointDividerAbove}
                  <span
                    class="inline-flex items-center gap-0.5 rounded-full border border-success/40 bg-success-soft px-1.5 py-0.2 text-[9.5px] font-semibold text-success"
                    title="Mốc đã đóng gói VDI gần nhất"
                  >
                    <PackageCheck size={9.5} /> Đã gói
                  </span>
                {/if}

                <span class="font-mono text-subtle">{c.shortSha}</span>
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
                    class="ml-auto inline-flex items-center gap-0.5 rounded-full border border-transparent px-1.5 py-0.2 text-[9.5px] font-medium text-fg opacity-0 transition-opacity group-hover:opacity-100 hover:border-line-strong hover:bg-surface-2 focus:opacity-100"
                    title={`Chọn nhanh toàn bộ ${idx + 1} commit từ ${c.shortSha} lên đến HEAD`}
                  >
                    <ArrowUpToLine size={9.5} /> Đến HEAD ({idx + 1})
                  </button>
                {/if}
              </div>
            </div>
          </div>

          <!-- Inline expandable changed files drawer (keeps vertical SVG rail unbroken!) -->
          {#if isExpanded}
            <div class="relative flex px-2.5">
              <span class="relative shrink-0" style={`width: ${railWidth}px`}>
                {#if !isLast}
                  <svg class="pointer-events-none absolute inset-0 h-full w-full" aria-hidden="true">
                    <line
                      x1={myX}
                      y1="0"
                      x2={myX}
                      y2="100%"
                      stroke={nextRailStyle.stroke}
                      stroke-width="2"
                      stroke-opacity={nextRailStyle.opacity}
                    />
                  </svg>
                {/if}
              </span>
              <div class="my-1 ml-2 flex-1 rounded-[6px] border border-line bg-surface px-2.5 py-1.5">
                <div class="mb-1 text-[10.5px] font-medium text-fg-strong break-words">{c.subject}</div>
                {#if c.files.length === 0}
                  <div class="text-[10.5px] text-subtle">Không có thay đổi file.</div>
                {:else}
                  <div class="max-h-[160px] overflow-y-auto">
                    {#each c.files as f (`${c.sha}:${f.path}`)}
                      <div class="flex items-center gap-1.5 py-0.5 font-mono text-[10.5px]">
                        <span
                          class="inline-flex w-4.5 shrink-0 justify-center rounded border text-[9px] font-bold {statusBadgeClass(
                            f.status,
                          )}"
                        >
                          {f.status}
                        </span>
                        <span class="min-w-0 flex-1 truncate text-fg" title={f.path}>{f.path}</span>
                        {#if typeof f.sizeBytes === 'number' && f.sizeBytes > 0}
                          <span class="shrink-0 text-[9.5px] text-success tabular-nums">{formatKb(f.sizeBytes)}</span>
                        {/if}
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
              class="rounded-full border border-line bg-surface px-3 py-1 text-[10.5px] font-medium text-muted transition-colors hover:border-line-strong hover:text-fg-strong disabled:opacity-50"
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
    class="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[8px] border px-2.5 py-1.5 text-[11px] {selectionInfo.empty
      ? 'border-warning/35 bg-warning-soft/50 text-warning'
      : 'border-line bg-surface text-fg-strong'}"
  >
    <span class="flex min-w-0 items-center gap-1.5">
      <GitCommitHorizontal size={13} class="shrink-0 text-fg-strong" />
      <span class="truncate font-medium" title={selectionInfo.label}>{selectionInfo.label}</span>
    </span>
    <div class="flex shrink-0 items-center gap-2 text-[10px] text-subtle">
      {#if !selectionInfo.empty && selectionInfo.fileCount > 0}
        <span class="rounded-full border border-line bg-bg px-1.5 py-0.2 font-mono font-medium text-fg tabular-nums">
          ~{selectionInfo.fileCount} file
        </span>
      {/if}
      <span class="hidden sm:inline">Kéo ô tick / Shift+Click</span>
    </div>
  </div>
</div>
