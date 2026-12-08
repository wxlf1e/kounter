<script lang="ts">
  import {
    ArrowLeft,
    Check,
    ChevronDown,
    ChevronRight,
    ExternalLink,
    FileCode2,
    FileDiff,
    Folder,
    FolderOpen,
    MessageSquarePlus,
    PanelLeftClose,
    PanelLeftOpen,
    RefreshCw,
    RotateCcw,
    Save,
    Search,
    X,
  } from '@lucide/svelte';
  import { api } from '../api';
  import { buildInlineDiffViews } from '../lineDiff';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { RepoChangedFile, RepoFileResponse, RepoTreeEntry, Task } from '../types';
  import { cx, errMessage, isImeComposing } from '../utils';
  import CodeMirrorEditor, {
    type EditorDiffSummary,
    type EditorSelectionSnippet,
  } from '../components/workbench/CodeMirrorEditor.svelte';
  import Button from '../components/ui/Button.svelte';

  let { task }: { task: Task } = $props();

  interface OpenFileTab {
    relPath: string;
    language: string;
    savedContent: string;
    initialContent: string;
    /** Git HEAD content (when in a Git repo) or null (fallback to initial opened content). */
    headContent: string | null;
    isGitRepo: boolean;
    dirty: boolean;
    reloadSeq: number;
    binary: boolean;
    lineCount: number;
    mtimeMs?: number;
    targetLine?: number;
    targetLineSeq: number;
    autoJumpFirstChange: boolean;
  }

  // Left sidebar mode: Git Changes vs File Tree
  let sidebarMode = $state<'changes' | 'files'>('files');
  // Responsive explorer: auto-collapses below 760px of workbench width unless the user pinned it explicitly
  let workbenchW = $state(0);
  let sidebarPref = $state<boolean | null>(null);
  const sidebarOpen = $derived(sidebarPref ?? (workbenchW === 0 || workbenchW >= 760));

  function toggleExplorer(): void {
    sidebarPref = !sidebarOpen;
  }
  let userPinnedMode = false;

  // Git Changes panel state
  let changedFiles = $state<RepoChangedFile[]>([]);
  let loadingChanges = $state(false);
  let revertingPath = $state<string | null>(null);

  // Tree & Arke instant search state
  let treeCache = $state<Record<string, RepoTreeEntry[]>>({});
  let expandedDirs = $state<Record<string, boolean>>({});
  let loadingDirs = $state<Record<string, boolean>>({});
  let quickSearch = $state('');
  let quickResults = $state<string[]>([]);
  let quickIdx = $state(0);
  let searchingFiles = $state(false);

  const MAX_SEARCH_CACHE = 48;
  const searchCache = new Map<string, string[]>();
  let searchSeq = 0;

  // Multi-tab editor state
  let openTabs = $state<OpenFileTab[]>([]);
  let activePath = $state<string | null>(null);
  let loadingFile = $state(false);
  let savingFile = $state(false);
  let revertingFile = $state(false);
  let editorRef = $state<CodeMirrorEditor | null>(null);

  // Inline `Code | Diff` mode & Selection-to-AI
  let editorViewMode = $state<'code' | 'diff'>('code');
  let diffSnapshotText = $state('');
  let diffSummary = $state<EditorDiffSummary>({ hunkCount: 0, added: 0, modified: 0, deleted: 0 });
  let selectionSnippet = $state<EditorSelectionSnippet | null>(null);

  const activeTab = $derived(openTabs.find((t) => t.relPath === activePath) ?? null);
  const activeDirty = $derived(Boolean(activeTab?.dirty));
  const activeDiffBaseline = $derived.by(() => {
    if (!activeTab) return '';
    return activeTab.headContent !== null ? activeTab.headContent : activeTab.initialContent;
  });

  const liveDiffViews = $derived.by(() => {
    if (editorViewMode !== 'diff' || !activeTab || activeTab.binary) {
      return { unified: [], split: [] };
    }
    return buildInlineDiffViews(activeDiffBaseline, diffSnapshotText, 3);
  });

  async function loadChangedFiles(autoSwitchMode = false): Promise<void> {
    if (!task.repoPath) {
      changedFiles = [];
      return;
    }
    loadingChanges = true;
    try {
      const res = await api<{ ok: boolean; files: RepoChangedFile[] }>(
        `/api/tasks/${encodeURIComponent(task.id)}/changed-files-diff?noDiff=1`,
      );
      const list = res.files ?? [];
      changedFiles = list;
      if (autoSwitchMode && !userPinnedMode && list.length > 0) {
        sidebarMode = 'changes';
      }
    } catch {
      changedFiles = [];
    } finally {
      loadingChanges = false;
    }
  }

  async function loadDir(dir = '', forceRefresh = false): Promise<void> {
    loadingDirs = { ...loadingDirs, [dir]: true };
    try {
      const qs = `dir=${encodeURIComponent(dir)}${forceRefresh ? '&refresh=1' : ''}`;
      const res = await api<{ ok: boolean; dir: string; entries: RepoTreeEntry[] }>(
        `/api/tasks/${encodeURIComponent(task.id)}/repo-tree?${qs}`,
      );
      treeCache = { ...treeCache, [dir]: res.entries ?? [] };
    } catch (err) {
      if (!dir) toasts.error(errMessage(err));
    } finally {
      loadingDirs = { ...loadingDirs, [dir]: false };
    }
  }

  async function toggleDir(relDir: string): Promise<void> {
    const nextOpen = !expandedDirs[relDir];
    expandedDirs = { ...expandedDirs, [relDir]: nextOpen };
    if (nextOpen && !treeCache[relDir]) {
      await loadDir(relDir);
    }
  }

  async function openFile(relPath: string, line?: number, jumpToFirstDiff = false): Promise<void> {
    const clean = relPath.trim().replace(/^\/+/, '');
    if (!clean) return;
    const existing = openTabs.find((t) => t.relPath === clean);
    if (existing) {
      activePath = clean;
      editorViewMode = 'code';
      if (line) {
        existing.targetLine = line;
        existing.targetLineSeq += 1;
        openTabs = [...openTabs];
      } else if (jumpToFirstDiff) {
        queueMicrotask(() => {
          editorRef?.jumpToChange('first');
        });
      }
      return;
    }

    loadingFile = true;
    try {
      const res = await api<RepoFileResponse>(
        `/api/tasks/${encodeURIComponent(task.id)}/repo-file?path=${encodeURIComponent(clean)}`,
      );
      const tab: OpenFileTab = {
        relPath: res.relPath,
        language: res.language,
        savedContent: res.content,
        initialContent: res.content,
        headContent: typeof res.headContent === 'string' ? res.headContent : null,
        isGitRepo: Boolean(res.isGitRepo),
        dirty: false,
        reloadSeq: 1,
        binary: res.binary,
        lineCount: res.lineCount,
        mtimeMs: res.mtimeMs,
        targetLine: line,
        targetLineSeq: line ? 1 : 0,
        autoJumpFirstChange: jumpToFirstDiff && !line,
      };
      openTabs = [...openTabs, tab];
      activePath = tab.relPath;
      editorViewMode = 'code';
      diffSnapshotText = res.content;
      selectionSnippet = null;
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Không mở được file' });
    } finally {
      loadingFile = false;
    }
  }

  function switchEditorViewMode(mode: 'code' | 'diff'): void {
    if (mode === editorViewMode) return;
    if (mode === 'diff' && activeTab) {
      diffSnapshotText = editorRef ? editorRef.getContent() : activeTab.initialContent;
    }
    editorViewMode = mode;
  }

  function handleDirtyChange(dirty: boolean): void {
    const tab = activeTab;
    if (!tab || tab.dirty === dirty) return;
    tab.dirty = dirty;
    openTabs = [...openTabs];
  }

  async function reloadTabFromDisk(tab: OpenFileTab): Promise<void> {
    try {
      const res = await api<RepoFileResponse>(
        `/api/tasks/${encodeURIComponent(task.id)}/repo-file?path=${encodeURIComponent(tab.relPath)}`,
      );
      tab.savedContent = res.content;
      tab.initialContent = res.content;
      tab.headContent = typeof res.headContent === 'string' ? res.headContent : null;
      tab.isGitRepo = Boolean(res.isGitRepo);
      tab.dirty = false;
      tab.binary = res.binary;
      tab.lineCount = res.lineCount;
      tab.mtimeMs = res.mtimeMs;
      tab.reloadSeq += 1;
      diffSnapshotText = res.content;
      openTabs = [...openTabs];
      toasts.show(`Đã tải lại ${tab.relPath.split('/').pop()} từ ổ đĩa.`, 'neutral');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Tải lại thất bại' });
    }
  }

  async function saveActiveFile(forceOverwrite = false): Promise<void> {
    const tab = activeTab;
    if (!tab || tab.binary || savingFile || (!tab.dirty && !forceOverwrite)) return;
    const currentContent = editorRef ? editorRef.getContent() : tab.initialContent;
    if (currentContent === tab.savedContent && !forceOverwrite) {
      tab.dirty = false;
      openTabs = [...openTabs];
      return;
    }
    savingFile = true;
    try {
      const res = await api<{ ok: boolean; lineCount: number; mtimeMs?: number }>(
        `/api/tasks/${encodeURIComponent(task.id)}/repo-file`,
        {
          method: 'POST',
          body: {
            path: tab.relPath,
            content: currentContent,
            expectedMtimeMs: forceOverwrite ? undefined : tab.mtimeMs,
            force: forceOverwrite,
          },
        },
      );
      tab.savedContent = currentContent;
      tab.initialContent = currentContent;
      tab.dirty = false;
      tab.lineCount = res.lineCount;
      if (typeof res.mtimeMs === 'number') {
        tab.mtimeMs = res.mtimeMs;
      }
      diffSnapshotText = currentContent;
      editorRef?.markSaved(currentContent);
      openTabs = [...openTabs];
      toasts.success(`Đã lưu ${tab.relPath.split('/').pop()}`);
      void loadChangedFiles(false);
      void loadDir('', true);
    } catch (err) {
      const msg = errMessage(err);
      if (!forceOverwrite && msg.includes('CONFLICT:')) {
        const overwrite = await ui.confirm({
          title: `File "${tab.relPath.split('/').pop()}" đã thay đổi bên ngoài`,
          message:
            'File trên ổ đĩa đã được Agent hoặc IDE chỉnh sửa sau khi bạn mở. Bấm "Ghi đè lên đĩa" để giữ bản trong Kounter, hoặc "Hủy" để tải lại bản mới trên đĩa.',
          confirmLabel: 'Ghi đè lên đĩa',
          danger: true,
        });
        savingFile = false;
        if (overwrite) {
          await saveActiveFile(true);
        } else {
          await reloadTabFromDisk(tab);
        }
        return;
      }
      toasts.error(msg, { title: 'Lưu file thất bại' });
    } finally {
      savingFile = false;
    }
  }

  async function revertByPath(relPath: string): Promise<void> {
    if (!relPath || revertingPath || revertingFile) return;
    const ok = await ui.confirm({
      title: `Revert "${relPath.split('/').pop()}"?`,
      message: `Hoàn tác toàn bộ thay đổi chưa commit của "${relPath}" về bản Git HEAD (hoặc xóa nếu là file mới chưa tracked).`,
      confirmLabel: 'Revert file',
      danger: true,
    });
    if (!ok) return;

    revertingPath = relPath;
    if (activePath === relPath) revertingFile = true;
    try {
      const res = await api<{ ok: boolean; action?: string }>(
        `/api/tasks/${encodeURIComponent(task.id)}/revert-file`,
        {
          method: 'POST',
          body: { path: relPath },
        },
      );
      const openTab = openTabs.find((t) => t.relPath === relPath);
      if (res.action === 'deleted_untracked') {
        if (openTab) {
          editorRef?.evictKeyPrefix(relPath);
          openTabs = openTabs.filter((t) => t.relPath !== relPath);
          if (activePath === relPath) activePath = openTabs[0]?.relPath ?? null;
        }
      } else if (openTab) {
        const fresh = await api<RepoFileResponse>(
          `/api/tasks/${encodeURIComponent(task.id)}/repo-file?path=${encodeURIComponent(relPath)}`,
        );
        editorRef?.evictKeyPrefix(relPath);
        openTab.savedContent = fresh.content;
        openTab.initialContent = fresh.content;
        openTab.headContent = typeof fresh.headContent === 'string' ? fresh.headContent : fresh.content;
        openTab.dirty = false;
        openTab.reloadSeq += 1;
        openTab.lineCount = fresh.lineCount;
        if (activePath === relPath) diffSnapshotText = fresh.content;
        openTabs = [...openTabs];
      }
      toasts.success(`Đã revert ${relPath.split('/').pop()}`);
      void loadChangedFiles(false);
      void loadDir('', true);
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Revert thất bại' });
    } finally {
      revertingPath = null;
      revertingFile = false;
    }
  }

  async function closeTab(relPath: string, e?: MouseEvent): Promise<void> {
    e?.stopPropagation();
    const tab = openTabs.find((t) => t.relPath === relPath);
    if (tab?.dirty) {
      const ok = await ui.confirm({
        title: `Đóng "${relPath.split('/').pop()}" chưa lưu?`,
        message: 'Các chỉnh sửa chưa lưu trong tab này sẽ bị bỏ qua.',
        confirmLabel: 'Đóng bỏ thay đổi',
        danger: true,
      });
      if (!ok) return;
    }
    editorRef?.evictKeyPrefix(relPath);
    const idx = openTabs.findIndex((t) => t.relPath === relPath);
    openTabs = openTabs.filter((t) => t.relPath !== relPath);
    if (activePath === relPath) {
      activePath = openTabs[Math.max(0, idx - 1)]?.relPath ?? null;
      editorViewMode = 'code';
      selectionSnippet = null;
    }
  }

  function askAntigravityAboutFile(relPath: string): void {
    const sel = selectionSnippet;
    const baseName = relPath.split('/').pop() || relPath;
    if (sel && activePath === relPath) {
      const rangeTag =
        sel.startLine === sel.endLine
          ? `L${sel.startLine}`
          : `L${sel.startLine}-L${sel.endLine}`;
      const lang = activeTab?.language && activeTab.language !== 'text' ? activeTab.language : '';
      ui.sendToAgentChat({
        contextLabel: `Code · ${baseName}:${rangeTag}`,
        sourceTab: 'code',
        mode: 'accept-edits',
        directChat: true,
        prompt: `@${relPath}:${rangeTag}\n\`\`\`${lang}\n${sel.text}\n\`\`\`\n`,
      });
    } else {
      ui.sendToAgentChat({
        contextLabel: `Code · ${baseName}`,
        sourceTab: 'code',
        mode: 'plan',
        directChat: true,
        prompt: `@${relPath} `,
      });
    }
  }

  function openExternalFile(relPath: string): void {
    if (!task.repoPath || !relPath) return;
    const abs = `${task.repoPath.replace(/\/$/, '')}/${relPath.replace(/^\//, '')}`;
    void tasks.openPath(abs, true);
  }

  function gitStatusBadge(st: string | null | undefined): { char: string; cls: string } | null {
    if (!st) return null;
    if (st === 'added' || st === 'untracked') return { char: 'U', cls: 'text-success' };
    if (st === 'deleted') return { char: 'D', cls: 'text-danger' };
    if (st === 'renamed') return { char: 'R', cls: 'text-info' };
    return { char: 'M', cls: 'text-warning' };
  }

  function diffLineBg(kind: 'ctx' | 'add' | 'del' | 'hunk' | 'empty'): string {
    if (kind === 'hunk') return 'bg-surface-2/75 text-info';
    if (kind === 'add') return 'bg-success-soft/55 text-success';
    if (kind === 'del') return 'bg-danger-soft/55 text-danger';
    if (kind === 'empty') return 'bg-bg/40 text-muted/40';
    return 'text-fg/85';
  }

  function onQuickSearchKeydown(e: KeyboardEvent): void {
    if (e.key === 'Escape') {
      quickSearch = '';
      return;
    }
    if (quickResults.length === 0) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      quickIdx = (quickIdx + 1) % quickResults.length;
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      quickIdx = (quickIdx - 1 + quickResults.length) % quickResults.length;
    } else if (e.key === 'Enter' && !isImeComposing(e)) {
      e.preventDefault();
      const target = quickResults[quickIdx] ?? quickResults[0];
      if (target) void openFile(target);
    }
  }

  // Initial load when task/repo changes (guarded so unrelated task patches don't wipe open tabs!)
  let loadedTaskKey = '';
  $effect(() => {
    const key = `${task.id}::${task.repoPath || ''}`;
    if (key === loadedTaskKey) return;
    loadedTaskKey = key;
    userPinnedMode = false;
    treeCache = {};
    expandedDirs = {};
    openTabs = [];
    activePath = null;
    editorViewMode = 'code';
    selectionSnippet = null;
    searchCache.clear();
    if (task.repoPath) {
      void loadChangedFiles(true);
      void loadDir('');
    }
  });

  // Auto-refresh changed files list when Git updates in the background (e.g. Antigravity edits a file!)
  let lastGitTickSeen = -1;
  $effect(() => {
    const tick = ui.gitTick;
    if (tick === lastGitTickSeen) return;
    lastGitTickSeen = tick;
    searchCache.clear();
    if (task.repoPath) {
      void loadChangedFiles(false);
    }
  });

  // Reload clean open tabs & tree when switching Git branches
  let lastBranchTickSeen = gitStore.branchSwitchTick;
  $effect(() => {
    const bTick = gitStore.branchSwitchTick;
    if (bTick === lastBranchTickSeen) return;
    lastBranchTickSeen = bTick;
    if (!task.repoPath) return;
    treeCache = {};
    searchCache.clear();
    void loadChangedFiles(false);
    void loadDir('', true);
    const tid = task.id;
    const cleanTabs = openTabs.filter((t) => !t.dirty);
    for (const tab of cleanTabs) {
      void api<RepoFileResponse>(
        `/api/tasks/${encodeURIComponent(tid)}/repo-file?path=${encodeURIComponent(tab.relPath)}`,
      )
        .then((fresh) => {
          if (task.id !== tid) return;
          const liveTab = openTabs.find((x) => x.relPath === tab.relPath);
          if (!liveTab || liveTab.dirty) return;
          editorRef?.evictKeyPrefix(tab.relPath);
          liveTab.savedContent = fresh.content;
          liveTab.initialContent = fresh.content;
          liveTab.headContent = typeof fresh.headContent === 'string' ? fresh.headContent : fresh.content;
          liveTab.lineCount = fresh.lineCount;
          liveTab.reloadSeq += 1;
          if (activePath === tab.relPath) diffSnapshotText = fresh.content;
          openTabs = [...openTabs];
        })
        .catch(() => {
          // File may not exist on the new branch
        });
    }
  });

  // Consume cross-tab deep-link `ui.pendingCodeFile`
  let lastPendingSeq = 0;
  $effect(() => {
    const req = ui.pendingCodeFile;
    if (!req || req.seq === lastPendingSeq) return;
    lastPendingSeq = req.seq;
    void openFile(req.relPath, req.line);
  });

  // Ultra-fast Arke-backed file search (25ms debounce + client LRU + monotonic sequence guard)
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const q = quickSearch.trim();
    const tid = task.id;
    if (searchTimer) clearTimeout(searchTimer);
    if (!q) {
      quickResults = [];
      quickIdx = 0;
      searchingFiles = false;
      return;
    }
    const cacheKey = `${tid}\0${q.toLowerCase()}`;
    const cached = searchCache.get(cacheKey);
    if (cached) {
      quickResults = cached;
      quickIdx = 0;
      searchingFiles = false;
      return;
    }

    const seq = ++searchSeq;
    searchTimer = setTimeout(() => {
      searchingFiles = true;
      void api<{ ok: boolean; files: string[] }>(
        `/api/tasks/${encodeURIComponent(tid)}/repo-files?q=${encodeURIComponent(q)}&limit=35`,
      )
        .then((res) => {
          if (seq !== searchSeq) return;
          const files = res.files ?? [];
          if (searchCache.size >= MAX_SEARCH_CACHE) {
            const oldest = searchCache.keys().next().value;
            if (oldest !== undefined) searchCache.delete(oldest);
          }
          searchCache.set(cacheKey, files);
          quickResults = files;
          quickIdx = 0;
        })
        .catch(() => {
          if (seq === searchSeq) quickResults = [];
        })
        .finally(() => {
          if (seq === searchSeq) searchingFiles = false;
        });
    }, 25);
    return () => {
      if (searchTimer) clearTimeout(searchTimer);
    };
  });
</script>

{#snippet renderTree(dir: string, depth: number)}
  {@const entries = treeCache[dir] ?? []}
  {#each entries as entry (entry.relPath)}
    {@const badge = gitStatusBadge(entry.gitStatus)}
    {#if entry.isDir}
      {@const isOpen = Boolean(expandedDirs[entry.relPath])}
      <button
        type="button"
        onclick={() => void toggleDir(entry.relPath)}
        style={`padding-left: ${8 + depth * 12}px;`}
        class="flex w-full items-center justify-between gap-1.5 py-1 pr-2 text-left font-mono text-[11.5px] text-fg transition-colors hover:bg-surface-2"
      >
        <span class="flex min-w-0 items-center gap-1.5">
          {#if isOpen}
            <ChevronDown size={11} class="shrink-0 text-muted" />
            <FolderOpen size={12.5} class="shrink-0 text-muted" />
          {:else}
            <ChevronRight size={11} class="shrink-0 text-muted" />
            <Folder size={12.5} class="shrink-0 text-muted" />
          {/if}
          <span class="truncate">{entry.name}</span>
        </span>
        {#if badge}
          <span class={cx('shrink-0 text-[10px] font-semibold', badge.cls)}>{badge.char}</span>
        {/if}
      </button>
      {#if isOpen}
        {#if loadingDirs[entry.relPath]}
          <div style={`padding-left: ${24 + depth * 12}px;`} class="py-0.5 font-mono text-[10.5px] text-muted">
            Đang đọc…
          </div>
        {:else}
          {@render renderTree(entry.relPath, depth + 1)}
        {/if}
      {/if}
    {:else}
      {@const isSel = activePath === entry.relPath}
      <button
        type="button"
        onclick={() => void openFile(entry.relPath)}
        style={`padding-left: ${20 + depth * 12}px;`}
        class={cx(
          'flex w-full items-center justify-between gap-1.5 py-1 pr-2 text-left font-mono text-[11.5px] transition-colors',
          isSel ? 'bg-surface-2 font-medium text-fg-strong' : 'text-fg/90 hover:bg-surface',
        )}
      >
        <span class="flex min-w-0 items-center gap-1.5">
          <FileCode2 size={12} class="shrink-0 text-muted" />
          <span class="truncate" title={entry.relPath}>{entry.name}</span>
        </span>
        {#if badge}
          <span class={cx('shrink-0 text-[10px] font-semibold', badge.cls)}>{badge.char}</span>
        {/if}
      </button>
    {/if}
  {/each}
{/snippet}

<div class="flex h-full min-h-0 w-full min-w-0 overflow-hidden bg-bg" bind:clientWidth={workbenchW}>
  {#if !sidebarOpen}
    <!-- Collapsed explorer rail -->
    <div class="flex w-9 shrink-0 flex-col items-center gap-1 border-r border-line bg-bg py-2">
      <button
        type="button"
        onclick={toggleExplorer}
        title="Mở thanh Files / Thay đổi"
        aria-label="Mở thanh Files và Thay đổi"
        class="flex size-7 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
      >
        <PanelLeftOpen size={14} />
      </button>
      {#if changedFiles.length > 0}
        <span class="rounded bg-surface px-1 font-mono text-[9.5px] text-warning tabular-nums" title="Số file thay đổi">{changedFiles.length}</span>
      {/if}
    </div>
  {:else}
  <!-- Left Workbench Sidebar: `Thay đổi (N)` | `Files` -->
  <aside class="flex w-[264px] max-w-[48%] shrink-0 flex-col border-r border-line bg-bg">
    <!-- Top Mode Switcher + Actions -->
    <div class="flex h-10 shrink-0 items-center justify-between gap-1.5 border-b border-line px-2">
      <div class="inline-flex rounded-[5px] border border-line bg-surface p-0.5 font-mono text-[10.5px]">
        <button
          type="button"
          onclick={() => {
            sidebarMode = 'changes';
            userPinnedMode = true;
            void loadChangedFiles(false);
          }}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[4px] px-2 transition-colors',
            sidebarMode === 'changes' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <span>Thay đổi</span>
          {#if changedFiles.length > 0}
            <span class="rounded bg-bg px-1 text-[9.5px] text-warning tabular-nums">{changedFiles.length}</span>
          {/if}
        </button>
        <button
          type="button"
          onclick={() => {
            sidebarMode = 'files';
            userPinnedMode = true;
          }}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[4px] px-2 transition-colors',
            sidebarMode === 'files' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <span>Files</span>
        </button>
      </div>

      <div class="flex items-center gap-0.5">
        <button
          type="button"
          onclick={toggleExplorer}
          title="Thu gọn thanh Files"
          aria-label="Thu gọn thanh Files"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <PanelLeftClose size={12.5} />
        </button>
        <button
          type="button"
          onclick={() => {
            treeCache = {};
            searchCache.clear();
            void loadChangedFiles(false);
            void loadDir('', true);
          }}
          title="Làm mới Git & cây thư mục"
          aria-label="Làm mới Git và cây thư mục"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <RefreshCw size={12} class={loadingChanges ? 'animate-spin' : ''} />
        </button>
      </div>
    </div>

    {#if sidebarMode === 'changes'}
      <!-- Git Changes View: Only files AI / user modified + Selective Quick Commit -->
      <div class="flex min-h-0 flex-1 flex-col overflow-hidden">
        {#if changedFiles.length === 0}
          <div class="flex flex-1 flex-col items-center justify-center gap-2 p-5 text-center text-muted">
            <Check size={20} class="text-success opacity-75" />
            <p class="font-mono text-[11.5px] text-fg-strong">Working tree sạch</p>
            <p class="text-[11px] leading-relaxed">
              Khi {ui.agentLabel} hoặc bạn sửa file, danh sách thay đổi sẽ hiện ngay tại đây để review từng dòng.
            </p>
            <Button
              size="xs"
              variant="outline"
              onclick={() => {
                sidebarMode = 'files';
                userPinnedMode = true;
              }}
            >
              Mở cây thư mục Files
            </Button>
          </div>
        {:else}
          <div class="min-h-0 flex-1 divide-y divide-line/50 overflow-y-auto">
            {#each changedFiles as f (f.relPath)}
              {@const badge = gitStatusBadge(f.status)}
              {@const isSel = activePath === f.relPath}
              {@const parts = f.relPath.split('/')}
              {@const baseName = parts.pop() || f.relPath}
              {@const dirLabel = parts.join('/')}
              <div
                class={cx(
                  'group flex items-center gap-1.5 px-2.5 py-1.5 font-mono transition-colors',
                  isSel ? 'bg-surface-2 text-fg-strong' : 'text-fg hover:bg-surface',
                )}
              >
                <button
                  type="button"
                  onclick={() => void openFile(f.relPath, undefined, true)}
                  class="flex min-w-0 flex-1 flex-col gap-0.5 text-left"
                  title={`${f.relPath} — bấm để mở và xem diff`}
                >
                  <span class="flex items-center justify-between gap-1">
                    <span class="flex min-w-0 items-center gap-1.5">
                      {#if badge}
                        <span class={cx('w-2.5 shrink-0 text-[10px] font-semibold', badge.cls)}>{badge.char}</span>
                      {/if}
                      <span class="truncate text-[11.5px] font-medium">{baseName}</span>
                    </span>
                    <span class="flex shrink-0 items-center gap-1 text-[10px] tabular-nums">
                      {#if f.additions > 0}<span class="text-success">+{f.additions}</span>{/if}
                      {#if f.deletions > 0}<span class="text-danger">-{f.deletions}</span>{/if}
                    </span>
                  </span>
                  {#if dirLabel}
                    <span class="truncate pl-4 text-[9.5px] text-muted">{dirLabel}</span>
                  {/if}
                </button>
                <button
                  type="button"
                  disabled={revertingPath === f.relPath}
                  onclick={() => void revertByPath(f.relPath)}
                  title={`Revert ${baseName} về Git HEAD`}
                  aria-label={`Revert ${f.relPath}`}
                  class="flex size-5 shrink-0 items-center justify-center rounded text-muted opacity-0 transition-opacity group-hover:opacity-100 hover:bg-danger-soft hover:text-danger focus-visible:opacity-100"
                >
                  <RotateCcw size={11} />
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {:else}
      <!-- Files Mode: Arke Quick Finder + Lazy Tree -->
      <div class="border-b border-line/70 p-2">
        <div class="relative">
          <Search size={12} class="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-muted" aria-hidden="true" />
          <input
            type="text"
            bind:value={quickSearch}
            onkeydown={onQuickSearchKeydown}
            aria-label="Tìm nhanh file trong repo"
            placeholder="Tìm file (vd: sub/modal)…"
            class="h-7 w-full rounded-[5px] border border-line bg-surface pr-6 pl-6.5 font-mono text-[11px] text-fg-strong placeholder:text-muted/65 focus:border-line-strong"
          />
          {#if quickSearch}
            <button
              type="button"
              onclick={() => (quickSearch = '')}
              aria-label="Xóa từ khóa tìm file"
              class="absolute top-1/2 right-1.5 -translate-y-1/2 text-muted hover:text-fg-strong"
            >
              <X size={11} />
            </button>
          {/if}
        </div>
      </div>

      <div class="min-h-0 flex-1 overflow-y-auto py-1">
        {#if quickSearch.trim()}
          {#if searchingFiles && quickResults.length === 0}
            <div class="px-3 py-2 font-mono text-[11px] text-muted">Đang tìm…</div>
          {:else if quickResults.length === 0}
            <div class="px-3 py-2 font-mono text-[11px] text-muted">Không tìm thấy file khớp.</div>
          {:else}
            {#each quickResults as rel, ri (rel)}
              <button
                type="button"
                onmousemove={() => (quickIdx = ri)}
                onclick={() => void openFile(rel)}
                class={cx(
                  'flex w-full flex-col gap-0.5 px-2.5 py-1.5 text-left font-mono transition-colors',
                  activePath === rel || ri === quickIdx
                    ? 'bg-surface-2 text-fg-strong'
                    : 'text-fg hover:bg-surface',
                )}
              >
                <span class="truncate text-[11.5px] font-medium">{rel.split('/').pop()}</span>
                <span class="truncate text-[10px] text-muted">{rel}</span>
              </button>
            {/each}
          {/if}
        {:else if !task.repoPath}
          <div class="p-3 text-[11.5px] text-muted">Chưa cấu hình thư mục Repo đích.</div>
        {:else}
          {@render renderTree('', 0)}
        {/if}
      </div>
    {/if}
  </aside>
  {/if}

  <!-- Right Multi-Tab AI Review & Git Editor -->
  <div class="flex min-w-0 flex-1 flex-col overflow-hidden bg-bg">
    <!-- Open Tabs Strip -->
    {#if openTabs.length > 0 || ui.previousTab}
      <div class="flex h-9 shrink-0 items-center overflow-x-auto border-b border-line bg-surface">
        {#if ui.previousTab}
          <button
            type="button"
            onclick={() => ui.returnFromCodeViewer()}
            title="Quay lại tab vừa xem"
            class="flex h-full shrink-0 items-center gap-1.5 border-r border-line bg-bg px-2.5 text-[11px] font-medium text-fg-strong transition-colors hover:bg-surface-2"
          >
            <ArrowLeft size={12} aria-hidden="true" />
            <span>Quay lại</span>
          </button>
        {/if}
        {#each openTabs as tab (tab.relPath)}
          {@const isActive = activePath === tab.relPath}
          <div
            class={cx(
              'group flex h-full max-w-[220px] shrink-0 items-center gap-1.5 border-r border-line px-2.5 font-mono text-[11px] transition-colors',
              isActive ? 'bg-bg font-medium text-fg-strong' : 'bg-surface text-muted hover:bg-surface-2 hover:text-fg',
            )}
          >
            <button
              type="button"
              onclick={() => {
                activePath = tab.relPath;
                editorViewMode = 'code';
                selectionSnippet = null;
              }}
              class="flex min-w-0 flex-1 items-center gap-1.5 truncate text-left"
              title={tab.relPath}
            >
              <span class="truncate">{tab.relPath.split('/').pop()}</span>
              {#if tab.dirty}
                <span class="text-warning" title="Có thay đổi chưa lưu">*</span>
              {/if}
            </button>
            <button
              type="button"
              onclick={(e) => void closeTab(tab.relPath, e)}
              aria-label={`Đóng ${tab.relPath}`}
              class="flex size-4 shrink-0 items-center justify-center rounded text-muted hover:bg-surface-2 hover:text-fg-strong"
            >
              <X size={11} />
            </button>
          </div>
        {/each}
      </div>
    {/if}

    {#if activeTab}
      <!-- File Action Toolbar: Path, Git Diff stats + Hunk Jump, Code|Diff toggle, Ask AI, Revert, Save -->
      <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line/70 bg-bg px-3 py-1.5 font-mono text-[11px]">
        <div class="flex min-w-0 items-center gap-2 text-muted">
          <span class="truncate text-fg-strong" title={activeTab.relPath}>{activeTab.relPath}</span>
          {#if !activeTab.binary}
            {#if diffSummary.hunkCount > 0}
              <span class="inline-flex shrink-0 items-center gap-1 rounded-[4px] border border-line bg-surface px-1.5 py-0.5 text-[10px] tabular-nums">
                {#if diffSummary.added > 0}<span class="text-success">+{diffSummary.added}</span>{/if}
                {#if diffSummary.modified > 0}<span class="text-warning">~{diffSummary.modified}</span>{/if}
                {#if diffSummary.deleted > 0}<span class="text-danger">-{diffSummary.deleted}</span>{/if}
                <span class="text-muted/70">
                  {activeTab.isGitRepo ? 'HEAD' : 'phiên'}
                </span>
              </span>
            {:else}
              <span class="hidden text-[10.5px] sm:inline">· {activeTab.lineCount} dòng</span>
            {/if}
          {/if}
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          {#if !activeTab.binary}
            <!-- Code | Diff Toggle -->
            <div class="inline-flex rounded-[5px] border border-line bg-surface p-0.5 text-[10.5px]">
              <button
                type="button"
                onclick={() => switchEditorViewMode('code')}
                class={cx(
                  'inline-flex h-5.5 items-center gap-1 rounded-[3px] px-2 transition-colors',
                  editorViewMode === 'code' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                )}
              >
                <FileCode2 size={10.5} />
                <span>Code</span>
              </button>
              <button
                type="button"
                onclick={() => switchEditorViewMode('diff')}
                class={cx(
                  'inline-flex h-5.5 items-center gap-1 rounded-[3px] px-2 transition-colors',
                  editorViewMode === 'diff' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                )}
              >
                <FileDiff size={10.5} />
                <span>Diff</span>
              </button>
            </div>
          {/if}

          <Button
            size="xs"
            variant={selectionSnippet ? 'primary' : 'ghost'}
            icon={MessageSquarePlus}
            onclick={() => askAntigravityAboutFile(activeTab.relPath)}
            title={selectionSnippet
              ? `Gửi đoạn đã chọn (L${selectionSnippet.startLine}–L${selectionSnippet.endLine}) sang ${ui.agentLabel} Chat`
              : `Mở ${ui.agentLabel} Chat với @file này`}
          >
            {selectionSnippet
              ? `Sửa AI (L${selectionSnippet.startLine}${selectionSnippet.endLine > selectionSnippet.startLine ? `–${selectionSnippet.endLine}` : ''})`
              : 'Hỏi AI'}
          </Button>
          <Button
            size="xs"
            variant="outline"
            icon={RotateCcw}
            loading={revertingFile}
            onclick={() => void revertByPath(activeTab.relPath)}
            title="Hoàn tác thay đổi file về Git HEAD"
          >
            Revert
          </Button>
          <Button
            size="xs"
            variant={activeDirty ? 'primary' : 'outline'}
            icon={Save}
            loading={savingFile}
            disabled={!activeDirty || activeTab.binary}
            onclick={() => void saveActiveFile()}
          >
            Lưu (⌘S)
          </Button>
          <button
            type="button"
            onclick={() => openExternalFile(activeTab.relPath)}
            title="Mở file bằng IDE ngoài / Finder"
            aria-label="Mở bằng IDE ngoài"
            class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-surface text-muted hover:text-fg-strong"
          >
            <ExternalLink size={11.5} />
          </button>
        </div>
      </div>

      <!-- Editor or Live Inline Diff Surface -->
      <div class="relative min-h-0 flex-1 overflow-hidden">
        {#if activeTab.binary}
          <div class="flex h-full flex-col items-center justify-center gap-2 p-6 text-center font-mono text-[12px] text-muted">
            <p>File nhị phân không hỗ trợ sửa văn bản trực tiếp.</p>
            <Button size="xs" variant="outline" icon={ExternalLink} onclick={() => openExternalFile(activeTab.relPath)}>
              Mở bằng ứng dụng ngoài
            </Button>
          </div>
        {:else}
          {#if editorViewMode === 'diff'}
            <!-- Instant Live Inline Diff against Git HEAD (or Session Baseline) -->
            <div class="flex h-full min-h-0 flex-col overflow-hidden bg-bg">
              <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line/60 bg-surface px-3.5 py-1.5 font-mono text-[10.5px] text-muted">
                <span>
                  So sánh trực tiếp với {activeTab.isGitRepo ? 'Git HEAD' : 'bản gốc lúc mở file'}
                  {#if activeDirty}
                    <span class="ml-1 text-warning">(bao gồm sửa chưa lưu)</span>
                  {/if}
                </span>
              </div>

              <div class="min-h-0 flex-1 overflow-auto p-3">
                {#if liveDiffViews.unified.length === 0}
                  <div class="flex h-full flex-col items-center justify-center gap-1.5 font-mono text-[12px] text-muted">
                    <Check size={18} class="text-success" />
                    <span>File hiện khớp 100% với {activeTab.isGitRepo ? 'Git HEAD' : 'bản gốc lúc mở'}.</span>
                  </div>
                {:else}
                  <div class="lh-code-block overflow-x-auto font-mono text-[11.5px] leading-[1.55]">
                    {#each liveDiffViews.unified as ln, li (li)}
                      <div class={cx('flex', diffLineBg(ln.kind))}>
                        <span class="w-10 shrink-0 pr-1.5 text-right text-[10px] text-muted/60 select-none tabular-nums">
                          {ln.oldLine ?? ''}
                        </span>
                        <span class="w-10 shrink-0 border-r border-line/50 pr-2 text-right text-[10px] text-muted/60 select-none tabular-nums">
                          {ln.newLine ?? ''}
                        </span>
                        <span class="w-4 shrink-0 text-center select-none">
                          {ln.kind === 'add' ? '+' : ln.kind === 'del' ? '-' : ln.kind === 'hunk' ? '' : ' '}
                        </span>
                        <span class="flex-1 pr-2.5 whitespace-pre">{ln.text || ' '}</span>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>
          {/if}

          <!-- Keep CodeMirror mounted while viewing Diff so undo history, cursor & unsaved edits persist cleanly -->
          <div class={cx('h-full w-full', editorViewMode === 'diff' && 'hidden')}>
            <CodeMirrorEditor
              bind:this={editorRef}
              docKey={`${activeTab.relPath}#${activeTab.reloadSeq}`}
              initialValue={activeTab.initialContent}
              savedValue={activeTab.savedContent}
              diffBaseline={activeDiffBaseline}
              language={activeTab.language}
              targetLine={activeTab.targetLine}
              targetLineSeq={activeTab.targetLineSeq}
              autoJumpFirstChange={activeTab.autoJumpFirstChange}
              onDirtyChange={handleDirtyChange}
              onDiffSummary={(s) => (diffSummary = s)}
              onSelectionChange={(sel) => (selectionSnippet = sel)}
              onSave={() => void saveActiveFile()}
            />

            {#if selectionSnippet && editorViewMode === 'code'}
              <div class="absolute right-4 bottom-4 z-20 flex items-center gap-1.5 rounded-md border border-line-strong bg-surface px-2.5 py-1.5 shadow-sm">
                <span class="font-mono text-[10.5px] text-muted tabular-nums">
                  L{selectionSnippet.startLine}{selectionSnippet.endLine > selectionSnippet.startLine ? `–${selectionSnippet.endLine}` : ''}
                </span>
                <Button
                  size="xs"
                  variant="primary"
                  icon={MessageSquarePlus}
                  onclick={() => askAntigravityAboutFile(activeTab.relPath)}
                >
                  Hỏi / Sửa đoạn này bằng AI
                </Button>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {:else}
      <!-- Empty Editor Landing -->
      <div class="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center text-muted">
        <FileCode2 size={28} class="opacity-45" />
        <div class="max-w-md">
          <p class="text-[13.5px] font-medium text-fg-strong">Xem nhanh Code &amp; Diff</p>
          <p class="mt-1 text-[12px] leading-relaxed">
            {loadingFile
              ? 'Đang mở file…'
              : `Mở file từ danh sách Thay đổi Git (tự nhảy tới dòng sửa + vạch màu xanh/vàng/đỏ) hoặc tìm nhanh ở tab Files. Bôi đen đoạn code bất kỳ để gửi thẳng sang ${ui.agentLabel} Chat, chuyển nhanh Code | Diff, hoặc nhấn Ctrl+\` mở Terminal.`}
          </p>
        </div>
      </div>
    {/if}
  </div>
</div>
