<script lang="ts">
  import {
    AlertTriangle,
    Copy,
    FileCode2,
    FolderSearch,
    GitBranch,
    GitCommitHorizontal,
    History,
    PackageOpen,
    RefreshCw,
    RotateCcw,
    SlidersHorizontal,
    Terminal,
    Trash2,
    Zap,
  } from '@lucide/svelte';
  import { onMount, untrack } from 'svelte';
  import { api } from '../api';
  import VdiGitGraph, { type AutoFollowMode } from '../components/VdiGitGraph.svelte';
  import VdiResult from '../components/VdiResult.svelte';
  import Button from '../components/ui/Button.svelte';
  import Card from '../components/ui/Card.svelte';
  import CodeViewer from '../components/ui/CodeViewer.svelte';
  import EmptyState from '../components/ui/EmptyState.svelte';
  import Field from '../components/ui/Field.svelte';
  import FileRow from '../components/ui/FileRow.svelte';
  import IconButton from '../components/ui/IconButton.svelte';
  import Input from '../components/ui/Input.svelte';
  import Skeleton from '../components/ui/Skeleton.svelte';
  import Textarea from '../components/ui/Textarea.svelte';
  import Toggle from '../components/ui/Toggle.svelte';
  import { copyText } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    GitGraphResponse,
    Task,
    VdiContentResponse,
    VdiFile,
    VdiHistoryEntry,
    VdiOutput,
    VdiPackResult,
    VdiPreflightInfo,
    VdiScope,
  } from '../types';
  import { errMessage, formatDateTime, formatKb } from '../utils';

  let { task }: { task: Task } = $props();
  const taskId = $derived(task.id);

  const DEFAULT_CMD =
    'powershell -ExecutionPolicy Bypass -File .\\vdi-apply.ps1; if ($LASTEXITCODE -eq 0) { Remove-Item .\\vdi-apply.ps1 -Force }';

  let scope = $state<VdiScope>('commits');
  let baseRef = $state('');
  let customRange = $state('');
  let includePng = $state(false);
  let excludeDocs = $state(true);
  let extraExcludes = $state('');

  // Interactive Git Graph state
  let gitGraph = $state<GitGraphResponse | null>(null);
  let gitLoading = $state(false);
  let gitError = $state<string | null>(null);
  let gitLimit = $state(40);
  let selectedShas = $state<string[]>([]);
  let includeWorkingTree = $state(false);
  let autoFollow = $state<AutoFollowMode>('branch');
  let justSynced = $state(false);
  let syncedTimer: ReturnType<typeof setTimeout> | null = null;
  let lastGraphFingerprint = '';
  let lastGraphBranch = '';
  let graphInitialized = false;

  let packing = $state(false);
  let result = $state<VdiPackResult | null>(null);
  let packError = $state<string | null>(null);
  let elapsedMs = $state(0);

  let files = $state<VdiFile[]>([]);
  let preflight = $state<VdiPreflightInfo | null>(null);
  let history = $state<VdiHistoryEntry[]>([]);
  let filesLoading = $state(false);
  let filesError = $state<string | null>(null);
  let preview = $state<{ fileName: string; content: string; sizeBytes: number }>({
    fileName: '',
    content: '',
    sizeBytes: 0,
  });
  let cmdText = $state(DEFAULT_CMD);

  const previewMeta = $derived(
    preview.content
      ? `${formatKb(preview.sizeBytes || preview.content.length)} · ${preview.content.split(/\r?\n/).length} dòng · 7-bit ASCII`
      : '',
  );

  const canPack = $derived(
    scope === 'commits'
      ? selectedShas.length > 0 || includeWorkingTree
      : scope === 'custom'
        ? customRange.trim().length > 0
        : true,
  );

  function computeFollowSelection(
    g: GitGraphResponse,
    mode: AutoFollowMode,
  ): { shas: string[]; includeWt: boolean; nextMode: AutoFollowMode } {
    const wtDirty = !g.workingTree.clean;
    if (mode === 'outgoing') {
      const shas = g.commits.filter((c) => c.isOutgoing).map((c) => c.sha);
      return { shas, includeWt: wtDirty, nextMode: 'outgoing' };
    }
    if (mode === 'branch') {
      const shas = g.commits.filter((c) => c.inBranch).map((c) => c.sha);
      if (shas.length > 0 || wtDirty) {
        return { shas, includeWt: wtDirty, nextMode: 'branch' };
      }
      return {
        shas: g.commits[0] ? [g.commits[0].sha] : [],
        includeWt: false,
        nextMode: 'head',
      };
    }
    if (mode === 'head') {
      return { shas: g.commits[0] ? [g.commits[0].sha] : [], includeWt: false, nextMode: 'head' };
    }
    if (mode === 'since-last-pack') {
      const idx = g.commits.findIndex((c) => c.isLastPacked);
      const shas = idx > 0 ? g.commits.slice(0, idx).map((c) => c.sha) : [];
      return { shas, includeWt: wtDirty, nextMode: 'since-last-pack' };
    }
    // Manual: keep still-existing manually picked SHAs intact
    const valid = new Set(g.commits.map((c) => c.sha));
    const kept = selectedShas.filter((s) => valid.has(s));
    return { shas: kept, includeWt: includeWorkingTree && wtDirty, nextMode: 'manual' };
  }

  function pulseSynced(): void {
    justSynced = true;
    if (syncedTimer) clearTimeout(syncedTimer);
    syncedTimer = setTimeout(() => {
      justSynced = false;
    }, 2600);
  }

  async function refreshGitGraph(opts: { silent?: boolean; fromIdeEvent?: boolean; resetSelection?: boolean } = {}): Promise<void> {
    if (!opts.silent) gitLoading = true;
    gitError = null;
    try {
      const qs = new URLSearchParams();
      if (baseRef.trim()) qs.set('baseRef', baseRef.trim());
      qs.set('limit', String(gitLimit));
      const data = await api<GitGraphResponse>(`/api/tasks/${taskId}/vdi-git-graph?${qs.toString()}`);
      if (!data.ok) {
        gitError = data.error || 'Không tải được cây Git của repo.';
        return;
      }

      const prevBranch = lastGraphBranch;
      const prevFp = lastGraphFingerprint;
      const branchSwitched = Boolean(prevBranch && prevBranch !== data.currentBranch);
      const changed = Boolean(prevFp && prevFp !== data.fingerprint);

      gitGraph = data;
      if (data.preflight) preflight = data.preflight;
      lastGraphBranch = data.currentBranch;
      lastGraphFingerprint = data.fingerprint;

      if (!graphInitialized || opts.resetSelection || branchSwitched) {
        graphInitialized = true;
        const init = computeFollowSelection(data, 'branch');
        selectedShas = init.shas;
        includeWorkingTree = init.includeWt;
        autoFollow = init.nextMode;
        if (branchSwitched) {
          toasts.show(`IDE đã chuyển sang nhánh ${data.currentBranch}`, 'neutral', 2600, { silentLog: true });
          void refreshFiles({ keepPreview: true });
        }
      } else if (changed) {
        const synced = computeFollowSelection(data, autoFollow);
        selectedShas = synced.shas;
        includeWorkingTree = synced.includeWt;
        autoFollow = synced.nextMode;
      }

      if (opts.fromIdeEvent && changed) {
        pulseSynced();
      }
    } catch (err) {
      gitError = errMessage(err);
      if (!opts.silent) toasts.error(gitError);
    } finally {
      if (!opts.silent) gitLoading = false;
    }
  }

  function handleBaseRefChange(nextBase: string): void {
    baseRef = nextBase;
    void refreshGitGraph({ resetSelection: autoFollow === 'branch' });
  }

  function handleSelectionChange(shas: string[], includeWt: boolean, mode: AutoFollowMode): void {
    selectedShas = shas;
    includeWorkingTree = includeWt;
    autoFollow = mode;
  }

  function handleLoadMore(): void {
    gitLimit = Math.min(150, gitLimit + 40);
    void refreshGitGraph();
  }

  function applyHistoryPreset(item: VdiHistoryEntry): void {
    const o = item.options;
    if (!o) return;
    if (o.scope === 'commits' || o.scope === 'custom') {
      scope = o.scope;
    } else if (o.scope === 'branch') {
      scope = 'commits';
      autoFollow = 'branch';
    } else if (o.scope === 'latest') {
      scope = 'commits';
      autoFollow = 'since-last-pack';
    }
    baseRef = o.baseRef ?? '';
    customRange = o.customRange ?? '';
    if (Array.isArray(o.selectedCommits) && o.selectedCommits.length > 0) {
      selectedShas = [...o.selectedCommits];
      includeWorkingTree = Boolean(o.includeWorkingTree);
      autoFollow = 'manual';
    } else if (o.scope === 'commits' && o.includeWorkingTree) {
      selectedShas = [];
      includeWorkingTree = true;
      autoFollow = 'manual';
    } else if (gitGraph) {
      const next = computeFollowSelection(gitGraph, autoFollow);
      selectedShas = next.shas;
      includeWorkingTree = next.includeWt;
    }
    includePng = Boolean(o.includePng);
    excludeDocs = o.excludeDocs !== false;
    extraExcludes = o.extraExcludes ?? '';
    toasts.show('Đã nạp lại cấu hình đóng gói VDI từ lịch sử.', 'neutral', 2400, { silentLog: true });
  }

  async function loadContent(fileName: string): Promise<void> {
    const data = await api<VdiContentResponse>(
      `/api/tasks/${taskId}/vdi-content?fileName=${encodeURIComponent(fileName)}`,
    );
    preview = { fileName: data.fileName, content: data.content, sizeBytes: data.sizeBytes };
  }

  async function refreshFiles(opts: { keepPreview?: boolean } = {}): Promise<void> {
    filesLoading = true;
    filesError = null;
    try {
      const data = await api<{ files: VdiFile[]; preflight?: VdiPreflightInfo; history?: VdiHistoryEntry[] }>(
        `/api/tasks/${taskId}/vdi-files`,
      );
      files = data.files ?? [];
      if (data.preflight) preflight = data.preflight;
      if (data.history) history = data.history;
      if (files.length === 0) {
        if (!opts.keepPreview) preview = { fileName: '', content: '', sizeBytes: 0 };
        return;
      }
      if (!opts.keepPreview) {
        const target = files.some((x) => x.name === preview.fileName) ? preview.fileName : files[0].name;
        await loadContent(target);
      }
    } catch (err) {
      filesError = errMessage(err);
      toasts.error(filesError);
    } finally {
      filesLoading = false;
    }
  }

  function buildCmd(outputs: VdiOutput[]): string {
    return outputs
      .map(
        (o) =>
          `powershell -ExecutionPolicy Bypass -File .\\${o.fileName}; if ($LASTEXITCODE -eq 0) { Remove-Item .\\${o.fileName} -Force }`,
      )
      .join('\n');
  }

  async function pack(): Promise<void> {
    if (packing) return;
    if (scope === 'commits' && selectedShas.length === 0 && !includeWorkingTree) {
      toasts.error('Vui lòng chọn ít nhất 1 commit hoặc Working Tree trên cây Git.');
      return;
    }
    packing = true;
    packError = null;
    const t0 = performance.now();
    try {
      const res = await api<VdiPackResult>(`/api/tasks/${taskId}/vdi-pack`, {
        method: 'POST',
        body: {
          scope,
          baseRef: baseRef.trim(),
          customRange: customRange.trim(),
          selectedCommits: scope === 'commits' ? selectedShas : [],
          includeWorkingTree: scope === 'commits' ? includeWorkingTree : false,
          includePng,
          excludeDocs,
          extraExcludes: extraExcludes.trim(),
        },
      });
      elapsedMs = Math.round(performance.now() - t0);
      result = res;
      if (res.preflight) preflight = res.preflight;
      if (res.history) history = res.history;
      const outputs = res.outputs ?? [];
      if (outputs.length > 0) {
        const main = outputs.find((o) => o.fileName === 'vdi-apply.ps1') ?? outputs[0];
        preview = { fileName: main.fileName, content: main.content, sizeBytes: main.sizeBytes };
        cmdText = buildCmd(outputs);
      }
      await Promise.all([
        refreshFiles({ keepPreview: outputs.length > 0 }),
        refreshGitGraph({ silent: true }),
      ]);
      toasts.success(`Đã tạo ${outputs.map((o) => o.fileName).join(', ') || 'gói VDI'} (${elapsedMs}ms)!`);
    } catch (err) {
      packError = errMessage(err);
      result = null;
      toasts.error(packError);
    } finally {
      packing = false;
    }
  }

  async function copyFile(f: VdiFile): Promise<void> {
    await tasks.guard(async () => {
      await api(`/api/tasks/${taskId}/vdi-copy`, { method: 'POST', body: { fileName: f.name } });
      await loadContent(f.name);
      toasts.success(`Đã copy ${f.name} (${formatKb(f.sizeBytes)}) vào clipboard!`);
    });
  }

  async function deleteFile(f: VdiFile): Promise<void> {
    const ok = await ui.confirm({
      title: 'Xóa file?',
      message: `Xóa file ${f.name} khỏi repo?`,
      confirmLabel: 'Xóa',
      danger: true,
    });
    if (!ok) return;
    await tasks.guard(async () => {
      await api(`/api/tasks/${taskId}/vdi-file`, { method: 'DELETE', body: { fileName: f.name } });
      await refreshFiles();
    });
  }

  /** Prefer backend pbcopy (byte-exact), fall back to the clipboard plugin. */
  async function copyPreview(): Promise<void> {
    if (preview.fileName) {
      try {
        await api(`/api/tasks/${taskId}/vdi-copy`, { method: 'POST', body: { fileName: preview.fileName } });
        toasts.success(`Đã copy text ${preview.fileName} vào clipboard!`);
        return;
      } catch {
        // fall back below
      }
    }
    await copyText(preview.content);
    toasts.success(`Đã copy text ${preview.fileName || '.ps1'} vào clipboard!`);
  }

  async function copyCmd(): Promise<void> {
    await copyText(cmdText);
    toasts.success('Đã copy lệnh PowerShell VDI vào clipboard!');
  }

  // Initial, task-switch, and repo-change load
  $effect(() => {
    void taskId;
    void task.repoPath;
    void ui.appInfo.defaultRepoPath;
    void ui.refreshTick;
    untrack(() => {
      result = null;
      packError = null;
      graphInitialized = false;
      lastGraphFingerprint = '';
      lastGraphBranch = '';
      gitLimit = 40;
      void refreshFiles();
      void refreshGitGraph({ resetSelection: true });
    });
  });

  // Realtime sync whenever Rust `.git` watcher broadcasts `git-updated`
  $effect(() => {
    const tick = ui.gitTick;
    if (tick === 0) return;
    untrack(() => {
      void refreshGitGraph({ silent: true, fromIdeEvent: true });
    });
  });

  $effect(() => {
    if (ui.pendingAction !== 'vdi-pack') return;
    ui.pendingAction = null;
    untrack(() => void pack());
  });

  // Instant sync when switching focus back from Antigravity IDE to Kounter
  onMount(() => {
    const onFocus = (): void => {
      if (document.visibilityState === 'visible') {
        void refreshGitGraph({ silent: true, fromIdeEvent: true });
      }
    };
    window.addEventListener('focus', onFocus);
    document.addEventListener('visibilitychange', onFocus);
    return () => {
      window.removeEventListener('focus', onFocus);
      document.removeEventListener('visibilitychange', onFocus);
      if (syncedTimer) clearTimeout(syncedTimer);
    };
  });
</script>

<div class="flex min-h-0 flex-col gap-3 min-[1180px]:h-full">
  <!-- Dark Fintech Claymorphism VDI Safety Hero Header Strip -->
  <div class="clay-card-hero flex shrink-0 flex-wrap items-center justify-between gap-3 px-4.5 py-3.5">
    <div class="flex items-center gap-3">
      <span class="glass-orb-active flex size-10 shrink-0 items-center justify-center rounded-full">
        <PackageOpen size={18} aria-hidden="true" />
      </span>
      <div>
        <h2 class="text-[15px] font-semibold tracking-tight text-fg-strong">
          Đóng gói sang VDI — Universal Non-Destructive
        </h2>
        <p class="text-[11.5px] text-muted">
          Pick từng commit trực quan theo cây Git realtime với IDE · Bảo toàn 100% code đồng nghiệp &amp; EOL gốc trên Windows VDI
        </p>
      </div>
    </div>
    <div class="flex flex-wrap items-center gap-1.5">
      {#if preflight?.ok}
        <span
          class="clay-subcard inline-flex items-center gap-1.5 rounded-full px-3 py-1 font-mono text-[10.5px] font-medium text-fg-strong"
          title={`HEAD: ${preflight.headShort}`}
        >
          <GitBranch size={11} aria-hidden="true" class="text-orchid" />
          {preflight.currentBranch}
          {#if preflight.headShort}
            <span class="text-subtle">@{preflight.headShort}</span>
          {/if}
        </span>
        {#if preflight.clean}
          <span class="rounded-full border border-success/40 bg-success-soft px-2.5 py-1 text-[10.5px] font-semibold text-success">
            Working tree sạch
          </span>
        {:else}
          <span
            class="rounded-full border border-warning/40 bg-warning-soft px-2.5 py-1 text-[10.5px] font-semibold text-warning"
            title={`${preflight.dirtyCount} file đã sửa · ${preflight.untrackedCount} file mới chưa track`}
          >
            {preflight.dirtyCount + preflight.untrackedCount} file chưa commit
          </span>
        {/if}
      {/if}
      <span class="rounded-full border border-success/35 bg-success-soft px-2.5 py-1 text-[10.5px] font-semibold text-success">
        Atomic 2-Phase
      </span>
      <span class="rounded-full border border-accent/40 bg-accent-soft px-2.5 py-1 text-[10.5px] font-semibold text-lavender">
        ≤ 145KB Chunk + SHA-256
      </span>
    </div>
  </div>

  <div class="grid min-h-0 flex-1 grid-cols-1 gap-3 min-[1180px]:grid-cols-[minmax(420px,0.98fr)_minmax(0,1.02fr)]">
    <!-- Left: Interactive Git Tree Scope + options -->
    <Card
      title="Phạm vi đóng gói"
      subtitle="Chọn từng commit trực tiếp trên cây Git (tự đồng bộ IDE realtime)"
      icon={PackageOpen}
      class="min-h-0 overflow-auto"
    >
      {#snippet actions()}
        <div class="inline-flex rounded-[9px] border border-line bg-surface-2/80 p-0.5 text-[10.5px]">
          <button
            type="button"
            onclick={() => (scope = 'commits')}
            class="inline-flex items-center gap-1 rounded-[7px] px-2.5 py-1 font-medium transition-colors {scope === 'commits'
              ? 'bg-[#2563eb] text-white shadow-xs'
              : 'text-muted hover:text-fg-strong'}"
          >
            <GitCommitHorizontal size={11} /> Cây Git
          </button>
          <button
            type="button"
            onclick={() => (scope = 'custom')}
            class="inline-flex items-center gap-1 rounded-[7px] px-2.5 py-1 font-medium transition-colors {scope === 'custom'
              ? 'bg-[#2563eb] text-white shadow-xs'
              : 'text-muted hover:text-fg-strong'}"
          >
            <SlidersHorizontal size={11} /> Dải thủ công
          </button>
        </div>
      {/snippet}

      {#if scope === 'commits'}
        <VdiGitGraph
          graph={gitGraph}
          loading={gitLoading}
          error={gitError}
          {baseRef}
          {selectedShas}
          {includeWorkingTree}
          {autoFollow}
          {justSynced}
          onBaseRefChange={handleBaseRefChange}
          onSelectionChange={handleSelectionChange}
          onRefresh={() => void refreshGitGraph()}
          onLoadMore={handleLoadMore}
        />
      {:else}
        <Field label="Dải commit (VD: HEAD~2..HEAD, abc1234..HEAD hoặc 1 SHA đơn)">
          <Input mono bind:value={customRange} placeholder="VD: HEAD~1..HEAD" />
          <div class="mt-1.5 flex flex-wrap gap-1.5">
            {#each [
              { label: '1 commit gần nhất', val: 'HEAD~1..HEAD' },
              { label: '2 commit gần nhất', val: 'HEAD~2..HEAD' },
              { label: '3 commit gần nhất', val: 'HEAD~3..HEAD' },
            ] as preset}
              <button
                type="button"
                onclick={() => (customRange = preset.val)}
                class="rounded-full border border-line bg-surface-2/70 px-2.5 py-0.5 text-[10.5px] text-muted transition-colors hover:border-accent/55 hover:bg-accent-soft hover:text-fg-strong"
              >
                {preset.label}
              </button>
            {/each}
          </div>
        </Field>
      {/if}

      <div class="flex flex-col gap-2.5 pt-1">
        <Toggle
          bind:checked={includePng}
          label="Đóng gói cả ảnh PNG (lossless)"
          description="Tự cắt mọi file/ảnh lớn thành nhiều file ≤ 145KB có kiểm tra SHA-256"
        />
        <Toggle bind:checked={excludeDocs} label="Bỏ qua file tài liệu (docs/, .md, .pdf, .docx)" />
      </div>

      <Field label="Đường dẫn / thư mục bỏ qua thêm (mỗi dòng 1 prefix)">
        <Textarea mono rows={2} bind:value={extraExcludes} placeholder="VD: src/assets/temp/" />
      </Field>

      <Button
        variant="primary"
        icon={Zap}
        loading={packing}
        disabled={!canPack}
        onclick={pack}
        class="h-10 w-full rounded-[12px]"
      >
        {packing ? 'Đang đóng gói & kiểm thử…' : 'Đóng gói ngay'}
      </Button>

      <VdiResult {result} {elapsedMs} error={packError} />

      {#if history.length > 0}
        <div class="glass-subcard flex flex-col gap-2 p-3">
          <div class="flex items-center justify-between">
            <span class="inline-flex items-center gap-1.5 text-[11px] font-semibold text-fg-strong">
              <History size={12} class="text-orchid" /> Lịch sử đóng gói gần nhất ({Math.min(5, history.length)})
            </span>
          </div>
          <div class="flex flex-col gap-1.5">
            {#each history.slice(0, 5) as item (item.id)}
              <div class="flex items-center justify-between gap-2 rounded-[10px] border border-line bg-surface/65 px-2.5 py-1.5">
                <div class="min-w-0 flex-1">
                  <div class="flex items-center gap-1.5">
                    <span class="truncate font-mono text-[11px] font-medium text-fg-strong">
                      {item.scopeLabel || item.branch || 'VDI Pack'}
                    </span>
                    <span class="shrink-0 rounded-full bg-accent-soft px-1.5 text-[9.5px] font-medium text-lavender tabular-nums">
                      {item.totalFiles ?? 0} file
                    </span>
                  </div>
                  <div class="truncate text-[10px] text-subtle">
                    {formatDateTime(item.timestamp)} · {(item.outputs ?? []).map((o) => o.fileName).join(', ')}
                  </div>
                </div>
                <button
                  type="button"
                  onclick={() => applyHistoryPreset(item)}
                  title="Nạp lại cấu hình đóng gói này"
                  class="inline-flex h-6 shrink-0 items-center gap-1 rounded-full border border-line bg-surface-2 px-2 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/50 hover:text-fg-strong"
                >
                  <RotateCcw size={10} /> Dùng lại
                </button>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    </Card>

    <!-- Right: files + code viewer -->
    <div class="flex min-h-0 flex-col gap-3">
      <Card
        title="File vdi-apply*.ps1 trong repo"
        icon={FileCode2}
        class="shrink-0"
        bodyClass="gap-1.5 p-3 max-h-[188px] overflow-auto"
      >
        {#snippet actions()}
          <IconButton icon={RefreshCw} label="Làm mới danh sách" onclick={() => refreshFiles()} />
        {/snippet}
        {#if filesLoading && files.length === 0}
          <Skeleton lines={2} />
        {:else if filesError && files.length === 0}
          <div
            role="alert"
            class="flex items-center justify-between gap-2 rounded-ctl border border-danger/40 bg-danger-soft/80 px-3 py-2.5 text-[11.5px] text-danger"
          >
            <span class="flex min-w-0 items-center gap-1.5">
              <AlertTriangle size={13} aria-hidden="true" class="shrink-0" />
              <span class="truncate" title={filesError}>Không tải được danh sách VDI: {filesError}</span>
            </span>
            <button
              type="button"
              onclick={() => void refreshFiles()}
              class="inline-flex h-6.5 shrink-0 items-center gap-1 rounded-[8px] border border-danger/45 bg-surface px-2 text-[11px] font-medium text-fg-strong hover:border-danger"
            >
              <RefreshCw size={10.5} aria-hidden="true" /> Thử lại
            </button>
          </div>
        {:else if files.length === 0}
          <EmptyState icon={FileCode2} title="Chưa có file vdi-apply*.ps1 nào trong repo." compact />
        {:else}
          {#each files as f (f.absPath)}
            <FileRow
              name={f.name}
              title={`${f.absPath} — bấm để xem nội dung`}
              meta={`${formatKb(f.sizeBytes)} · ${formatDateTime(f.updatedAt)}`}
              active={preview.fileName === f.name}
              onselect={() => loadContent(f.name).catch((e) => toasts.error(errMessage(e)))}
            >
              {#snippet actions()}
                <IconButton size="sm" icon={Copy} label="Copy vào clipboard" onclick={() => copyFile(f)} />
                <IconButton
                  size="sm"
                  icon={FolderSearch}
                  label="Hiện trong Finder"
                  onclick={() => tasks.openPath(f.absPath, true)}
                />
                <IconButton size="sm" icon={Trash2} label="Xóa file" tone="danger" onclick={() => deleteFile(f)} />
              {/snippet}
            </FileRow>
          {/each}
        {/if}
      </Card>

      <CodeViewer
        class="min-h-[240px] flex-1"
        title={preview.fileName || 'vdi-apply.ps1'}
        meta={previewMeta}
        content={preview.content}
        copyLabel="Copy text"
        oncopy={copyPreview}
        placeholder="Chọn commit trên cây Git bên trái rồi bấm “Đóng gói ngay” để xuất và xem PowerShell tại đây…"
      />

      <div class="clay-card shrink-0 overflow-hidden p-3">
        <div class="mb-2 flex items-center justify-between gap-2 px-1">
          <span class="flex items-center gap-2 text-[12.5px] font-semibold text-fg-strong">
            <Terminal size={13} aria-hidden="true" class="text-orchid" /> Lệnh chạy trên PowerShell VDI
          </span>
          <Button size="xs" variant="soft" icon={Copy} onclick={copyCmd}>Copy lệnh</Button>
        </div>
        <pre class="clay-well mono overflow-x-auto px-3.5 py-2.5 text-lavender" data-selectable>{cmdText}</pre>
      </div>
    </div>
  </div>
</div>
