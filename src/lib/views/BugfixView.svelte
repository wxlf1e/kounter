<script lang="ts">
  import {
    AlertTriangle,
    Bug,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Copy,
    Flame,
    GitCommitHorizontal,
    ImagePlus,
    Layers,
    ListChecks,
    Loader2,
    MessageSquare,
    Network,
    Play,
    Plus,
    RefreshCw,
    RotateCcw,
    Search,
    ShieldAlert,
    ShieldCheck,
    SlidersHorizontal,
    Trash2,
    Wrench,
    X,
    Zap,
  } from '@lucide/svelte';
  import { onDestroy, tick, type Component } from 'svelte';
  import { api, taskFileUrl } from '../api';
  import {
    chooseBugfixEffort,
    formatBugDescription,
    parseBugDescriptionPatch,
    shouldResetConversationForFix,
    shouldShowFixBriefCard,
    summarizeNetworkSnippet,
  } from '../bugfixHelpers';
  import { clusterBugsByRootCause, formatBugRepliesAsTsv } from '../bugfixCluster';
  import BugCommitDialog from '../components/bugfix/BugCommitDialog.svelte';
  import BugFixBriefCard from '../components/bugfix/BugFixBriefCard.svelte';
  import BugInlineDiffCard from '../components/bugfix/BugInlineDiffCard.svelte';
  import BugTraceCard from '../components/bugfix/BugTraceCard.svelte';
  import Badge from '../components/ui/Badge.svelte';
  import Button from '../components/ui/Button.svelte';
  import Select, { type SelectOption } from '../components/ui/Select.svelte';
  import { agent } from '../stores/agent.svelte';
  import { gitStore } from '../stores/git.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    BatchConflictReport,
    BugBatchStrategy,
    BugCategory,
    BugItem,
    BugStatus,
    BugfixStateResponse,
    BugfixWorkspace,
    CommitExecuteResponse,
    FeatureGraphPayload,
    ParsedBugDraft,
    Task,
  } from '../types';
  import { buildBugfixMcpPrompt, handoffToIde } from '../ideHandoff';
  import { copyText } from '../native';
  import { cx, errMessage, modKey, type Tone } from '../utils';

  let { task }: { task: Task } = $props();

  type ViewMode = 'queue' | 'graph';
  type StatusFilter = 'all' | 'open' | 'be_issue' | 'ready_to_test' | 'done' | 'failed' | 'committed';
  type EditableBugStatus = 'open' | 'ready_to_test' | 'done' | 'failed' | 'be_issue';

  const CATEGORY_OPTIONS: SelectOption[] = [
    { value: 'logic-state', label: 'Logic / State' },
    { value: 'ui-style', label: 'UI / CSS' },
    { value: 'api-data', label: 'API / Dữ liệu' },
    { value: 'navigation-guard', label: 'Điều hướng / Cache' },
    { value: 'i18n-text', label: 'i18n / Text' },
  ];

  const EDITABLE_STATUS_OPTIONS: SelectOption[] = [
    { value: 'open', label: 'Chờ sửa' },
    { value: 'be_issue', label: 'Lỗi BE' },
    { value: 'ready_to_test', label: 'Cần test' },
    { value: 'done', label: 'Đã xong' },
    { value: 'failed', label: 'Vẫn lỗi' },
  ];

  // Core workspace state
  let viewMode = $state<ViewMode>('queue');
  let workspace = $state<BugfixWorkspace | null>(null);
  let graph = $state<FeatureGraphPayload | null>(null);
  let conflicts = $state<BatchConflictReport>({ conflicts: [], waves: [] });
  let dirtyFiles = $state<string[]>([]);
  let loading = $state(false);
  let loadError = $state('');
  let rebuildingGraph = $state(false);

  // Queue / Selection / Intake composer
  let statusFilter = $state<StatusFilter>('all');
  let selectedBugId = $state<string | null>(null);
  let checkedBugIds = $state<string[]>([]);
  let pasteOpen = $state(false);
  let rawPasteText = $state('');
  let pasteTextareaEl = $state<HTMLTextAreaElement | null>(null);
  let parsedPreview = $state<ParsedBugDraft[]>([]);
  let parsingPreview = $state(false);
  let addingBugs = $state(false);
  let strategy = $state<BugBatchStrategy>('fast');
  let warmSessionEnabled = $state(true);
  let autoHealEnabled = $state(true);
  let resettingWarmSession = $state(false);
  let advancedOpen = $state(false);

  const SAMPLE_BUGS = [
    '1. HT: Bấm "Thử lại" ở bước thanh toán thì giỏ hàng bị xóa trắng',
    'MM: Giữ nguyên các gói đã chọn sau khi bấm Thử lại',
    '',
    '2. HT: Ô tìm kiếm vẫn hiển thị kết quả cũ khi đã xóa hết từ khóa',
    'MM: Xóa hết từ khóa thì hiển thị lại toàn bộ danh sách',
  ].join('\n');

  async function fillSampleBugs(): Promise<void> {
    rawPasteText = SAMPLE_BUGS;
    await openAddBugBox();
  }
  let deletingInvariantId = $state('');
  let clustersExpanded = $state(false);

  const warmTurns = $derived(workspace?.warmSessionTurns ?? 0);
  const hasWarmSession = $derived(Boolean(workspace?.warmConversationId));
  const invariants = $derived(workspace?.invariants ?? []);

  // Detail drafts (unified description + network snippet + category)
  let editDescription = $state('');
  let editCategory = $state<BugCategory>('logic-state');
  let editNetworkSnippet = $state('');
  let networkExpanded = $state(false);
  let savingDetail = $state(false);
  let uploadingForBug = $state<string | null>(null);

  let activeEditorBugId = '';
  let descriptionDirty = false;
  let networkDirty = false;
  let descTextareaEl = $state<HTMLTextAreaElement | null>(null);
  let networkTextareaEl = $state<HTMLTextAreaElement | null>(null);

  // Timers
  let parseTimer: ReturnType<typeof setTimeout> | null = null;
  let descSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let networkSaveTimer: ReturnType<typeof setTimeout> | null = null;

  // Graph focus, Commit dialog & Run states
  let graphFocusBugId = $state('');
  let commitDialogOpen = $state(false);
  let runningFix = $state(false);
  let runningTrace = $state(false);
  let GraphCanvasComp = $state<Component<
    {
      taskId: string;
      repoPath: string;
      graph: FeatureGraphPayload | null;
      bugs: BugItem[];
      focusBugId?: string;
      rebuilding: boolean;
      onRebuild: () => void;
      onSelectBug: (bugId: string) => void;
    },
    Record<string, never>,
    'focusBugId'
  > | null>(null);
  let loadingGraphCanvas = $state(false);
  let graphCanvasError = $state('');

  function loadGraphCanvas(): void {
    if (GraphCanvasComp || loadingGraphCanvas) return;
    loadingGraphCanvas = true;
    graphCanvasError = '';
    void import('../components/bugfix/FeatureGraphCanvas.svelte')
      .then((mod) => {
        GraphCanvasComp = mod.default;
      })
      .catch((err) => {
        graphCanvasError = errMessage(err);
      })
      .finally(() => {
        loadingGraphCanvas = false;
      });
  }

  $effect(() => {
    if (viewMode !== 'graph' || GraphCanvasComp || loadingGraphCanvas || graphCanvasError) return;
    loadGraphCanvas();
  });

  onDestroy(() => {
    if (activeEditorBugId) {
      void flushPendingEditsForBug(activeEditorBugId);
    }
    if (parseTimer) clearTimeout(parseTimer);
    if (descSaveTimer) clearTimeout(descSaveTimer);
    if (networkSaveTimer) clearTimeout(networkSaveTimer);
  });

  const bugs = $derived(workspace?.bugs ?? []);
  const selectedBug = $derived(bugs.find((b) => b.id === selectedBugId) ?? null);
  const doneBugs = $derived(bugs.filter((b) => b.status === 'done'));
  const isAgentRunning = $derived(task.status === 'running');
  const isBusy = $derived(isAgentRunning || runningFix || runningTrace);

  const counts = $derived.by(() => {
    let open = 0;
    let beIssue = 0;
    let ready = 0;
    let done = 0;
    let failed = 0;
    let committed = 0;
    for (const b of bugs) {
      if (b.status === 'open' || b.status === 'tracing' || b.status === 'fixing') open++;
      else if (b.status === 'be_issue') beIssue++;
      else if (b.status === 'ready_to_test') ready++;
      else if (b.status === 'done') done++;
      else if (b.status === 'failed') failed++;
      else if (b.status === 'committed') committed++;
    }
    return { all: bugs.length, open, beIssue, ready, done, failed, committed };
  });

  const filterTabs = $derived.by(() => {
    const tabs: { id: StatusFilter; label: string; count: number }[] = [
      { id: 'all', label: 'Tất cả', count: counts.all },
      { id: 'open', label: 'Chờ', count: counts.open },
      { id: 'be_issue', label: 'Lỗi BE', count: counts.beIssue },
      { id: 'ready_to_test', label: 'Cần test', count: counts.ready },
      { id: 'done', label: 'Xong', count: counts.done },
    ];
    if (counts.failed > 0) {
      tabs.push({ id: 'failed', label: 'Vẫn lỗi', count: counts.failed });
    }
    if (counts.committed > 0) {
      tabs.push({ id: 'committed', label: 'Đã commit', count: counts.committed });
    }
    return tabs;
  });

  const filteredBugs = $derived.by(() => {
    if (statusFilter === 'all') return bugs;
    if (statusFilter === 'open') {
      return bugs.filter((b) => b.status === 'open' || b.status === 'tracing' || b.status === 'fixing');
    }
    return bugs.filter((b) => b.status === statusFilter);
  });

  const scopeOptions = $derived.by<SelectOption[]>(() => {
    const dirs = graph?.featureDirs ?? [];
    const opts: SelectOption[] = dirs.map((d) => ({
      value: d,
      label: d.replace(/^src\/app\/features\//, ''),
      hint: d,
    }));
    const cur = graph?.scopeDir || workspace?.scopeDir || '';
    if (cur && !opts.some((o) => o.value === cur)) {
      opts.unshift({ value: cur, label: cur.replace(/^src\/app\/features\//, ''), hint: cur });
    }
    return opts;
  });

  const fixableCheckedIds = $derived(
    checkedBugIds.filter((id) => {
      const b = bugs.find((x) => x.id === id);
      return isBatchFixable(b);
    }),
  );

  const rootCauseClusters = $derived(clusterBugsByRootCause(bugs, conflicts.conflicts));

  const replyExportTargets = $derived.by(() => {
    if (checkedBugIds.length > 0) {
      const set = new Set(checkedBugIds);
      return bugs.filter((b) => set.has(b.id));
    }
    const replied = bugs.filter(
      (b) => b.status === 'done' || b.status === 'committed' || b.status === 'ready_to_test' || b.status === 'be_issue',
    );
    return replied.length > 0 ? replied : filteredBugs;
  });

  const checkedConflictSummary = $derived.by(() => {
    if (fixableCheckedIds.length <= 1) return '';
    const checkedSet = new Set(fixableCheckedIds);
    const matches = (conflicts.conflicts ?? []).filter(
      (cg) => cg.bugIds.filter((id) => checkedSet.has(id)).length >= 2,
    );
    if (matches.length === 0) return '';
    const first = matches[0];
    const sharedIds = first.bugIds.filter((id) => checkedSet.has(id)).join(' + ');
    const target = first.sharedStores[0] || first.sharedFiles[0] || 'file dùng chung';
    const shortTarget = target.split('/').pop() || target;
    return `${sharedIds} cùng đụng ${shortTarget} — nên cân nhắc sửa lần lượt để tránh xung đột.`;
  });

  const networkSummary = $derived(summarizeNetworkSnippet(editNetworkSnippet));

  const statusDropdownOptions = $derived.by<SelectOption[]>(() => {
    if (!selectedBug) return EDITABLE_STATUS_OPTIONS;
    if (
      selectedBug.status === 'tracing' ||
      selectedBug.status === 'fixing' ||
      selectedBug.status === 'committed'
    ) {
      return [
        ...EDITABLE_STATUS_OPTIONS,
        { value: selectedBug.status, label: statusLabel(selectedBug.status), disabled: true },
      ];
    }
    return EDITABLE_STATUS_OPTIONS;
  });

  const isStatusLocked = $derived(
    !selectedBug ||
      selectedBug.status === 'tracing' ||
      selectedBug.status === 'fixing' ||
      selectedBug.status === 'committed',
  );

  const isSelectedActionDisabled = $derived(
    !selectedBug ||
      isBusy ||
      selectedBug.status === 'committed' ||
      selectedBug.status === 'tracing' ||
      selectedBug.status === 'fixing',
  );

  const isSelectedFixDisabled = $derived(
    isSelectedActionDisabled || selectedBug?.status === 'be_issue',
  );

  function isBatchFixable(bug: BugItem | undefined | null): boolean {
    return Boolean(bug && bug.status !== 'be_issue' && bug.status !== 'committed');
  }

  function resizeDescriptionTextarea(): void {
    if (!descTextareaEl) return;
    descTextareaEl.style.height = 'auto';
    const nextHeight = Math.max(82, Math.min(260, descTextareaEl.scrollHeight));
    descTextareaEl.style.height = `${nextHeight}px`;
  }

  async function openAddBugBox(): Promise<void> {
    viewMode = 'queue';
    pasteOpen = true;
    await tick();
    pasteTextareaEl?.focus();
    pasteTextareaEl?.scrollIntoView({ block: 'nearest' });
  }

  async function focusNetworkSnippetBox(): Promise<void> {
    networkExpanded = true;
    await tick();
    networkTextareaEl?.focus();
    networkTextareaEl?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }

  // Reset conditional filter back to 'all' if its count drops to 0
  $effect(() => {
    if (statusFilter === 'failed' && counts.failed === 0) {
      statusFilter = 'all';
    } else if (statusFilter === 'committed' && counts.committed === 0) {
      statusFilter = 'all';
    }
  });

  // Sync unified editor drafts with selectedBug without overwriting active local typing
  $effect(() => {
    const b = selectedBug;
    if (!b) {
      activeEditorBugId = '';
      descriptionDirty = false;
      networkDirty = false;
      editDescription = '';
      editNetworkSnippet = '';
      networkExpanded = false;
      return;
    }

    const switchingBug = b.id !== activeEditorBugId;
    if (switchingBug) {
      const prevId = activeEditorBugId;
      if (prevId) {
        void flushPendingEditsForBug(prevId);
      }
      activeEditorBugId = b.id;
      descriptionDirty = false;
      networkDirty = false;
      editDescription = formatBugDescription(b);
      editCategory = b.category || 'logic-state';
      editNetworkSnippet = b.networkSnippet ?? '';
      networkExpanded = Boolean((b.networkSnippet ?? '').trim());
      void tick().then(() => resizeDescriptionTextarea());
      return;
    }

    editCategory = b.category || 'logic-state';
    if (!descriptionDirty && document.activeElement !== descTextareaEl) {
      const formatted = formatBugDescription(b);
      if (editDescription !== formatted) {
        editDescription = formatted;
        void tick().then(() => resizeDescriptionTextarea());
      }
    }
    if (!networkDirty && document.activeElement !== networkTextareaEl) {
      const serverSnippet = b.networkSnippet ?? '';
      if (editNetworkSnippet !== serverSnippet) {
        editNetworkSnippet = serverSnippet;
        if (serverSnippet.trim()) {
          networkExpanded = true;
        }
      }
    }
  });

  // Load workspace on task switch
  $effect(() => {
    const tid = task.id;
    if (!tid) return;
    void loadState(tid, false);
  });

  // Auto-refresh when Antigravity finishes a run on this task
  let lastSeenAgySeq = 0;
  $effect(() => {
    const done = ui.lastAgyDone;
    if (!done || done.seq === lastSeenAgySeq) return;
    lastSeenAgySeq = done.seq;
    if (done.taskId === task.id) {
      void loadState(task.id, false);
    }
  });

  // Fallback refresh when task.status transitions out of running
  let prevTaskStatus = $state('');
  $effect(() => {
    const st = task.status;
    if (prevTaskStatus === 'running' && st !== 'running') {
      void loadState(task.id, false);
    }
    prevTaskStatus = st;
  });

  // Debounced live parse preview when pasting HT:/MM:
  $effect(() => {
    const txt = rawPasteText;
    if (parseTimer) clearTimeout(parseTimer);
    if (!txt.trim()) {
      parsedPreview = [];
      return;
    }
    parseTimer = setTimeout(() => {
      void previewParse(txt);
    }, 240);
    return () => {
      if (parseTimer) clearTimeout(parseTimer);
    };
  });

  let loadSeq = 0;
  async function loadState(tid: string, forceRefresh = false): Promise<void> {
    const seq = ++loadSeq;
    loading = true;
    loadError = '';
    try {
      const qs = forceRefresh ? '?refresh=1' : '';
      const res = await api<BugfixStateResponse>(`/api/tasks/${encodeURIComponent(tid)}/bugfix${qs}`);
      if (seq !== loadSeq || task.id !== tid) return;
      applyStateResponse(res);
    } catch (err) {
      if (seq !== loadSeq || task.id !== tid) return;
      loadError = errMessage(err);
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  let lastBugfixBranchTick = gitStore.branchSwitchTick;
  $effect(() => {
    const bTick = gitStore.branchSwitchTick;
    if (bTick === lastBugfixBranchTick) return;
    lastBugfixBranchTick = bTick;
    if (task.repoPath) {
      void loadState(task.id, true);
    }
  });

  function applyStateResponse(res: BugfixStateResponse): void {
    workspace = res.workspace;
    graph = res.graph;
    conflicts = res.conflicts ?? { conflicts: [], waves: [] };
    dirtyFiles = res.dirtyFiles ?? [];
    if (
      res.workspace.strategy === 'fast' ||
      res.workspace.strategy === 'sequential' ||
      res.workspace.strategy === 'plan-only' ||
      (res.workspace.strategy === 'smart-waves' && Boolean(res.workspace.lastRunId))
    ) {
      strategy = res.workspace.strategy;
    }
    const list = res.workspace.bugs ?? [];
    if (list.length === 0) {
      pasteOpen = true;
      selectedBugId = null;
    } else if (!selectedBugId || !list.some((b) => b.id === selectedBugId)) {
      selectedBugId = list[0].id;
    }
    checkedBugIds = checkedBugIds.filter((id) => {
      const found = list.find((b) => b.id === id);
      return isBatchFixable(found);
    });
  }

  async function rebuildGraph(scopeDir?: string): Promise<void> {
    rebuildingGraph = true;
    try {
      const res = await api<BugfixStateResponse>(`/api/tasks/${encodeURIComponent(task.id)}/bugfix/graph/rebuild`, {
        method: 'POST',
        body: scopeDir ? { scopeDir } : {},
      });
      applyStateResponse(res);
      toasts.success(
        `Đã quét ${res.graph.nodeCount} node · ${res.graph.edgeCount} cạnh · ${res.graph.i18nCount} i18n (${res.graph.buildMs}ms)`,
      );
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Quét Bản đồ lỗi' });
    } finally {
      rebuildingGraph = false;
    }
  }

  async function previewParse(rawText: string): Promise<void> {
    parsingPreview = true;
    try {
      const res = await api<{ ok: boolean; drafts: ParsedBugDraft[] }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/parse`,
        { method: 'POST', body: { rawText } },
      );
      parsedPreview = res.drafts ?? [];
    } catch {
      parsedPreview = [];
    } finally {
      parsingPreview = false;
    }
  }

  async function addParsedBugs(autoFixAfter = false): Promise<void> {
    if (addingBugs || !rawPasteText.trim()) return;
    addingBugs = true;
    let addedToFix: string[] = [];
    try {
      const res = await api<BugfixStateResponse & { addedIds?: string[] }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs`,
        {
          method: 'POST',
          body: { rawText: rawPasteText },
        },
      );
      applyStateResponse(res);
      rawPasteText = '';
      parsedPreview = [];
      pasteOpen = false;
      const added = res.addedIds ?? [];
      if (added.length > 0) {
        selectedBugId = added[0];
        checkedBugIds = [...new Set([...checkedBugIds, ...added])];
        addedToFix = added;
        if (!autoFixAfter) {
          toasts.success(`Đã thêm ${added.length} bug và định vị trên Bản đồ`);
        }
      }
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Không thể tách bug' });
    } finally {
      addingBugs = false;
    }
    if (autoFixAfter && addedToFix.length > 0 && !isAgentRunning) {
      await runFixForBugs(addedToFix, 'fast');
    }
  }

  async function saveBugPatch(bugId: string, patch: Record<string, unknown>, reloadFull = false): Promise<void> {
    savingDetail = true;
    try {
      const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bugId)}`,
        { method: 'PATCH', body: patch },
      );
      workspace = res.workspace;
      if (reloadFull) {
        void loadState(task.id, false);
      }
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      savingDetail = false;
    }
  }

  async function flushDescriptionSave(bugId: string): Promise<void> {
    if (descSaveTimer) {
      clearTimeout(descSaveTimer);
      descSaveTimer = null;
    }
    if (!descriptionDirty) return;
    const rawSnapshot = editDescription;
    const b = bugs.find((x) => x.id === bugId);
    if (!b) {
      descriptionDirty = false;
      return;
    }
    const parsed = parseBugDescriptionPatch(rawSnapshot);
    const nextTitle = parsed.title || b.id;
    const unchanged =
      nextTitle === b.title &&
      parsed.ht === b.ht &&
      parsed.mm === b.mm &&
      parsed.extraContext === (b.extraContext || '');
    if (unchanged) {
      descriptionDirty = false;
      return;
    }
    descriptionDirty = false;
    await saveBugPatch(
      bugId,
      {
        title: nextTitle,
        ht: parsed.ht,
        mm: parsed.mm,
        extraContext: parsed.extraContext,
      },
      false,
    );
  }

  async function flushNetworkSave(bugId: string): Promise<void> {
    if (networkSaveTimer) {
      clearTimeout(networkSaveTimer);
      networkSaveTimer = null;
    }
    if (!networkDirty) return;
    const rawSnapshot = editNetworkSnippet;
    const b = bugs.find((x) => x.id === bugId);
    if (!b) {
      networkDirty = false;
      return;
    }
    if (rawSnapshot === (b.networkSnippet ?? '')) {
      networkDirty = false;
      return;
    }
    networkDirty = false;
    await saveBugPatch(bugId, { networkSnippet: rawSnapshot }, false);
  }

  async function flushPendingEditsForBug(bugId: string): Promise<void> {
    await Promise.all([flushDescriptionSave(bugId), flushNetworkSave(bugId)]);
  }

  function handleDescriptionInput(value: string): void {
    editDescription = value;
    descriptionDirty = true;
    resizeDescriptionTextarea();
    const bugId = selectedBug?.id;
    if (!bugId) return;
    if (descSaveTimer) clearTimeout(descSaveTimer);
    descSaveTimer = setTimeout(() => {
      descSaveTimer = null;
      void flushDescriptionSave(bugId);
    }, 450);
  }

  function handleNetworkInput(value: string): void {
    editNetworkSnippet = value;
    networkDirty = true;
    const bugId = selectedBug?.id;
    if (!bugId) return;
    if (networkSaveTimer) clearTimeout(networkSaveTimer);
    networkSaveTimer = setTimeout(() => {
      networkSaveTimer = null;
      void flushNetworkSave(bugId);
    }, 450);
  }

  async function clearNetworkSnippet(): Promise<void> {
    const bugId = selectedBug?.id;
    if (!bugId) return;
    if (networkSaveTimer) {
      clearTimeout(networkSaveTimer);
      networkSaveTimer = null;
    }
    editNetworkSnippet = '';
    networkDirty = false;
    await saveBugPatch(bugId, { networkSnippet: '' }, false);
  }

  async function deleteBug(bug: BugItem, e?: MouseEvent): Promise<void> {
    e?.stopPropagation();
    const ok = await ui.confirm({
      title: `Xóa ${bug.id}?`,
      message: `Xóa bug "${bug.title}" cùng ảnh đính kèm và lịch sử sửa của nó khỏi danh sách.`,
      confirmLabel: 'Xóa bug',
      danger: true,
    });
    if (!ok) return;
    try {
      const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bug.id)}`,
        { method: 'DELETE' },
      );
      workspace = res.workspace;
      checkedBugIds = checkedBugIds.filter((id) => id !== bug.id);
      if (selectedBugId === bug.id) {
        selectedBugId = res.workspace.bugs[0]?.id ?? null;
      }
      toasts.show(`Đã xóa ${bug.id}`);
      void loadState(task.id, false);
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  async function updateBugStatus(
    bugId: string,
    status: EditableBugStatus,
  ): Promise<void> {
    try {
      const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bugId)}/status`,
        {
          method: 'POST',
          body: { status },
        },
      );
      workspace = res.workspace;
      if (status === 'be_issue') {
        checkedBugIds = checkedBugIds.filter((id) => id !== bugId);
        toasts.show(`${bugId} đã đánh dấu Lỗi BE`);
      } else if (status === 'done') {
        toasts.success(`${bugId} đã đánh dấu Đã xong · Sẵn sàng Commit`);
      }
      void loadState(task.id, false);
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  async function submitBugFail(
    bugId: string,
    note: string,
    images: { mimeType: string; base64: string; label: string }[],
  ): Promise<void> {
    const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
      `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bugId)}/status`,
      {
        method: 'POST',
        body: {
          status: 'failed',
          failNote: note,
          images,
        },
      },
    );
    workspace = res.workspace;
    await loadState(task.id, false);
  }

  function fileToBase64(file: File): Promise<{ mimeType: string; base64: string; name: string }> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const str = String(reader.result || '');
        const comma = str.indexOf(',');
        const b64 = comma >= 0 ? str.slice(comma + 1) : str;
        resolve({
          mimeType: file.type || 'image/png',
          base64: b64,
          name: file.name || 'screenshot.png',
        });
      };
      reader.onerror = () => reject(new Error('Không thể đọc file ảnh'));
      reader.readAsDataURL(file);
    });
  }

  async function uploadImagesToBug(bugId: string, files: File[]): Promise<void> {
    const imgs = files.filter((f) => f.type.startsWith('image/'));
    if (imgs.length === 0) return;
    uploadingForBug = bugId;
    try {
      for (const f of imgs) {
        const data = await fileToBase64(f);
        const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
          `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bugId)}/attachments`,
          {
            method: 'POST',
            body: {
              target: 'original',
              mimeType: data.mimeType,
              base64: data.base64,
              label: data.name,
            },
          },
        );
        workspace = res.workspace;
      }
      toasts.success(`Đã gắn ${imgs.length} ảnh vào ${bugId}`);
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Gắn ảnh thất bại' });
    } finally {
      uploadingForBug = null;
    }
  }

  function onPasteImage(e: ClipboardEvent, bugId: string): void {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === 'file' && item.type.startsWith('image/')) {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      void uploadImagesToBug(bugId, files);
    }
  }

  function onFileInputChange(e: Event & { currentTarget: HTMLInputElement }, bugId: string): void {
    const list = e.currentTarget.files;
    if (!list || list.length === 0) return;
    const files = Array.from(list);
    e.currentTarget.value = '';
    void uploadImagesToBug(bugId, files);
  }

  async function removeAttachment(bugId: string, fileName: string, e: MouseEvent): Promise<void> {
    e.stopPropagation();
    try {
      const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bugId)}/attachments`,
        {
          method: 'DELETE',
          body: { target: 'original', fileName },
        },
      );
      workspace = res.workspace;
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  async function traceBug(bugId: string): Promise<void> {
    if (runningTrace || runningFix || isAgentRunning) return;
    runningTrace = true;
    try {
      await flushPendingEditsForBug(bugId);
      if (ui.aiMode === 'ide-mcp') {
        await handoffToIde(buildBugfixMcpPrompt(task, [bugId], 'trace'), `Soi FE/BE ${bugId}`);
        return;
      }
      agent.set(task.id, `Đang soi luồng FE hay BE cho ${bugId}…\n\n`, true);
      ui.openAgentDrawer();
      const res = await api<{ ok: boolean; runId: string; workspace?: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/bugs/${encodeURIComponent(bugId)}/trace`,
        {
          method: 'POST',
          body: {
            warmSession: warmSessionEnabled,
            model: (task.model || '').trim(),
            autoApprove: !!task.autoApprove,
          },
        },
      );
      if (res.workspace) {
        workspace = res.workspace;
      }
    } catch (err) {
      agent.clear(task.id);
      toasts.error(errMessage(err), { title: 'Không thể soi FE hay BE' });
    } finally {
      runningTrace = false;
    }
  }

  async function deleteInvariant(invId: string): Promise<void> {
    if (deletingInvariantId || isBusy) return;
    deletingInvariantId = invId;
    try {
      const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/invariants/${encodeURIComponent(invId)}`,
        { method: 'DELETE', body: {} },
      );
      workspace = res.workspace;
      toasts.success('Đã xóa quy tắc chống tái lỗi.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Xóa quy tắc' });
    } finally {
      deletingInvariantId = '';
    }
  }

  async function resetWarmSession(): Promise<void> {
    if (resettingWarmSession || isBusy) return;
    resettingWarmSession = true;
    try {
      const res = await api<{ ok: boolean; workspace: BugfixWorkspace }>(
        `/api/tasks/${encodeURIComponent(task.id)}/bugfix/session/reset`,
        { method: 'POST', body: {} },
      );
      workspace = res.workspace;
      toasts.success('Đã làm mới phiên AI cho Fix Bug.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Làm mới phiên ấm' });
    } finally {
      resettingWarmSession = false;
    }
  }

  async function fixTypeErrorsForBug(bug: BugItem): Promise<void> {
    if (isBusy || !bug.typeCheck || bug.typeCheck.ok) return;
    const errors = bug.typeCheck.relevantErrors ?? [];
    if (errors.length === 0) return;
    const note = `Vá nhanh ${errors.length} lỗi TypeScript sau lần sửa vừa rồi:\n${errors.slice(0, 8).join('\n')}`;
    try {
      await submitBugFail(bug.id, note, []);
      await runFixForBugs([bug.id], 'fast');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Vá lỗi TypeScript' });
    }
  }

  async function runFixForBugs(bugIds: string[], overrideStrategy?: BugBatchStrategy): Promise<void> {
    const validIds = bugIds.filter((id) => {
      const b = bugs.find((x) => x.id === id);
      return isBatchFixable(b);
    });
    if (runningFix || runningTrace || isAgentRunning || validIds.length === 0) return;
    runningFix = true;
    try {
      if (selectedBug && validIds.includes(selectedBug.id)) {
        await flushPendingEditsForBug(selectedBug.id);
      }

      const strat = overrideStrategy ?? strategy;
      if (ui.aiMode === 'ide-mcp') {
        const label = strat === 'plan-only' ? `Soi ${validIds.join(', ')}` : `Sửa ${validIds.join(', ')}`;
        await handoffToIde(buildBugfixMcpPrompt(task, validIds, strat), label);
        return;
      }
      const mode = strat === 'plan-only' ? 'plan' : 'accept-edits';
      const targetBugs = bugs.filter((b) => validIds.includes(b.id));
      const effort = chooseBugfixEffort(targetBugs, strat, task.effort);
      const resetConversation = shouldResetConversationForFix(targetBugs, {
        warmSession: warmSessionEnabled,
        warmTurns,
        maxWarmTurns: 6,
      });

      agent.set(
        task.id,
        `Đang chạy ${ui.agentLabel} (${strat === 'fast' ? `Fast · effort=${effort}` : strat}) sửa ${validIds.length} bug (${validIds.join(', ')})…\n\n`,
        true,
      );
      ui.openAgentDrawer();
      await api(`/api/tasks/${encodeURIComponent(task.id)}/bugfix/run`, {
        method: 'POST',
        body: {
          bugIds: validIds,
          strategy: strat,
          mode,
          effort,
          warmSession: warmSessionEnabled,
          autoHeal: autoHealEnabled,
          resetConversation,
          model: (task.model || '').trim(),
          autoApprove: !!task.autoApprove,
        },
      });
      if (workspace) {
        workspace = {
          ...workspace,
          strategy: strat,
          bugs: workspace.bugs.map((b) => (validIds.includes(b.id) ? { ...b, status: 'fixing' } : b)),
        };
      }
    } catch (err) {
      agent.clear(task.id);
      toasts.error(errMessage(err), { title: 'Không thể chạy Sửa bug' });
    } finally {
      runningFix = false;
    }
  }

  function toggleChecked(bugId: string): void {
    if (checkedBugIds.includes(bugId)) {
      checkedBugIds = checkedBugIds.filter((id) => id !== bugId);
    } else {
      checkedBugIds = [...checkedBugIds, bugId];
    }
  }

  function toggleSelectAllFiltered(): void {
    const ids = filteredBugs.filter((b) => isBatchFixable(b)).map((b) => b.id);
    if (ids.length === 0) return;
    const allChecked = ids.every((id) => checkedBugIds.includes(id));
    if (allChecked) {
      checkedBugIds = checkedBugIds.filter((id) => !ids.includes(id));
    } else {
      checkedBugIds = [...new Set([...checkedBugIds, ...ids])];
    }
  }

  function jumpToGraphForBug(bugId: string): void {
    graphFocusBugId = bugId;
    viewMode = 'graph';
  }

  function askChatAboutBug(bug: BugItem): void {
    const activeCandidates = (bug.candidates ?? [])
      .filter((c) => !c.excluded)
      .slice(0, 8)
      .map((c) => `@${c.relPath}`);
    const lines: string[] = [
      `Mình cần trao đổi về bug ${bug.id}${bug.title ? ` — ${bug.title}` : ''} (${bug.category}, trạng thái: ${statusLabel(bug.status)}):`,
    ];
    if (bug.ht?.trim()) lines.push(`- Hiện tại (HT): ${bug.ht.trim()}`);
    if (bug.mm?.trim()) lines.push(`- Mong muốn (MM): ${bug.mm.trim()}`);
    if (bug.extraContext?.trim()) lines.push(`- Bối cảnh thêm: ${bug.extraContext.trim()}`);
    if (bug.networkSnippet?.trim()) {
      const snippetPreview = bug.networkSnippet.trim().slice(0, 1200);
      lines.push(`- Log Network đính kèm:\n\`\`\`\n${snippetPreview}\n\`\`\``);
    }
    if (bug.latestFailNote?.trim()) lines.push(`- Ghi chú lỗi gần nhất: ${bug.latestFailNote.trim()}`);
    if (bug.rootCause?.trim()) lines.push(`- Root cause đã ghi nhận: ${bug.rootCause.trim()}`);
    if (activeCandidates.length > 0) lines.push(`- File nghi ngờ liên quan: ${activeCandidates.join(' ')}`);
    if ((bug.matchedI18nKeys ?? []).length > 0) {
      lines.push(`- Key i18n khớp: ${bug.matchedI18nKeys.slice(0, 6).join(', ')}`);
    }
    lines.push('', 'Hãy phân tích nguyên nhân gốc, chỉ ra chính xác vị trí code và đề xuất cách xử lý ít rủi ro nhất.');
    ui.sendToAgentChat({
      contextLabel: `Sửa Bug · ${bug.id}`,
      sourceTab: 'bugfix',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

  function statusLabel(status: BugStatus | string): string {
    switch (status) {
      case 'tracing':
        return 'Đang soi…';
      case 'fixing':
        return 'Đang sửa…';
      case 'be_issue':
        return 'Lỗi BE';
      case 'ready_to_test':
        return 'Cần test';
      case 'done':
        return 'Đã xong';
      case 'failed':
        return 'Vẫn lỗi';
      case 'committed':
        return 'Đã commit';
      default:
        return 'Chờ sửa';
    }
  }

  function statusTone(status: BugStatus | string): Tone {
    switch (status) {
      case 'tracing':
      case 'fixing':
        return 'info';
      case 'ready_to_test':
        return 'warning';
      case 'done':
      case 'committed':
        return 'success';
      case 'failed':
      case 'be_issue':
        return 'danger';
      default:
        return 'neutral';
    }
  }

  function categoryLabel(cat: string): string {
    const found = CATEGORY_OPTIONS.find((o) => o.value === cat);
    return found?.label ?? cat;
  }

  function networkBadgeTone(kind: 'empty' | 'json' | 'curl' | 'text'): Tone {
    if (kind === 'json') return 'success';
    if (kind === 'curl') return 'info';
    return 'neutral';
  }

  function selectClusterBugs(ids: string[]): void {
    if (ids.length === 0) return;
    checkedBugIds = [...new Set(ids)];
    if (!ids.includes(selectedBugId ?? '')) {
      selectedBugId = ids[0];
    }
    toasts.show(`Đã chọn cụm ${ids.length} bug chung file gốc (${ids.join(', ')}).`, 'info');
  }

  async function copyBugReplies(targetBugs: BugItem[], includeHeader: boolean): Promise<void> {
    const tsv = formatBugRepliesAsTsv(targetBugs, { includeHeader });
    if (!tsv) {
      toasts.show('Chưa có bug nào để copy reply.', 'info');
      return;
    }
    try {
      await copyText(tsv);
      toasts.success(
        targetBugs.length === 1
          ? `Đã copy reply ${targetBugs[0].id} (dán thẳng vào Excel/Sheets).`
          : `Đã copy ${targetBugs.length} dòng reply (TSV — dán thẳng vào Excel/Google Sheets/Jira).`,
      );
    } catch {
      toasts.error('Không thể copy vào clipboard.');
    }
  }

  function handleCommitted(res: CommitExecuteResponse): void {
    workspace = res.workspace;
    void loadState(task.id, false);
  }
</script>

<div class="flex h-full min-h-0 w-full flex-col overflow-hidden bg-bg">
  <!-- Top Command Toolbar -->
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-bg px-3 py-1.5">
    <div class="flex min-w-0 flex-wrap items-center gap-2">
      <!-- Mode Toggle -->
      <div class="flex items-center rounded-[6px] border border-line bg-surface p-0.5">
        <button
          type="button"
          onclick={() => (viewMode = 'queue')}
          class={cx(
            'inline-flex h-6.5 items-center gap-1.5 rounded-[4px] px-2.5 text-[11.5px] font-medium transition-colors',
            viewMode === 'queue' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <ListChecks size={13} />
          <span>Danh sách bug</span>
          {#if counts.all > 0}
            <span class="font-mono text-[10px] opacity-75">({counts.all})</span>
          {/if}
        </button>
        <button
          type="button"
          onclick={() => (viewMode = 'graph')}
          class={cx(
            'inline-flex h-6.5 items-center gap-1.5 rounded-[4px] px-2.5 text-[11.5px] font-medium transition-colors',
            viewMode === 'graph' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <Network size={13} />
          <span>Bản đồ</span>
          {#if graph}
            <span class="font-mono text-[10px] opacity-75">({graph.nodeCount})</span>
          {/if}
        </button>
      </div>

      <!-- Feature Scope Selector -->
      {#if scopeOptions.length > 0}
        <div class="w-[210px]">
          <Select
            inputSize="xs"
            class="w-full"
            ariaLabel="Chọn vùng tính năng cần xử lý"
            options={scopeOptions}
            value={graph?.scopeDir || workspace?.scopeDir || ''}
            onvaluechange={(val) => void rebuildGraph(val)}
          />
        </div>
      {/if}

      <button
        type="button"
        disabled={rebuildingGraph || loading}
        onclick={() => void rebuildGraph()}
        title="Quét lại mã nguồn và định vị các bug"
        aria-label="Quét lại Bản đồ"
        class="flex h-6.5 w-6.5 items-center justify-center rounded-[5px] border border-line bg-surface text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong disabled:opacity-45"
      >
        <RefreshCw size={12} class={rebuildingGraph || loading ? 'animate-spin' : ''} />
      </button>

      <!-- Advanced options: hidden by default so new users only see what they need -->
      <div class="relative">
        <button
          type="button"
          aria-expanded={advancedOpen}
          onclick={() => (advancedOpen = !advancedOpen)}
          title="Tùy chọn nâng cao: giữ ngữ cảnh AI, tự sửa lỗi kiểu, quy tắc chống lặp lỗi"
          class={cx(
            'inline-flex h-6.5 items-center gap-1 rounded-[5px] border border-line px-2 text-[11px] font-medium transition-colors',
            advancedOpen ? 'bg-surface-2 text-fg-strong' : 'bg-surface text-muted hover:text-fg-strong',
          )}
        >
          <SlidersHorizontal size={11} />
          <span>Nâng cao</span>
          {#if invariants.length > 0}
            <span class="font-mono text-[10px] opacity-75">· {invariants.length} quy tắc</span>
          {/if}
        </button>

        {#if advancedOpen}
          <div class="absolute top-8 left-0 z-30 flex w-[360px] max-w-[90vw] flex-col gap-2.5 rounded-[6px] border border-line-strong bg-bg p-3 shadow-lg">
            <div class="flex items-center justify-between gap-2 border-b border-line pb-1.5">
              <span class="text-[11.5px] font-semibold text-fg-strong">Tùy chọn nâng cao</span>
              <button
                type="button"
                onclick={() => (advancedOpen = false)}
                aria-label="Đóng tùy chọn nâng cao"
                class="flex size-5 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
              >
                <X size={11} />
              </button>
            </div>

            <!-- Warm session -->
            <div class="flex items-start justify-between gap-3">
              <div class="min-w-0">
                <p class="flex items-center gap-1 text-[11.5px] font-medium text-fg-strong">
                  <Flame size={11} class={warmSessionEnabled ? 'text-warning' : 'text-muted'} />
                  Nhớ ngữ cảnh giữa các lần sửa ({Math.min(warmTurns, 6)}/6)
                </p>
                <p class="mt-0.5 text-[10.5px] leading-snug text-muted">
                  AI nhớ code đã đọc ở lần trước nên sửa bug tiếp theo nhanh hơn (tối đa 6 lượt rồi tự làm mới).
                </p>
              </div>
              <div class="flex shrink-0 items-center gap-1">
                {#if hasWarmSession || warmTurns > 0}
                  <button
                    type="button"
                    disabled={resettingWarmSession || isBusy}
                    onclick={() => void resetWarmSession()}
                    title="Quên ngữ cảnh đã nhớ, lần sửa sau bắt đầu lại từ đầu"
                    aria-label="Làm mới ngữ cảnh"
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line text-muted hover:bg-surface-2 hover:text-fg-strong disabled:opacity-45"
                  >
                    <RotateCcw size={11} class={resettingWarmSession ? 'animate-spin' : ''} />
                  </button>
                {/if}
                <button
                  type="button"
                  role="switch"
                  aria-checked={warmSessionEnabled}
                  aria-label="Nhớ ngữ cảnh giữa các lần sửa"
                  onclick={() => (warmSessionEnabled = !warmSessionEnabled)}
                  class={cx(
                    'h-6 rounded-[4px] border px-2 text-[10.5px] font-medium',
                    warmSessionEnabled ? 'border-line-strong bg-surface-2 text-fg-strong' : 'border-line text-muted',
                  )}
                >
                  {warmSessionEnabled ? 'Bật' : 'Tắt'}
                </button>
              </div>
            </div>

            <!-- Auto-heal type errors -->
            <div class="flex items-start justify-between gap-3">
              <div class="min-w-0">
                <p class="flex items-center gap-1 text-[11.5px] font-medium text-fg-strong">
                  <Wrench size={11} class={autoHealEnabled ? 'text-success' : 'text-muted'} />
                  Tự sửa lỗi biên dịch sau khi sửa
                </p>
                <p class="mt-0.5 text-[10.5px] leading-snug text-muted">
                  Nếu code AI vừa sửa bị báo lỗi kiểu (TypeScript / template), Kounter tự nhờ AI vá thêm 1 lần.
                </p>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={autoHealEnabled}
                aria-label="Tự sửa lỗi biên dịch"
                onclick={() => (autoHealEnabled = !autoHealEnabled)}
                class={cx(
                  'h-6 shrink-0 rounded-[4px] border px-2 text-[10.5px] font-medium',
                  autoHealEnabled ? 'border-line-strong bg-surface-2 text-fg-strong' : 'border-line text-muted',
                )}
              >
                {autoHealEnabled ? 'Bật' : 'Tắt'}
              </button>
            </div>

            <!-- Learned anti-regression rules -->
            <div class="border-t border-line pt-2">
              <p class="flex items-center gap-1 text-[11.5px] font-medium text-fg-strong">
                <ShieldCheck size={11} class="text-success" />
                Quy tắc chống lặp lại lỗi ({invariants.length})
              </p>
              <p class="mt-0.5 text-[10.5px] leading-snug text-muted">
                Kounter tự rút ra từ các bug đã sửa và nhắc AI tuân thủ để không làm hỏng lại.
              </p>
              {#if invariants.length === 0}
                <p class="mt-1.5 text-[10.5px] text-subtle">Chưa có quy tắc nào — sẽ tự xuất hiện sau khi sửa xong bug.</p>
              {:else}
                <ul class="mt-1.5 max-h-48 space-y-1.5 overflow-y-auto pr-0.5">
                  {#each invariants as inv (inv.id)}
                    <li class="flex items-start justify-between gap-2 rounded-[4px] border border-line bg-surface px-2 py-1.5">
                      <div class="min-w-0 flex-1">
                        <span class="font-mono text-[10px] font-semibold text-accent">{inv.bugId}</span>
                        <p class="mt-0.5 text-[11px] leading-snug text-fg">{inv.rule}</p>
                      </div>
                      <button
                        type="button"
                        disabled={deletingInvariantId === inv.id || isBusy}
                        onclick={() => void deleteInvariant(inv.id)}
                        title={`Xóa quy tắc của ${inv.bugId}`}
                        aria-label={`Xóa quy tắc của ${inv.bugId}`}
                        class="mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-[4px] text-muted hover:bg-danger-soft hover:text-danger disabled:opacity-45"
                      >
                        <Trash2 size={11} />
                      </button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          </div>
        {/if}
      </div>
    </div>

    {#if bugs.length > 0}
      <div class="flex shrink-0 items-center gap-1.5">
        {#if replyExportTargets.length > 0}
          <Button
            size="xs"
            variant="outline"
            icon={Copy}
            onclick={() => void copyBugReplies(replyExportTargets, true)}
            title="Copy bảng phản hồi Tester dạng TSV để dán thẳng vào Excel / Google Sheets / Jira"
          >
            Copy Reply ({replyExportTargets.length})
          </Button>
        {/if}
        {#if doneBugs.length > 0}
          <Button
            size="xs"
            variant="primary"
            icon={GitCommitHorizontal}
            onclick={() => (commitDialogOpen = true)}
          >
            Commit đã xong ({doneBugs.length})
          </Button>
        {/if}
      </div>
    {/if}
  </div>

  {#if loadError}
    <div class="flex flex-1 items-center justify-center p-6">
      <div role="alert" class="flex max-w-md flex-col items-center gap-3 rounded-[6px] border border-danger/45 bg-danger-soft/50 p-5 text-center">
        <AlertTriangle size={20} class="text-danger" />
        <p class="text-[12.5px] text-fg-strong">{loadError}</p>
        <div class="flex gap-2">
          <Button size="sm" variant="primary" onclick={() => void loadState(task.id, true)}>Thử lại</Button>
          <Button size="sm" variant="outline" onclick={() => ui.openSettings('workspace')}>Chọn Repo đích</Button>
        </div>
      </div>
    </div>
  {:else if viewMode === 'graph'}
    {#if GraphCanvasComp}
      <GraphCanvasComp
        taskId={task.id}
        repoPath={task.repoPath ?? ''}
        {graph}
        {bugs}
        bind:focusBugId={graphFocusBugId}
        rebuilding={rebuildingGraph}
        onRebuild={() => void rebuildGraph()}
        onSelectBug={(bid) => {
          selectedBugId = bid;
          viewMode = 'queue';
        }}
      />
    {:else if graphCanvasError}
      <div class="flex flex-1 flex-col items-center justify-center gap-2.5 p-6 text-center">
        <AlertTriangle size={20} class="text-danger" />
        <p class="text-[12.5px] text-fg-strong">Không thể nạp Bản đồ Code Graph</p>
        <p class="max-w-sm text-[11.5px] text-muted">{graphCanvasError}</p>
        <Button size="xs" variant="primary" onclick={loadGraphCanvas}>Thử lại</Button>
      </div>
    {:else}
      <div class="flex flex-1 items-center justify-center font-mono text-[12px] text-muted">
        Đang nạp Bản đồ Code Graph…
      </div>
    {/if}
  {:else}
    <!-- Main Split Workspace: Left Bug Queue | Right Progressive-Disclosure Detail -->
    <div class="flex min-h-0 flex-1 flex-col overflow-hidden @min-[900px]:flex-row">
      <!-- LEFT PANE -->
      <section class="flex max-h-[44%] min-h-0 w-full shrink-0 flex-col border-b border-line bg-bg @min-[900px]:max-h-none @min-[900px]:w-[340px] @min-[1160px]:w-[380px] @min-[900px]:border-r @min-[900px]:border-b-0">
        <!-- Collapsible Bulk HT/MM Intake -->
        {#if pasteOpen}
          <div class="flex shrink-0 flex-col gap-2 border-b border-line bg-surface p-3">
            <div class="flex items-center justify-between">
              <span class="text-[11.5px] font-medium text-fg-strong">Dán 1 hoặc nhiều bug từ Tester (HT = Hiện tại, MM = Mong muốn, hoặc bảng Excel)</span>
              {#if bugs.length > 0}
                <button
                  type="button"
                  onclick={() => (pasteOpen = false)}
                  aria-label="Đóng khung dán bug"
                  class="text-muted hover:text-fg-strong"
                >
                  <X size={13} />
                </button>
              {/if}
            </div>
            <textarea
              bind:this={pasteTextareaEl}
              rows={5}
              bind:value={rawPasteText}
              aria-label="Dán danh sách bug HT và MM từ Tester"
              placeholder={"1. HT: Bấm Thử lại thanh toán bị xóa trắng giỏ hàng\nMM: Vẫn giữ nguyên các gói đã chọn\n\n2. HT: Thoát ra màn khác rồi quay lại không clear cache\nMM: Clear cache giỏ hàng & màn chọn gói"}
              class="w-full rounded-[5px] border border-line bg-bg p-2 font-mono text-[11px] leading-relaxed text-fg-strong placeholder:text-muted/60 focus:border-line-strong"
            ></textarea>
            <div class="flex items-center justify-between gap-2">
              <div class="text-[11px] text-muted">
                {#if parsingPreview}
                  Đang phân tích…
                {:else if parsedPreview.length > 0}
                  Phát hiện <strong class="text-fg-strong">{parsedPreview.length} bug</strong> · tự định vị trên Bản đồ
                {:else}
                  Hỗ trợ HT:/MM:, đánh số 1. 2., copy bảng Excel
                  {#if !rawPasteText.trim()}
                    · <button type="button" class="text-fg-strong underline-offset-2 hover:underline" onclick={() => void fillSampleBugs()}>Dùng bug mẫu</button>
                  {/if}
                {/if}
              </div>
              <div class="flex items-center gap-1.5">
                <Button
                  size="xs"
                  variant="secondary"
                  icon={Plus}
                  loading={addingBugs}
                  disabled={!rawPasteText.trim()}
                  onclick={() => void addParsedBugs(false)}
                >
                  Chỉ thêm
                </Button>
                <Button
                  size="xs"
                  variant="primary"
                  icon={Zap}
                  loading={addingBugs || runningFix}
                  disabled={!rawPasteText.trim() || isAgentRunning}
                  onclick={() => void addParsedBugs(true)}
                  title="Tách bug, định vị file và chạy sửa ngay"
                >
                  Thêm &amp; Sửa ngay ({parsedPreview.length > 0 ? parsedPreview.length : 1})
                </Button>
              </div>
            </div>
          </div>
        {/if}

        <!-- Status Filter Strip -->
        <div class="flex shrink-0 items-center justify-between gap-1 border-b border-line px-2.5 py-2">
          <div class="flex flex-wrap items-center gap-1">
            {#each filterTabs as tab (tab.id)}
              {@const active = statusFilter === tab.id}
              <button
                type="button"
                onclick={() => (statusFilter = tab.id)}
                class={cx(
                  'inline-flex h-6 items-center gap-1 rounded-[4px] border px-2 text-[10.5px] transition-colors',
                  active
                    ? 'border-line-strong bg-surface-2 font-medium text-fg-strong'
                    : 'border-transparent bg-transparent text-muted hover:bg-surface hover:text-fg-strong',
                )}
              >
                <span>{tab.label}</span>
                {#if tab.count > 0}
                  <span class="font-mono text-[10px] opacity-75">{tab.count}</span>
                {/if}
              </button>
            {/each}
          </div>

          {#if filteredBugs.some((b) => isBatchFixable(b))}
            <button
              type="button"
              onclick={toggleSelectAllFiltered}
              class="shrink-0 text-[10.5px] text-muted hover:text-fg-strong"
              title="Chọn hoặc bỏ chọn tất cả bug có thể sửa trong bộ lọc"
            >
              Chọn hết
            </button>
          {/if}
        </div>

        <!-- Root-Cause Cluster Ribbon -->
        {#if rootCauseClusters.length > 0}
          <div class="shrink-0 border-b border-line bg-surface/65 px-2.5 py-1.5">
            <button
              type="button"
              aria-expanded={clustersExpanded}
              onclick={() => (clustersExpanded = !clustersExpanded)}
              class="flex w-full items-center justify-between gap-2 text-left text-[11px] font-medium text-fg-strong"
            >
              <span class="inline-flex items-center gap-1.5">
                <Layers size={12} class="text-accent" />
                <span>Gom theo file gốc ({rootCauseClusters.length} cụm liên quan)</span>
              </span>
              {#if clustersExpanded}
                <ChevronDown size={12} class="text-muted" />
              {:else}
                <ChevronRight size={12} class="text-muted" />
              {/if}
            </button>
            {#if clustersExpanded}
              <div class="mt-2 flex flex-col gap-1.5">
                {#each rootCauseClusters as cluster (cluster.id)}
                  <div class="flex flex-col gap-1 rounded-[5px] border border-line bg-bg px-2 py-1.5">
                    <div class="flex items-center justify-between gap-1.5">
                      <span
                        class="truncate font-mono text-[10.5px] font-semibold text-fg-strong"
                        title={cluster.sharedFiles.join(', ')}
                      >
                        {cluster.label}
                      </span>
                      <Badge tone="info">{cluster.bugs.length} bug</Badge>
                    </div>
                    <div class="flex flex-wrap items-center justify-between gap-1.5">
                      <span class="truncate font-mono text-[10px] text-muted">
                        {cluster.bugs.map((b) => b.id).join(', ')}
                      </span>
                      {#if cluster.fixableIds.length > 0}
                        <div class="flex items-center gap-1">
                          <button
                            type="button"
                            onclick={() => selectClusterBugs(cluster.fixableIds)}
                            class="rounded-[4px] border border-line bg-surface px-1.5 py-0.5 text-[10px] font-medium text-fg hover:bg-surface-2"
                          >
                            Chọn cụm
                          </button>
                          <button
                            type="button"
                            disabled={isBusy}
                            onclick={() => void runFixForBugs(cluster.fixableIds)}
                            class="rounded-[4px] bg-accent/15 px-1.5 py-0.5 text-[10px] font-semibold text-accent hover:bg-accent/25 disabled:opacity-45"
                          >
                            Sửa ({cluster.fixableIds.length})
                          </button>
                        </div>
                      {/if}
                    </div>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}

        <!-- Bug Cards Scroll List -->
        <div class="flex min-h-0 flex-1 flex-col divide-y divide-line overflow-y-auto">
          {#if filteredBugs.length === 0}
            <div class="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center text-muted">
              <Bug size={24} class="opacity-50" />
              <p class="text-[12px]">
                {bugs.length === 0 ? 'Chưa có bug nào trong danh sách.' : 'Không có bug nào ở trạng thái này.'}
              </p>
              {#if !pasteOpen}
                <Button size="xs" variant="primary" icon={Plus} onclick={() => void openAddBugBox()}>
                  Thêm bug
                </Button>
              {/if}
            </div>
          {:else}
            {#each filteredBugs as bug (bug.id)}
              {@const isSelected = selectedBugId === bug.id}
              {@const isChecked = checkedBugIds.includes(bug.id)}
              {@const summaryLine = bug.title?.trim() || formatBugDescription(bug) || bug.id}
              <div
                class={cx(
                  'cv-auto group flex items-start gap-2 px-3 py-2.5 transition-colors',
                  isSelected ? 'bg-surface-2/85' : 'bg-bg hover:bg-surface/70',
                )}
              >
                {#if bug.status === 'committed'}
                  <CheckCircle2 size={14} class="mt-0.5 shrink-0 text-success" aria-label="Đã commit" />
                {:else if bug.status === 'be_issue'}
                  <ShieldAlert size={14} class="mt-0.5 shrink-0 text-danger" aria-label="Lỗi BE" />
                {:else}
                  <input
                    type="checkbox"
                    checked={isChecked}
                    onchange={() => toggleChecked(bug.id)}
                    aria-label={`Chọn ${bug.id}`}
                    class="mt-1 size-3.5 shrink-0 accent-fg-strong"
                  />
                {/if}

                <button
                  type="button"
                  onclick={() => (selectedBugId = bug.id)}
                  class="min-w-0 flex-1 text-left"
                >
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="font-mono text-[11px] font-semibold text-fg-strong">{bug.id}</span>
                    <Badge tone={statusTone(bug.status)}>
                      {#if bug.status === 'fixing' || bug.status === 'tracing'}
                        <Loader2 size={10} class="animate-spin" />
                      {/if}
                      {statusLabel(bug.status)}
                    </Badge>
                    {#if bug.commitHash}
                      <span class="font-mono text-[10px] text-success">#{bug.commitHash}</span>
                    {/if}
                    {#if bug.attachments.length > 0}
                      <span class="text-[10px] text-muted">{bug.attachments.length} ảnh</span>
                    {/if}
                  </div>

                  <p class="mt-1 truncate text-[12px] font-medium text-fg-strong">
                    {summaryLine}
                  </p>

                  <div class="mt-1.5 flex flex-wrap items-center gap-1.5 text-[10px] text-muted">
                    <span class="rounded-[3px] border border-line bg-bg px-1.5 py-0">{categoryLabel(bug.category)}</span>
                    {#if bug.changedFiles.length > 0}
                      <span class="font-mono text-fg">{bug.changedFiles.length} file đã sửa</span>
                    {/if}
                  </div>
                </button>

                <button
                  type="button"
                  onclick={(e) => void deleteBug(bug, e)}
                  title={`Xóa ${bug.id}`}
                  aria-label={`Xóa ${bug.id}`}
                  class="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-[4px] text-muted opacity-0 transition-opacity hover:bg-danger-soft hover:text-danger focus:opacity-100 group-hover:opacity-100"
                >
                  <X size={13} />
                </button>
              </div>
            {/each}

            <div class="p-2.5">
              <button
                type="button"
                onclick={() => void openAddBugBox()}
                class="flex w-full items-center justify-center gap-1.5 rounded-[5px] border border-dashed border-line-strong/80 bg-bg px-3 py-2 text-[11.5px] font-medium text-muted transition-colors hover:border-fg-strong hover:bg-surface hover:text-fg-strong"
              >
                <Plus size={13} aria-hidden="true" />
                <span>Thêm bug</span>
              </button>
            </div>
          {/if}
        </div>
      </section>

      <!-- RIGHT PANE: Progressive-Disclosure Detail -->
      <section
        class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-bg"
        onpaste={(e) => {
          if (selectedBug) onPasteImage(e, selectedBug.id);
        }}
      >
        {#if !selectedBug}
          <div class="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center text-muted">
            <Bug size={28} class="opacity-45" />
            <div class="max-w-md">
              <p class="text-[13.5px] font-medium text-fg-strong">Chọn một bug hoặc dán danh sách bên trái</p>
              <p class="mt-1 text-[12px] leading-relaxed">
                <strong class="text-fg-strong">Soi FE hay BE</strong>: chỉ đọc code (không sửa gì) để biết lỗi do giao diện hay do API trả sai — dùng khi chưa chắc lỗi của ai.
                <br />
                <strong class="text-fg-strong">Sửa bug</strong>: AI sửa code ngay, sau đó bạn xem lại thay đổi và báo Đã xong / Vẫn lỗi.
              </p>
              {#if bugs.length === 0}
                <div class="mt-3 flex justify-center">
                  <Button size="xs" variant="outline" onclick={() => void fillSampleBugs()}>Thử với bug mẫu</Button>
                </div>
              {/if}
            </div>
          </div>
        {:else}
          <!-- 1. Detail Header Row -->
          <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-surface px-4 py-2">
            <div class="flex min-w-0 flex-wrap items-center gap-2">
              <span class="font-mono text-[13px] font-semibold text-fg-strong">{selectedBug.id}</span>

              <div class="w-[142px]">
                <Select
                  inputSize="xs"
                  class="w-full"
                  ariaLabel="Nhóm lỗi"
                  options={CATEGORY_OPTIONS}
                  value={editCategory}
                  onvaluechange={(val) => {
                    editCategory = val;
                    void saveBugPatch(selectedBug.id, { category: val }, false);
                  }}
                />
              </div>

              <div class="w-[124px]">
                <Select
                  inputSize="xs"
                  class="w-full"
                  ariaLabel="Trạng thái bug"
                  disabled={isStatusLocked}
                  options={statusDropdownOptions}
                  value={selectedBug.status}
                  onvaluechange={(val) => void updateBugStatus(selectedBug.id, val as EditableBugStatus)}
                />
              </div>

              {#if selectedBug.commitHash}
                <Badge tone="success" mono>#{selectedBug.commitHash}</Badge>
              {/if}
            </div>

            <div class="flex shrink-0 items-center gap-1">
              <button
                type="button"
                onclick={() => jumpToGraphForBug(selectedBug.id)}
                title="Xem trên Bản đồ"
                aria-label="Xem trên Bản đồ"
                class="flex h-6.5 w-6.5 items-center justify-center rounded-[5px] border border-line bg-bg text-muted transition-colors hover:border-line-strong hover:bg-surface-2 hover:text-fg-strong"
              >
                <Network size={13} />
              </button>
              <button
                type="button"
                onclick={() => void copyBugReplies([selectedBug], false)}
                title="Copy 1 dòng Reply Excel / Jira cho bug này"
                aria-label="Copy dòng Reply Excel"
                class="flex h-6.5 w-6.5 items-center justify-center rounded-[5px] border border-line bg-bg text-muted transition-colors hover:border-line-strong hover:bg-surface-2 hover:text-fg-strong"
              >
                <Copy size={13} />
              </button>
              <button
                type="button"
                onclick={() => askChatAboutBug(selectedBug)}
                title="Hỏi Chat"
                aria-label="Hỏi Chat"
                class="flex h-6.5 w-6.5 items-center justify-center rounded-[5px] border border-line bg-bg text-muted transition-colors hover:border-line-strong hover:bg-surface-2 hover:text-fg-strong"
              >
                <MessageSquare size={13} />
              </button>
              <button
                type="button"
                onclick={(e) => void deleteBug(selectedBug, e)}
                title={`Xóa ${selectedBug.id}`}
                aria-label={`Xóa ${selectedBug.id}`}
                class="flex h-6.5 w-6.5 items-center justify-center rounded-[5px] border border-line bg-bg text-muted transition-colors hover:border-danger/50 hover:bg-danger-soft hover:text-danger"
              >
                <Trash2 size={13} />
              </button>
            </div>
          </div>

          <!-- Detail Scroll Body -->
          <div class="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 py-4">
            <!-- 2. Unified Input Card -->
            <div class="flex flex-col gap-3 rounded-[6px] border border-line bg-surface/50 p-3.5">
              <div class="flex items-center justify-between gap-2">
                <label for="bug-description-input" class="text-[11px] font-medium text-muted">
                  Mô tả bug (có thể ghi tự do hoặc theo dòng HT: / MM:)
                </label>
                {#if savingDetail}
                  <span class="text-[10.5px] text-muted">Đang lưu…</span>
                {/if}
              </div>

              <textarea
                id="bug-description-input"
                bind:this={descTextareaEl}
                rows={3}
                value={editDescription}
                oninput={(e) => handleDescriptionInput(e.currentTarget.value)}
                onblur={() => void flushDescriptionSave(selectedBug.id)}
                placeholder={"VD: Bấm lưu cấu hình nhưng danh sách không tự cập nhật lại.\nHoặc:\nHT: Bấm Lưu không reload danh sách\nMM: Danh sách tự cập nhật ngay sau khi lưu"}
                class="w-full resize-none rounded-[5px] border border-line bg-bg p-2.5 text-[12px] leading-relaxed text-fg-strong placeholder:text-muted/65 focus:border-line-strong"
              ></textarea>

              <!-- Inline Screenshot Strip -->
              <div class="flex flex-col gap-1.5">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <span class="text-[11px] text-muted">
                    Ảnh đính kèm ({selectedBug.attachments.length}) · Nhấn {modKey}+V để dán
                  </span>
                  <label class="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-fg hover:bg-surface-2">
                    <ImagePlus size={11} aria-hidden="true" />
                    <span>{uploadingForBug === selectedBug.id ? 'Đang tải…' : '+ Ảnh'}</span>
                    <input
                      type="file"
                      accept="image/*"
                      multiple
                      class="hidden"
                      onchange={(e) => onFileInputChange(e, selectedBug.id)}
                    />
                  </label>
                </div>

                {#if selectedBug.attachments.length > 0}
                  <div class="flex flex-wrap gap-2">
                    {#each selectedBug.attachments as att (att.fileName)}
                      {@const imgUrl = taskFileUrl(task.id, att.relPath, att.addedAt)}
                      <div class="relative h-16 w-24 overflow-hidden rounded-[5px] border border-line bg-bg">
                        <button
                          type="button"
                          onclick={() => ui.openLightbox(imgUrl)}
                          class="h-full w-full"
                          title="Xem ảnh phóng to"
                        >
                          <img src={imgUrl} alt={att.label || 'Ảnh lỗi'} class="h-full w-full object-cover" />
                        </button>
                        <button
                          type="button"
                          onclick={(e) => void removeAttachment(selectedBug.id, att.fileName, e)}
                          aria-label="Xóa ảnh đính kèm"
                          title="Xóa ảnh"
                          class="absolute top-1 right-1 flex size-4 items-center justify-center rounded-full bg-bg/90 text-fg-strong hover:bg-danger hover:text-bg"
                        >
                          <X size={10} />
                        </button>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>

              <!-- Collapsible DevTools Network Snippet -->
              <div class="border-t border-line/70 pt-2">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <button
                    type="button"
                    onclick={() => (networkExpanded = !networkExpanded)}
                    class="inline-flex items-center gap-1 text-[11px] font-medium text-muted hover:text-fg-strong"
                  >
                    {#if networkExpanded}
                      <ChevronDown size={12} />
                    {:else}
                      <ChevronRight size={12} />
                    {/if}
                    <span>+ Dán JSON / cURL từ Network</span>
                  </button>

                  <div class="flex items-center gap-1.5">
                    {#if networkSummary.kind !== 'empty'}
                      <Badge tone={networkBadgeTone(networkSummary.kind)}>
                        {networkSummary.label}
                      </Badge>
                      <button
                        type="button"
                        onclick={() => void clearNetworkSnippet()}
                        class="text-[10.5px] text-muted hover:text-danger"
                      >
                        Xóa
                      </button>
                    {/if}
                  </div>
                </div>

                {#if networkExpanded}
                  <textarea
                    bind:this={networkTextareaEl}
                    rows={4}
                    value={editNetworkSnippet}
                    oninput={(e) => handleNetworkInput(e.currentTarget.value)}
                    onblur={() => void flushNetworkSave(selectedBug.id)}
                    aria-label="Dán response JSON hoặc cURL từ tab Network"
                    placeholder="Dán response JSON, cURL hoặc fetch từ DevTools tab Network để AI kiểm tra dữ liệu API trả về…"
                    class="mt-2 w-full rounded-[5px] border border-line bg-bg p-2 font-mono text-[11px] leading-relaxed text-fg-strong placeholder:text-muted/65 focus:border-line-strong"
                  ></textarea>
                {/if}
              </div>
            </div>

            <!-- 3. Primary Action Row -->
            <div class="flex flex-col gap-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  icon={Search}
                  loading={runningTrace}
                  disabled={isSelectedActionDisabled}
                  title="Chỉ đọc code, không sửa gì: cho biết lỗi do giao diện (FE) hay do API trả sai (BE)"
                  onclick={() => void traceBug(selectedBug.id)}
                >
                  Soi FE hay BE
                </Button>

                <Button
                  size="sm"
                  variant="primary"
                  icon={Play}
                  loading={runningFix}
                  disabled={isSelectedFixDisabled}
                  title={selectedBug.status === 'be_issue' ? 'Bug đang đánh dấu Lỗi BE — mở lại để sửa FE nếu cần' : undefined}
                  onclick={() => void runFixForBugs([selectedBug.id])}
                >
                  Sửa bug
                </Button>

                {#if fixableCheckedIds.length > 1}
                  <Button
                    size="sm"
                    variant="secondary"
                    icon={Zap}
                    loading={runningFix}
                    disabled={isBusy}
                    onclick={() => void runFixForBugs(fixableCheckedIds)}
                  >
                    Sửa {fixableCheckedIds.length} bug đã chọn
                  </Button>
                {/if}
              </div>

              {#if checkedConflictSummary}
                <div class="flex items-center gap-1.5 text-[11px] text-warning">
                  <AlertTriangle size={12} class="shrink-0" aria-hidden="true" />
                  <span class="truncate">{checkedConflictSummary}</span>
                </div>
              {/if}
            </div>

            <!-- 4. Progressive Disclosure Cards -->
            {#if selectedBug.status === 'tracing' || selectedBug.trace}
              <BugTraceCard
                bug={selectedBug}
                busy={isBusy}
                onMarkBe={() => void updateBugStatus(selectedBug.id, 'be_issue')}
                onReopen={() => void updateBugStatus(selectedBug.id, 'open')}
                onFixFromTrace={() => void runFixForBugs([selectedBug.id])}
                onFocusNetwork={() => void focusNetworkSnippetBox()}
              />
            {/if}

            {#if shouldShowFixBriefCard(selectedBug)}
              <BugFixBriefCard
                bug={selectedBug}
                busy={isBusy}
                typeCheck={selectedBug.typeCheck ?? null}
                isRunning={isBusy}
                onMarkDone={() => void updateBugStatus(selectedBug.id, 'done')}
                onSubmitFail={(note, images) => submitBugFail(selectedBug.id, note, images)}
                onRefix={() => void runFixForBugs([selectedBug.id])}
                onFixTypeErrors={() => void fixTypeErrorsForBug(selectedBug)}
                onOpenFile={(f, line) => ui.openCodeFile(f, line)}
                onCommitBug={() => {
                  checkedBugIds = [selectedBug.id];
                  commitDialogOpen = true;
                }}
              />
            {/if}

            {#if selectedBug.changedFiles.length > 0}
              <BugInlineDiffCard
                taskId={task.id}
                bug={selectedBug}
                {dirtyFiles}
                onOpenFile={(f, line) => ui.openCodeFile(f, line)}
                onReverted={(ws, dirty) => {
                  workspace = ws;
                  dirtyFiles = dirty;
                }}
              />
            {/if}
          </div>
        {/if}
      </section>
    </div>
  {/if}
</div>

<BugCommitDialog
  open={commitDialogOpen}
  taskId={task.id}
  {doneBugs}
  initialSelectedIds={checkedBugIds}
  onClose={() => (commitDialogOpen = false)}
  onCommitted={handleCommitted}
/>
