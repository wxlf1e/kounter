<script lang="ts">
  import {
    ArrowLeft,
    Check,
    CheckCircle2,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ClipboardCopy,
    CornerDownRight,
    Cpu,
    ExternalLink,
    FileCheck2,
    FileOutput,
    FileText,
    FolderOpen,
    FolderSearch,
    GitBranch,
    Globe,
    History,
    Image as ImageIcon,
    ImagePlus,
    Layers,
    LogIn,
    LogOut,
    MessageSquare,
    Monitor,
    NotebookPen,
    Pencil,
    Plus,
    RefreshCw,
    Save,
    ScanSearch,
    Search,
    SquareArrowOutUpRight,
    Trash2,
    Wand,
    X,
  } from '@lucide/svelte';
  import { untrack } from 'svelte';
  import { api, taskFileUrl } from '../api';
  import TlgpAnnotatorCanvas from '../components/TlgpAnnotatorCanvas.svelte';
  import TlgpFilesPanel from '../components/TlgpFilesPanel.svelte';
  import Badge from '../components/ui/Badge.svelte';
  import Button from '../components/ui/Button.svelte';
  import EmptyState from '../components/ui/EmptyState.svelte';
  import ErrorBanner from '../components/ui/ErrorBanner.svelte';
  import Field from '../components/ui/Field.svelte';
  import Input from '../components/ui/Input.svelte';
  import Select, { type SelectOption } from '../components/ui/Select.svelte';
  import Textarea from '../components/ui/Textarea.svelte';
  import {
    chooseBrowserFiles,
    copyText,
    hasNativeDialogs,
    openExternal,
    pickDirectory,
    pickFiles,
    pickSaveFile,
    readFileAsBase64,
  } from '../native';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import { removeComponentSubtree } from '../tlgpOrdering';
  import type {
    GitBranchesInfo,
    Task,
    TlgpAutoAnnotatedGroup,
    TlgpBadgePosition,
    TlgpBoxComponent,
    TlgpBranchScopesResponse,
    TlgpCaptureMode,
    TlgpCompileDocxResponse,
    TlgpConfig,
    TlgpDocMode,
    TlgpGdocsInsertMode,
    TlgpGdocsInspectResponse,
    TlgpGitDeltaResponse,
    TlgpHistoryEntry,
    TlgpInfoResponse,
    TlgpMediaItem,
    TlgpPillCorner,
    TlgpPushGdocsResponse,
    TlgpRenderStyle,
    TlgpScaffoldResponse,
    TlgpScreenSpec,
    TlgpSpecNode,
    TlgpStatus,
    TlgpWorkspace,
    TlgpWorkspaceResponse,
    ToolFile,
  } from '../types';
  import { cx, errMessage, formatDateTime, formatKb, isImeComposing, splitLines } from '../utils';

  type SubMode = 'auto' | 'annotate';
  type ExportScope = 'all' | 'single';
  type ResultTab = 'gallery' | 'files';

  const BADGE_POS_OPTIONS: SelectOption[] = [
    { value: 'top_left', label: '↖ Trên-Trái', triggerLabel: '↖' },
    { value: 'top_center', label: '↑ Trên-Giữa', triggerLabel: '↑' },
    { value: 'top_right', label: '↗ Trên-Phải', triggerLabel: '↗' },
    { value: 'middle_left', label: '← Giữa-Trái', triggerLabel: '←' },
    { value: 'middle_right', label: '→ Giữa-Phải', triggerLabel: '→' },
    { value: 'bottom_left', label: '↙ Dưới-Trái', triggerLabel: '↙' },
    { value: 'bottom_center', label: '↓ Dưới-Giữa', triggerLabel: '↓' },
    { value: 'bottom_right', label: '↘ Dưới-Phải', triggerLabel: '↘' },
  ];

  let { task }: { task: Task } = $props();
  const taskId = $derived(task.id);
  const running = $derived(task.status === 'running');

  let subMode = $state<SubMode>('auto');
  let exportScope = $state<ExportScope>('all');
  let resultTab = $state<ResultTab>('gallery');
  let showAllScopes = $state(false);
  let cfg = $state<TlgpConfig>(emptyCfg());
  let infoLoading = $state(false);
  let infoError = $state<string | null>(null);
  let wsLoading = $state(false);
  let addingImages = $state(false);
  let suggesting = $state(false);
  let scaffolding = $state(false);
  let compilingDocx = $state(false);
  let pushingGdocs = $state(false);
  let inspectingGdocs = $state(false);
  let authLoading = $state(false);
  let analyzingDelta = $state(false);
  let loadingScopes = $state(false);
  let copyingPrompt = $state(false);
  let gitDelta = $state<TlgpGitDeltaResponse | null>(null);
  let branchScopes = $state<TlgpBranchScopesResponse | null>(null);
  let gdocsInspect = $state<TlgpGdocsInspectResponse | null>(null);
  let lastGdocsPush = $state<TlgpPushGdocsResponse | null>(null);
  let renamingItemId = $state<string | null>(null);
  let renameDraft = $state('');

  let status = $state<TlgpStatus | null>(null);
  let git = $state<GitBranchesInfo>({ currentBranch: '', branches: [] });
  let files = $state<ToolFile[]>([]);
  let autoAnnotated = $state<TlgpAutoAnnotatedGroup[]>([]);
  let tlgpHistory = $state<TlgpHistoryEntry[]>([]);

  let mediaItems = $state<TlgpMediaItem[]>([]);
  let wsMeta = $state<TlgpWorkspaceResponse | null>(null);
  let workspace = $state<TlgpWorkspace | null>(null);
  let annotatedRelPaths = $state<string[]>([]);
  let imgBust = $state(String(Date.now()));

  let currentParentId = $state<string | null>(null);
  let selectedBoxId = $state<string | null>(null);

  let wsSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let pendingWsTaskId: string | null = null;
  let pendingWsItemId: string | null = null;
  let pendingWsSnapshot: TlgpWorkspace | null = null;
  let renderDirty = $state(false);

  function emptyCfg(): TlgpConfig {
    return {
      tlgpMode: 'full',
      fastMode: true,
      targetBranch: '',
      diffBase: 'master',
      diffScope: '',
      captureMode: 'auto',
      liveAppUrl: '',
      liveLoginHint: '',
      screenId: '',
      imagePath: '',
      branches: '',
      sectionTitle: '',
      moduleTitle: '',
      prevDocRef: '',
      targetDocUrl: '',
      targetTabId: '',
      gdocsInsertMode: 'upsert_module',
      gdocsCreateBackup: false,
      numberHeadings: false,
      sectionPrefix: '1.4',
      outputPath: '',
      extraNote: '',
    };
  }

  function normalizeDocMode(v: unknown): TlgpDocMode {
    return v === 'upgrade' ? 'upgrade' : 'full';
  }

  function normalizeCaptureMode(v: unknown): TlgpCaptureMode {
    if (v === 'live' || v === 'figma') return v;
    return 'auto';
  }

  function normalizeInsertMode(v: unknown): TlgpGdocsInsertMode {
    if (v === 'replace_section' || v === 'append_section' || v === 'append') return v;
    return 'upsert_module';
  }

  function cfgFromTask(t: Task): TlgpConfig {
    const c = t.tlgpConfig ?? {};
    const legacy = t.tlgpSkillConfig ?? {};
    const screens = t.screens ?? [];
    return {
      tlgpMode: normalizeDocMode(c.tlgpMode),
      fastMode: c.fastMode !== false,
      targetBranch: c.targetBranch ?? '',
      diffBase: c.diffBase || 'master',
      diffScope: c.diffScope ?? '',
      captureMode: normalizeCaptureMode(c.captureMode),
      liveAppUrl: c.liveAppUrl ?? '',
      liveLoginHint: c.liveLoginHint ?? '',
      screenId: c.screenId || tasks.selectedScreen?.id || screens[0]?.id || '',
      imagePath: '',
      branches: c.branches ?? legacy.branches ?? '',
      sectionTitle: c.sectionTitle ?? '',
      moduleTitle: c.moduleTitle ?? '',
      prevDocRef: c.prevDocRef ?? legacy.prevDocRef ?? '',
      targetDocUrl: c.targetDocUrl ?? '',
      targetTabId: c.targetTabId ?? '',
      gdocsInsertMode: normalizeInsertMode(c.gdocsInsertMode),
      gdocsCreateBackup: c.gdocsCreateBackup === true,
      numberHeadings: c.numberHeadings === true,
      sectionPrefix: c.sectionPrefix || legacy.sectionRoot || '1.4',
      outputPath: c.outputPath ?? '',
      extraNote: c.extraNote ?? legacy.extraNote ?? '',
    };
  }

  function collect(): TlgpConfig {
    return {
      tlgpMode: normalizeDocMode(cfg.tlgpMode),
      fastMode: cfg.fastMode !== false,
      targetBranch: (cfg.targetBranch ?? '').trim(),
      diffBase: (cfg.diffBase ?? 'master').trim() || 'master',
      diffScope: (cfg.diffScope ?? '').trim(),
      captureMode: normalizeCaptureMode(cfg.captureMode),
      liveAppUrl: (cfg.liveAppUrl ?? '').trim(),
      liveLoginHint: (cfg.liveLoginHint ?? '').trim(),
      screenId: cfg.screenId ?? '',
      imagePath: '',
      branches: cfg.branches.trim(),
      sectionTitle: cfg.sectionTitle.trim(),
      moduleTitle: cfg.moduleTitle.trim(),
      prevDocRef: cfg.prevDocRef.trim(),
      targetDocUrl: cfg.targetDocUrl.trim(),
      targetTabId: (cfg.targetTabId ?? '').trim(),
      gdocsInsertMode: normalizeInsertMode(cfg.gdocsInsertMode),
      gdocsCreateBackup: cfg.gdocsCreateBackup === true,
      numberHeadings: cfg.numberHeadings === true,
      sectionPrefix: cfg.sectionPrefix.trim() || '1.4',
      outputPath: cfg.outputPath.trim(),
      extraNote: cfg.extraNote.trim(),
    };
  }

  function saveCfg(): void {
    queueMicrotask(() => void tasks.saveTlgpConfig(collect()));
  }

  async function flushPendingWorkspaceSave(): Promise<void> {
    if (wsSaveTimer) {
      clearTimeout(wsSaveTimer);
      wsSaveTimer = null;
    }
    if (pendingWsTaskId && pendingWsItemId && pendingWsSnapshot) {
      const targetTaskId = pendingWsTaskId;
      const id = pendingWsItemId;
      const snap = pendingWsSnapshot;
      pendingWsTaskId = null;
      pendingWsItemId = null;
      pendingWsSnapshot = null;
      try {
        const res = await api<{ ok: boolean; items?: TlgpMediaItem[] }>(`/api/tasks/${targetTaskId}/tlgp-workspace`, {
          method: 'PUT',
          body: { screenId: id, workspace: snap },
        });
        // Only apply response items if the user is still viewing the same task
        if (res.items && targetTaskId === taskId) mediaItems = res.items;
      } catch (err) {
        toasts.error(errMessage(err));
      }
    }
  }

  async function refreshBranchScopes(): Promise<void> {
    loadingScopes = true;
    try {
      const qs = new URLSearchParams();
      qs.set('base', (cfg.diffBase ?? 'master').trim() || 'master');
      if ((cfg.targetBranch ?? '').trim()) qs.set('target', (cfg.targetBranch ?? '').trim());
      branchScopes = await api<TlgpBranchScopesResponse>(`/api/tasks/${taskId}/tlgp-branch-scopes?${qs.toString()}`);
    } catch {
      branchScopes = null;
    } finally {
      loadingScopes = false;
    }
  }

  async function refreshInfo(): Promise<void> {
    infoLoading = true;
    infoError = null;
    try {
      const data = await api<TlgpInfoResponse>(`/api/tasks/${taskId}/tlgp-info`);
      status = data.status ?? null;
      git = data.git ?? { currentBranch: '', branches: [] };
      files = data.files ?? [];
      autoAnnotated = data.autoAnnotated ?? [];
      if (data.history) tlgpHistory = data.history;
      void refreshBranchScopes();
    } catch (err) {
      infoError = errMessage(err);
      toasts.error(infoError);
    } finally {
      infoLoading = false;
    }
  }

  let wsLoadSeq = 0;
  let userPickedMediaManually = false;

  function pickPreferredAutoItem(items: TlgpMediaItem[]): TlgpMediaItem | null {
    const autoItems = items.filter((m) => m.kind === 'auto');
    if (autoItems.length === 0) return null;
    // Prefer the main Screen (with nested children) from the latest auto run, else the first auto item
    return (
      autoItems.find((m) => m.isScreen === true) ??
      autoItems.find((m) => m.boxCount > m.rootBoxCount) ??
      autoItems[0] ??
      null
    );
  }

  async function loadWorkspace(
    targetItemId?: string,
    opts?: { autoFocusLatest?: boolean },
  ): Promise<void> {
    await flushPendingWorkspaceSave();
    const seq = ++wsLoadSeq;
    const loadingTaskId = taskId;
    wsLoading = true;
    try {
      const reqId = opts?.autoFocusLatest ? '' : (targetItemId ?? cfg.screenId ?? '');
      const qs = new URLSearchParams();
      if (reqId) qs.set('screenId', reqId);
      let res = await api<TlgpWorkspaceResponse>(`/api/tasks/${loadingTaskId}/tlgp-workspace?${qs.toString()}`);
      if (seq !== wsLoadSeq || loadingTaskId !== taskId) return;

      const items = res.items ?? [];
      const bestAuto = pickPreferredAutoItem(items);
      const shouldSwitchToAuto =
        bestAuto !== null &&
        bestAuto.id !== res.itemId &&
        (opts?.autoFocusLatest === true ||
          (!userPickedMediaManually && isLiveCapture && !String(res.itemId ?? '').startsWith('auto::')));

      if (shouldSwitchToAuto && bestAuto) {
        const autoQs = new URLSearchParams({ screenId: bestAuto.id });
        res = await api<TlgpWorkspaceResponse>(`/api/tasks/${loadingTaskId}/tlgp-workspace?${autoQs.toString()}`);
        if (seq !== wsLoadSeq || loadingTaskId !== taskId) return;
      }

      wsMeta = res;
      mediaItems = res.items ?? [];
      if (res.itemId && res.itemId !== cfg.screenId) {
        cfg.screenId = res.itemId;
      }
      workspace = res.workspace ?? null;
      annotatedRelPaths = res.annotatedRelPaths ?? [];
      currentParentId = null;
      selectedBoxId = null;
      imgBust = String(Date.now());
    } catch (err) {
      if (seq === wsLoadSeq) toasts.error(errMessage(err));
    } finally {
      if (seq === wsLoadSeq) wsLoading = false;
    }
  }

  async function selectMediaItem(itemId: string): Promise<void> {
    userPickedMediaManually = true;
    if (itemId === cfg.screenId && workspace) return;
    cfg.screenId = itemId;
    saveCfg();
    await loadWorkspace(itemId);
  }

  async function stepMediaItem(delta: number): Promise<void> {
    if (mediaItems.length <= 1) return;
    const curIdx = mediaItems.findIndex((m) => m.id === cfg.screenId);
    const base = curIdx >= 0 ? curIdx : 0;
    const nextIdx = (base + delta + mediaItems.length) % mediaItems.length;
    const target = mediaItems[nextIdx];
    if (target) await selectMediaItem(target.id);
  }

  async function addImages(): Promise<void> {
    addingImages = true;
    try {
      await flushPendingWorkspaceSave();
      let res: { ok: boolean; addedIds: string[]; items: TlgpMediaItem[] } | null = null;
      if (hasNativeDialogs) {
        const picked = await pickFiles({
          multiple: true,
          filters: [{ name: 'Ảnh màn hình', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
        });
        if (picked.length === 0) return;
        res = await api(`/api/tasks/${taskId}/tlgp-images`, {
          method: 'POST',
          body: { paths: picked },
        });
      } else {
        const pickedFiles = await chooseBrowserFiles('image/*', true);
        if (pickedFiles.length === 0) return;
        const payload: { name: string; base64: string }[] = [];
        for (const f of pickedFiles) {
          payload.push({ name: f.name, base64: await readFileAsBase64(f) });
        }
        res = await api(`/api/tasks/${taskId}/tlgp-images`, {
          method: 'POST',
          body: { files: payload },
        });
      }
      if (res) {
        mediaItems = res.items ?? [];
        const firstNew = res.addedIds?.[0];
        if (firstNew) {
          cfg.screenId = firstNew;
          saveCfg();
          await loadWorkspace(firstNew);
        }
        toasts.success(`Đã thêm ${res.addedIds.length} ảnh vào danh sách TLGP`);
      }
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      addingImages = false;
    }
  }

  function beginRenameItem(item: TlgpMediaItem): void {
    if (item.kind !== 'custom' && item.kind !== 'auto') return;
    renamingItemId = item.id;
    renameDraft = item.name;
  }

  async function commitRenameItem(itemId: string): Promise<void> {
    const clean = renameDraft.trim();
    renamingItemId = null;
    if (!clean) return;
    try {
      const res = await api<{ ok: boolean; items: TlgpMediaItem[] }>(`/api/tasks/${taskId}/tlgp-images`, {
        method: 'PATCH',
        body: { itemId, name: clean },
      });
      mediaItems = res.items ?? [];
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  async function deleteCustomItem(item: TlgpMediaItem): Promise<void> {
    if (item.kind !== 'custom' && item.kind !== 'auto') return;
    const ok = await ui.confirm({
      title: 'Xóa ảnh này khỏi TLGP?',
      message: `Ảnh "${item.name}" cùng các khung đánh số của ảnh này sẽ bị xóa.`,
      confirmLabel: 'Xóa ảnh',
      danger: true,
    });
    if (!ok) return;
    try {
      const res = await api<{ ok: boolean; items: TlgpMediaItem[] }>(`/api/tasks/${taskId}/tlgp-images`, {
        method: 'DELETE',
        body: { itemId: item.id },
      });
      mediaItems = res.items ?? [];
      if (cfg.screenId === item.id) {
        const nextId = mediaItems[0]?.id ?? '';
        cfg.screenId = nextId;
        saveCfg();
        await loadWorkspace(nextId);
      }
      toasts.success(`Đã xóa ảnh "${item.name}"`);
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  function handleWorkspaceChange(next: TlgpWorkspace): void {
    workspace = next;
    renderDirty = true;
    const curId = cfg.screenId ?? '';
    const boxCount = Object.keys(next.components).length;
    const rootCount = next.rootComponents.length;
    mediaItems = mediaItems.map((m) =>
      m.id === curId ? { ...m, boxCount, rootBoxCount: rootCount } : m,
    );

    pendingWsTaskId = taskId;
    pendingWsItemId = curId;
    pendingWsSnapshot = next;
    if (wsSaveTimer) clearTimeout(wsSaveTimer);
    wsSaveTimer = setTimeout(() => {
      void flushPendingWorkspaceSave();
    }, 280);
  }

  async function applyStyleAcrossAllImages(rs: TlgpRenderStyle): Promise<void> {
    try {
      await flushPendingWorkspaceSave();
      await api(`/api/tasks/${taskId}/tlgp-apply-style-all`, {
        method: 'POST',
        body: { renderStyle: rs },
      });
      renderDirty = true;
      toasts.success(`Đã đồng bộ kiểu viền & vị trí số cho toàn bộ ${mediaItems.length} ảnh`);
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  async function suggestFromFigma(): Promise<void> {
    suggesting = true;
    try {
      const res = await api<{ ok: boolean; workspace: TlgpWorkspace; items?: TlgpMediaItem[] }>(
        `/api/tasks/${taskId}/tlgp-suggest`,
        {
          method: 'POST',
          body: { screenId: cfg.screenId ?? '' },
        },
      );
      workspace = res.workspace;
      if (res.items) mediaItems = res.items;
      currentParentId = null;
      selectedBoxId = null;
      renderDirty = true;
      toasts.success('Đã tạo khung gợi ý ban đầu từ cấu trúc Figma');
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      suggesting = false;
    }
  }

  async function runScaffold(): Promise<boolean> {
    if (!workspace) return false;
    scaffolding = true;
    try {
      await flushPendingWorkspaceSave();
      const res = await api<TlgpScaffoldResponse>(`/api/tasks/${taskId}/tlgp-scaffold`, {
        method: 'POST',
        body: {
          ...collect(),
          workspace,
        },
      });
      workspace = res.workspace;
      annotatedRelPaths = res.annotatedRelPaths ?? [];
      if (res.items) mediaItems = res.items;
      imgBust = String(Date.now());
      renderDirty = false;
      void refreshInfo();
      toasts.success('Đã lưu khung & cập nhật ảnh đánh số');
      return true;
    } catch (err) {
      toasts.error(errMessage(err));
      return false;
    } finally {
      scaffolding = false;
    }
  }

  async function renderAllAnnotatedImages(): Promise<void> {
    scaffolding = true;
    try {
      await flushPendingWorkspaceSave();
      const res = await api<TlgpWorkspaceResponse>(`/api/tasks/${taskId}/tlgp-scaffold-all`, {
        method: 'POST',
        body: collect(),
      });
      mediaItems = res.items ?? [];
      if (res.workspace) workspace = res.workspace;
      annotatedRelPaths = res.annotatedRelPaths ?? [];
      imgBust = String(Date.now());
      renderDirty = false;
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      scaffolding = false;
    }
  }

  async function switchSubMode(nextMode: SubMode): Promise<void> {
    subMode = nextMode;
    if (nextMode === 'auto' && renderDirty && annotatedItemsCount > 0) {
      await renderAllAnnotatedImages();
    } else if (nextMode === 'annotate' && !userPickedMediaManually && isLiveCapture) {
      const bestAuto = pickPreferredAutoItem(mediaItems);
      if (bestAuto && activeItem?.kind !== 'auto') {
        cfg.screenId = bestAuto.id;
        await loadWorkspace(bestAuto.id);
      }
    }
  }

  async function openAnnotatorForItem(itemId: string): Promise<void> {
    if (itemId && itemId !== cfg.screenId) {
      await selectMediaItem(itemId);
    }
    subMode = 'annotate';
  }

  async function compileDocxInstant(): Promise<void> {
    compilingDocx = true;
    try {
      await flushPendingWorkspaceSave();
      const effectiveScope: ExportScope = mediaItems.length > 1 ? exportScope : 'single';
      const res = await api<TlgpCompileDocxResponse>(`/api/tasks/${taskId}/tlgp-compile-docx`, {
        method: 'POST',
        body: {
          ...collect(),
          scope: effectiveScope,
          autoFillDefaults: true,
        },
      });
      if (res.items) mediaItems = res.items;
      if (res.files) files = res.files;
      else void refreshInfo();
      if (res.history) tlgpHistory = res.history;
      imgBust = String(Date.now());
      renderDirty = false;
      subMode = 'auto';
      const countLabel = res.screenCount && res.screenCount > 1 ? ` (${res.screenCount} màn hình)` : '';
      toasts.success(
        res.outputPath
          ? `Đã xuất file Word${countLabel}: ${res.outputPath}`
          : `Đã xuất file .docx${countLabel} thành công`,
      );
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      compilingDocx = false;
    }
  }

  async function runAgentTlgp(action: 'plan' | 'compile'): Promise<void> {
    await flushPendingWorkspaceSave();
    const effectiveScope: ExportScope = mediaItems.length > 1 ? exportScope : 'single';
    const preferManual = subMode !== 'auto';
    await tasks.runTlgp(action, collect(), effectiveScope, preferManual);
  }

  async function copyTlgpPrompt(): Promise<void> {
    copyingPrompt = true;
    try {
      await flushPendingWorkspaceSave();
      const effectiveScope: ExportScope = mediaItems.length > 1 ? exportScope : 'single';
      const preferManual = subMode !== 'auto';
      const res = await api<{ ok: boolean; prompt: string; scriptsDir?: string }>(
        `/api/tasks/${taskId}/tlgp-preview-prompt`,
        {
          method: 'POST',
          body: {
            action: 'compile',
            scope: effectiveScope,
            preferManual,
            ...collect(),
          },
        },
      );
      await copyText(res.prompt);
      toasts.success(
        'Đã chuẩn bị đủ 4 script TLGP & copy Prompt! Dán thẳng vào Cursor / Windsurf / Copilot / Antigravity Chat / Claude để chạy.',
      );
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      copyingPrompt = false;
    }
  }

  async function analyzeGitDelta(): Promise<void> {
    analyzingDelta = true;
    try {
      const res = await api<TlgpGitDeltaResponse>(`/api/tasks/${taskId}/tlgp-git-delta`, {
        method: 'POST',
        body: {
          diffBase: (cfg.diffBase ?? 'master').trim() || 'master',
          targetBranch: (cfg.targetBranch ?? '').trim(),
          diffScope: (cfg.diffScope ?? '').trim(),
        },
      });
      gitDelta = res;
      const s = res.summary;
      toasts.success(
        `Delta (${res.currentBranch} vs ${res.baseRef}): +${s.newComponentsCount} mới · ~${s.modifiedComponentsCount} sửa · ${s.apiChangesCount} API · bỏ qua ${s.unchangedComponentsCount} cũ`,
      );
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      analyzingDelta = false;
    }
  }

  function gdocsBadgeTone(): 'success' | 'warning' {
    return status?.gdocsAuthenticated ? 'success' : 'warning';
  }

  async function loginGdocs(): Promise<void> {
    authLoading = true;
    try {
      const res = await api<{
        ok: boolean;
        alreadyAuthenticated?: boolean;
        authUrl?: string;
        browserOpened?: boolean;
        message?: string;
        status?: TlgpStatus;
      }>('/api/tlgp/gdocs-auth', { method: 'POST', body: {} });
      if (res.status) status = { ...status, ...res.status };
      if (res.alreadyAuthenticated) {
        ui.gdocsAuthUrl = '';
        toasts.success('Google Docs CLI (`gdocs`) đã đăng nhập sẵn sàng.');
      } else {
        if (res.authUrl) {
          ui.gdocsAuthUrl = res.authUrl;
          if (!res.browserOpened) {
            void openExternal(res.authUrl);
          }
        }
        toasts.show(res.message ?? 'Đã mở trình duyệt đăng nhập Google Docs.');
      }
      void refreshInfo();
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      authLoading = false;
    }
  }

  async function logoutGdocs(): Promise<void> {
    authLoading = true;
    try {
      const res = await api<{ ok: boolean; status?: TlgpStatus }>('/api/tlgp/gdocs-logout', {
        method: 'POST',
        body: {},
      });
      if (res.status) status = { ...status, ...res.status };
      gdocsInspect = null;
      toasts.show('Đã đăng xuất tài khoản Google Docs CLI.');
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      authLoading = false;
    }
  }

  async function inspectTargetDoc(): Promise<void> {
    const url = cfg.targetDocUrl.trim();
    if (!url) {
      toasts.error('Hãy nhập link hoặc DOC_ID Google Docs đích trước.');
      return;
    }
    inspectingGdocs = true;
    try {
      const res = await api<TlgpGdocsInspectResponse>('/api/tlgp/gdocs-inspect', {
        method: 'POST',
        body: { targetDocUrl: url, tabId: cfg.targetTabId ?? '' },
      });
      gdocsInspect = res;
      if (!cfg.targetTabId && res.tabId) {
        cfg.targetTabId = res.tabId;
        saveCfg();
      }
      toasts.success(res.title ? `Đã kết nối: ${res.title}` : `Đã đọc cấu trúc tài liệu (${res.docId})`);
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      inspectingGdocs = false;
    }
  }

  async function pushToGdocsInstant(): Promise<void> {
    const url = cfg.targetDocUrl.trim();
    if (!url) {
      toasts.error('Hãy nhập Link hoặc DOC_ID Google Docs đích trước khi đẩy.');
      return;
    }
    const mode = cfg.gdocsInsertMode ?? 'upsert_module';
    const existingMods = gdocsInspect?.existingModules ?? [];
    if (mode === 'replace_section' && existingMods.length > 0) {
      const okReplace = window.confirm(
        `Chế độ "Thay Mục ${cfg.sectionPrefix || '1.4'}" sẽ XÓA toàn bộ ${existingMods.length} phân hệ đang có (${existingMods.join(', ')}).\n\nNên dùng chế độ "Chèn / cập nhật Phân hệ" để giữ nguyên phân hệ của đồng nghiệp.\nBạn vẫn chắc chắn muốn thay toàn bộ mục ${cfg.sectionPrefix || '1.4'}?`,
      );
      if (!okReplace) return;
    }
    pushingGdocs = true;
    try {
      await flushPendingWorkspaceSave();
      await tasks.saveTlgpConfig(collect());
      const effectiveScope: ExportScope = mediaItems.length > 1 ? exportScope : 'single';
      const res = await api<TlgpPushGdocsResponse>(`/api/tasks/${taskId}/tlgp-push-gdocs`, {
        method: 'POST',
        body: {
          ...collect(),
          tabId: cfg.targetTabId ?? '',
          insertMode: mode,
          createBackup: cfg.gdocsCreateBackup === true,
          numberHeadings: cfg.numberHeadings === true,
          scope: effectiveScope,
          autoFillDefaults: true,
        },
      });
      lastGdocsPush = res;
      if (res.items) mediaItems = res.items;
      if (res.history) tlgpHistory = res.history;
      imgBust = String(Date.now());
      renderDirty = false;
      const waitedNote = res.lockWaitedCycles && res.lockWaitedCycles > 0 ? ' (đã tự xếp hàng chờ đồng nghiệp)' : '';
      toasts.success(
        `Đã ghi ${res.sectionCount ?? 0} mục, ${res.tableCount ?? 0} bảng, ${res.uploadedImages ?? 0} ảnh lên Google Docs${waitedNote}!`,
      );
      void refreshInfo();
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      pushingGdocs = false;
    }
  }

  function nearestCorner(pos: TlgpBadgePosition): TlgpPillCorner {
    switch (pos) {
      case 'top_right':
      case 'middle_right':
        return 'top_right';
      case 'bottom_left':
        return 'bottom_left';
      case 'bottom_center':
      case 'bottom_right':
        return 'bottom_right';
      default:
        return 'top_left';
    }
  }

  function updateBoxLabelInSidebar(boxId: string, label: string): void {
    if (!workspace) return;
    const comp = workspace.components[boxId];
    if (!comp) return;
    const next: TlgpWorkspace = {
      ...workspace,
      revision: (workspace.revision || 0) + 1,
      components: {
        ...workspace.components,
        [boxId]: { ...comp, label },
      },
    };
    handleWorkspaceChange(next);
  }

  function updateBoxPositionInSidebar(boxId: string, pos: TlgpBadgePosition): void {
    if (!workspace) return;
    const comp = workspace.components[boxId];
    if (!comp) return;
    const next: TlgpWorkspace = {
      ...workspace,
      revision: (workspace.revision || 0) + 1,
      components: {
        ...workspace.components,
        [boxId]: {
          ...comp,
          style: {
            ...comp.style,
            pillCorner: nearestCorner(pos),
            badgePosition: pos,
          },
        },
      },
    };
    handleWorkspaceChange(next);
  }

  function deleteBoxFromSidebar(boxId: string): void {
    if (!workspace) return;
    const next = JSON.parse(JSON.stringify(workspace)) as TlgpWorkspace;
    removeComponentSubtree(next, boxId);
    if (selectedBoxId === boxId) selectedBoxId = null;
    next.revision = (next.revision || 0) + 1;
    handleWorkspaceChange(next);
  }

  function appendBranch(name: string): void {
    if (!name) return;
    const existing = splitLines(cfg.branches);
    if (existing.includes(name)) return;
    existing.push(name);
    cfg.branches = existing.join('\n');
    saveCfg();
  }

  function toggleBranch(name: string): void {
    if (!name) return;
    const existing = splitLines(cfg.branches);
    const next = existing.includes(name)
      ? existing.filter((b) => b !== name)
      : [...existing, name];
    cfg.branches = next.join('\n');
    saveCfg();
  }

  function removeBranch(name: string): void {
    const next = splitLines(cfg.branches).filter((b) => b !== name);
    cfg.branches = next.join('\n');
    saveCfg();
  }

  function clearBranches(): void {
    if (!cfg.branches.trim()) return;
    cfg.branches = '';
    saveCfg();
  }

  async function useCurrentBranch(): Promise<void> {
    if (!git.currentBranch) await refreshInfo();
    if (git.currentBranch) appendBranch(git.currentBranch);
    else toasts.show('Không phát hiện nhánh git hiện tại trong repo.');
  }

  async function pickDocx(): Promise<void> {
    const picked = await pickSaveFile(`TLGP_${task.title || 'feature'}.docx`);
    if (!picked) return;
    cfg.outputPath = picked;
    saveCfg();
  }

  async function pickOutDir(): Promise<void> {
    const picked = await pickDirectory(cfg.outputPath);
    if (!picked) return;
    cfg.outputPath = picked;
    saveCfg();
  }

  let lastLoadedTaskId = '';
  let lastHandledAgySeq = 0;
  $effect(() => {
    const tid = taskId;
    const tickVal = ui.refreshTick;
    const doneEvt = ui.lastAgyDone;
    void tickVal;
    untrack(() => {
      let autoFocusLatest = false;
      if (tid !== lastLoadedTaskId) {
        lastLoadedTaskId = tid;
        userPickedMediaManually = false;
        cfg = cfgFromTask(task);
        gitDelta = null;
        branchScopes = null;
        gdocsInspect = null;
        lastGdocsPush = null;
      }
      if (
        doneEvt &&
        doneEvt.taskId === tid &&
        (doneEvt.status === 'done' || doneEvt.status === 'SUCCESS') &&
        doneEvt.seq !== lastHandledAgySeq
      ) {
        lastHandledAgySeq = doneEvt.seq;
        userPickedMediaManually = false;
        autoFocusLatest = true;
      }
      void refreshInfo();
      void loadWorkspace(cfg.screenId, { autoFocusLatest });
    });
  });

  $effect(() => {
    if (ui.pendingAction !== 'tlgp-annotator') return;
    ui.pendingAction = null;
    subMode = 'annotate';
  });

  // Refresh TLGP Git branch scopes & clear stale delta on branch switch
  let lastTlgpBranchTick = gitStore.branchSwitchTick;
  $effect(() => {
    const bTick = gitStore.branchSwitchTick;
    if (bTick === lastTlgpBranchTick) return;
    lastTlgpBranchTick = bTick;
    untrack(() => {
      gitDelta = null;
      void refreshInfo();
    });
  });

  const branchList = $derived(splitLines(cfg.branches));

  const baseBranchOptions = $derived.by<string[]>(() => {
    const out: string[] = [];
    const curBase = (cfg.diffBase ?? 'master').trim() || 'master';
    const preferred = [curBase, 'master', 'main', 'develop', 'features'];
    for (const b of preferred) {
      if (b && !out.includes(b) && (b === curBase || git.branches.includes(b))) {
        out.push(b);
      }
    }
    for (const b of git.branches) {
      if (!out.includes(b)) out.push(b);
    }
    return out;
  });

  function onBranchSelectionChanged(): void {
    gitDelta = null;
    saveCfg();
    void refreshBranchScopes();
  }

  function parseScopePaths(raw: string): string[] {
    const out: string[] = [];
    for (const part of raw.split(/[,\n;]+/)) {
      const cleaned = part.trim().replace(/\\/g, '/').replace(/^\/+|\/+$/g, '');
      if (cleaned && !out.includes(cleaned)) out.push(cleaned);
    }
    return out;
  }

  const selectedScopes = $derived(parseScopePaths(cfg.diffScope ?? ''));

  function pickBranchScope(scopePath: string): void {
    const cleaned = scopePath.trim().replace(/\\/g, '/').replace(/^\/+|\/+$/g, '');
    if (!cleaned) {
      cfg.diffScope = '';
    } else {
      const cur = parseScopePaths(cfg.diffScope ?? '');
      const next = cur.includes(cleaned) ? cur.filter((p) => p !== cleaned) : [...cur, cleaned];
      cfg.diffScope = next.join(', ');
    }
    gitDelta = null;
    saveCfg();
  }

  const activeItem = $derived<TlgpMediaItem | null>(
    mediaItems.find((m) => m.id === cfg.screenId) ?? mediaItems[0] ?? null,
  );

  const annotatedItemsCount = $derived(
    mediaItems.filter((m) => m.rootBoxCount > 0).length,
  );

  const totalBoxesAcrossAll = $derived(
    mediaItems.reduce((sum, m) => sum + (m.boxCount || 0), 0),
  );

  const totalBoxesCurrent = $derived(workspace ? Object.keys(workspace.components).length : 0);

  const parentComp = $derived<TlgpBoxComponent | null>(
    workspace && currentParentId ? (workspace.components[currentParentId] ?? null) : null,
  );

  const currentLevelBoxes = $derived.by<TlgpBoxComponent[]>(() => {
    if (!workspace) return [];
    const ids = parentComp ? parentComp.childrenIds : workspace.rootComponents;
    return ids
      .map((id) => workspace?.components[id])
      .filter((c): c is TlgpBoxComponent => Boolean(c));
  });

  const imageUrl = $derived(
    wsMeta?.hasImage && wsMeta.imageRelPath ? taskFileUrl(taskId, wsMeta.imageRelPath, imgBust) : '',
  );

  const canSuggestFigma = $derived(Boolean(activeItem?.kind === 'figma'));

  const targetBranchOptions = $derived<SelectOption[]>([
    { value: '', label: git.currentBranch ? `* ${git.currentBranch}` : 'Nhánh hiện tại (HEAD)' },
    ...git.branches.filter((br) => br !== git.currentBranch).map((br) => ({ value: br, label: br })),
  ]);

  const diffBaseOptions = $derived<SelectOption[]>(baseBranchOptions.map((b) => ({ value: b, label: b })));

  const gdocsTabOptions = $derived<SelectOption[]>([
    { value: '', label: 'Tab mặc định' },
    ...(gdocsInspect?.tabs ?? []).map((t) => ({ value: t.tabId, label: t.title })),
  ]);

  const gdocsInsertModeOptions = $derived<SelectOption[]>([
    { value: 'upsert_module', label: 'Chèn / cập nhật Phân hệ (trước Nghiệp vụ ảnh hưởng)' },
    { value: 'append_section', label: `Chèn cuối Mục ${cfg.sectionPrefix || '1.4'} (trước Nghiệp vụ ảnh hưởng)` },
    { value: 'replace_section', label: `Thay Mục ${cfg.sectionPrefix || '1.4'} (giữ Nghiệp vụ ảnh hưởng)` },
    { value: 'append', label: 'Nối cuối tài liệu' },
  ]);

  const allAnnotatedGroups = $derived(
    mediaItems.filter((m) => (m.annotatedRelPaths?.length ?? 0) > 0),
  );

  interface DisplayAnnotatedGroup {
    key: string;
    title: string;
    badge: string;
    relPaths: string[];
    itemId?: string;
  }

  const displayAnnotatedGroups = $derived.by<DisplayAnnotatedGroup[]>(() => {
    const out: DisplayAnnotatedGroup[] = [];
    const seenRel = new Set<string>();
    for (const m of allAnnotatedGroups) {
      const rels = m.annotatedRelPaths ?? [];
      for (const r of rels) seenRel.add(r);
      const badgeLabel = m.kind === 'auto' ? `Auto · ${m.boxCount} khung` : `${m.boxCount} khung`;
      out.push({
        key: `item:${m.id}`,
        title: m.name,
        badge: badgeLabel,
        relPaths: rels,
        itemId: m.id,
      });
    }
    for (const g of autoAnnotated) {
      const fresh = (g.relPaths ?? []).filter((r) => !seenRel.has(r));
      if (fresh.length === 0) continue;
      for (const r of fresh) seenRel.add(r);
      out.push({
        key: `auto:${g.group}`,
        title: g.group,
        badge: `Auto · ${fresh.length} ảnh`,
        relPaths: fresh,
      });
    }
    return out;
  });

  const totalAnnotatedImages = $derived(
    displayAnnotatedGroups.reduce((sum, g) => sum + g.relPaths.length, 0),
  );

  const docxFiles = $derived(
    files.filter((f) => (f.kind || '').toLowerCase() === 'docx' || f.name.toLowerCase().endsWith('.docx')),
  );
  const latestDocx = $derived<ToolFile | null>(docxFiles[0] ?? null);

  const MAX_COMPACT_SCOPES = 4;
  const visibleBranchScopes = $derived.by(() => {
    const all = branchScopes?.scopes ?? [];
    if (showAllScopes || all.length <= MAX_COMPACT_SCOPES) return all;
    const top = all.slice(0, MAX_COMPACT_SCOPES);
    for (const pickedPath of selectedScopes) {
      if (!top.some((s) => s.path === pickedPath)) {
        const picked = all.find((s) => s.path === pickedPath);
        if (picked) top.push(picked);
      }
    }
    return top;
  });
  const hiddenScopesCount = $derived(
    Math.max(0, (branchScopes?.scopes.length ?? 0) - visibleBranchScopes.length),
  );

  function fileFolderBadge(absPath: string): string {
    const parts = absPath.replace(/\\/g, '/').split('/').filter(Boolean);
    const parent = parts.length >= 2 ? parts[parts.length - 2] : '';
    return parent && parent !== 'tlgp' ? `${parent}/` : '';
  }

  const isLiveCapture = $derived((cfg.captureMode ?? 'auto') !== 'figma');

  function cleanDisplayText(raw: string | undefined): string {
    if (!raw) return '';
    if (raw.startsWith('[TODO:')) return '';
    return raw;
  }

  function askAiAboutTlgp(): void {
    const modeLabel = cfg.tlgpMode === 'upgrade' ? 'Nâng cấp (Upgrade)' : 'Đầy đủ (Full)';
    const targetBr = cfg.targetBranch?.trim() || git.currentBranch || '(HEAD)';
    const baseBr = cfg.diffBase?.trim() || 'master';
    const screenName = activeItem?.name || cfg.sectionTitle || task.title;
    const lines: string[] = [
      `Mình đang soạn Tài liệu Giải pháp (TLGP) cho Feature "${task.title}":`,
      `- Chế độ tài liệu: ${modeLabel} · Mục ${cfg.sectionPrefix || '1.4'}`,
      `- Nhánh code: ${targetBr} (so với ${baseBr})${cfg.diffScope?.trim() ? ` · Phạm vi: ${cfg.diffScope.trim()}` : ''}`,
    ];
    if (activeItem) {
      lines.push(`- Màn hình đang xem: "${activeItem.name}" (${totalBoxesCurrent || activeItem.boxCount} khung đánh số)`);
    }
    if (currentLevelBoxes.length > 0) {
      const boxSummary = currentLevelBoxes
        .slice(0, 15)
        .map((b) => `${b.number}. ${b.label}`)
        .join('; ');
      lines.push(`- Các thành phần mức hiện tại (${currentLevelBoxes.length}): ${boxSummary}`);
    }
    if (gitDelta?.ok) {
      const s = gitDelta.summary;
      lines.push(
        `- Delta Git: ${s.newComponentsCount} component mới, ${s.modifiedComponentsCount} sửa, ${s.apiChangesCount} API thay đổi`,
      );
    }
    if (cfg.targetDocUrl?.trim()) lines.push(`- Google Docs đích: ${cfg.targetDocUrl.trim()}`);
    if (cfg.extraNote?.trim()) lines.push(`- Ghi chú bổ sung: ${cfg.extraNote.trim()}`);
    lines.push(
      '',
      'Hãy hỗ trợ mình kiểm tra danh sách đánh số (đảm bảo ≤ 20 mục/cấp), rà soát mô tả bảng 7 cột hoặc các API/nghiệp vụ còn thiếu trong TLGP.',
    );

    ui.sendToAgentChat({
      contextLabel: `TLGP · ${screenName}`,
      sourceTab: 'tlgp',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

  function itemBoxBadge(item: TlgpMediaItem): string {
    if (item.boxCount > 0) return `${item.boxCount} khung`;
    if (item.kind === 'figma') return 'Auto IR';
    return 'Auto AI';
  }
</script>

<div class="flex min-h-0 flex-col bg-bg @min-[880px]:h-full">
  <!-- Single Flush Top Mode Switcher Bar -->
  <div class="flex h-11 shrink-0 items-center justify-between gap-2 border-b border-line px-3.5">
    <div class="inline-flex shrink-0 items-center rounded-md border border-line bg-surface p-0.5 text-[11px]">
      <button
        type="button"
        onclick={() => void switchSubMode('auto')}
        class={cx(
          'inline-flex h-7 items-center gap-1.5 rounded-[4px] px-2.5 font-medium whitespace-nowrap transition-colors',
          subMode === 'auto' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
        )}
      >
        <Wand size={12} aria-hidden="true" />
        Tạo TLGP
      </button>

      <button
        type="button"
        onclick={() => void switchSubMode('annotate')}
        title="Tinh chỉnh vị trí khung đỏ / STT trên ảnh"
        class={cx(
          'inline-flex h-7 items-center gap-1.5 rounded-[4px] px-2.5 font-medium whitespace-nowrap transition-colors',
          subMode === 'annotate' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
        )}
      >
        <ScanSearch size={12} aria-hidden="true" />
        Chỉnh khung
        {#if totalBoxesAcrossAll > 0}
          <span class={cx('font-mono text-[10px] tabular-nums', subMode === 'annotate' ? 'opacity-80' : 'text-muted')}>
            {annotatedItemsCount}/{mediaItems.length}
          </span>
        {/if}
      </button>
    </div>

    {#if subMode === 'auto'}
      <div class="flex min-w-0 items-center gap-1.5">
        {#if latestDocx}
          <Button
            size="xs"
            variant="soft"
            icon={SquareArrowOutUpRight}
            title={`Mở file Word mới nhất: ${latestDocx.name}`}
            onclick={() => tasks.openPath(latestDocx.absPath, false)}
          >
            Mở Word
          </Button>
          <button
            type="button"
            aria-label="Hiện file Word trong Finder"
            title={`Hiện ${latestDocx.name} trong Finder`}
            onclick={() => tasks.openPath(latestDocx.absPath, true)}
            class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
          >
            <FolderSearch size={12.5} aria-hidden="true" />
          </button>
        {/if}
        <Button size="xs" variant="ghost" icon={ImagePlus} loading={addingImages} onclick={addImages}>
          + Thêm ảnh
        </Button>
        <Button
          size="xs"
          variant="outline"
          icon={MessageSquare}
          title="Đưa ngữ cảnh màn hình, khung đánh số & Git delta TLGP sang Antigravity Chat"
          onclick={askAiAboutTlgp}
        >
          Hỏi AI
        </Button>
      </div>
    {:else}
      <div class="flex min-w-0 flex-1 items-center justify-end gap-1.5">
        {#if mediaItems.length > 1}
          <button
            type="button"
            onclick={() => void stepMediaItem(-1)}
            title="Ảnh trước"
            aria-label="Ảnh trước"
            class="flex size-7 shrink-0 items-center justify-center rounded-md border border-line bg-surface text-muted hover:text-fg-strong"
          >
            <ChevronLeft size={13} />
          </button>
        {/if}

        <div class="flex min-w-0 items-center gap-1 overflow-x-auto">
          {#each mediaItems as item, idx (item.id)}
            {@const isCur = item.id === (activeItem?.id ?? cfg.screenId)}
            <div
              role="button"
              tabindex="0"
              onclick={() => void selectMediaItem(item.id)}
              onkeydown={(e) => {
                if (e.key === 'Enter' && !isImeComposing(e)) void selectMediaItem(item.id);
              }}
              class={cx(
                'group/item flex h-7 shrink-0 items-center gap-1.5 rounded-md border pr-2 pl-1 text-[11px] transition-colors',
                isCur
                  ? 'border-line-strong bg-surface-2 text-fg-strong'
                  : 'border-transparent text-muted hover:bg-surface-2/70 hover:text-fg-strong',
              )}
            >
              <img
                src={taskFileUrl(taskId, item.imageRelPath)}
                alt={item.name}
                class="h-4.5 w-6 shrink-0 rounded-[3px] border border-line object-cover"
              />

              {#if renamingItemId === item.id}
                <input
                  value={renameDraft}
                  aria-label={`Tên mới cho ảnh ${item.name}`}
                  onclick={(e) => e.stopPropagation()}
                  oninput={(e) => (renameDraft = (e.currentTarget as HTMLInputElement).value)}
                  onblur={() => void commitRenameItem(item.id)}
                  onkeydown={(e) => {
                    if (e.key === 'Enter' && !isImeComposing(e)) void commitRenameItem(item.id);
                    if (e.key === 'Escape') renamingItemId = null;
                  }}
                  class="w-[105px] rounded-[3px] border border-line-strong bg-bg px-1.5 py-0.5 text-[11px] text-fg-strong"
                />
              {:else}
                <span class="max-w-[125px] truncate font-medium" title={`${idx + 1}. ${item.name}`}>
                  {idx + 1}. {item.name}
                </span>
              {/if}

              <span class="font-mono text-[10px] text-muted tabular-nums">{item.boxCount}</span>

              {#if (item.kind === 'custom' || item.kind === 'auto') && renamingItemId !== item.id}
                <button
                  type="button"
                  title="Đổi tên ảnh"
                  aria-label={`Đổi tên ảnh ${item.name}`}
                  onclick={(e) => {
                    e.stopPropagation();
                    beginRenameItem(item);
                  }}
                  class="inline-flex rounded p-0.5 text-muted opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:text-fg-strong focus-visible:opacity-100"
                >
                  <Pencil size={10} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  title="Xóa ảnh này"
                  aria-label={`Xóa ảnh ${item.name}`}
                  onclick={(e) => {
                    e.stopPropagation();
                    void deleteCustomItem(item);
                  }}
                  class="inline-flex rounded p-0.5 text-muted opacity-70 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:text-danger focus-visible:opacity-100"
                >
                  <X size={10.5} aria-hidden="true" />
                </button>
              {/if}
            </div>
          {/each}

          <Button size="xs" variant="ghost" icon={ImagePlus} loading={addingImages} onclick={addImages}>
            + Thêm
          </Button>
        </div>

        {#if mediaItems.length > 1}
          <button
            type="button"
            onclick={() => void stepMediaItem(1)}
            title="Ảnh tiếp theo"
            aria-label="Ảnh tiếp theo"
            class="flex size-7 shrink-0 items-center justify-center rounded-md border border-line bg-surface text-muted hover:text-fg-strong"
          >
            <ChevronRight size={13} />
          </button>
        {/if}
        <Button
          size="xs"
          variant="outline"
          icon={MessageSquare}
          title="Đưa ngữ cảnh ảnh & khung đánh số hiện tại sang Antigravity Chat"
          onclick={askAiAboutTlgp}
        >
          Hỏi AI
        </Button>
      </div>
    {/if}
  </div>

  <!-- TAB 1: FLUSH 2-PANE WORKSPACE (FLAT CONFIG RAIL + CLEAN VISUAL WORKBENCH) -->
  {#if subMode === 'auto'}
    <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[880px]:grid-cols-[minmax(330px,368px)_minmax(0,1fr)] @min-[880px]:divide-x @min-[880px]:divide-y-0">
      <!-- Left Rail: Flat Hairline Sections + Sticky Action Footer -->
      <section class="flex min-h-0 flex-col overflow-hidden bg-bg">
        <div class="flex min-h-0 flex-1 flex-col divide-y divide-line overflow-y-auto">
          <!-- Section 1: Branch & Scope -->
          <div class="flex flex-col gap-2.5 p-3.5">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11.5px] font-medium text-fg-strong">Nhánh &amp; Phạm vi</span>
              <Button size="xs" variant="ghost" icon={ScanSearch} loading={analyzingDelta} onclick={analyzeGitDelta}>
                Quét Delta
              </Button>
            </div>

            <Field label="Nhánh viết TLGP">
              {#if git.branches.length > 0}
                <Select
                  mono
                  inputSize="md"
                  class="w-full"
                  ariaLabel="Nhánh viết TLGP"
                  options={targetBranchOptions}
                  bind:value={cfg.targetBranch}
                  onvaluechange={() => onBranchSelectionChanged()}
                />
              {:else}
                <Input
                  mono
                  inputSize="sm"
                  bind:value={cfg.targetBranch}
                  title={cfg.targetBranch || git.currentBranch || 'feat/...'}
                  onchange={onBranchSelectionChanged}
                  placeholder={git.currentBranch || 'feat/...'}
                />
              {/if}
            </Field>

            <div class="grid grid-cols-[minmax(0,0.85fr)_minmax(0,1.15fr)] items-end gap-2">
              <Field label="So với nhánh">
                {#if baseBranchOptions.length > 0}
                  <Select
                    mono
                    inputSize="md"
                    class="w-full"
                    ariaLabel="So với nhánh"
                    options={diffBaseOptions}
                    bind:value={cfg.diffBase}
                    onvaluechange={() => onBranchSelectionChanged()}
                  />
                {:else}
                  <Input
                    mono
                    inputSize="sm"
                    bind:value={cfg.diffBase}
                    onchange={onBranchSelectionChanged}
                    placeholder="master"
                  />
                {/if}
              </Field>

              <Field label="Chế độ viết">
                <div class="grid h-8 grid-cols-2 gap-0.5 rounded-md border border-line bg-surface p-0.5" role="group" aria-label="Chế độ viết TLGP">
                  <button
                    type="button"
                    aria-pressed={cfg.tlgpMode !== 'upgrade'}
                    onclick={() => {
                      cfg.tlgpMode = 'full';
                      saveCfg();
                    }}
                    class={cx(
                      'inline-flex items-center justify-center rounded-[4px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                      cfg.tlgpMode !== 'upgrade' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    Tạo mới
                  </button>
                  <button
                    type="button"
                    aria-pressed={cfg.tlgpMode === 'upgrade'}
                    onclick={() => {
                      cfg.tlgpMode = 'upgrade';
                      saveCfg();
                    }}
                    class={cx(
                      'inline-flex items-center justify-center rounded-[4px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                      cfg.tlgpMode === 'upgrade' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    Nâng cấp
                  </button>
                </div>
              </Field>
            </div>

            {#if branchScopes && !branchScopes.isCheckedOut && isLiveCapture}
              <p class="rounded-[4px] border border-warning/35 bg-warning-soft px-2.5 py-1.5 text-[10.5px] leading-snug text-warning">
                Repo đang ở <code class="font-mono">{branchScopes.currentBranch}</code>. Checkout <code class="font-mono">{branchScopes.targetBranch}</code> để Chrome chụp đúng UI mới (hoặc dùng Ảnh Figma).
              </p>
            {/if}

            {#if loadingScopes}
              <span class="text-[10.5px] text-muted">Đang đọc thư mục thay đổi trên nhánh…</span>
            {:else if branchScopes && branchScopes.scopes.length > 0}
              <div class="flex flex-col gap-1.5">
                <div class="flex items-center justify-between gap-2 text-[10.5px] text-muted">
                  <span>
                    Phạm vi ({branchScopes.totalChangedFiles} file{selectedScopes.length > 0 ? ` · chọn ${selectedScopes.length}` : ''})
                  </span>
                  <div class="flex items-center gap-2">
                    {#if selectedScopes.length > 0}
                      <button
                        type="button"
                        onclick={() => pickBranchScope('')}
                        class="text-muted hover:text-danger hover:underline"
                      >
                        Xoá chọn
                      </button>
                    {/if}
                    {#if showAllScopes && branchScopes.scopes.length > MAX_COMPACT_SCOPES}
                      <button
                        type="button"
                        onclick={() => (showAllScopes = false)}
                        class="text-muted hover:text-fg-strong hover:underline"
                      >
                        Thu gọn
                      </button>
                    {/if}
                  </div>
                </div>
                <div class="flex flex-wrap gap-1">
                  <button
                    type="button"
                    onclick={() => pickBranchScope('')}
                    class={cx(
                      'inline-flex h-6 items-center gap-1 rounded-[4px] border px-2 text-[10.5px] whitespace-nowrap transition-colors',
                      selectedScopes.length === 0
                        ? 'border-line-strong bg-fg-strong font-medium text-bg'
                        : 'border-line bg-surface text-muted hover:text-fg-strong',
                    )}
                  >
                    Tất cả
                  </button>
                  {#each visibleBranchScopes as sc (sc.path)}
                    {@const picked = selectedScopes.includes(sc.path)}
                    <button
                      type="button"
                      title={picked ? `Bấm để gỡ ${sc.path}` : `Bấm để chọn ${sc.path}`}
                      onclick={() => pickBranchScope(sc.path)}
                      class={cx(
                        'inline-flex h-6 max-w-full items-center gap-1 rounded-[4px] border px-2 font-mono text-[10px] whitespace-nowrap transition-colors',
                        picked
                          ? 'border-line-strong bg-fg-strong font-medium text-bg'
                          : 'border-line bg-surface text-muted hover:text-fg-strong',
                      )}
                    >
                      <span class="max-w-[148px] truncate">{sc.label}</span>
                      <span class="opacity-65 tabular-nums">({sc.fileCount})</span>
                      {#if picked}
                        <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                      {/if}
                    </button>
                  {/each}
                  {#if hiddenScopesCount > 0}
                    <button
                      type="button"
                      onclick={() => (showAllScopes = true)}
                      class="inline-flex h-6 items-center rounded-[4px] border border-dashed border-line-strong px-2 text-[10px] whitespace-nowrap text-muted transition-colors hover:text-fg-strong"
                    >
                      +{hiddenScopesCount} khác
                    </button>
                  {/if}
                </div>
              </div>
            {/if}

            {#if gitDelta}
              <div class="flex flex-wrap items-center gap-1.5 text-[10.5px]">
                <Badge tone="success">+{gitDelta.summary.newComponentsCount} mới</Badge>
                <Badge tone="orchid">~{gitDelta.summary.modifiedComponentsCount} sửa</Badge>
                <Badge tone="warning">{gitDelta.summary.apiChangesCount} API</Badge>
                <Badge tone="neutral">Bỏ qua {gitDelta.summary.unchangedComponentsCount}</Badge>
              </div>
            {/if}
          </div>

          <!-- Section 2: Capture Source & Title -->
          <div class="flex flex-col gap-2.5 p-3.5">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11.5px] font-medium text-fg-strong">Nguồn chụp &amp; Tiêu đề</span>
              {#if mediaItems.length > 0}
                <button
                  type="button"
                  onclick={() => void switchSubMode('annotate')}
                  class="text-[11px] text-muted transition-colors hover:text-fg-strong hover:underline"
                >
                  Chỉnh khung ({mediaItems.length}) →
                </button>
              {/if}
            </div>

            <div class="grid grid-cols-2 gap-0.5 rounded-md border border-line bg-surface p-0.5" role="group" aria-label="Nguồn chụp ảnh">
              <button
                type="button"
                aria-pressed={isLiveCapture}
                onclick={() => {
                  cfg.captureMode = 'auto';
                  saveCfg();
                }}
                class={cx(
                  'inline-flex h-7 items-center justify-center gap-1.5 rounded-[4px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                  isLiveCapture ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                )}
              >
                <Monitor size={11.5} aria-hidden="true" />
                Live App
              </button>
              <button
                type="button"
                aria-pressed={!isLiveCapture}
                onclick={() => {
                  cfg.captureMode = 'figma';
                  saveCfg();
                }}
                class={cx(
                  'inline-flex h-7 items-center justify-center gap-1.5 rounded-[4px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                  !isLiveCapture ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                )}
              >
                <ImageIcon size={11.5} aria-hidden="true" />
                Ảnh Figma / Tải lên
              </button>
            </div>

            {#if isLiveCapture}
              <Field label="URL màn hình local (để trống tự dò)">
                <Input
                  mono
                  inputSize="sm"
                  bind:value={cfg.liveAppUrl}
                  title={cfg.liveAppUrl || 'http://localhost:4200/...'}
                  onchange={saveCfg}
                  placeholder="http://localhost:4200/..."
                />
              </Field>
            {:else}
              <div class="flex flex-col gap-2">
                {#if mediaItems.length === 0}
                  <div class="flex items-center justify-between gap-2 rounded-[4px] border border-dashed border-line px-2.5 py-2 text-[11px] text-muted">
                    <span>Chưa có ảnh nào</span>
                    <Button size="xs" variant="soft" icon={ImagePlus} loading={addingImages} onclick={addImages}>
                      + Thêm ảnh
                    </Button>
                  </div>
                {:else}
                  <div class="flex items-center gap-1 overflow-x-auto">
                    {#each mediaItems as item, idx (item.id)}
                      {@const isCur = item.id === (activeItem?.id ?? cfg.screenId)}
                      <div
                        role="button"
                        tabindex="0"
                        onclick={() => void selectMediaItem(item.id)}
                        onkeydown={(e) => {
                          if (e.key === 'Enter' && !isImeComposing(e)) void selectMediaItem(item.id);
                        }}
                        class={cx(
                          'group/item flex h-7 shrink-0 items-center gap-1.5 rounded-[4px] border pr-1.5 pl-1 text-[10.5px] transition-colors',
                          isCur
                            ? 'border-line-strong bg-surface-2 text-fg-strong'
                            : 'border-line bg-surface text-muted hover:text-fg-strong',
                        )}
                      >
                        <img
                          src={taskFileUrl(taskId, item.imageRelPath)}
                          alt={item.name}
                          class="h-4.5 w-6 shrink-0 rounded-[2px] border border-line object-cover"
                        />
                        <span class="max-w-[100px] truncate" title={item.name}>{idx + 1}. {item.name}</span>
                        <span class="font-mono text-[9.5px] text-muted">{itemBoxBadge(item)}</span>
                        {#if item.kind === 'custom'}
                          <button
                            type="button"
                            title="Xóa ảnh"
                            aria-label={`Xóa ảnh ${item.name}`}
                            onclick={(e) => {
                              e.stopPropagation();
                              void deleteCustomItem(item);
                            }}
                            class="inline-flex rounded p-0.5 text-muted opacity-70 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:text-danger focus-visible:opacity-100"
                          >
                            <X size={10} aria-hidden="true" />
                          </button>
                        {/if}
                      </div>
                    {/each}
                  </div>

                  {#if mediaItems.length > 1}
                    <div class="grid grid-cols-2 gap-0.5 rounded-[4px] border border-line bg-surface p-0.5 text-[10.5px]" role="group" aria-label="Phạm vi xuất">
                      <button
                        type="button"
                        aria-pressed={exportScope === 'all'}
                        onclick={() => (exportScope = 'all')}
                        class={cx(
                          'rounded-[3px] px-2 py-1 font-medium whitespace-nowrap transition-colors',
                          exportScope === 'all' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
                        )}
                      >
                        Gộp tất cả ({mediaItems.length})
                      </button>
                      <button
                        type="button"
                        aria-pressed={exportScope === 'single'}
                        onclick={() => (exportScope = 'single')}
                        class={cx(
                          'rounded-[3px] px-2 py-1 font-medium whitespace-nowrap transition-colors',
                          exportScope === 'single' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
                        )}
                      >
                        Chỉ ảnh đang chọn
                      </button>
                    </div>
                  {/if}
                {/if}
              </div>
            {/if}

            <div class="grid grid-cols-[minmax(0,1fr)_72px] gap-2">
              <Field label="Tên phân hệ (Heading 3)">
                <Input
                  inputSize="sm"
                  bind:value={cfg.moduleTitle}
                  title={cfg.moduleTitle || task.title || 'VD: Quản lý'}
                  onchange={saveCfg}
                  placeholder={task.title || 'VD: Quản lý'}
                />
              </Field>
              <Field label="Mục">
                <Input mono inputSize="sm" bind:value={cfg.sectionPrefix} onchange={saveCfg} placeholder="1.4" />
              </Field>
            </div>
          </div>

          <!-- Collapsible 1: Google Docs -->
          <details class="group">
            <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3.5 py-2.5 text-[11.5px] font-medium text-fg select-none hover:bg-surface/50 hover:text-fg-strong">
              <span class="flex items-center gap-1.5">
                <Globe size={12} aria-hidden="true" class="text-muted" />
                Google Docs
              </span>
              <span class="flex items-center gap-1.5">
                <Badge tone={gdocsBadgeTone()}>{status?.gdocsAuthenticated ? 'Đã nối' : 'Chưa nối'}</Badge>
                <ChevronDown size={12.5} aria-hidden="true" class="text-muted transition-transform group-open:rotate-180" />
              </span>
            </summary>

            <div class="flex flex-col gap-2.5 border-t border-line bg-surface/35 px-3.5 py-3">
              <div class="flex items-center gap-1.5">
                <Input
                  mono
                  inputSize="sm"
                  bind:value={cfg.targetDocUrl}
                  onchange={saveCfg}
                  placeholder="https://docs.google.com/document/d/<DOC_ID>/edit"
                />
                {#if status?.gdocsAuthenticated}
                  <Button size="xs" variant="ghost" icon={LogOut} loading={authLoading} onclick={logoutGdocs}>
                    Đổi TK
                  </Button>
                {:else}
                  <Button size="xs" variant="soft" icon={LogIn} loading={authLoading} onclick={loginGdocs}>
                    Đăng nhập
                  </Button>
                {/if}
              </div>

              {#if cfg.targetDocUrl.trim()}
                <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  <Field label="Tab đích">
                    {#if gdocsInspect && gdocsInspect.tabs.length > 0}
                      <Select
                        inputSize="md"
                        class="w-full"
                        ariaLabel="Tab đích"
                        options={gdocsTabOptions}
                        bind:value={cfg.targetTabId}
                        onvaluechange={() => saveCfg()}
                      />
                    {:else}
                      <Input mono inputSize="sm" bind:value={cfg.targetTabId} onchange={saveCfg} placeholder="Mặc định" />
                    {/if}
                  </Field>

                  <Field label={`Ghi Mục ${cfg.sectionPrefix || '1.4'}`}>
                    <Select
                      inputSize="md"
                      class="w-full"
                      minMenuWidth={280}
                      ariaLabel={`Ghi Mục ${cfg.sectionPrefix || '1.4'}`}
                      options={gdocsInsertModeOptions}
                      bind:value={cfg.gdocsInsertMode}
                      onvaluechange={() => saveCfg()}
                    />
                  </Field>
                </div>

                <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
                  <input
                    type="checkbox"
                    bind:checked={cfg.numberHeadings}
                    onchange={saveCfg}
                    class="h-3.5 w-3.5 accent-fg-strong"
                  />
                  Gắn cứng số chỉ mục (tắt để Google Docs tự đánh số)
                </label>

                <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
                  <input
                    type="checkbox"
                    bind:checked={cfg.gdocsCreateBackup}
                    onchange={saveCfg}
                    class="h-3.5 w-3.5 accent-fg-strong"
                  />
                  Tạo bản sao dự phòng trên Drive trước khi ghi
                </label>

                <div class="flex items-center gap-1.5">
                  <Button size="xs" variant="ghost" icon={Search} loading={inspectingGdocs} onclick={inspectTargetDoc}>
                    Kiểm tra Doc
                  </Button>
                  <Button size="xs" variant="soft" icon={Globe} loading={pushingGdocs} onclick={pushToGdocsInstant}>
                    Đẩy Google Docs ngay
                  </Button>
                </div>
              {/if}

              {#if ui.gdocsAuthUrl && !status?.gdocsAuthenticated}
                <div class="flex flex-wrap items-center justify-between gap-2 rounded-[4px] border border-line-strong bg-surface p-2 text-[11px] text-fg">
                  <span>Đang chờ OAuth trên trình duyệt (3 phút)…</span>
                  <div class="flex items-center gap-1.5">
                    <button
                      type="button"
                      onclick={() => void openExternal(ui.gdocsAuthUrl)}
                      class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 font-medium text-fg-strong hover:bg-surface-2"
                    >
                      Mở <ExternalLink size={10.5} />
                    </button>
                    <button
                      type="button"
                      onclick={() => {
                        void copyText(ui.gdocsAuthUrl);
                        toasts.show('Đã copy link đăng nhập Google Docs.');
                      }}
                      class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 text-muted hover:text-fg-strong"
                    >
                      <ClipboardCopy size={10.5} /> Copy
                    </button>
                  </div>
                </div>
              {/if}

              {#if status?.gdocsAuthError && !status?.gdocsAuthenticated}
                <ErrorBanner compact error={status.gdocsAuthError} area="Google Docs TLGP" onretry={loginGdocs} />
              {/if}

              {#if gdocsInspect}
                <div class="flex flex-col gap-1 rounded-[4px] border border-line bg-bg px-2.5 py-2 text-[11px]">
                  <div class="flex items-center justify-between gap-2 font-medium text-fg-strong">
                    <span class="truncate">{gdocsInspect.title || gdocsInspect.docId}</span>
                    <button
                      type="button"
                      onclick={() => void openExternal(gdocsInspect?.webUrl || cfg.targetDocUrl)}
                      class="inline-flex shrink-0 items-center gap-1 text-muted hover:text-fg-strong hover:underline"
                    >
                      Mở <ExternalLink size={10.5} />
                    </button>
                  </div>
                  {#if gdocsInspect.detectedAnchor && gdocsInspect.detectedStopHeading}
                    <p class="text-[10.5px] text-success">
                      Chèn sau “{gdocsInspect.detectedAnchor}” · trước “{gdocsInspect.detectedStopHeading}”
                    </p>
                  {:else if gdocsInspect.detectedAnchor}
                    <p class="text-[10.5px] text-muted">Mục gốc: “{gdocsInspect.detectedAnchor}”</p>
                  {/if}
                  {#if gdocsInspect.existingModules && gdocsInspect.existingModules.length > 0}
                    <p class="text-[10.5px] text-muted">Phân hệ hiện có: {gdocsInspect.existingModules.join(', ')}</p>
                  {/if}
                  {#if gdocsInspect.openCommentsCount && gdocsInspect.openCommentsCount > 0}
                    <p class="text-[10.5px] text-warning">
                      Có {gdocsInspect.openCommentsCount} comment đang mở (sẽ tự dừng nếu vùng ghi đè có comment).
                    </p>
                  {/if}
                  {#if gdocsInspect.activeLockHolder}
                    <p class="rounded-[4px] border border-line bg-surface px-2 py-1 text-[10.5px] text-fg">
                      {gdocsInspect.activeLockHolder} đang đẩy TLGP — Kounter sẽ tự xếp hàng chờ.
                    </p>
                  {/if}
                  {#if gdocsInspect.isOfficeFile}
                    <p class="rounded-[4px] border border-warning/40 bg-warning-soft px-2 py-1 text-[10.5px] leading-snug text-warning">
                      {gdocsInspect.officeWarning || 'File đích là .docx/Office. Hãy chuyển sang Google Tài liệu rồi dán link mới.'}
                    </p>
                  {/if}
                </div>
              {/if}

              {#if lastGdocsPush}
                <div class="flex flex-col gap-1 rounded-[4px] border border-success/35 bg-success-soft px-2.5 py-1.5 text-[11px]">
                  <div class="flex items-center justify-between gap-2">
                    <span class="flex items-center gap-1.5 font-medium text-success">
                      <CheckCircle2 size={12} aria-hidden="true" />
                      Đã đẩy {lastGdocsPush.sectionCount ?? 0} mục · {lastGdocsPush.uploadedImages ?? 0} ảnh
                    </span>
                    <button
                      type="button"
                      onclick={() => void openExternal(lastGdocsPush?.webUrl || cfg.targetDocUrl)}
                      class="inline-flex shrink-0 items-center gap-1 font-medium text-success hover:underline"
                    >
                      Xem <ExternalLink size={10.5} />
                    </button>
                  </div>
                  {#if lastGdocsPush.backupWebUrl}
                    <button
                      type="button"
                      onclick={() => void openExternal(lastGdocsPush?.backupWebUrl || '')}
                      class="self-start text-[10.5px] text-success/85 hover:underline"
                    >
                      Mở bản sao dự phòng ↗
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          </details>

          <!-- Collapsible 2: Advanced Options -->
          <details class="group">
            <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3.5 py-2.5 text-[11.5px] font-medium text-fg select-none hover:bg-surface/50 hover:text-fg-strong">
              <span>Tùy chọn nâng cao</span>
              <span class="flex items-center gap-1.5 text-[10.5px] text-muted">
                <span>{cfg.fastMode !== false ? 'Nhanh' : 'Chuyên sâu'}</span>
                <ChevronDown size={12.5} aria-hidden="true" class="transition-transform group-open:rotate-180" />
              </span>
            </summary>

            <div class="flex flex-col gap-2.5 border-t border-line bg-surface/35 px-3.5 py-3">
              <Field label="Mức phân tích AI">
                <div class="grid grid-cols-2 gap-0.5 rounded-[4px] border border-line bg-bg p-0.5" role="group" aria-label="Mức độ phân tích">
                  <button
                    type="button"
                    aria-pressed={cfg.fastMode !== false}
                    onclick={() => {
                      cfg.fastMode = true;
                      saveCfg();
                    }}
                    class={cx(
                      'inline-flex h-7 items-center justify-center gap-1 rounded-[3px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                      cfg.fastMode !== false ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    Nhanh (Khuyên dùng)
                  </button>
                  <button
                    type="button"
                    aria-pressed={cfg.fastMode === false}
                    onclick={() => {
                      cfg.fastMode = false;
                      saveCfg();
                    }}
                    class={cx(
                      'inline-flex h-7 items-center justify-center gap-1 rounded-[3px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                      cfg.fastMode === false ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    <Cpu size={11} aria-hidden="true" />
                    Chuyên sâu
                  </button>
                </div>
              </Field>

              <Field label="Đường dẫn thư mục màn hình (phân tách dấu phẩy)">
                <Input
                  mono
                  inputSize="sm"
                  bind:value={cfg.diffScope}
                  title={cfg.diffScope || 'Có thể chọn nhiều đường dẫn, phân tách bằng dấu phẩy'}
                  onchange={saveCfg}
                  placeholder="VD: src/app/features/a, src/app/features/b"
                />
              </Field>

              <Field label="Tiêu đề Mục (Heading 2)">
                <Input inputSize="sm" bind:value={cfg.sectionTitle} onchange={saveCfg} placeholder="VD: Chi tiết các chức năng yêu cầu" />
              </Field>

              <Field label="File .docx / Thư mục xuất">
                {#snippet actions()}
                  {#if hasNativeDialogs}
                    <Button size="xs" variant="ghost" icon={FileOutput} onclick={pickDocx}>.docx…</Button>
                    <Button size="xs" variant="ghost" icon={FolderOpen} onclick={pickOutDir}>Thư mục…</Button>
                  {/if}
                {/snippet}
                <Input mono inputSize="sm" bind:value={cfg.outputPath} onchange={saveCfg} placeholder="Mặc định: tasks/<feature>/tlgp/..." />
              </Field>

              {#if isLiveCapture}
                <Field label="Ghi chú login / trạng thái Live App">
                  <Input
                    inputSize="sm"
                    bind:value={cfg.liveLoginHint}
                    onchange={saveCfg}
                    placeholder="VD: mở cả bộ lọc, cài đặt cột & modal"
                  />
                </Field>
              {/if}

              <Field label="Nhánh Git bổ sung (khi gộp nhiều nhánh)">
                {#snippet actions()}
                  <div class="flex items-center gap-1">
                    {#if branchList.length > 0}
                      <button
                        type="button"
                        onclick={clearBranches}
                        class="px-1 text-[10.5px] text-muted hover:text-danger hover:underline"
                      >
                        Xoá hết
                      </button>
                    {/if}
                    <Button size="xs" variant="ghost" icon={Plus} onclick={useCurrentBranch}>Branch hiện tại</Button>
                  </div>
                {/snippet}
                <Textarea mono rows={2} bind:value={cfg.branches} onchange={saveCfg} placeholder="VD: feat/employee-management" />
                {#if branchList.some((b) => !git.branches.includes(b))}
                  <div class="flex flex-wrap gap-1">
                    {#each branchList.filter((b) => !git.branches.includes(b)) as customBr (customBr)}
                      <button
                        type="button"
                        onclick={() => removeBranch(customBr)}
                        title={`Gỡ nhánh ${customBr}`}
                        class="inline-flex h-5.5 items-center gap-1 rounded-[4px] border border-line-strong bg-fg-strong px-2 font-mono text-[10px] text-bg transition-colors hover:opacity-85"
                      >
                        <GitBranch size={9.5} aria-hidden="true" />
                        <span>{customBr}</span>
                        <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                      </button>
                    {/each}
                  </div>
                {/if}
                {#if git.branches.length > 0}
                  <div class="flex max-h-[60px] flex-wrap gap-1 overflow-auto">
                    {#each git.branches as br (br)}
                      {@const added = branchList.includes(br)}
                      <button
                        type="button"
                        onclick={() => toggleBranch(br)}
                        title={added ? `Bấm để gỡ nhánh ${br}` : `Bấm để thêm nhánh ${br}`}
                        class={cx(
                          'inline-flex h-5.5 items-center gap-1 rounded-[4px] border px-2 font-mono text-[10px] transition-colors',
                          added ? 'border-line-strong bg-fg-strong text-bg' : 'border-line bg-bg text-muted hover:text-fg-strong',
                        )}
                      >
                        <GitBranch size={9.5} aria-hidden="true" />
                        <span>{br === git.currentBranch ? `* ${br}` : br}</span>
                        {#if added}
                          <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                        {/if}
                      </button>
                    {/each}
                  </div>
                {/if}
              </Field>

              <Field label="TLGP kỳ trước / tài liệu tham khảo">
                <Input inputSize="sm" bind:value={cfg.prevDocRef} onchange={saveCfg} placeholder="Link hoặc đường dẫn TLGP kỳ trước" />
              </Field>

              <Field label="Ghi chú thêm cho Agent">
                <Textarea rows={2} bind:value={cfg.extraNote} onchange={saveCfg} placeholder="VD: Tập trung các rule validate và luồng tương tác chính…" />
              </Field>

              <div class="grid grid-cols-2 gap-1.5 border-t border-line pt-2.5">
                <Button
                  size="xs"
                  variant="soft"
                  icon={FileOutput}
                  loading={compilingDocx}
                  title="Xuất ngay .docx từ khung đã vẽ / Figma IR không cần gọi Agent"
                  onclick={compileDocxInstant}
                >
                  Xuất nhanh .docx
                </Button>
                <Button
                  size="xs"
                  variant="ghost"
                  icon={NotebookPen}
                  disabled={running}
                  onclick={() => void runAgentTlgp('plan')}
                >
                  Lập Plan trước
                </Button>
              </div>
            </div>
          </details>
        </div>

        <!-- Sticky 2-Button Action Footer -->
        <div class="flex shrink-0 items-center gap-2 border-t border-line bg-bg px-3.5 py-2.5">
          <Button
            class="flex-1"
            variant="primary"
            icon={Wand}
            disabled={running}
            onclick={() => void runAgentTlgp('compile')}
          >
            {cfg.tlgpMode === 'upgrade' ? 'Tạo TLGP Nâng cấp' : 'Tạo TLGP tự động'}
          </Button>
          <Button
            variant="soft"
            icon={ClipboardCopy}
            loading={copyingPrompt}
            title="Copy Prompt chuẩn bị sẵn để dán sang IDE / Antigravity"
            onclick={copyTlgpPrompt}
          >
            Prompt
          </Button>
        </div>
      </section>

      <!-- Right Workbench: Single Sub-Bar + Flat Gallery / Files -->
      <section class="flex min-h-0 flex-col overflow-hidden bg-bg">
        {#if infoError}
          <div class="shrink-0 border-b border-line px-3.5 py-2">
            <ErrorBanner compact error={infoError} area="Tài liệu TLGP" onretry={refreshInfo} />
          </div>
        {/if}

        <!-- Single Slim Result Tab Bar -->
        <div class="flex h-9 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/40 px-3.5">
          <div class="inline-flex items-center gap-1 text-[11px]" role="tablist" aria-label="Kết quả TLGP">
            <button
              type="button"
              role="tab"
              aria-selected={resultTab === 'gallery'}
              onclick={() => (resultTab = 'gallery')}
              class={cx(
                'inline-flex items-center gap-1.5 rounded-[4px] px-2 py-0.5 font-medium whitespace-nowrap transition-colors',
                resultTab === 'gallery' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
              )}
            >
              <FileCheck2 size={12} aria-hidden="true" />
              Ảnh đánh số
              <span class="font-mono text-[10px] opacity-75 tabular-nums">{totalAnnotatedImages}</span>
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={resultTab === 'files'}
              onclick={() => (resultTab = 'files')}
              class={cx(
                'inline-flex items-center gap-1.5 rounded-[4px] px-2 py-0.5 font-medium whitespace-nowrap transition-colors',
                resultTab === 'files' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
              )}
            >
              <FileText size={12} aria-hidden="true" />
              Tệp đã xuất
              <span class="font-mono text-[10px] opacity-75 tabular-nums">{files.length}</span>
            </button>
          </div>

          <div class="flex shrink-0 items-center gap-1">
            {#if resultTab === 'gallery'}
              {#if annotatedItemsCount > 0}
                <Button
                  size="xs"
                  variant="ghost"
                  icon={ImageIcon}
                  loading={scaffolding}
                  aria-label="Vẽ lại ảnh"
                  title="Vẽ lại toàn bộ ảnh đánh số"
                  onclick={() => void renderAllAnnotatedImages()}
                >
                  <span class="hidden @min-[1000px]:inline">Vẽ lại</span>
                </Button>
                <Button
                  size="xs"
                  variant="soft"
                  icon={FileOutput}
                  loading={compilingDocx}
                  title="Xuất lại file Word .docx ngay (<1s)"
                  onclick={compileDocxInstant}
                >
                  Xuất .docx
                </Button>
              {/if}
              <Button size="xs" variant="ghost" icon={RefreshCw} loading={infoLoading} onclick={refreshInfo} aria-label="Làm mới kết quả" title="Làm mới kết quả" />
            {/if}
          </div>
        </div>

        <div class="flex min-h-0 flex-1 flex-col overflow-y-auto p-3.5">
          {#if resultTab === 'gallery'}
            {#if displayAnnotatedGroups.length === 0}
              <div class="flex flex-1 flex-col items-center justify-center px-6 py-10 text-center">
                <ImageIcon size={22} class="mb-2.5 text-muted" aria-hidden="true" />
                <p class="text-[13px] font-medium text-fg-strong">Chưa có ảnh đánh số nào</p>
                <p class="mt-1 max-w-sm text-[11.5px] leading-relaxed text-muted">
                  Bấm <strong class="font-medium text-fg">Tạo TLGP tự động</strong> để chụp giao diện, vẽ khung đỏ ≤ 20 đơn vị và xuất file Word <code class="font-mono">.docx</code>.
                </p>
                {#if files.length > 0}
                  <div class="mt-3">
                    <Button size="xs" variant="ghost" icon={FileText} onclick={() => (resultTab = 'files')}>
                      Xem {files.length} tệp đã xuất →
                    </Button>
                  </div>
                {/if}
              </div>
            {:else}
              <!-- Flat 2-Layer Gallery (zero nested boxes or numbered badges) -->
              <div class="grid grid-cols-1 gap-4 @min-[1000px]:grid-cols-2">
                {#each displayAnnotatedGroups as group (group.key)}
                  {@const multi = group.relPaths.length > 1}
                  <div class={cx('flex flex-col gap-2', multi && 'xl:col-span-2')}>
                    <div class="flex items-center justify-between gap-2">
                      <div class="flex min-w-0 items-center gap-2">
                        <span class="truncate text-[12px] font-medium text-fg-strong" title={group.title}>
                          {group.title}
                        </span>
                        <span class="shrink-0 font-mono text-[10px] text-muted">{group.badge}</span>
                      </div>
                      {#if group.itemId}
                        <button
                          type="button"
                          title="Mở trình chỉnh khung cho màn này"
                          aria-label={`Sửa khung ${group.title}`}
                          onclick={() => void openAnnotatorForItem(group.itemId ?? '')}
                          class="inline-flex h-6 shrink-0 items-center gap-1 rounded-[4px] border border-line bg-surface px-2 text-[10.5px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                        >
                          <ScanSearch size={10.5} aria-hidden="true" />
                          Sửa
                        </button>
                      {/if}
                    </div>

                    <div class={cx('grid grid-cols-1 gap-2', multi && 'sm:grid-cols-2')}>
                      {#each group.relPaths as rel (rel)}
                        {@const fname = rel.split('/').pop() || rel}
                        <button
                          type="button"
                          onclick={() => (ui.lightboxSrc = taskFileUrl(taskId, rel, imgBust))}
                          title={`${fname} — bấm để phóng to`}
                          class="group flex flex-col overflow-hidden rounded-md border border-line bg-surface/50 text-left transition-colors hover:border-line-strong"
                        >
                          <div class="flex h-[210px] w-full items-center justify-center overflow-hidden bg-bg p-2">
                            <img
                              src={taskFileUrl(taskId, rel, imgBust)}
                              alt={fname}
                              loading="lazy"
                              class="max-h-full max-w-full rounded-[3px] object-contain"
                            />
                          </div>
                          <div class="truncate border-t border-line/70 px-2.5 py-1 font-mono text-[10px] text-muted group-hover:text-fg-strong">
                            {fname}
                          </div>
                        </button>
                      {/each}
                    </div>
                  </div>
                {/each}
              </div>
            {/if}
          {:else}
            <div class="flex flex-col gap-3">
              <TlgpFilesPanel {files} loading={infoLoading} error={infoError} onrefresh={refreshInfo} />

              {#if tlgpHistory.length > 0}
                <details class="group border-t border-line pt-2.5">
                  <summary class="flex cursor-pointer list-none items-center justify-between gap-2 text-[11.5px] font-medium text-muted select-none hover:text-fg-strong">
                    <span class="inline-flex items-center gap-1.5">
                      <History size={12} aria-hidden="true" />
                      Lịch sử đẩy Google Docs &amp; xuất Word ({tlgpHistory.length})
                    </span>
                    <ChevronDown size={12.5} aria-hidden="true" class="transition-transform group-open:rotate-180" />
                  </summary>
                  <div class="mt-2 divide-y divide-line rounded-md border border-line bg-surface/40">
                    {#each tlgpHistory.slice(0, 10) as h (h.id)}
                      <div class="flex items-center justify-between gap-2 px-3 py-2 text-[11px]">
                        <div class="min-w-0 flex-1">
                          <div class="flex items-center gap-2">
                            <span class="shrink-0 font-mono text-[10px] text-muted">
                              {h.kind === 'gdocs' ? 'GDocs' : 'Word'}
                            </span>
                            <span class="truncate font-medium text-fg-strong">{h.moduleTitle || h.title}</span>
                          </div>
                          <div class="truncate text-[10px] text-muted">
                            {formatDateTime(h.timestamp)}
                            {#if h.kind === 'gdocs'}
                              · {h.tableCount ?? 0} bảng · {h.uploadedImages ?? 0} ảnh
                            {:else if h.screenCount}
                              · {h.screenCount} màn
                            {/if}
                          </div>
                        </div>
                        <div class="flex shrink-0 items-center gap-1">
                          {#if h.webUrl}
                            <button
                              type="button"
                              onclick={() => void openExternal(h.webUrl ?? '')}
                              class="inline-flex h-6 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-fg hover:border-line-strong"
                            >
                              Mở Doc <ExternalLink size={9.5} aria-hidden="true" />
                            </button>
                          {:else if h.outputPath}
                            <button
                              type="button"
                              onclick={() => tasks.openPath(h.outputPath ?? '', false)}
                              class="inline-flex h-6 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-fg hover:border-line-strong"
                            >
                              Mở file
                            </button>
                          {/if}
                          {#if h.backupWebUrl}
                            <button
                              type="button"
                              onclick={() => void openExternal(h.backupWebUrl ?? '')}
                              title="Mở bản sao lưu Google Docs"
                              class="inline-flex h-6 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-success hover:border-success/50"
                            >
                              Backup
                            </button>
                          {/if}
                        </div>
                      </div>
                    {/each}
                  </div>
                </details>
              {/if}
            </div>
          {/if}
        </div>
      </section>
    </div>

  <!-- TAB 2: FLUSH ANNOTATOR CANVAS + COMPACT INSPECTOR -->
  {:else}
    {#if wsLoading && !workspace}
      <div class="flex flex-1 items-center justify-center p-6 text-[12px] text-muted">
        Đang chuẩn bị ảnh và khung TLGP…
      </div>
    {:else if !wsMeta?.hasImage || !workspace}
      <div class="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
        <EmptyState
          icon={ImagePlus}
          title={wsMeta?.message || 'Chưa có ảnh màn hình để chỉnh khung.'}
        />
        <div class="flex flex-wrap justify-center gap-2">
          <Button variant="primary" icon={ImagePlus} loading={addingImages} onclick={addImages}>
            + Thêm ảnh…
          </Button>
          <Button variant="ghost" icon={ArrowLeft} onclick={() => (subMode = 'auto')}>
            Về Tạo TLGP
          </Button>
        </div>
      </div>
    {:else}
      <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[960px]:grid-cols-[minmax(0,1fr)_296px] @min-[960px]:divide-x @min-[960px]:divide-y-0">
        <div class="min-h-0 overflow-hidden p-3">
          <TlgpAnnotatorCanvas
            {workspace}
            {imageUrl}
            {currentParentId}
            {selectedBoxId}
            {canSuggestFigma}
            hasMultipleImages={mediaItems.length > 1}
            {suggesting}
            saving={scaffolding}
            onworkspacechange={handleWorkspaceChange}
            onselect={(id) => (selectedBoxId = id)}
            ondrilldown={(pid) => {
              currentParentId = pid;
              selectedBoxId = null;
            }}
            onsuggest={suggestFromFigma}
            onscaffold={() => void runScaffold()}
            onapplystyleallimages={(rs) => void applyStyleAcrossAllImages(rs)}
          />
        </div>

        <!-- Flush Right Component Tree -->
        <aside class="flex min-h-0 flex-col overflow-hidden bg-bg">
          <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line px-3">
            <div class="flex min-w-0 items-center gap-1.5">
              <Layers size={12} class="shrink-0 text-muted" aria-hidden="true" />
              <span class="truncate text-[11.5px] font-medium text-fg-strong">
                {parentComp ? `#${parentComp.number} ${parentComp.label || 'Khối con'}` : activeItem?.name || 'Các khung'}
              </span>
              <span class="shrink-0 font-mono text-[10px] text-muted tabular-nums">{currentLevelBoxes.length}/20</span>
            </div>
            {#if currentParentId}
              <Button
                size="xs"
                variant="ghost"
                icon={ArrowLeft}
                onclick={() => {
                  currentParentId = parentComp?.parentId ?? null;
                  selectedBoxId = null;
                }}
              >
                Lên
              </Button>
            {/if}
          </div>

          <div class="min-h-0 flex-1 overflow-y-auto">
            {#if currentLevelBoxes.length === 0}
              <div class="p-6 text-center text-[11.5px] text-muted">
                Kéo chuột trên ảnh bên trái để vẽ khung số <strong class="font-medium text-fg">1, 2, 3…</strong>
                {#if canSuggestFigma && !currentParentId}
                  <div class="mt-3 flex justify-center">
                    <Button size="xs" variant="soft" icon={ScanSearch} loading={suggesting} onclick={suggestFromFigma}>
                      Gợi ý từ Figma
                    </Button>
                  </div>
                {/if}
              </div>
            {:else}
              <div class="divide-y divide-line">
                {#each currentLevelBoxes as box (box.id)}
                  {@const active = box.id === selectedBoxId}
                  <div
                    role="button"
                    tabindex="0"
                    onclick={() => (selectedBoxId = box.id)}
                    onkeydown={(e) => {
                      if (e.key === 'Enter' && !isImeComposing(e)) selectedBoxId = box.id;
                    }}
                    class={cx(
                      'flex items-center gap-1.5 px-2.5 py-1.5 transition-colors',
                      active ? 'bg-surface-2' : 'hover:bg-surface/60',
                    )}
                  >
                    <span class="flex size-5 shrink-0 items-center justify-center rounded-full border border-[#dc2626] bg-white text-[9.5px] font-bold text-[#dc2626]">
                      {box.number}
                    </span>

                    <input
                      value={box.label}
                      aria-label={`Tên thành phần số ${box.number}`}
                      onclick={(e) => e.stopPropagation()}
                      oninput={(e) => updateBoxLabelInSidebar(box.id, (e.currentTarget as HTMLInputElement).value)}
                      placeholder={`Thành phần #${box.number}…`}
                      class="min-w-0 flex-1 rounded-[3px] bg-transparent px-1 text-[11.5px] text-fg placeholder:text-muted/60 focus:bg-bg"
                    />

                    <Select
                      inputSize="xs"
                      align="right"
                      minMenuWidth={136}
                      class="w-11 shrink-0"
                      ariaLabel="Vị trí số thứ tự"
                      title="Vị trí số thứ tự"
                      options={BADGE_POS_OPTIONS}
                      value={box.style?.badgePosition ?? workspace.renderStyle?.defaultPosition ?? 'top_left'}
                      onvaluechange={(val) => updateBoxPositionInSidebar(box.id, val as TlgpBadgePosition)}
                    />

                    <button
                      type="button"
                      title="Khoanh phần tử con"
                      onclick={(e) => {
                        e.stopPropagation();
                        selectedBoxId = null;
                        currentParentId = box.id;
                      }}
                      class={cx(
                        'inline-flex h-6 shrink-0 items-center gap-0.5 rounded-[3px] px-1 font-mono text-[10px] transition-colors',
                        box.childrenIds.length > 0
                          ? 'bg-surface text-fg-strong'
                          : 'text-muted hover:bg-surface hover:text-fg-strong',
                      )}
                    >
                      <CornerDownRight size={10.5} />
                      {box.childrenIds.length || ''}
                    </button>

                    <button
                      type="button"
                      title="Xóa khung này"
                      aria-label={`Xóa khung ${box.number}`}
                      onclick={(e) => {
                        e.stopPropagation();
                        deleteBoxFromSidebar(box.id);
                      }}
                      class="flex size-5.5 shrink-0 items-center justify-center rounded-[3px] text-muted hover:bg-danger-soft hover:text-danger"
                    >
                      <Trash2 size={11} />
                    </button>
                  </div>
                {/each}
              </div>
            {/if}
          </div>

          <div class="flex shrink-0 flex-col gap-1.5 border-t border-line bg-bg p-3">
            <Button
              size="sm"
              class="w-full"
              variant="soft"
              icon={Save}
              loading={scaffolding}
              disabled={currentLevelBoxes.length > 20}
              onclick={() => void runScaffold()}
            >
              Lưu khung &amp; vẽ lại ảnh
            </Button>
            <Button
              size="sm"
              class="w-full"
              variant="primary"
              icon={FileOutput}
              loading={compilingDocx}
              disabled={currentLevelBoxes.length > 20}
              onclick={async () => {
                await runScaffold();
                await compileDocxInstant();
              }}
            >
              Lưu &amp; Xuất .docx
            </Button>
          </div>
        </aside>
      </div>
    {/if}
  {/if}
</div>
