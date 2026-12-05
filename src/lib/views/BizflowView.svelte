<script lang="ts">
  import {
    AlertTriangle,
    BookOpenCheck,
    Copy,
    FileDown,
    FileText,
    FolderOpen,
    GitBranch,
    ListChecks,
    Network,
    RefreshCw,
    Rows3,
    ShieldAlert,
    Sparkles,
    Workflow,
  } from '@lucide/svelte';
  import { untrack } from 'svelte';
  import { api } from '../api';
  import {
    buildMarkdown,
    indexFlow,
    STATUS_META,
    STATUS_ORDER,
    type BizFlow,
    type BizflowResponse,
    type BizSelection,
    type BizSelectionKind,
    type BizStatus,
  } from '../bizflow';
  import ApiErrorMap from '../components/bizflow/ApiErrorMap.svelte';
  import DetailPanel from '../components/bizflow/DetailPanel.svelte';
  import GapList from '../components/bizflow/GapList.svelte';
  import JourneyGraph from '../components/bizflow/JourneyGraph.svelte';
  import RuleMatrix from '../components/bizflow/RuleMatrix.svelte';
  import SwimlaneView from '../components/bizflow/SwimlaneView.svelte';
  import Button from '../components/ui/Button.svelte';
  import EmptyState from '../components/ui/EmptyState.svelte';
  import Skeleton from '../components/ui/Skeleton.svelte';
  import Textarea from '../components/ui/Textarea.svelte';
  import { copyText, pickFiles } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import type { Task } from '../types';
  import { formatDateTime } from '../utils';

  let { task }: { task: Task } = $props();

  type ViewId = 'journey' | 'swimlane' | 'rules' | 'errors' | 'gaps';

  let resp = $state<BizflowResponse | null>(null);
  let loading = $state(true);
  let busy = $state<'' | 'parse' | 'map' | 'export' | 'save'>('');
  let loadError = $state('');
  let view = $state<ViewId>('journey');
  let selected = $state<BizSelection | null>(null);
  let ucId = $state('');
  let showNote = $state(false);
  let extraNote = $state('');

  const flow = $derived<BizFlow | null>(resp?.flow ?? null);
  const validation = $derived(resp?.validation ?? null);
  const index = $derived(flow ? indexFlow(flow) : new Map());
  const running = $derived(task.status === 'running');
  const stats = $derived(flow?.meta?.stats);
  const repo = $derived(flow?.feature.repo);

  async function load(silent = false): Promise<void> {
    if (!silent) loading = true;
    loadError = '';
    try {
      resp = await api<BizflowResponse>(`/api/tasks/${task.id}/bizflow`);
      if (flow && !flow.useCases.some((u) => u.id === ucId)) ucId = flow.useCases[0]?.id ?? '';
    } catch (err) {
      loadError = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  // Reload when the task changes or the backend bumps `bizflowUpdatedAt` (parse / AI map / save).
  $effect(() => {
    void task.id;
    void task.bizflowUpdatedAt;
    untrack(() => void load(resp !== null));
  });

  async function parse(keepMapping = true): Promise<void> {
    busy = 'parse';
    try {
      resp = await api<BizflowResponse>(`/api/tasks/${task.id}/bizflow-parse`, { method: 'POST', body: { keepMapping } });
      const n = resp.flow?.useCases.length ?? 0;
      toasts.success(`Đã tách ${n} use case từ TLNV${keepMapping && resp.flow?.meta?.mappedAt ? ' (giữ nguyên phần đã map code)' : ''}`);
      if (resp.flow && !resp.flow.useCases.some((u) => u.id === ucId)) ucId = resp.flow.useCases[0]?.id ?? '';
    } catch (err) {
      toasts.error(err instanceof Error ? err.message : String(err));
    } finally {
      busy = '';
    }
  }

  async function mapCode(): Promise<void> {
    if (!task.repoPath) {
      toasts.error('Feature chưa chọn Repo. Hãy chọn Repo ở thanh Config trước khi AI map code.');
      return;
    }
    busy = 'map';
    const ok = await tasks.runBizflowMap(extraNote);
    busy = '';
    if (ok) toasts.show('AI đang map TLNV ↔ code. Kết quả tự nạp lại khi phiên Antigravity kết thúc.', 'neutral', 3200);
  }

  async function copyPrompt(): Promise<void> {
    try {
      const res = await api<{ prompt: string }>(`/api/tasks/${task.id}/bizflow-preview-prompt`, {
        method: 'POST',
        body: { extraNote },
      });
      await copyText(res.prompt);
      toasts.success('Đã copy prompt AI map code (có thể dán vào Antigravity IDE)');
      if (!flow) void load(true);
    } catch (err) {
      toasts.error(err instanceof Error ? err.message : String(err));
    }
  }

  async function exportMarkdown(): Promise<void> {
    if (!flow) return;
    busy = 'export';
    try {
      const markdown = buildMarkdown(flow);
      const res = await api<{ path: string }>(`/api/tasks/${task.id}/bizflow-export`, { method: 'POST', body: { markdown } });
      await copyText(markdown);
      toasts.success(`Đã xuất ${res.path.split(/[\\/]/).pop()} và copy Markdown (kèm Mermaid)`);
      void tasks.openPath(res.path, true);
    } catch (err) {
      toasts.error(err instanceof Error ? err.message : String(err));
    } finally {
      busy = '';
    }
  }

  async function openFolder(): Promise<void> {
    if (resp?.path) await tasks.openPath(resp.exists ? resp.path : resp.path.replace(/[\\/]bizflow\.json$/, ''), resp.exists);
  }

  async function openCode(ref: string): Promise<void> {
    try {
      const res = await api<{ editor: string }>(`/api/tasks/${task.id}/bizflow-open`, {
        method: 'POST',
        body: { ref, featureRoot: flow?.feature.repo?.root ?? '' },
      });
      toasts.show(`Đã mở ${ref.split('/').pop()} (${res.editor})`, 'neutral', 1800, { silentLog: true });
    } catch (err) {
      toasts.error(err instanceof Error ? err.message : String(err));
    }
  }

  async function copy(text: string): Promise<void> {
    await copyText(text);
    toasts.show('Đã copy', 'neutral', 1200, { silentLog: true });
  }

  async function changeStatus(sel: BizSelection, status: BizStatus): Promise<void> {
    if (!flow) return;
    const next = structuredClone($state.snapshot(flow)) as BizFlow;
    const entry = indexFlow(next).get(sel.id);
    if (!entry) return;
    if (entry.kind === 'rule') {
      const r = entry.item as { impl?: { status?: BizStatus } };
      r.impl = { ...(r.impl ?? {}), status };
    } else {
      (entry.item as { status?: BizStatus }).status = status;
    }
    busy = 'save';
    try {
      resp = await api<BizflowResponse>(`/api/tasks/${task.id}/bizflow`, { method: 'PUT', body: { flow: next } });
    } catch (err) {
      toasts.error(err instanceof Error ? err.message : String(err));
    } finally {
      busy = '';
    }
  }

  function select(sel: BizSelection): void {
    selected = sel;
    const e = index.get(sel.id);
    if (e?.uc && view === 'swimlane') ucId = e.uc.id;
  }

  function resolveKind(id: string): BizSelectionKind | null {
    return (index.get(id)?.kind as BizSelectionKind | undefined) ?? null;
  }

  async function attachTlnv(): Promise<void> {
    const paths = await pickFiles({ filters: [{ name: 'TLNV', extensions: ['md', 'markdown', 'txt', 'docx'] }] });
    if (paths.length === 0) return;
    const ok = await tasks.addLocalDocPaths('tlnv', paths);
    if (ok) await parse(false);
  }

  const views = $derived([
    { id: 'journey' as const, label: 'Luồng màn hình', icon: Network, badge: flow?.states.length || flow?.useCases.length || 0 },
    { id: 'swimlane' as const, label: 'Swimlane UC', icon: Rows3, badge: flow?.useCases.length ?? 0 },
    { id: 'rules' as const, label: 'Quy tắc', icon: ListChecks, badge: flow?.rules.length ?? 0 },
    { id: 'errors' as const, label: 'API & lỗi', icon: ShieldAlert, badge: flow?.apis.length ?? 0 },
    { id: 'gaps' as const, label: 'Gap', icon: AlertTriangle, badge: flow?.gaps.length ?? 0 },
  ]);
</script>

<div class="flex h-full min-h-0 flex-col gap-3">
  <!-- Hero -->
  <div class="clay-card-hero flex shrink-0 flex-wrap items-center justify-between gap-3 px-4.5 py-3">
    <div class="flex min-w-0 items-center gap-3">
      <span class="glass-orb-active flex size-10 shrink-0 items-center justify-center rounded-full">
        <Workflow size={18} aria-hidden="true" />
      </span>
      <div class="min-w-0">
        <h2 class="truncate text-[15px] font-semibold tracking-tight text-fg-strong">
          Sơ đồ nghiệp vụ{flow?.feature.name ? ` — ${flow.feature.name}` : ''}
        </h2>
        <p class="flex flex-wrap items-center gap-x-2 text-[11.5px] text-muted">
          {#if flow?.feature.doc?.title}
            <span class="inline-flex items-center gap-1"><FileText size={11} /> {flow.feature.doc.title}</span>
          {:else}
            <span>TLNV → luồng màn hình, swimlane, rule, API/lỗi &amp; gap so với code</span>
          {/if}
          {#if repo?.branch}
            <span class="inline-flex items-center gap-1 font-mono text-[10.5px]">
              <GitBranch size={11} class="text-orchid" />{repo.branch}{repo.commit ? `@${repo.commit}` : ''}
            </span>
          {/if}
          {#if flow?.meta?.mappedAt}
            <span class="text-[10.5px] text-success">AI map: {formatDateTime(flow.meta.mappedAt)}</span>
          {:else if flow}
            <span class="text-[10.5px] text-warning">Chưa map code</span>
          {/if}
        </p>
      </div>
    </div>
    <div class="flex flex-wrap items-center gap-1.5">
      {#if stats?.byStatus}
        {#each STATUS_ORDER.filter((s) => stats.byStatus?.[s]) as s (s)}
          <span
            class="rounded-full border px-2 py-0.5 text-[10.5px] font-semibold tabular-nums"
            style={`color:${STATUS_META[s].color}; border-color: color-mix(in srgb, ${STATUS_META[s].color} 40%, transparent)`}
            title="Số use case">{STATUS_META[s].label} {stats.byStatus?.[s]}</span
          >
        {/each}
      {/if}
      {#if validation}
        <span
          class="rounded-full border px-2 py-0.5 text-[10.5px] font-semibold {validation.errors > 0
            ? 'border-danger/40 text-danger'
            : validation.warnings > 0
              ? 'border-warning/40 text-warning'
              : 'border-success/40 text-success'}"
          title={`${validation.checkedRefs} tham chiếu code đã kiểm tra`}
        >
          {validation.errors > 0 ? `${validation.errors} lỗi ref` : validation.warnings > 0 ? `${validation.warnings} cảnh báo` : 'Ref hợp lệ'}
        </span>
      {/if}
    </div>
  </div>

  {#if loading}
    <div class="flex flex-col gap-2"><Skeleton class="h-10" /><Skeleton class="h-64" /></div>
  {:else if loadError}
    <EmptyState icon={AlertTriangle} title="Không đọc được sơ đồ nghiệp vụ" description={loadError}>
      <Button icon={RefreshCw} onclick={() => load()}>Thử lại</Button>
    </EmptyState>
  {:else if !flow}
    <EmptyState
      icon={Workflow}
      title={task.tlnvFiles.length === 0 ? 'Chưa có TLNV cho Feature này' : 'Chưa phân tích TLNV'}
      description={task.tlnvFiles.length === 0
        ? 'Gắn file TLNV (.md / .docx). Kounter tách từng UC, bước, nhánh ngoại lệ, quy tắc và màn hình thành sơ đồ, sau đó AI đối chiếu với code nhánh hiện tại.'
        : `Có ${task.tlnvFiles.length} file TLNV. Bấm Phân tích để dựng khung sơ đồ (không tốn AI), sau đó AI map code.`}
    >
      <div class="flex flex-wrap justify-center gap-2">
        {#if task.tlnvFiles.length === 0}
          <Button variant="primary" icon={FileText} onclick={attachTlnv}>Chọn file TLNV</Button>
        {:else}
          <Button variant="primary" icon={BookOpenCheck} loading={busy === 'parse'} onclick={() => parse(false)}>Phân tích TLNV</Button>
        {/if}
      </div>
    </EmptyState>
  {:else}
    <!-- Toolbar -->
    <div class="flex shrink-0 flex-wrap items-center gap-1.5">
      <div class="inline-flex rounded-[10px] border border-line bg-surface-2/80 p-0.5 text-[11.5px]">
        {#each views as v (v.id)}
          <button
            type="button"
            onclick={() => (view = v.id)}
            class="inline-flex items-center gap-1.5 rounded-[8px] px-2.5 py-1 font-medium transition-colors {view === v.id
              ? 'bg-accent text-white shadow-xs'
              : 'text-muted hover:text-fg-strong'}"
          >
            <v.icon size={12} />
            {v.label}
            {#if v.badge}<span class="rounded-full bg-black/15 px-1.5 text-[9.5px] tabular-nums">{v.badge}</span>{/if}
          </button>
        {/each}
      </div>
      <div class="ml-auto flex flex-wrap items-center gap-1.5">
        <Button size="sm" icon={RefreshCw} loading={busy === 'parse'} disabled={running} onclick={() => parse(true)} title="Tách lại TLNV, giữ phần đã map code">
          Phân tích lại
        </Button>
        <Button size="sm" variant="primary" icon={Sparkles} loading={busy === 'map' || running} disabled={running} onclick={mapCode}>
          {running ? 'AI đang chạy…' : 'AI map code'}
        </Button>
        <Button size="sm" variant="ghost" icon={Copy} onclick={copyPrompt} title="Copy prompt AI để chạy ở IDE">Prompt</Button>
        <Button size="sm" variant="ghost" icon={FileDown} loading={busy === 'export'} onclick={exportMarkdown} title="Xuất Markdown + Mermaid">MD</Button>
        <Button size="sm" variant="ghost" icon={FolderOpen} onclick={openFolder} title="Mở bizflow.json">JSON</Button>
        <button type="button" class="text-[11px] text-muted underline-offset-2 hover:text-fg-strong hover:underline" onclick={() => (showNote = !showNote)}>
          {showNote ? 'Ẩn ghi chú' : '+ Ghi chú cho AI'}
        </button>
      </div>
    </div>
    {#if showNote}
      <Textarea rows={2} bind:value={extraNote} placeholder="VD: Feature nằm ở src/app/features/subscription-package; bỏ qua UC push tin (BE)…" />
    {/if}

    <div class="grid min-h-0 flex-1 grid-cols-1 gap-3 min-[1180px]:grid-cols-[minmax(0,1fr)_330px]">
      <div class="min-h-[420px] min-w-0">
        {#if view === 'journey'}
          <JourneyGraph {flow} {selected} onselect={select} />
        {:else if view === 'swimlane'}
          <SwimlaneView {flow} ucId={ucId || flow.useCases[0]?.id || ''} {selected} onselect={select} onucchange={(id) => (ucId = id)} />
        {:else if view === 'rules'}
          <RuleMatrix {flow} {selected} onselect={select} />
        {:else if view === 'errors'}
          <ApiErrorMap {flow} {selected} onselect={select} />
        {:else}
          <GapList {flow} {validation} {selected} onselect={select} {resolveKind} />
        {/if}
      </div>
      <DetailPanel
        {flow}
        {selected}
        onselect={select}
        onclose={() => (selected = null)}
        onopencode={openCode}
        oncopy={copy}
        onstatuschange={changeStatus}
      />
    </div>
  {/if}
</div>
