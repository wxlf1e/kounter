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
    Maximize2,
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
    Zap,
  } from '@lucide/svelte';
  import { untrack } from 'svelte';
  import { api, taskFileUrl } from '../api';
  import TlgpAnnotatorCanvas from '../components/TlgpAnnotatorCanvas.svelte';
  import TlgpFilesPanel from '../components/TlgpFilesPanel.svelte';
  import Badge from '../components/ui/Badge.svelte';
  import Button from '../components/ui/Button.svelte';
  import Card from '../components/ui/Card.svelte';
  import EmptyState from '../components/ui/EmptyState.svelte';
  import Field from '../components/ui/Field.svelte';
  import Input from '../components/ui/Input.svelte';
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

  type SubMode = 'auto' | 'annotate' | 'spec';
  type ExportScope = 'all' | 'single';
  type ResultTab = 'gallery' | 'files';

  const BADGE_POS_CHOICES: { id: TlgpBadgePosition; label: string }[] = [
    { id: 'top_left', label: '↖ Trên-Trái' },
    { id: 'top_center', label: '↑ Trên-Giữa' },
    { id: 'top_right', label: '↗ Trên-Phải' },
    { id: 'middle_left', label: '← Giữa-Trái' },
    { id: 'middle_right', label: '→ Giữa-Phải' },
    { id: 'bottom_left', label: '↙ Dưới-Trái' },
    { id: 'bottom_center', label: '↓ Dưới-Giữa' },
    { id: 'bottom_right', label: '↘ Dưới-Phải' },
  ];

  const CONTROL_TYPES = [
    'Text',
    'TextField',
    'Button',
    'Checkbox',
    'Tabbar',
    'Select',
    'Datepicker',
    'Switch',
    'Radio',
    'Table',
    'Icon',
    'Image',
    'Divider',
    'Card',
    'Component',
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
  let savingSpec = $state(false);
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
  let spec = $state<TlgpScreenSpec | null>(null);
  let annotatedRelPaths = $state<string[]>([]);
  let imgBust = $state(String(Date.now()));

  let currentParentId = $state<string | null>(null);
  let selectedBoxId = $state<string | null>(null);
  let activeContainerId = $state<string>('root');

  let wsSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let pendingWsItemId: string | null = null;
  let pendingWsSnapshot: TlgpWorkspace | null = null;
  let specDirty = $state(false);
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
    if (pendingWsItemId && pendingWsSnapshot) {
      const id = pendingWsItemId;
      const snap = pendingWsSnapshot;
      pendingWsItemId = null;
      pendingWsSnapshot = null;
      try {
        const res = await api<{ ok: boolean; items?: TlgpMediaItem[] }>(`/api/tasks/${taskId}/tlgp-workspace`, {
          method: 'PUT',
          body: { screenId: id, workspace: snap },
        });
        if (res.items) mediaItems = res.items;
      } catch (err) {
        toasts.error(errMessage(err));
      }
    }
    if (spec && specDirty && cfg.screenId) {
      await saveSpecNow(true);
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
      spec = res.spec ?? null;
      annotatedRelPaths = res.annotatedRelPaths ?? [];
      currentParentId = null;
      selectedBoxId = null;
      activeContainerId = 'root';
      specDirty = false;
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

  async function runScaffold(switchToSpec = true): Promise<boolean> {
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
      spec = res.spec;
      annotatedRelPaths = res.annotatedRelPaths ?? [];
      if (res.items) mediaItems = res.items;
      imgBust = String(Date.now());
      specDirty = false;
      renderDirty = false;
      void refreshInfo();
      if (switchToSpec) {
        subMode = 'spec';
        toasts.success('Đã kết xuất ảnh đánh số & cập nhật bảng đặc tả');
      } else {
        toasts.success('Đã kết xuất lại ảnh đánh số & khung đặc tả');
      }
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
      if (res.spec) spec = res.spec;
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
    } else if ((nextMode === 'annotate' || nextMode === 'spec') && !userPickedMediaManually && isLiveCapture) {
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

  async function saveSpecNow(silent = false): Promise<boolean> {
    if (!spec) return false;
    savingSpec = true;
    try {
      await api(`/api/tasks/${taskId}/tlgp-spec`, {
        method: 'PUT',
        body: {
          screenId: cfg.screenId ?? '',
          spec,
        },
      });
      specDirty = false;
      if (!silent) toasts.success('Đã lưu nội dung đặc tả');
      return true;
    } catch (err) {
      toasts.error(errMessage(err));
      return false;
    } finally {
      savingSpec = false;
    }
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
      spec = res.spec;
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
      if (res.spec) spec = res.spec;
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
    const next = JSON.parse(JSON.stringify(workspace)) as TlgpWorkspace;
    const comp = next.components[boxId];
    if (!comp) return;
    comp.label = label;
    next.revision = (next.revision || 0) + 1;
    handleWorkspaceChange(next);
  }

  function updateBoxPositionInSidebar(boxId: string, pos: TlgpBadgePosition): void {
    if (!workspace) return;
    const next = JSON.parse(JSON.stringify(workspace)) as TlgpWorkspace;
    const comp = next.components[boxId];
    if (!comp) return;
    comp.style = {
      ...comp.style,
      pillCorner: nearestCorner(pos),
      badgePosition: pos,
    };
    next.revision = (next.revision || 0) + 1;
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

  function markSpecDirty(): void {
    specDirty = true;
  }

  function addInteractionRow(node: TlgpSpecNode): void {
    node.interactions = [...(node.interactions ?? []), { action: '', reaction: '' }];
    specDirty = true;
  }

  function removeInteractionRow(node: TlgpSpecNode, idx: number): void {
    node.interactions = (node.interactions ?? []).filter((_, i) => i !== idx);
    specDirty = true;
  }

  function appendBranch(name: string): void {
    if (!name) return;
    const existing = splitLines(cfg.branches);
    if (existing.includes(name)) return;
    existing.push(name);
    cfg.branches = existing.join('\n');
    saveCfg();
  }

  async function useCurrentBranch(): Promise<void> {
    if (!git.currentBranch) await refreshInfo();
    if (git.currentBranch) appendBranch(git.currentBranch);
    else toasts.show('Không phát hiện nhánh git hiện tại trong repo.');
  }

  async function openSkill(): Promise<void> {
    if (!status?.skillPath) await refreshInfo();
    if (status?.skillPath) await tasks.openPath(status.skillPath, false);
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
      if (doneEvt && doneEvt.taskId === tid && doneEvt.status === 'done' && doneEvt.seq !== lastHandledAgySeq) {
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

  const containerNodes = $derived.by<TlgpSpecNode[]>(() => {
    if (!spec?.nodes) return [];
    return spec.nodes.filter((n) => n.id === spec?.rootId || (n.childrenIds?.length ?? 0) > 0);
  });

  const activeContainer = $derived<TlgpSpecNode | null>(
    containerNodes.find((n) => n.id === activeContainerId) ?? containerNodes[0] ?? null,
  );

  const specNodeMap = $derived.by<Record<string, TlgpSpecNode>>(() => {
    const map: Record<string, TlgpSpecNode> = {};
    for (const n of spec?.nodes ?? []) {
      map[n.id] = n;
    }
    return map;
  });

  const activeChildNodes = $derived.by<TlgpSpecNode[]>(() => {
    if (!activeContainer) return [];
    return (activeContainer.childrenIds ?? [])
      .map((cid) => specNodeMap[cid])
      .filter((n): n is TlgpSpecNode => Boolean(n));
  });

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

  function itemBoxBadge(item: TlgpMediaItem): string {
    if (item.boxCount > 0) return `${item.boxCount} khung`;
    if (item.kind === 'figma') return 'Auto IR';
    return 'Auto AI';
  }
</script>

<div class="flex min-h-0 flex-col gap-2.5 min-[1060px]:h-full">
  <!-- Floating Dark Fintech Clay Mode Switcher Bar (pinned on split & sticky on stacked) -->
  <div class="clay-card-hero sticky top-0 z-20 flex shrink-0 flex-wrap items-center justify-between gap-2.5 px-3.5 py-2">
    <div class="clay-well flex shrink-0 items-center gap-1 rounded-full p-1">
      <button
        type="button"
        onclick={() => void switchSubMode('auto')}
        class={cx(
          'inline-flex h-7 items-center gap-1.5 rounded-full px-3 text-[12px] font-medium whitespace-nowrap transition-colors',
          subMode === 'auto' ? 'lunor-btn-primary shadow-xs' : 'text-muted hover:text-fg-strong',
        )}
      >
        <Wand size={12.5} aria-hidden="true" />
        Tạo TLGP
      </button>

      <button
        type="button"
        onclick={() => void switchSubMode('annotate')}
        title="Tùy chọn: tinh chỉnh thủ công vị trí khung đỏ / STT trên ảnh"
        class={cx(
          'inline-flex h-7 items-center gap-1.5 rounded-full px-3 text-[12px] font-medium whitespace-nowrap transition-colors',
          subMode === 'annotate' ? 'lunor-btn-primary shadow-xs' : 'text-muted hover:text-fg-strong',
        )}
      >
        <ScanSearch size={12.5} aria-hidden="true" />
        Chỉnh khung
        {#if totalBoxesAcrossAll > 0}
          <span class="rounded-full bg-white/18 px-1.5 font-mono text-[10px] tabular-nums">
            {annotatedItemsCount}/{mediaItems.length}
          </span>
        {/if}
      </button>

      <button
        type="button"
        onclick={() => void switchSubMode('spec')}
        title="Tùy chọn: xem hoặc sửa trực tiếp bảng 7 cột và luồng tương tác"
        class={cx(
          'inline-flex h-7 items-center gap-1.5 rounded-full px-3 text-[12px] font-medium whitespace-nowrap transition-colors',
          subMode === 'spec' ? 'lunor-btn-primary shadow-xs' : 'text-muted hover:text-fg-strong',
        )}
      >
        <NotebookPen size={12.5} aria-hidden="true" />
        Bảng 7 cột
        {#if specDirty}
          <span class="size-1.5 rounded-full bg-warning" title="Có thay đổi chưa lưu"></span>
        {/if}
      </button>
    </div>

    {#if subMode === 'auto'}
      <div class="flex items-center gap-2 text-[11.5px] text-muted">
        {#if docxFiles.length > 0 || totalAnnotatedImages > 0}
          <span class="hidden rounded-full border border-line bg-surface-2/70 px-2.5 py-0.5 font-mono text-[10.5px] text-subtle sm:inline-flex">
            {docxFiles.length} .docx · {totalAnnotatedImages} ảnh đánh số
          </span>
        {/if}
        <Button size="xs" variant="ghost" icon={ImagePlus} loading={addingImages} onclick={addImages}>
          + Thêm ảnh
        </Button>
      </div>
    {:else}
      <div class="flex min-w-0 flex-1 items-center justify-end gap-1.5">
        {#if mediaItems.length > 1}
          <button
            type="button"
            onclick={() => void stepMediaItem(-1)}
            title="Ảnh trước"
            class="flex size-7 shrink-0 items-center justify-center rounded-full border border-line bg-surface-2 text-muted hover:text-fg"
          >
            <ChevronLeft size={14} />
          </button>
        {/if}

        <div class="flex min-w-0 items-center gap-1.5 overflow-x-auto py-0.5">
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
                'group/item flex h-7.5 shrink-0 items-center gap-1.5 rounded-full border pr-2 pl-1 text-[11.5px] transition-colors',
                isCur
                  ? 'border-accent/60 bg-accent-soft text-fg'
                  : 'border-line bg-surface-2/65 text-muted hover:border-line-strong hover:text-fg',
              )}
            >
              <img
                src={taskFileUrl(taskId, item.imageRelPath)}
                alt={item.name}
                class="h-5 w-6.5 shrink-0 rounded-full border border-white/10 object-cover"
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
                  class="w-[110px] rounded bg-surface px-1.5 py-0.5 text-[11px] text-fg ring-1 ring-accent focus:outline-none focus:ring-2"
                />
              {:else}
                <span class="max-w-[130px] truncate font-medium" title={`${idx + 1}. ${item.name}`}>
                  {idx + 1}. {item.name}
                </span>
              {/if}

              {#if item.kind === 'auto'}
                <span class="rounded-full bg-accent/15 px-1.5 text-[9.5px] font-semibold text-accent">Auto</span>
              {/if}

              <span
                title={item.boxCount > item.rootBoxCount ? `${item.rootBoxCount} khối · ${item.boxCount} khung (có khung con)` : `${item.boxCount} khung`}
                class={cx(
                  'rounded-full px-1.5 font-mono text-[10px] leading-4 tabular-nums',
                  item.boxCount > 0 ? 'bg-orchid/20 font-semibold text-orchid' : 'bg-black/30 text-subtle',
                )}
              >
                {item.boxCount}
              </span>

              {#if (item.kind === 'custom' || item.kind === 'auto') && renamingItemId !== item.id}
                <button
                  type="button"
                  title="Đổi tên ảnh"
                  aria-label={`Đổi tên ảnh ${item.name}`}
                  onclick={(e) => {
                    e.stopPropagation();
                    beginRenameItem(item);
                  }}
                  class="inline-flex rounded p-0.5 text-subtle opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:text-fg focus-visible:opacity-100"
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
                  class="inline-flex rounded p-0.5 text-subtle opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:text-danger focus-visible:opacity-100"
                >
                  <X size={11} aria-hidden="true" />
                </button>
              {/if}
            </div>
          {/each}

          <Button size="xs" variant="soft" icon={ImagePlus} loading={addingImages} onclick={addImages}>
            + Thêm ảnh
          </Button>
        </div>

        {#if mediaItems.length > 1}
          <button
            type="button"
            onclick={() => void stepMediaItem(1)}
            title="Ảnh tiếp theo"
            class="flex size-7 shrink-0 items-center justify-center rounded-full border border-line bg-surface-2 text-muted hover:text-fg"
          >
            <ChevronRight size={14} />
          </button>
        {/if}
      </div>
    {/if}
  </div>

  <!-- PRIMARY TAB: BALANCED 2-COLUMN WORKSPACE (STRUCTURED CONFIG RAIL + VISUAL-FIRST WORKBENCH) -->
  {#if subMode === 'auto'}
    <div class="grid min-h-0 flex-1 grid-cols-1 gap-3 min-[1060px]:grid-cols-[minmax(350px,396px)_minmax(0,1fr)] xl:grid-cols-[412px_minmax(0,1fr)]">
      <!-- Left Rail: Progressive-Disclosure Configuration Cards + Sticky Action Bar -->
      <section class="clay-card flex min-h-0 flex-col overflow-hidden">
        <div class="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto p-3">
          <!-- Step 1 Card: Branch, Mode & Compact Scope Picker -->
          <div class="clay-subcard flex flex-col gap-2.5 p-3">
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span class="flex size-5 shrink-0 items-center justify-center rounded-full border border-accent/45 bg-accent-soft font-mono text-[10.5px] font-bold text-lavender">
                  1
                </span>
                <span class="text-[12px] font-semibold tracking-tight text-fg-strong">Nhánh &amp; Phạm vi</span>
              </div>
              <Button size="xs" variant="ghost" icon={ScanSearch} loading={analyzingDelta} onclick={analyzeGitDelta}>
                Quét Delta
              </Button>
            </div>

            <!-- Full-width target branch selector so long feat/* branch names never truncate -->
            <Field label="Nhánh viết TLGP">
              {#if git.branches.length > 0}
                <select
                  bind:value={cfg.targetBranch}
                  onchange={onBranchSelectionChanged}
                  title={cfg.targetBranch || git.currentBranch || 'Nhánh hiện tại (HEAD)'}
                  class="ctl h-8 px-2.5 font-mono text-[11px]"
                >
                  <option value="">
                    {git.currentBranch ? `* ${git.currentBranch}` : 'Nhánh hiện tại (HEAD)'}
                  </option>
                  {#each git.branches as br (br)}
                    {#if br !== git.currentBranch}
                      <option value={br}>{br}</option>
                    {/if}
                  {/each}
                </select>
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

            <!-- Compact paired row: Base branch + Full/Delta Mode -->
            <div class="grid grid-cols-[minmax(0,0.85fr)_minmax(0,1.15fr)] items-end gap-2">
              <Field label="So với nhánh gốc">
                {#if baseBranchOptions.length > 0}
                  <select
                    bind:value={cfg.diffBase}
                    onchange={onBranchSelectionChanged}
                    class="ctl h-8 px-2 font-mono text-[11px]"
                  >
                    {#each baseBranchOptions as b (b)}
                      <option value={b}>{b}</option>
                    {/each}
                  </select>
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
                <div class="grid h-8 grid-cols-2 gap-1 rounded-ctl border border-line bg-surface-2/70 p-0.5" role="group" aria-label="Chế độ viết TLGP">
                  <button
                    type="button"
                    aria-pressed={cfg.tlgpMode !== 'upgrade'}
                    onclick={() => {
                      cfg.tlgpMode = 'full';
                      saveCfg();
                    }}
                    class={cx(
                      'inline-flex items-center justify-center rounded-[7px] border px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                      cfg.tlgpMode !== 'upgrade' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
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
                      'inline-flex items-center justify-center rounded-[7px] border px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
                      cfg.tlgpMode === 'upgrade' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                    )}
                  >
                    Nâng cấp
                  </button>
                </div>
              </Field>
            </div>

            {#if branchScopes && !branchScopes.isCheckedOut && isLiveCapture}
              <p class="rounded-ctl border border-warning/35 bg-warning-soft px-2.5 py-1.5 text-[10.5px] leading-snug text-warning">
                Repo đang ở <code class="font-mono">{branchScopes.currentBranch}</code>. Để Chrome chụp đúng UI mới của <code class="font-mono">{branchScopes.targetBranch}</code> hãy checkout nhánh này (hoặc đổi sang Ảnh Figma).
              </p>
            {/if}

            <!-- Progressive-Disclosure Scope Chips (capped to top 4 with expand toggle) -->
            {#if loadingScopes}
              <span class="text-[10.5px] text-subtle">Đang đọc thư mục thay đổi trên nhánh…</span>
            {:else if branchScopes && branchScopes.scopes.length > 0}
              <div class="flex flex-col gap-1.5">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[10.5px] text-subtle">
                    Phạm vi gợi ý ({branchScopes.totalChangedFiles} file · bấm để chọn nhiều)
                    {#if selectedScopes.length > 0}
                      <b class="ml-1 text-orchid">({selectedScopes.length} đã chọn)</b>
                    {/if}
                  </span>
                  {#if branchScopes.scopes.length > MAX_COMPACT_SCOPES}
                    <button
                      type="button"
                      onclick={() => (showAllScopes = !showAllScopes)}
                      class="text-[10.5px] font-medium text-orchid hover:underline"
                    >
                      {showAllScopes ? 'Thu gọn' : `Xem hết (${branchScopes.scopes.length})`}
                    </button>
                  {/if}
                </div>
                <div class="flex flex-wrap gap-1">
                  <button
                    type="button"
                    onclick={() => pickBranchScope('')}
                    class={cx(
                      'inline-flex h-6 items-center gap-1 rounded-full border px-2 text-[10.5px] whitespace-nowrap transition-colors',
                      selectedScopes.length === 0
                        ? 'border-accent/55 bg-accent-soft font-medium text-orchid'
                        : 'border-line bg-surface-2 text-muted hover:text-fg',
                    )}
                  >
                    Tất cả
                  </button>
                  {#each visibleBranchScopes as sc (sc.path)}
                    {@const picked = selectedScopes.includes(sc.path)}
                    <button
                      type="button"
                      title={`${sc.path} (bấm để chọn/bỏ chọn)`}
                      onclick={() => pickBranchScope(sc.path)}
                      class={cx(
                        'inline-flex h-6 max-w-full items-center gap-1 rounded-full border px-2 font-mono text-[10px] whitespace-nowrap transition-colors',
                        picked
                          ? 'border-accent/55 bg-accent-soft font-medium text-orchid'
                          : 'border-line bg-surface-2 text-muted hover:text-fg',
                      )}
                    >
                      {#if picked}
                        <Check size={10} class="shrink-0" />
                      {/if}
                      <span class="max-w-[155px] truncate">{sc.label}</span>
                      <span class="opacity-65 tabular-nums">({sc.fileCount})</span>
                    </button>
                  {/each}
                  {#if hiddenScopesCount > 0}
                    <button
                      type="button"
                      onclick={() => (showAllScopes = true)}
                      class="inline-flex h-6 items-center rounded-full border border-dashed border-line-strong bg-surface/60 px-2 text-[10px] font-medium whitespace-nowrap text-muted transition-colors hover:border-accent/50 hover:text-fg-strong"
                    >
                      +{hiddenScopesCount} phạm vi khác
                    </button>
                  {/if}
                </div>
              </div>
            {/if}

            <Field label="Thư mục / đường dẫn các màn hình (tùy chọn, phân tách dấu phẩy)">
              <Input
                mono
                inputSize="sm"
                bind:value={cfg.diffScope}
                title={cfg.diffScope || 'Có thể chọn nhiều đường dẫn màn hình, phân tách bằng dấu phẩy'}
                onchange={saveCfg}
                placeholder="VD: src/app/features/a, src/app/features/b"
              />
            </Field>

            {#if gitDelta}
              <div class="flex flex-wrap items-center gap-1.5 rounded-ctl border border-line bg-surface/55 px-2.5 py-1.5 text-[10.5px]">
                <Badge tone="success">+{gitDelta.summary.newComponentsCount} mới</Badge>
                <Badge tone="orchid">~{gitDelta.summary.modifiedComponentsCount} sửa</Badge>
                <Badge tone="warning">{gitDelta.summary.apiChangesCount} API</Badge>
                <Badge tone="neutral">Bỏ qua {gitDelta.summary.unchangedComponentsCount}</Badge>
              </div>
            {/if}
          </div>

          <!-- Step 2 Card: Capture Source, Metadata & Speed -->
          <div class="clay-subcard flex flex-col gap-2.5 p-3">
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span class="flex size-5 shrink-0 items-center justify-center rounded-full border border-accent/45 bg-accent-soft font-mono text-[10.5px] font-bold text-lavender">
                  2
                </span>
                <span class="text-[12px] font-semibold tracking-tight text-fg-strong">Nguồn chụp &amp; Tài liệu</span>
              </div>
              {#if mediaItems.length > 0}
                <button
                  type="button"
                  onclick={() => void switchSubMode('annotate')}
                  class="text-[11px] font-medium whitespace-nowrap text-orchid hover:underline"
                >
                  Chỉnh khung ({mediaItems.length}) →
                </button>
              {/if}
            </div>

            <div class="grid grid-cols-2 gap-1 rounded-ctl border border-line bg-surface-2/60 p-1" role="group" aria-label="Nguồn chụp ảnh">
              <button
                type="button"
                aria-pressed={isLiveCapture}
                onclick={() => {
                  cfg.captureMode = 'auto';
                  saveCfg();
                }}
                class={cx(
                  'inline-flex items-center justify-center gap-1.5 rounded-[7px] border px-2 py-1.5 text-[11px] font-medium whitespace-nowrap transition-colors',
                  isLiveCapture ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                )}
              >
                <Monitor size={12} aria-hidden="true" class={isLiveCapture ? 'text-orchid' : ''} />
                Live App (Chrome)
              </button>
              <button
                type="button"
                aria-pressed={!isLiveCapture}
                onclick={() => {
                  cfg.captureMode = 'figma';
                  saveCfg();
                }}
                class={cx(
                  'inline-flex items-center justify-center gap-1.5 rounded-[7px] border px-2 py-1.5 text-[11px] font-medium whitespace-nowrap transition-colors',
                  !isLiveCapture ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                )}
              >
                <ImageIcon size={12} aria-hidden="true" class={!isLiveCapture ? 'text-orchid' : ''} />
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
            {/if}

            {#if !isLiveCapture || mediaItems.length > 0}
              <div class="flex flex-col gap-2">
                {#if mediaItems.length === 0}
                  <div class="flex items-center justify-between gap-2 rounded-ctl border border-dashed border-line bg-surface/40 px-2.5 py-2 text-[11px] text-subtle">
                    <span>Chưa có ảnh Figma hay ảnh tải lên</span>
                    <Button size="xs" variant="soft" icon={ImagePlus} loading={addingImages} onclick={addImages}>
                      + Thêm ảnh
                    </Button>
                  </div>
                {:else}
                  <div class="flex items-center gap-1.5 overflow-x-auto py-0.5">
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
                          'group/item flex h-7.5 shrink-0 items-center gap-1.5 rounded-ctl border pr-2 pl-1 text-[11px] transition-colors',
                          isCur
                            ? 'border-accent/60 bg-accent-soft text-fg'
                            : 'border-line bg-surface/65 text-muted hover:border-line-strong hover:text-fg',
                        )}
                      >
                        <img
                          src={taskFileUrl(taskId, item.imageRelPath)}
                          alt={item.name}
                          class="h-5 w-6.5 shrink-0 rounded border border-white/10 object-cover"
                        />
                        <span class="max-w-[115px] truncate" title={item.name}>{idx + 1}. {item.name}</span>
                        <span class="rounded bg-surface px-1 font-mono text-[9.5px] whitespace-nowrap text-subtle">
                          {itemBoxBadge(item)}
                        </span>
                        {#if item.kind === 'custom'}
                          <button
                            type="button"
                            title="Xóa ảnh"
                            aria-label={`Xóa ảnh ${item.name}`}
                            onclick={(e) => {
                              e.stopPropagation();
                              void deleteCustomItem(item);
                            }}
                            class="inline-flex rounded p-0.5 text-subtle opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-within/item:opacity-100 hover:text-danger focus-visible:opacity-100"
                          >
                            <X size={10.5} aria-hidden="true" />
                          </button>
                        {/if}
                      </div>
                    {/each}
                  </div>

                  {#if !isLiveCapture && mediaItems.length > 1}
                    <div class="grid grid-cols-2 gap-1 rounded-ctl border border-line bg-surface/50 p-0.5 text-[11px]" role="group" aria-label="Phạm vi xuất">
                      <button
                        type="button"
                        aria-pressed={exportScope === 'all'}
                        onclick={() => (exportScope = 'all')}
                        class={cx(
                          'rounded-[6px] border px-2 py-1 font-medium whitespace-nowrap transition-colors',
                          exportScope === 'all' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                        )}
                      >
                        Gộp tất cả ({mediaItems.length})
                      </button>
                      <button
                        type="button"
                        aria-pressed={exportScope === 'single'}
                        onclick={() => (exportScope = 'single')}
                        class={cx(
                          'rounded-[6px] border px-2 py-1 font-medium whitespace-nowrap transition-colors',
                          exportScope === 'single' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                        )}
                      >
                        Chỉ ảnh đang chọn
                      </button>
                    </div>
                  {/if}
                {/if}
              </div>
            {/if}

            <div class="grid grid-cols-[minmax(0,1fr)_78px] gap-2 border-t border-line/70 pt-2.5">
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

            <div class="grid grid-cols-2 gap-1 rounded-ctl border border-line bg-surface-2/60 p-1" role="group" aria-label="Mức độ phân tích">
              <button
                type="button"
                aria-pressed={cfg.fastMode !== false}
                title="Quét sẵn route/i18n/mockApis, dùng effort=medium, kiểm tra 1 phát bằng lưới ảnh — nhanh gấp 3-4 lần"
                onclick={() => {
                  cfg.fastMode = true;
                  saveCfg();
                }}
                class={cx(
                  'inline-flex items-center justify-center gap-1 rounded-[7px] border px-2 py-1.5 text-[11px] font-medium whitespace-nowrap transition-colors',
                  cfg.fastMode !== false ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                )}
              >
                <Zap size={11.5} aria-hidden="true" class={cfg.fastMode !== false ? 'text-orchid' : ''} />
                Nhanh (Khuyên dùng)
              </button>
              <button
                type="button"
                aria-pressed={cfg.fastMode === false}
                title="Giữ nguyên mức suy luận cao nhất của Feature (chậm hơn)"
                onclick={() => {
                  cfg.fastMode = false;
                  saveCfg();
                }}
                class={cx(
                  'inline-flex items-center justify-center gap-1 rounded-[7px] border px-2 py-1.5 text-[11px] font-medium whitespace-nowrap transition-colors',
                  cfg.fastMode === false ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                )}
              >
                <Cpu size={11.5} aria-hidden="true" class={cfg.fastMode === false ? 'text-orchid' : ''} />
                Chuyên sâu
              </button>
            </div>
          </div>

          <!-- Optional Collapsible: Google Docs -->
          <details class="clay-subcard group">
            <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3 py-2.5 text-[11.5px] font-medium text-fg select-none hover:text-fg-strong">
              <span class="flex items-center gap-1.5">
                <Globe size={13} aria-hidden="true" class="text-orchid" />
                Đẩy lên Google Docs
              </span>
              <span class="flex items-center gap-1.5">
                {#if cfg.targetDocUrl.trim()}
                  <span class="size-1.5 rounded-full bg-success" title="Đã nhập link Google Docs"></span>
                {/if}
                <Badge tone={gdocsBadgeTone()}>{status?.gdocsAuthenticated ? 'Đã đăng nhập' : 'Chưa nối'}</Badge>
                <ChevronDown size={13} aria-hidden="true" class="text-subtle transition-transform group-open:rotate-180" />
              </span>
            </summary>

            <div class="flex flex-col gap-2.5 border-t border-line px-3 py-2.5">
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
                      <select
                        bind:value={cfg.targetTabId}
                        onchange={saveCfg}
                        class="h-8 w-full rounded-ctl border border-line bg-surface px-2 text-[11.5px] text-fg focus:border-accent focus:outline-none"
                      >
                        <option value="">Tab mặc định</option>
                        {#each gdocsInspect.tabs as tab (tab.tabId)}
                          <option value={tab.tabId}>{tab.title}</option>
                        {/each}
                      </select>
                    {:else}
                      <Input mono inputSize="sm" bind:value={cfg.targetTabId} onchange={saveCfg} placeholder="Mặc định" />
                    {/if}
                  </Field>

                  <Field label={`Ghi Mục ${cfg.sectionPrefix || '1.4'}`}>
                    <select
                      bind:value={cfg.gdocsInsertMode}
                      onchange={saveCfg}
                      class="h-8 w-full rounded-ctl border border-line bg-surface px-2 text-[11.5px] text-fg focus:border-accent focus:outline-none"
                    >
                      <option value="upsert_module">Chèn / cập nhật Phân hệ (trước Nghiệp vụ ảnh hưởng)</option>
                      <option value="append_section">Chèn cuối Mục {cfg.sectionPrefix || '1.4'} (trước Nghiệp vụ ảnh hưởng)</option>
                      <option value="replace_section">Thay Mục {cfg.sectionPrefix || '1.4'} (giữ Nghiệp vụ ảnh hưởng)</option>
                      <option value="append">Nối cuối tài liệu</option>
                    </select>
                  </Field>
                </div>

                <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
                  <input
                    type="checkbox"
                    bind:checked={cfg.numberHeadings}
                    onchange={saveCfg}
                    class="h-3.5 w-3.5 accent-accent"
                  />
                  Gắn cứng số chỉ mục (tắt để Google Docs tự đánh số)
                </label>

                <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
                  <input
                    type="checkbox"
                    bind:checked={cfg.gdocsCreateBackup}
                    onchange={saveCfg}
                    class="h-3.5 w-3.5 accent-accent"
                  />
                  Tạo bản sao dự phòng trên Drive trước khi ghi (khuyên dùng cho file nghiệm thu)
                </label>

                <div class="flex items-center gap-2">
                  <Button size="xs" variant="ghost" icon={Search} loading={inspectingGdocs} onclick={inspectTargetDoc}>
                    Kiểm tra Doc
                  </Button>
                  <Button size="xs" variant="soft" icon={Globe} loading={pushingGdocs} onclick={pushToGdocsInstant}>
                    Đẩy Google Docs ngay
                  </Button>
                </div>
              {/if}

              {#if ui.gdocsAuthUrl && !status?.gdocsAuthenticated}
                <div class="flex flex-wrap items-center justify-between gap-2 rounded-[10px] border border-accent/45 bg-accent-soft px-2.5 py-1.5 text-[11px] text-lavender">
                  <span>Đang chờ xác nhận OAuth trên trình duyệt (3 phút)…</span>
                  <div class="flex items-center gap-1.5">
                    <button
                      type="button"
                      onclick={() => void openExternal(ui.gdocsAuthUrl)}
                      class="inline-flex items-center gap-1 rounded-full bg-accent/25 px-2.5 py-0.5 font-medium text-fg-strong transition-colors hover:bg-accent/40"
                    >
                      Mở trang đăng nhập <ExternalLink size={11} />
                    </button>
                    <button
                      type="button"
                      onclick={() => {
                        void copyText(ui.gdocsAuthUrl);
                        toasts.show('Đã copy link đăng nhập Google Docs.');
                      }}
                      class="inline-flex items-center gap-1 rounded-full border border-accent/40 px-2 py-0.5 text-lavender transition-colors hover:bg-accent/20"
                    >
                      <ClipboardCopy size={11} /> Copy
                    </button>
                  </div>
                </div>
              {/if}

              {#if status?.gdocsAuthError && !status?.gdocsAuthenticated}
                <p class="text-[11px] text-warning">{status.gdocsAuthError}</p>
              {/if}

              {#if gdocsInspect}
                <div class="rounded border border-line bg-surface-2/40 px-2.5 py-1.5 text-[11px] flex flex-col gap-1.5">
                  <div class="flex items-center justify-between gap-2 font-medium text-fg">
                    <span class="truncate">{gdocsInspect.title || gdocsInspect.docId}</span>
                    <button
                      type="button"
                      onclick={() => void openExternal(gdocsInspect?.webUrl || cfg.targetDocUrl)}
                      class="inline-flex shrink-0 items-center gap-1 text-orchid hover:underline"
                    >
                      Mở <ExternalLink size={11} />
                    </button>
                  </div>
                  {#if gdocsInspect.detectedAnchor && gdocsInspect.detectedStopHeading}
                    <p class="text-[10.5px] text-success">
                      Vị trí chèn: sau “{gdocsInspect.detectedAnchor}” · trước “{gdocsInspect.detectedStopHeading}”
                    </p>
                  {:else if gdocsInspect.detectedAnchor}
                    <p class="text-[10.5px] text-muted">
                      Đã khớp mục gốc: “{gdocsInspect.detectedAnchor}”
                    </p>
                  {/if}
                  {#if gdocsInspect.existingModules && gdocsInspect.existingModules.length > 0}
                    <p class="text-[10.5px] text-muted">
                      Phân hệ hiện có: {gdocsInspect.existingModules.join(', ')}
                    </p>
                  {/if}
                  {#if gdocsInspect.openCommentsCount && gdocsInspect.openCommentsCount > 0}
                    <p class="text-[10.5px] text-warning">
                      Có {gdocsInspect.openCommentsCount} comment đang mở (sẽ tự dừng nếu vùng ghi đè chứa comment chưa resolve).
                    </p>
                  {/if}
                  {#if gdocsInspect.activeLockHolder}
                    <p class="rounded-[9px] border border-accent/40 bg-accent-soft px-2 py-1 text-[10.5px] text-lavender">
                      Đồng nghiệp ({gdocsInspect.activeLockHolder}) đang đẩy TLGP — nếu bạn bấm đẩy lúc này, Kounter sẽ tự xếp hàng chờ xong rồi mới ghi.
                    </p>
                  {/if}
                  {#if gdocsInspect.isOfficeFile}
                    <p class="rounded border border-warning/40 bg-warning-soft px-2 py-1 text-[10.5px] leading-snug text-warning">
                      {gdocsInspect.officeWarning || 'File đích đang ở định dạng Word (.docx / Office). Hãy mở file trên Google Drive → Tệp → Lưu dưới dạng Google Tài liệu rồi dán link mới.'}
                    </p>
                  {/if}
                </div>
              {/if}

              {#if lastGdocsPush}
                <div class="flex flex-col gap-1 rounded border border-success/35 bg-success-soft px-2.5 py-1.5 text-[11px]">
                  <div class="flex items-center justify-between gap-2">
                    <span class="flex items-center gap-1.5 font-medium text-success">
                      <CheckCircle2 size={12.5} aria-hidden="true" />
                      Đã đẩy {lastGdocsPush.sectionCount ?? 0} mục · {lastGdocsPush.uploadedImages ?? 0} ảnh
                    </span>
                    <button
                      type="button"
                      onclick={() => void openExternal(lastGdocsPush?.webUrl || cfg.targetDocUrl)}
                      class="inline-flex shrink-0 items-center gap-1 font-semibold text-success hover:underline"
                    >
                      Xem <ExternalLink size={11} />
                    </button>
                  </div>
                  {#if lastGdocsPush.backupWebUrl}
                    <button
                      type="button"
                      onclick={() => void openExternal(lastGdocsPush?.backupWebUrl || '')}
                      class="self-start text-[10.5px] text-success/85 hover:underline"
                    >
                      Mở bản sao dự phòng trước khi ghi ↗
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          </details>

          <!-- Optional Collapsible: Advanced Settings & Secondary Actions -->
          <details class="clay-subcard group">
            <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3 py-2.5 text-[11.5px] font-medium text-fg select-none hover:text-fg-strong">
              <span>Tùy chọn nâng cao</span>
              <span class="flex items-center gap-1.5 text-[10.5px] text-subtle">
                <span>H2, Đường dẫn, Git, Plan</span>
                <ChevronDown size={13} aria-hidden="true" class="transition-transform group-open:rotate-180" />
              </span>
            </summary>

            <div class="flex flex-col gap-2.5 border-t border-line px-3 py-2.5">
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
                  <Button size="xs" variant="ghost" icon={Plus} onclick={useCurrentBranch}>Branch hiện tại</Button>
                {/snippet}
                <Textarea mono rows={2} bind:value={cfg.branches} onchange={saveCfg} placeholder="VD: feat/employee-management" />
                {#if git.branches.length > 0}
                  <div class="flex max-h-[64px] flex-wrap gap-1 overflow-auto">
                    {#each git.branches as br (br)}
                      {@const added = branchList.includes(br)}
                      <button
                        type="button"
                        onclick={() => appendBranch(br)}
                        class={cx(
                          'inline-flex h-5.5 items-center gap-1 rounded-full border px-2 font-mono text-[10px] transition-colors',
                          added ? 'border-accent/40 bg-accent-soft text-orchid' : 'border-line bg-surface-2 text-muted hover:text-fg',
                        )}
                      >
                        <GitBranch size={9.5} />
                        {br === git.currentBranch ? `* ${br}` : br}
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

              <div class="grid grid-cols-2 gap-2 border-t border-line pt-2.5">
                <Button
                  size="xs"
                  variant="soft"
                  icon={Zap}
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

        <!-- Clean 2-Button Action Footer -->
        <div class="flex shrink-0 items-center gap-2 border-t border-line bg-surface px-4 py-3">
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
            title="Chuẩn bị đủ 4 script & copy Prompt để dán sang Cursor / Windsurf / Copilot / Antigravity Chat / Claude"
            onclick={copyTlgpPrompt}
          >
            Copy Prompt
          </Button>
        </div>
      </section>

      <!-- Right Workbench: Pinned Latest Deliverable + Spacious Tabbed Gallery & Export Vault -->
      <section class="clay-card flex min-h-0 flex-col overflow-hidden">
        <!-- Pinned Strip 1: Latest Word Deliverable Hero Bar (1-click access without stealing gallery height) -->
        {#if latestDocx}
          {@const latestFolder = fileFolderBadge(latestDocx.absPath)}
          <div class="flex shrink-0 items-center justify-between gap-2.5 border-b border-line bg-accent-soft/20 px-4 py-2.5">
            <div class="flex min-w-0 flex-1 items-center gap-2.5">
              <span class="flex size-8 shrink-0 items-center justify-center rounded-[10px] border border-accent/45 bg-accent-soft text-orchid">
                <FileText size={15} aria-hidden="true" />
              </span>
              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-1.5">
                  <span class="truncate font-mono text-[12px] font-semibold text-fg-strong" title={latestDocx.absPath}>
                    {latestDocx.name}
                  </span>
                  <span class="hidden shrink-0 xl:inline-flex">
                    <Badge tone="orchid">Mới nhất</Badge>
                  </span>
                </div>
                <p class="truncate text-[10.5px] text-subtle">
                  {[latestFolder, formatKb(latestDocx.sizeBytes), formatDateTime(latestDocx.updatedAt)].filter(Boolean).join(' · ')}
                </p>
              </div>
            </div>

            <div class="flex shrink-0 items-center gap-1.5">
              <Button
                size="xs"
                variant="soft"
                icon={SquareArrowOutUpRight}
                onclick={() => tasks.openPath(latestDocx.absPath, false)}
              >
                Mở Word
              </Button>
              <button
                type="button"
                aria-label="Hiện file Word trong Finder"
                title="Hiện trong Finder"
                onclick={() => tasks.openPath(latestDocx.absPath, true)}
                class="flex size-6.5 items-center justify-center rounded-[8px] border border-line bg-surface-2/80 text-muted transition-colors hover:border-accent/45 hover:text-fg-strong"
              >
                <FolderSearch size={12.5} aria-hidden="true" />
              </button>
              {#if annotatedItemsCount > 0}
                <Button
                  size="xs"
                  variant="ghost"
                  icon={Zap}
                  loading={compilingDocx}
                  title="Xuất lại file Word .docx ngay (<1s) sau khi chỉnh khung hoặc bảng 7 cột"
                  onclick={compileDocxInstant}
                >
                  <span class="hidden xl:inline">Xuất lại</span>
                </Button>
              {/if}
            </div>
          </div>
        {:else if infoError}
          <div role="alert" class="flex shrink-0 items-center justify-between gap-2 border-b border-danger/35 bg-danger-soft/75 px-4 py-2 text-[11.5px] text-danger">
            <span class="truncate" title={infoError}>Không tải được danh sách TLGP: {infoError}</span>
            <Button size="xs" variant="secondary" icon={RefreshCw} onclick={refreshInfo}>Thử lại</Button>
          </div>
        {/if}

        <!-- Pinned Strip 2: Clean Single-Line Workbench Tab Switcher (Gallery Default vs Files & History) -->
        <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line px-4 py-2">
          <div class="clay-well inline-flex min-w-0 items-center gap-1 rounded-full p-0.5" role="tablist" aria-label="Kết quả TLGP">
            <button
              type="button"
              role="tab"
              aria-selected={resultTab === 'gallery'}
              onclick={() => (resultTab = 'gallery')}
              class={cx(
                'inline-flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors xl:px-3',
                resultTab === 'gallery'
                  ? 'glass-seg-active'
                  : 'border border-transparent text-muted hover:text-fg-strong',
              )}
            >
              <FileCheck2 size={12.5} aria-hidden="true" class={resultTab === 'gallery' ? 'text-orchid' : ''} />
              Ảnh đã đánh số
              <span class="rounded-full bg-surface-2/85 px-1.5 font-mono text-[10px] text-subtle tabular-nums">
                {totalAnnotatedImages}
              </span>
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={resultTab === 'files'}
              onclick={() => (resultTab = 'files')}
              class={cx(
                'inline-flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors xl:px-3',
                resultTab === 'files'
                  ? 'glass-seg-active'
                  : 'border border-transparent text-muted hover:text-fg-strong',
              )}
            >
              <FileText size={12.5} aria-hidden="true" class={resultTab === 'files' ? 'text-orchid' : ''} />
              Tệp đã xuất
              <span class="rounded-full bg-surface-2/85 px-1.5 font-mono text-[10px] text-subtle tabular-nums">
                {files.length}
              </span>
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
                  <span class="hidden xl:inline">Vẽ lại ảnh</span>
                </Button>
                {#if !latestDocx}
                  <Button
                    size="xs"
                    variant="soft"
                    icon={Zap}
                    loading={compilingDocx}
                    title="Xuất lại file Word .docx ngay (<1s)"
                    onclick={compileDocxInstant}
                  >
                    Xuất lại .docx
                  </Button>
                {/if}
              {/if}
              <Button size="xs" variant="ghost" icon={RefreshCw} loading={infoLoading} onclick={refreshInfo} aria-label="Làm mới kết quả" title="Làm mới kết quả" />
            {:else}
              <Button size="xs" variant="ghost" icon={FileText} title="Mở quy chuẩn SKILL.md" onclick={openSkill}>
                <span class="hidden sm:inline">SKILL.md</span>
              </Button>
            {/if}
          </div>
        </div>

        <!-- Spacious Independent Scroll Body -->
        <div class="flex min-h-0 flex-1 flex-col overflow-y-auto p-3.5">
          {#if resultTab === 'gallery'}
            {#if displayAnnotatedGroups.length === 0}
              <div class="clay-well flex flex-1 flex-col items-center justify-center border-dashed px-6 py-10 text-center">
                <span class="mb-3 flex size-12 items-center justify-center rounded-full border border-accent/30 bg-accent-soft text-orchid">
                  <ImageIcon size={22} aria-hidden="true" />
                </span>
                <p class="text-[13px] font-semibold text-fg-strong">Chưa có ảnh đánh số nào</p>
                <p class="mt-1 max-w-sm text-[11.5px] leading-relaxed text-muted">
                  Bấm <b class="text-fg">Tạo TLGP tự động</b> (hoặc <b class="text-fg">Copy Prompt</b> dán sang Antigravity) để chụp giao diện, vẽ khung đỏ ≤ 20 đơn vị và xuất file Word <code class="font-mono">.docx</code>.
                </p>
                <div class="mt-4 flex flex-wrap justify-center gap-2">
                  <Button size="xs" variant="soft" icon={ImagePlus} loading={addingImages} onclick={addImages}>
                    + Thêm ảnh màn hình
                  </Button>
                  {#if files.length > 0}
                    <Button size="xs" variant="ghost" icon={FileText} onclick={() => (resultTab = 'files')}>
                      Xem {files.length} tệp đã xuất →
                    </Button>
                  {/if}
                </div>
              </div>
            {:else}
              <!-- Smart Bento Gallery: 2-column grid for single-image components; full-width span for multi-image groups -->
              <div class="grid grid-cols-1 gap-3 xl:grid-cols-2">
                {#each displayAnnotatedGroups as group, gIdx (group.key)}
                  {@const multi = group.relPaths.length > 1}
                  <div class={cx('clay-subcard flex flex-col gap-2.5 p-3', multi && 'xl:col-span-2')}>
                    <div class="flex items-center justify-between gap-2">
                      <div class="flex min-w-0 items-center gap-2">
                        <span class="flex size-5.5 shrink-0 items-center justify-center rounded-full border border-accent/40 bg-accent-soft font-mono text-[10.5px] font-semibold text-lavender tabular-nums">
                          {gIdx + 1}
                        </span>
                        <span class="truncate text-[12px] font-semibold text-fg-strong" title={group.title}>
                          {group.title}
                        </span>
                      </div>
                      <div class="flex shrink-0 items-center gap-1">
                        <Badge tone="orchid">{group.badge}</Badge>
                        {#if group.itemId}
                          <button
                            type="button"
                            title="Mở trình chỉnh khung cho màn này"
                            aria-label={`Sửa khung ${group.title}`}
                            onclick={() => void openAnnotatorForItem(group.itemId ?? '')}
                            class="inline-flex h-6 items-center gap-1 rounded-full border border-line bg-surface-2/80 px-2 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/50 hover:text-fg-strong"
                          >
                            <ScanSearch size={11} aria-hidden="true" />
                            <span>Sửa</span>
                          </button>
                        {/if}
                      </div>
                    </div>

                    <div class={cx('grid grid-cols-1 gap-2', multi && 'sm:grid-cols-2')}>
                      {#each group.relPaths as rel (rel)}
                        {@const fname = rel.split('/').pop() || rel}
                        <button
                          type="button"
                          onclick={() => (ui.lightboxSrc = taskFileUrl(taskId, rel, imgBust))}
                          class="clay-well group flex flex-col overflow-hidden p-2 text-left transition-colors hover:border-accent/55"
                        >
                          <div class="mb-1.5 flex items-center justify-between gap-2 px-0.5">
                            <span class="truncate font-mono text-[10.5px] text-subtle group-hover:text-fg-strong">{fname}</span>
                            <span class="inline-flex shrink-0 items-center gap-1 rounded-full bg-surface-2/80 px-1.5 py-0.5 text-[9.5px] text-muted opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100">
                              <Maximize2 size={9.5} aria-hidden="true" /> Phóng to
                            </span>
                          </div>
                          <div class="flex h-[200px] w-full items-center justify-center overflow-hidden rounded-[10px] bg-black/30 p-1.5">
                            <img
                              src={taskFileUrl(taskId, rel, imgBust)}
                              alt={fname}
                              loading="lazy"
                              class="max-h-full max-w-full rounded object-contain"
                            />
                          </div>
                        </button>
                      {/each}
                    </div>
                  </div>
                {/each}
              </div>
            {/if}
          {:else}
            <div class="flex flex-col gap-4">
              <TlgpFilesPanel {files} loading={infoLoading} error={infoError} onrefresh={refreshInfo} />

              {#if tlgpHistory.length > 0}
                <div class="clay-subcard flex flex-col gap-2 p-3">
                  <div class="flex items-center gap-1.5 text-[12px] font-semibold text-fg-strong">
                    <History size={13} aria-hidden="true" class="text-orchid" />
                    <span>Lịch sử đẩy Google Docs &amp; xuất Word ({tlgpHistory.length})</span>
                  </div>
                  <div class="flex flex-col gap-1.5">
                    {#each tlgpHistory.slice(0, 10) as h (h.id)}
                      <div class="flex items-center justify-between gap-2 rounded-[10px] border border-line bg-surface/75 px-3 py-2 text-[11px]">
                        <div class="min-w-0 flex-1">
                          <div class="flex items-center gap-1.5">
                            <span
                              class={cx(
                                'shrink-0 rounded-full px-1.5 py-0 text-[9.5px] font-semibold',
                                h.kind === 'gdocs'
                                  ? 'bg-accent-soft text-lavender'
                                  : 'bg-success-soft text-success',
                              )}
                            >
                              {h.kind === 'gdocs' ? 'Google Docs' : 'Word'}
                            </span>
                            <span class="truncate font-medium text-fg-strong">{h.moduleTitle || h.title}</span>
                          </div>
                          <div class="mt-0.5 truncate text-[10px] text-subtle">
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
                              class="inline-flex h-6 items-center gap-1 rounded-full border border-accent/40 bg-accent-soft px-2 text-[10.5px] font-medium text-lavender transition-colors hover:bg-accent/25 hover:text-fg-strong"
                            >
                              Mở Doc <ExternalLink size={10} aria-hidden="true" />
                            </button>
                          {:else if h.outputPath}
                            <button
                              type="button"
                              onclick={() => tasks.openPath(h.outputPath ?? '', false)}
                              class="inline-flex h-6 items-center gap-1 rounded-full border border-line bg-surface-2 px-2 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/45 hover:text-fg-strong"
                            >
                              Mở file
                            </button>
                          {/if}
                          {#if h.backupWebUrl}
                            <button
                              type="button"
                              onclick={() => void openExternal(h.backupWebUrl ?? '')}
                              title="Mở bản sao lưu Google Docs được tạo trước khi đẩy"
                              class="inline-flex h-6 items-center gap-1 rounded-full border border-success/40 bg-success-soft px-2 text-[10.5px] font-medium text-success transition-colors hover:bg-success/25"
                            >
                              Backup <ExternalLink size={10} aria-hidden="true" />
                            </button>
                          {/if}
                        </div>
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          {/if}
        </div>
      </section>
    </div>

  <!-- OPTIONAL TAB 2: INTERACTIVE ANNOTATOR CANVAS (FOR FINE-TUNING RED BOXES) -->
  {:else if subMode === 'annotate'}
    {#if wsLoading && !workspace}
      <Card title="Đang tải không gian chỉnh khung…" icon={ScanSearch} class="flex-1">
        <p class="text-[12px] text-muted">Đang chuẩn bị ảnh và cấu hình TLGP…</p>
      </Card>
    {:else if !wsMeta?.hasImage || !workspace}
      <Card title="Chưa có ảnh màn hình để chỉnh khung" icon={ImageIcon} class="flex-1">
        <EmptyState
          icon={ImagePlus}
          title={wsMeta?.message || 'Hãy gửi màn hình từ plugin Kounter trên Figma hoặc bấm "+ Thêm ảnh…" để nạp ảnh chụp màn hình.'}
        />
        <div class="mt-2 flex justify-center gap-2">
          <Button variant="primary" icon={ImagePlus} loading={addingImages} onclick={addImages}>
            + Thêm ảnh chụp màn hình…
          </Button>
          <Button variant="ghost" icon={ArrowLeft} onclick={() => (subMode = 'auto')}>
            Quay lại Tự động tạo TLGP
          </Button>
        </div>
      </Card>
    {:else}
      <div class="grid min-h-0 flex-1 grid-cols-1 gap-3.5 min-[1180px]:grid-cols-[minmax(0,1fr)_316px]">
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
          onscaffold={() => void runScaffold(true)}
          onapplystyleallimages={(rs) => void applyStyleAcrossAllImages(rs)}
        />

        <!-- Right Component Tree / Level List -->
        <Card
          title={parentComp ? `Khối #${parentComp.number}: ${parentComp.label || 'Phần tử con'}` : activeItem?.name || 'Các khung trên ảnh'}
          subtitle={`${currentLevelBoxes.length}/20 mục ở cấp này`}
          icon={Layers}
          class="min-h-0 overflow-hidden"
          bodyClass="min-h-0 flex-1 overflow-y-auto gap-2"
        >
          {#snippet actions()}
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
          {/snippet}

          {#if currentLevelBoxes.length === 0}
            <div class="rounded-ctl border border-dashed border-line-strong bg-surface-2/40 px-3 py-6 text-center text-[12px] text-muted">
              Chưa có khung nào trên ảnh này.<br />
              Kéo chuột trên ảnh bên trái để vẽ khung số <b class="text-fg">1, 2, 3…</b>
              {#if canSuggestFigma && !currentParentId}
                <div class="mt-3 flex justify-center">
                  <Button size="xs" variant="soft" icon={ScanSearch} loading={suggesting} onclick={suggestFromFigma}>
                    Gợi ý tự động từ Figma
                  </Button>
                </div>
              {/if}
            </div>
          {:else}
            <div class="flex flex-col gap-1.5">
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
                    'flex items-center gap-1.5 rounded-ctl border px-2 py-1.5 transition-colors',
                    active
                      ? 'border-accent/55 bg-accent-soft/60'
                      : 'border-line bg-surface-2/50 hover:border-line-strong',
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
                    class="min-w-0 flex-1 rounded bg-transparent px-1 text-[12px] text-fg placeholder:text-subtle focus:outline-none focus:ring-2 focus:ring-accent/60"
                  />

                  <select
                    title="Vị trí số thứ tự của riêng khung này"
                    value={box.style?.badgePosition ?? workspace.renderStyle?.defaultPosition ?? 'top_left'}
                    onclick={(e) => e.stopPropagation()}
                    onchange={(e) =>
                      updateBoxPositionInSidebar(box.id, (e.currentTarget as HTMLSelectElement).value as TlgpBadgePosition)}
                    class="h-6 w-10 shrink-0 rounded border border-line bg-surface px-1 text-[11px] text-muted outline-none hover:text-fg focus:border-accent"
                  >
                    {#each BADGE_POS_CHOICES as ch (ch.id)}
                      <option value={ch.id}>{ch.label}</option>
                    {/each}
                  </select>

                  <button
                    type="button"
                    title="Đi vào khoanh các phần tử con của khối này"
                    onclick={(e) => {
                      e.stopPropagation();
                      selectedBoxId = null;
                      currentParentId = box.id;
                    }}
                    class={cx(
                      'inline-flex h-6 shrink-0 items-center gap-0.5 rounded px-1 font-mono text-[10.5px] transition-colors',
                      box.childrenIds.length > 0
                        ? 'bg-accent-soft text-orchid'
                        : 'text-subtle hover:bg-surface hover:text-fg',
                    )}
                  >
                    <CornerDownRight size={11} />
                    {box.childrenIds.length || ''}
                  </button>

                  <button
                    type="button"
                    title="Xóa khung này"
                    onclick={(e) => {
                      e.stopPropagation();
                      deleteBoxFromSidebar(box.id);
                    }}
                    class="flex size-6 shrink-0 items-center justify-center rounded text-subtle hover:bg-danger-soft hover:text-danger"
                  >
                    <Trash2 size={12} />
                  </button>
                </div>
              {/each}
            </div>
          {/if}

          <div class="mt-auto flex flex-col gap-1.5 border-t border-line pt-3">
            {#if mediaItems.length > 1}
              <Button
                size="sm"
                variant="ghost"
                icon={ChevronRight}
                onclick={() => void stepMediaItem(1)}
              >
                Chuyển sang ảnh kế tiếp →
              </Button>
            {/if}
            <Button
              class="w-full"
              variant="soft"
              icon={NotebookPen}
              loading={scaffolding}
              disabled={currentLevelBoxes.length > 20}
              onclick={() => void runScaffold(true)}
            >
              Lưu &amp; Sửa Bảng 7 cột
            </Button>
            <Button
              class="w-full"
              variant="primary"
              icon={Zap}
              loading={compilingDocx}
              disabled={currentLevelBoxes.length > 20}
              onclick={async () => {
                await runScaffold(false);
                await compileDocxInstant();
              }}
            >
              Lưu &amp; Xuất lại .docx ngay
            </Button>
          </div>
        </Card>
      </div>
    {/if}

  <!-- OPTIONAL TAB 3: FULL-WIDTH 7-COLUMN SPEC & INTERACTION EDITOR -->
  {:else}
    <Card
      title={`Bảng đặc tả 7 cột: ${activeItem?.name || 'Màn hình đang chọn'}`}
      subtitle="Xem hoặc tinh chỉnh nhanh nội dung bảng thành phần và luồng tương tác trước khi xuất .docx / Google Docs"
      icon={NotebookPen}
      class="min-h-0 flex-1 overflow-auto"
      bodyClass="gap-4"
    >
      {#snippet actions()}
        <Button size="xs" variant="ghost" icon={RefreshCw} loading={scaffolding} onclick={() => void runScaffold(false)}>
          Đồng bộ từ khung vẽ
        </Button>
        <Button size="xs" variant="soft" icon={Save} loading={savingSpec} disabled={!spec} onclick={() => void saveSpecNow(false)}>
          Lưu đặc tả
        </Button>
        <Button size="xs" variant="primary" icon={Zap} loading={compilingDocx} onclick={compileDocxInstant}>
          Xuất .docx ngay
        </Button>
      {/snippet}

      {#if !spec || (spec.nodes?.length ?? 0) <= 1}
        <div class="flex flex-col items-center gap-3 rounded-ctl border border-dashed border-line-strong bg-surface-2/40 px-4 py-10 text-center">
          <p class="max-w-md text-[12.5px] text-muted">
            Ảnh <b class="text-fg">{activeItem?.name || 'này'}</b> chưa có bảng đặc tả <code class="font-mono">spec.json</code>.
          </p>
          <div class="flex flex-wrap justify-center gap-2">
            <Button variant="primary" icon={Wand} onclick={() => (subMode = 'auto')}>
              ← Về tab Tự động tạo TLGP
            </Button>
            <Button variant="soft" icon={ScanSearch} onclick={() => (subMode = 'annotate')}>
              Chỉnh khung ảnh
            </Button>
            {#if totalBoxesCurrent > 0}
              <Button variant="ghost" icon={RefreshCw} loading={scaffolding} onclick={() => void runScaffold(false)}>
                Tạo bảng từ {totalBoxesCurrent} khung hiện có
              </Button>
            {/if}
          </div>
        </div>
      {:else if activeContainer}
        {#if containerNodes.length > 1}
          <div class="flex flex-wrap items-center gap-1.5">
            {#each containerNodes as cn (cn.id)}
              {@const isRoot = cn.id === spec.rootId}
              <button
                type="button"
                onclick={() => (activeContainerId = cn.id)}
                class={cx(
                  'rounded-full border px-3 py-1 text-[11.5px] font-medium transition-colors',
                  activeContainer.id === cn.id
                    ? 'border-accent/50 bg-accent-soft text-orchid'
                    : 'border-line bg-surface-2 text-muted hover:text-fg',
                )}
              >
                {isRoot ? 'Màn hình: ' : 'Khối con: '}
                {cleanDisplayText(cn.label) || (isRoot ? 'Màn hình chính' : cn.id.slice(0, 6))}
                ({cn.childrenIds.length})
              </button>
            {/each}
          </div>
        {/if}

        <!-- Section 1: General Info -->
        <div class="grid grid-cols-1 gap-3 rounded-ctl border border-line bg-surface-2/40 p-3 md:grid-cols-2">
          <Field label="Tên chức năng / Khối (Heading không đánh số)">
            <Input
              inputSize="sm"
              value={cleanDisplayText(activeContainer.label)}
              oninput={(e) => {
                activeContainer.label = (e.currentTarget as HTMLInputElement).value;
                markSpecDirty();
              }}
              placeholder="VD: Danh sách nhân viên"
            />
          </Field>

          {#if activeContainer.id === spec.rootId}
            <Field label="Vị trí màn hình (Menu / Route URL)">
              <Input
                inputSize="sm"
                value={activeContainer.screenLocation ?? spec.screenLocation ?? ''}
                oninput={(e) => {
                  const v = (e.currentTarget as HTMLInputElement).value;
                  activeContainer.screenLocation = v;
                  if (spec) spec.screenLocation = v;
                  markSpecDirty();
                }}
                placeholder="VD: Quản trị nhân sự > Nhân viên (/employees)"
              />
            </Field>
          {/if}

          <div class="md:col-span-2">
            <Field label="Vai trò nghiệp vụ">
              <Textarea
                rows={2}
                value={cleanDisplayText(activeContainer.description)}
                oninput={(e) => {
                  activeContainer.description = (e.currentTarget as HTMLTextAreaElement).value;
                  markSpecDirty();
                }}
                placeholder="Tóm tắt mục đích nghiệp vụ của màn hình / khối giao diện…"
              />
            </Field>
          </div>
        </div>

        <!-- Section 2: 7-Column UI Elements Table -->
        <div class="flex flex-col gap-2">
          <div class="flex items-center justify-between">
            <span class="text-[12px] font-semibold text-fg">
              Mô tả các thành phần trên màn hình ({activeChildNodes.length} dòng)
            </span>
            <Badge tone={activeChildNodes.length > 20 ? 'warning' : 'neutral'}>
              Chuẩn 7 cột · ≤ 20 dòng
            </Badge>
          </div>

          <div class="overflow-x-auto rounded-ctl border border-line">
            <table class="w-full border-collapse text-left text-[12px]">
              <thead>
                <tr class="border-b border-line bg-surface-2 text-[11px] font-semibold text-muted">
                  <th class="w-9 px-2 py-2 text-center">STT</th>
                  <th class="min-w-[160px] px-2 py-2">Tên thành phần</th>
                  <th class="w-[124px] px-2 py-2">Loại Control</th>
                  <th class="w-16 px-1.5 py-2 text-center" title="Bắt buộc">B.Buộc</th>
                  <th class="w-20 px-1.5 py-2 text-center">Độ dài</th>
                  <th class="w-16 px-1.5 py-2 text-center" title="Cho phép chỉnh sửa">Sửa</th>
                  <th class="min-w-[260px] px-2 py-2">Mô tả nghiệp vụ</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-line">
                {#each activeChildNodes as child, idx (child.id)}
                  {@const isSubContainer = (child.childrenIds?.length ?? 0) > 0}
                  <tr class="bg-surface/40 align-top hover:bg-surface-2/40">
                    <td class="px-2 py-2 text-center font-mono font-semibold text-orchid">{idx + 1}</td>
                    <td class="px-2 py-1.5">
                      <input
                        value={cleanDisplayText(child.label)}
                        aria-label={`Tên mục #${idx + 1}`}
                        oninput={(e) => {
                          child.label = (e.currentTarget as HTMLInputElement).value;
                          markSpecDirty();
                        }}
                        placeholder={`Tên mục #${idx + 1}`}
                        class="w-full rounded border border-transparent bg-transparent px-1.5 py-1 text-[12px] text-fg focus:border-accent focus:bg-surface-2 focus:outline-none focus:ring-2 focus:ring-accent/30"
                      />
                    </td>
                    <td class="px-2 py-1.5">
                      {#if isSubContainer}
                        <span class="inline-block rounded bg-accent-soft px-2 py-1 font-mono text-[11px] text-orchid">
                          Component
                        </span>
                      {:else}
                        <select
                          aria-label={`Loại điều khiển mục #${idx + 1}`}
                          value={cleanDisplayText(child.controlType) || 'Text'}
                          onchange={(e) => {
                            child.controlType = (e.currentTarget as HTMLSelectElement).value;
                            markSpecDirty();
                          }}
                          class="w-full rounded border border-line bg-surface-2 px-1.5 py-1 text-[11.5px] text-fg focus:border-accent focus:outline-none focus:ring-2 focus:ring-accent/30"
                        >
                          {#each CONTROL_TYPES as ct (ct)}
                            <option value={ct}>{ct}</option>
                          {/each}
                        </select>
                      {/if}
                    </td>
                    <td class="px-1.5 py-2 text-center">
                      <input
                        type="checkbox"
                        aria-label={`Bắt buộc mục #${idx + 1}`}
                        disabled={isSubContainer}
                        checked={Boolean(child.required)}
                        onchange={(e) => {
                          child.required = (e.currentTarget as HTMLInputElement).checked;
                          markSpecDirty();
                        }}
                        class="accent-orchid"
                      />
                    </td>
                    <td class="px-1.5 py-1.5">
                      <input
                        type="number"
                        min="0"
                        aria-label={`Độ dài tối đa mục #${idx + 1}`}
                        disabled={isSubContainer}
                        value={child.maxLength ?? ''}
                        oninput={(e) => {
                          const raw = (e.currentTarget as HTMLInputElement).value.trim();
                          child.maxLength = raw ? Number(raw) : null;
                          markSpecDirty();
                        }}
                        placeholder="-"
                        class="w-full rounded border border-line bg-surface-2 px-1.5 py-1 text-center font-mono text-[11px] text-fg focus:border-accent focus:outline-none focus:ring-2 focus:ring-accent/30 disabled:opacity-35"
                      />
                    </td>
                    <td class="px-1.5 py-2 text-center">
                      <input
                        type="checkbox"
                        aria-label={`Cho phép sửa mục #${idx + 1}`}
                        disabled={isSubContainer}
                        checked={Boolean(child.editable)}
                        onchange={(e) => {
                          child.editable = (e.currentTarget as HTMLInputElement).checked;
                          markSpecDirty();
                        }}
                        class="accent-orchid"
                      />
                    </td>
                    <td class="px-2 py-1.5">
                      <textarea
                        rows={1}
                        aria-label={`Mô tả nghiệp vụ mục #${idx + 1}`}
                        value={cleanDisplayText(child.description)}
                        oninput={(e) => {
                          child.description = (e.currentTarget as HTMLTextAreaElement).value;
                          markSpecDirty();
                        }}
                        placeholder="Giá trị mặc định, miền dữ liệu, validate…"
                        class="w-full resize-y rounded border border-transparent bg-transparent px-1.5 py-1 text-[12px] text-fg focus:border-accent focus:bg-surface-2 focus:outline-none focus:ring-2 focus:ring-accent/30"
                      ></textarea>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>

        <!-- Section 3: 2-Column Interactions Table -->
        <div class="flex flex-col gap-2">
          <div class="flex items-center justify-between">
            <span class="text-[12px] font-semibold text-fg">
              Xử lý luồng sự kiện tương tác ({activeContainer.interactions?.length ?? 0} dòng)
            </span>
            <Button size="xs" variant="ghost" icon={Plus} onclick={() => addInteractionRow(activeContainer)}>
              Thêm tương tác
            </Button>
          </div>

          {#if (activeContainer.interactions?.length ?? 0) === 0}
            <div class="rounded-ctl border border-dashed border-line px-3 py-3 text-center text-[11.5px] text-subtle">
              Chưa có dòng sự kiện tương tác. Bấm <b>Thêm tương tác</b> hoặc chạy <b>Tự động tạo TLGP (Agent)</b> để tự sinh từ code.
            </div>
          {:else}
            <div class="flex flex-col gap-2">
              {#each activeContainer.interactions as inter, idx (idx)}
                <div class="grid grid-cols-1 gap-2 rounded-ctl border border-line bg-surface-2/40 p-2.5 md:grid-cols-[minmax(0,0.85fr)_minmax(0,1.15fr)_auto]">
                  <Textarea
                    rows={2}
                    value={cleanDisplayText(inter.action)}
                    oninput={(e) => {
                      inter.action = (e.currentTarget as HTMLTextAreaElement).value;
                      markSpecDirty();
                    }}
                    placeholder="Hành động của tác nhân (VD: Nhấn nút Tìm kiếm…)"
                  />
                  <Textarea
                    rows={2}
                    value={cleanDisplayText(inter.reaction)}
                    oninput={(e) => {
                      inter.reaction = (e.currentTarget as HTMLTextAreaElement).value;
                      markSpecDirty();
                    }}
                    placeholder="Phản ứng của hệ thống (validation, trạng thái, thông báo inline/toast)…"
                  />
                  <button
                    type="button"
                    onclick={() => removeInteractionRow(activeContainer, idx)}
                    title="Xóa dòng tương tác"
                    class="flex size-7 items-center justify-center self-start rounded text-subtle hover:bg-danger-soft hover:text-danger"
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </Card>
  {/if}
</div>
