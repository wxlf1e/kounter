<script lang="ts">
  import {
    AlertTriangle,
    CheckCircle2,
    ChevronRight,
    GitBranch,
    History,
    MessageSquare,
    PackageOpen,
    RotateCcw,
  } from '@lucide/svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { api } from '../api';
  import VdiGitGraph, { type AutoFollowMode } from '../components/VdiGitGraph.svelte';
  import VdiTransferRelay from '../components/VdiTransferRelay.svelte';
  import Button from '../components/ui/Button.svelte';
  import Field from '../components/ui/Field.svelte';
  import Textarea from '../components/ui/Textarea.svelte';
  import Toggle from '../components/ui/Toggle.svelte';
  import { copyText } from '../native';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    GitGraphResponse,
    Task,
    VdiContentResponse,
    VdiDryRunResult,
    VdiFile,
    VdiHistoryEntry,
    VdiPackResult,
    VdiPreflightInfo,
  } from '../types';
  import { errMessage, formatDateTime, formatKb } from '../utils';
  import {
    buildChainedPowerShellCommand,
    buildRelaySteps,
    computeSmartInitialSelection,
    summarizeSelectionAssets,
  } from '../vdiHelpers';

  let { task }: { task: Task } = $props();
  const taskId = $derived(task.id);

  let baseRef = $state('');
  let includePng = $state(true);
  let excludeDocs = $state(true);
  let extraExcludes = $state('');
  let historyOpen = $state(false);
  let showScriptCode = $state(false);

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

  // Clipboard relay tracking
  let copiedFiles = $state<Set<string>>(new Set());
  let cmdCopied = $state(false);

  // Target-branch Dry-Run state
  let dryRunTargetRef = $state('');
  let dryRunRunning = $state(false);
  let dryRunResult = $state<VdiDryRunResult | null>(null);
  let dryRunError = $state<string | null>(null);
  let dryRunSeq = 0;
  let disposed = false;

  onDestroy(() => {
    disposed = true;
    dryRunSeq += 1;
  });

  function invalidateDryRun(): void {
    dryRunSeq += 1;
    dryRunRunning = false;
    dryRunResult = null;
    dryRunError = null;
  }

  async function runDryRunOnTarget(): Promise<void> {
    if (dryRunRunning) return;
    const seq = ++dryRunSeq;
    const reqTaskId = taskId;
    dryRunRunning = true;
    dryRunError = null;
    try {
      const freshOutputs = (result?.outputs ?? []).map((o) => o.fileName).filter(Boolean);
      const fileNames =
        freshOutputs.length > 0
          ? freshOutputs
          : relaySteps
              .map((s) => s.fileName)
              .filter((n) => /^vdi-apply(-(part|assets)-\d+)?\.ps1$/i.test(n));
      const data = await api<VdiDryRunResult>(`/api/tasks/${reqTaskId}/vdi-dry-run`, {
        method: 'POST',
        body: {
          targetRef: dryRunTargetRef.trim(),
          fileNames,
        },
      });
      if (disposed || seq !== dryRunSeq || reqTaskId !== taskId) return;
      dryRunResult = data;
      if (data.pass1Ok && data.pass2Idempotent) {
        toasts.success(
          `Dry-run đạt 100% trên ${data.targetRef}@${data.targetSha} (${data.changedCount} file, ${data.durationMs}ms)!`,
        );
      } else {
        toasts.error(data.error || `Dry-run phát hiện xung đột trên ${data.targetRef}`);
      }
    } catch (err) {
      if (disposed || seq !== dryRunSeq || reqTaskId !== taskId) return;
      dryRunError = errMessage(err);
      dryRunResult = null;
      toasts.error(dryRunError);
    } finally {
      if (!disposed && seq === dryRunSeq) {
        dryRunRunning = false;
      }
    }
  }

  const previewMeta = $derived(
    preview.content
      ? `${formatKb(preview.sizeBytes || preview.content.length)} · ${preview.content.split(/\r?\n/).length} dòng · 7-bit ASCII`
      : '',
  );

  const canPack = $derived(selectedShas.length > 0 || includeWorkingTree);

  const selectionAssets = $derived(
    summarizeSelectionAssets(
      gitGraph?.commits ?? [],
      selectedShas,
      includeWorkingTree,
      gitGraph?.workingTree?.files ?? [],
    ),
  );

  const relaySteps = $derived.by(() => {
    if (files.length > 0) {
      return buildRelaySteps(
        files.map((f) => ({ fileName: f.name, absPath: f.absPath, sizeBytes: f.sizeBytes })),
      );
    }
    const outputs = result?.outputs ?? [];
    if (outputs.length > 0) {
      return buildRelaySteps(outputs);
    }
    return [];
  });

  const cmdText = $derived(buildChainedPowerShellCommand(relaySteps.map((s) => s.fileName)));

  function askAiAboutVdi(): void {
    const branch = preflight?.currentBranch || gitGraph?.currentBranch || '(chưa xác định)';
    const effectiveBase = baseRef.trim() || gitGraph?.baseRef || 'master';
    const commitBySha = new Map((gitGraph?.commits ?? []).map((c) => [c.sha, c]));
    const pickedCommits = selectedShas
      .map((sha) => commitBySha.get(sha))
      .filter((c): c is NonNullable<typeof c> => Boolean(c));

    const lines: string[] = [
      `Mình đang chuẩn bị đóng gói VDI cho Feature "${task.title}":`,
      `- Nhánh hiện tại: ${branch} (so với mốc: ${effectiveBase})`,
    ];

    if (pickedCommits.length > 0) {
      lines.push(`- Các commit đã chọn (${pickedCommits.length}):`);
      for (const c of pickedCommits.slice(0, 10)) {
        lines.push(`  • ${c.shortSha} — ${c.subject} (${c.fileCount} file)`);
      }
    } else if (selectedShas.length > 0) {
      lines.push(
        `- Đã chọn ${selectedShas.length} commit: ${selectedShas.slice(0, 8).map((s) => s.slice(0, 7)).join(', ')}`,
      );
    }

    if (includeWorkingTree) {
      const dirty = gitGraph?.workingTree?.dirtyCount ?? 0;
      const untracked = gitGraph?.workingTree?.untrackedCount ?? 0;
      lines.push(`- Kèm thay đổi chưa commit (Working Tree: ${dirty} sửa, ${untracked} mới)`);
    }

    if (selectionAssets.imageCount > 0) {
      lines.push(
        `- Hình ảnh trong phạm vi: ${selectionAssets.imageCount} ảnh (${includePng ? 'đóng gói lossless SHA-256' : 'đang bỏ qua'})`,
      );
    }

    if (packError) {
      lines.push(`- Lỗi đóng gói gần nhất: ${packError}`);
    } else if (result?.ok) {
      const total = result.counts?.total ?? 0;
      lines.push(
        `- Gói VDI gần nhất: ${result.scope?.label ?? 'OK'} (${total} file, self-test: ${result.selfTestPassed ? 'PASS' : 'chưa rõ'})`,
      );
    }

    lines.push(
      '',
      'Hãy kiểm tra giúp mình phạm vi thay đổi trước khi gửi sang VDI (có file thừa/debug, nguy cơ xung đột hay thiếu file nào không) và gợi ý lưu ý khi áp dụng trên VDI.',
    );

    ui.sendToAgentChat({
      contextLabel: `VDI · ${branch}`,
      sourceTab: 'vdi',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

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
      const smart = computeSmartInitialSelection(g);
      return { shas: smart.shas, includeWt: smart.includeWt, nextMode: smart.mode };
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

  async function refreshGitGraph(
    opts: { silent?: boolean; fromIdeEvent?: boolean; resetSelection?: boolean; afterPack?: boolean } = {},
  ): Promise<void> {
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

      if (!graphInitialized || opts.resetSelection || branchSwitched || opts.afterPack) {
        graphInitialized = true;
        const smart = computeSmartInitialSelection(data);
        selectedShas = smart.shas;
        includeWorkingTree = smart.includeWt;
        autoFollow = smart.mode;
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
    void refreshGitGraph({ resetSelection: autoFollow === 'branch' || autoFollow === 'since-last-pack' });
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
    if (o.scope === 'branch') {
      autoFollow = 'branch';
    } else if (o.scope === 'latest') {
      autoFollow = 'since-last-pack';
    }
    baseRef = o.baseRef ?? '';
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
    includePng = o.includePng !== false;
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

  async function copyFileByName(fileName: string, quiet = false): Promise<boolean> {
    try {
      await api(`/api/tasks/${taskId}/vdi-copy`, { method: 'POST', body: { fileName } });
      await loadContent(fileName).catch(() => {});
      copiedFiles = new Set([...copiedFiles, fileName]);
      if (!quiet) toasts.success(`Đã copy ${fileName} vào clipboard!`);
      return true;
    } catch (err) {
      const outputFallback = (result?.outputs ?? []).find((o) => o.fileName === fileName);
      if (outputFallback?.content) {
        await copyText(outputFallback.content);
        copiedFiles = new Set([...copiedFiles, fileName]);
        if (!quiet) toasts.success(`Đã copy ${fileName} vào clipboard!`);
        return true;
      }
      if (!quiet) toasts.error(errMessage(err));
      return false;
    }
  }

  async function deleteFileByName(fileName: string): Promise<void> {
    const ok = await ui.confirm({
      title: 'Xóa file?',
      message: `Xóa file ${fileName} khỏi repo?`,
      confirmLabel: 'Xóa',
      danger: true,
    });
    if (!ok) return;
    await tasks.guard(async () => {
      await api(`/api/tasks/${taskId}/vdi-file`, { method: 'DELETE', body: { fileName } });
      invalidateDryRun();
      const nextCopied = new Set(copiedFiles);
      nextCopied.delete(fileName);
      copiedFiles = nextCopied;
      await refreshFiles();
    });
  }

  async function pack(): Promise<void> {
    if (packing) return;
    if (selectedShas.length === 0 && !includeWorkingTree) {
      toasts.error('Vui lòng chọn ít nhất 1 commit hoặc Working Tree trên cây Git.');
      return;
    }
    packing = true;
    packError = null;
    invalidateDryRun();
    copiedFiles = new Set();
    cmdCopied = false;
    const t0 = performance.now();
    try {
      const res = await api<VdiPackResult>(`/api/tasks/${taskId}/vdi-pack`, {
        method: 'POST',
        body: {
          scope: 'commits',
          baseRef: baseRef.trim(),
          customRange: '',
          selectedCommits: selectedShas,
          includeWorkingTree,
          includePng,
          excludeDocs,
          extraExcludes: extraExcludes.trim(),
        },
      });
      elapsedMs = Math.round(performance.now() - t0);
      result = res;
      if (res.preflight) preflight = res.preflight;
      if (res.history) history = res.history;
      if (Array.isArray(res.vdiFiles)) files = res.vdiFiles;

      const outputs = res.outputs ?? [];
      const steps = buildRelaySteps(outputs);
      if (outputs.length > 0) {
        const firstStepName = steps[0]?.fileName ?? outputs[0].fileName;
        const firstOutput = outputs.find((o) => o.fileName === firstStepName) ?? outputs[0];
        preview = {
          fileName: firstOutput.fileName,
          content: firstOutput.content,
          sizeBytes: firstOutput.sizeBytes,
        };
      }

      let autoCopiedFirst = false;
      if (steps.length > 0) {
        autoCopiedFirst = await copyFileByName(steps[0].fileName, true);
      }

      await Promise.all([
        refreshFiles({ keepPreview: outputs.length > 0 }),
        refreshGitGraph({ silent: true, afterPack: true }),
      ]);

      if (autoCopiedFirst && steps.length === 1) {
        toasts.success(`Đã đóng gói & tự copy ${steps[0].fileName} vào clipboard (${elapsedMs}ms)!`);
      } else if (autoCopiedFirst && steps.length > 1) {
        toasts.success(
          `Đã tạo ${steps.length} mảnh & tự copy mảnh 1 (${steps[0].fileName}) vào clipboard!`,
        );
      } else {
        toasts.success(`Đã tạo ${outputs.map((o) => o.fileName).join(', ') || 'gói VDI'} (${elapsedMs}ms)!`);
      }
    } catch (err) {
      packError = errMessage(err);
      result = null;
      toasts.error(packError);
    } finally {
      packing = false;
    }
  }

  /** Prefer backend pbcopy (byte-exact), fall back to the clipboard plugin. */
  async function copyPreview(): Promise<void> {
    if (preview.fileName) {
      const ok = await copyFileByName(preview.fileName);
      if (ok) return;
    }
    await copyText(preview.content);
    toasts.success(`Đã copy text ${preview.fileName || '.ps1'} vào clipboard!`);
  }

  async function selectPreview(fileName: string): Promise<void> {
    try {
      await loadContent(fileName);
      showScriptCode = true;
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  async function copyCmd(): Promise<void> {
    await copyText(cmdText);
    cmdCopied = true;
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
      invalidateDryRun();
      copiedFiles = new Set();
      cmdCopied = false;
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

  // Reset stale commit SHAs & recompute smart selection immediately on branch switch
  let lastVdiBranchTick = gitStore.branchSwitchTick;
  $effect(() => {
    const bTick = gitStore.branchSwitchTick;
    if (bTick === lastVdiBranchTick) return;
    lastVdiBranchTick = bTick;
    untrack(() => {
      selectedShas = [];
      graphInitialized = false;
      void refreshGitGraph({ silent: false, fromIdeEvent: true });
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

<div class="flex min-h-0 flex-col bg-bg @min-[920px]:h-full">
  <!-- Minimal Toolbar -->
  <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line px-4">
    <div class="flex min-w-0 items-center gap-2">
      {#if preflight?.ok}
        <span
          class="inline-flex items-center gap-1.5 truncate font-mono text-[11.5px] text-muted"
          title={`HEAD: ${preflight.headShort}`}
        >
          <GitBranch size={12} aria-hidden="true" class="shrink-0" />
          <span class="truncate font-medium text-fg-strong">{preflight.currentBranch}</span>
          {#if preflight.headShort}
            <span class="opacity-65">@{preflight.headShort}</span>
          {/if}
        </span>
      {:else}
        <span class="text-[11.5px] font-medium text-muted">Đóng gói VDI</span>
      {/if}
    </div>

    <div class="flex shrink-0 items-center gap-2">
      <Button
        size="xs"
        variant="outline"
        icon={MessageSquare}
        title={`Gửi ngữ cảnh nhánh, commit & trạng thái đóng gói VDI sang ${ui.agentLabel} Chat`}
        onclick={askAiAboutVdi}
      >
        Hỏi AI
      </Button>
      {#if history.length > 0}
        <button
          type="button"
          onclick={() => (historyOpen = !historyOpen)}
          class="inline-flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-[11px] transition-colors {historyOpen
            ? 'border-line-strong bg-surface-2 text-fg-strong'
            : 'border-line bg-surface text-muted hover:text-fg-strong'}"
        >
          <History size={11} aria-hidden="true" />
          Lịch sử ({Math.min(5, history.length)})
        </button>
      {/if}
    </div>
  </div>

  <!-- Collapsible Recent History Strip -->
  {#if historyOpen && history.length > 0}
    <div class="shrink-0 border-b border-line bg-surface/50 px-4 py-2.5">
      <div class="flex flex-col gap-1">
        {#each history.slice(0, 5) as item (item.id)}
          <div class="flex items-center justify-between gap-2 rounded-[4px] px-2 py-1 hover:bg-surface-2/60">
            <div class="flex min-w-0 flex-1 items-center gap-2">
              <span class="truncate font-mono text-[11px] text-fg-strong">
                {item.scopeLabel || item.branch || 'VDI Pack'}
              </span>
              <span class="shrink-0 text-[10.5px] text-muted tabular-nums">{item.totalFiles ?? 0} file</span>
              <span class="hidden truncate text-[10.5px] text-muted/75 md:inline">
                {formatDateTime(item.timestamp)}
              </span>
            </div>
            <button
              type="button"
              onclick={() => {
                applyHistoryPreset(item);
                historyOpen = false;
              }}
              title="Nạp lại cấu hình đóng gói này"
              class="inline-flex h-6 shrink-0 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
            >
              <RotateCcw size={10} /> Dùng lại
            </button>
          </div>
        {/each}
      </div>
    </div>
  {/if}

  <!-- Flush 2-Pane Split: Left Vector Commit Tree (55%) + Right Transfer Relay (45%) -->
  <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[900px]:grid-cols-[minmax(360px,1.15fr)_minmax(320px,0.85fr)] @min-[900px]:divide-x @min-[900px]:divide-y-0">
    <!-- Left Pane: Full-height Commit Tree + Filters + Lossless Image Status + Sticky Pack Action -->
    <div class="flex min-h-0 min-w-0 flex-col bg-bg">
      <div class="flex min-h-0 flex-1 flex-col p-3.5 pb-2.5">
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
      </div>

      <!-- Sticky Left Footer: Filter Disclosure + Lossless Image Status + Pack Button -->
      <div class="flex shrink-0 flex-col gap-2 border-t border-line bg-bg px-3.5 py-2.5">
        <details class="group">
          <summary class="flex cursor-pointer list-none items-center justify-between gap-2 text-[11px] text-muted select-none hover:text-fg-strong">
            <span class="inline-flex items-center gap-1.5 font-medium">
              <ChevronRight size={12} class="transition-transform group-open:rotate-90" />
              Tùy chọn lọc file
            </span>
            <span class="truncate text-[10.5px] text-muted/80">
              {includePng ? 'Ảnh gốc lossless' : 'Bỏ ảnh'} · {excludeDocs ? 'Bỏ docs' : 'Gồm docs'}{extraExcludes.trim() ? ' · Loại trừ thêm' : ''}
            </span>
          </summary>
          <div class="mt-2.5 flex flex-col gap-2 border-t border-line/60 pt-2.5 pl-4">
            <Toggle
              bind:checked={includePng}
              label="Đóng gói ảnh nguyên gốc (lossless 100%)"
              description="Không nén, giữ từng byte gốc — tự tách mảnh ≤ 145 KB kèm SHA-256"
            />
            <Toggle bind:checked={excludeDocs} label="Bỏ qua tài liệu (docs/, .md, .pdf, .docx)" />
            <Field label="Đường dẫn bỏ qua thêm (mỗi dòng 1 prefix)">
              <Textarea mono rows={2} bind:value={extraExcludes} placeholder="VD: src/assets/temp/" />
            </Field>
          </div>
        </details>

        {#if selectionAssets.imageCount > 0}
          {#if includePng}
            <div class="flex items-center gap-1.5 rounded-[6px] border border-success/35 bg-success-soft/60 px-2.5 py-1 text-[11px] text-success">
              <CheckCircle2 size={12} class="shrink-0" />
              <span class="truncate">
                {selectionAssets.imageCount} ảnh{selectionAssets.imageBytes > 0 ? ` (${formatKb(selectionAssets.imageBytes)})` : ''} — đóng gói nguyên gốc 100%, không nén (SHA-256)
              </span>
            </div>
          {:else}
            <div class="flex items-center justify-between gap-2 rounded-[6px] border border-warning/45 bg-warning-soft/75 px-2.5 py-1 text-[11px] text-warning">
              <span class="flex min-w-0 items-center gap-1.5 truncate">
                <AlertTriangle size={12} class="shrink-0" />
                Có {selectionAssets.imageCount} ảnh đang bị bỏ qua (nguy cơ thiếu ảnh trên VDI)
              </span>
              <button
                type="button"
                onclick={() => (includePng = true)}
                class="shrink-0 rounded-[4px] border border-warning/50 bg-bg px-2 py-0.5 text-[10.5px] font-medium text-fg-strong hover:border-warning"
              >
                Bật lại
              </button>
            </div>
          {/if}
        {/if}

        <Button
          variant="primary"
          icon={PackageOpen}
          loading={packing}
          disabled={!canPack}
          onclick={pack}
          class="h-9 w-full"
        >
          {packing ? 'Đang đóng gói & kiểm thử…' : 'Đóng gói & Copy ngay'}
        </Button>
      </div>
    </div>

    <!-- Right Pane: Step-by-Step Clipboard Relay + Chained Command + Collapsible Script Inspector -->
    <VdiTransferRelay
      steps={relaySteps}
      copiedSet={copiedFiles}
      {cmdText}
      {cmdCopied}
      {result}
      {elapsedMs}
      {packError}
      {filesLoading}
      {filesError}
      {preview}
      {previewMeta}
      {showScriptCode}
      {dryRunTargetRef}
      baseBranchRef={baseRef.trim() || gitGraph?.baseRef || ''}
      {dryRunRunning}
      {dryRunResult}
      {dryRunError}
      onDryRunTargetChange={(nextRef) => (dryRunTargetRef = nextRef)}
      onRunDryRun={runDryRunOnTarget}
      onCopyStep={async (fileName) => {
        await copyFileByName(fileName);
      }}
      onCopyCmd={copyCmd}
      onCopyPreview={copyPreview}
      onSelectPreview={(fileName) => selectPreview(fileName)}
      onToggleScriptCode={() => (showScriptCode = !showScriptCode)}
      onOpenFinder={(absPath) => tasks.openPath(absPath, true)}
      onDeleteFile={(fileName) => deleteFileByName(fileName)}
      onRefreshFiles={() => refreshFiles()}
      onRetryPack={pack}
    />
  </div>
</div>
