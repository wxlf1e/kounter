<script lang="ts">
  import {
    AlertTriangle,
    ArrowLeft,
    ArrowRight,
    Box,
    Check,
    CheckCircle2,
    ChevronLeft,
    ChevronRight,
    ClipboardCopy,
    Code,
    CodeXml,
    Download,
    Eye,
    FileCode,
    FileJson,
    FileText,
    ImageOff,
    Layers,
    Link2,
    Maximize2,
    MessageSquare,
    MonitorSmartphone,
    Pencil,
    Play,
    Plus,
    Save,
    ScanSearch,
    ShieldCheck,
    Square,
    Trash2,
    Upload,
    Wand,
    X,
  } from '@lucide/svelte';
  import { api, fetchTaskText, taskFileUrl } from '../api';
  import { copyAntigravityContext, importScreenIntoTask, runCode, runPlan } from '../commands';
  import FrameGraphView from '../components/FrameGraphView.svelte';
  import SvgManagerView from '../components/SvgManagerView.svelte';
  import Button from '../components/ui/Button.svelte';
  import CodeViewer from '../components/ui/CodeViewer.svelte';
  import Dialog from '../components/ui/Dialog.svelte';
  import Input from '../components/ui/Input.svelte';
  import Select, { type SelectOption } from '../components/ui/Select.svelte';
  import Tabs from '../components/ui/Tabs.svelte';
  import Textarea from '../components/ui/Textarea.svelte';
  import {
    buildFeatureFrameTree,
    effectiveFrameRole,
    effectiveParentId,
    formatStructuredFrameTitle,
    rawFigmaFrameName,
    roleLabelVi,
  } from '../frameTree';
  import { chooseBrowserFiles, copyText, hasNativeDialogs, pickFiles } from '../native';
  import { dragdrop } from '../stores/dragdrop.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    AutoClusterResponse,
    DocCategory,
    ExecutionWave,
    FrameRole,
    RepoContextScanResponse,
    Screen,
    Task,
  } from '../types';
  import { cx, errMessage, formatKb, isImeComposing, screenSize } from '../utils';

  let { task }: { task: Task } = $props();

  type FlowStep = 1 | 2 | 3 | 4;
  type RightTab = 'frame' | 'docs';
  type DocTab = 'tlnv' | 'api' | 'prompt';
  type CodeTab = 'summary' | 'html' | 'css' | 'ir' | 'variants';

  const codeFiles: Record<CodeTab, string> = {
    summary: 'design-summary.md',
    html: 'raw.html',
    css: 'raw.css',
    ir: 'design-ir.json',
    variants: 'component-variants.json',
  };

  let step = $state<FlowStep>(1);
  let rightTab = $state<RightTab>('frame');
  let docTab = $state<DocTab>('tlnv');
  let codeOpen = $state(false);
  let codeTab = $state<CodeTab>('summary');
  let code = $state('');
  let showPathInput = $state(false);
  let pathValue = $state('');
  let htmlDragOver = $state(false);
  let uploading = $state(false);
  let copyingCtx = $state(false);
  let previewOpen = $state(false);
  let previewLoading = $state(false);
  let previewPrompt = $state('');
  let graphSelectedId = $state<string | null>(null);

  // Sequential frame draft form state (saved explicitly with "Lưu" or auto-saved on Back/Next)
  let draftScreenId = $state('');
  let draftSyncedStamp = $state('');
  let draftScreenName = $state('');
  let draftRoute = $state('');
  let draftStateLabel = $state('');
  let draftIsComp = $state(false);
  let draftComponentName = $state('');
  let draftDisplayCondition = $state('');
  let draftNotes = $state('');
  let savingFrame = $state(false);
  let sessionSavedIds = $state<Record<string, boolean>>({});
  let carryScreenMeta = $state(true);
  let lastSavedScreenMeta = $state<{ screenName: string; routeHint: string } | null>(null);
  let autoCarriedFromPrev = $state(false);
  let screenNameInputEl = $state<HTMLInputElement | null>(null);

  // Inline Batch Assign state (assign current Screen Name + Route URL to multiple frames at once)
  let batchOpen = $state(false);
  let batchApplying = $state(false);
  let batchSelected = $state<Record<string, boolean>>({});
  let batchLastIdx = $state<number | null>(null);

  // Auto-cluster / Repo scan / Wave state
  let clustering = $state(false);
  let applyingCluster = $state(false);
  let clusterData = $state<AutoClusterResponse | null>(null);
  let scanningRepo = $state(false);
  let repoScan = $state<RepoContextScanResponse | null>(null);
  let applyingWave = $state(false);
  let lastTaskId = $state('');

  $effect(() => {
    if (task.id !== lastTaskId) {
      lastTaskId = task.id;
      step = 1;
      rightTab = 'frame';
      clusterData = null;
      repoScan = null;
      codeOpen = false;
      graphSelectedId = null;
      sessionSavedIds = {};
      lastSavedScreenMeta = null;
      autoCarriedFromPrev = false;
      batchOpen = false;
      batchSelected = {};
      batchLastIdx = null;
      draftScreenId = '';
      draftSyncedStamp = '';
    }
  });

  const screens = $derived(task.screens ?? []);
  const screen = $derived<Screen | null>(tasks.selectedScreen);
  const frameTree = $derived(buildFeatureFrameTree(screens));
  const primaryScreens = $derived(frameTree.screens.map((b) => b.screen));

  // Stable sequential index in screens[] so saving/grouping never jumps the user's cursor
  const curIdx = $derived.by(() => {
    if (!screen || screens.length === 0) return 0;
    const found = screens.findIndex((s) => s.id === screen.id);
    return found >= 0 ? found : 0;
  });
  const isFirstFrame = $derived(curIdx <= 0);
  const isLastFrame = $derived(screens.length > 0 && curIdx >= screens.length - 1);
  const curScreenRole = $derived<FrameRole>(screen ? effectiveFrameRole(screen) : 'screen');

  function isFrameAnnotated(s: Screen): boolean {
    if (sessionSavedIds[s.id]) return true;
    return Boolean(
      s.screenName?.trim() ||
        s.routeHint?.trim() ||
        s.stateLabel?.trim() ||
        s.componentName?.trim() ||
        s.notes?.trim() ||
        s.parentScreenId?.trim(),
    );
  }

  const annotatedCount = $derived(screens.filter((s) => isFrameAnnotated(s)).length);
  const currentAnnotated = $derived(screen ? isFrameAnnotated(screen) : false);
  const progressPct = $derived(
    screens.length > 0 ? Math.round(((curIdx + 1) / screens.length) * 100) : 0,
  );

  function extractStateHintFromRaw(rawName: string, screenName: string): string {
    const raw = rawName.trim();
    const sn = screenName.trim();
    if (!raw || !sn) return '';
    const lowRaw = raw.toLowerCase();
    const lowSn = sn.toLowerCase();
    if (lowRaw === lowSn) return '';
    if (lowRaw.startsWith(lowSn)) {
      const rest = raw.slice(sn.length).replace(/^[\s\-–—:|/]+/, '').trim();
      if (rest) return rest;
    }
    const parts = raw.split(/\s[-–—|:]\s/);
    if (parts.length >= 2) {
      const tail = parts.slice(1).join(' - ').trim();
      if (tail && tail.toLowerCase() !== lowSn) return tail;
    }
    return '';
  }

  // Sync local form draft whenever current screen or its updatedAt changes
  $effect(() => {
    if (!screen) {
      draftScreenId = '';
      draftSyncedStamp = '';
      autoCarriedFromPrev = false;
      return;
    }
    const stamp = `${screen.id}|${screen.updatedAt ?? ''}`;
    if (draftScreenId === screen.id && draftSyncedStamp === stamp) return;
    draftScreenId = screen.id;
    draftSyncedStamp = stamp;

    const hasOwnScreenName = Boolean(screen.screenName?.trim());
    const r = effectiveFrameRole(screen);
    draftIsComp = r === 'component' || r === 'shared-component';
    draftComponentName = screen.componentName ?? '';
    draftDisplayCondition = screen.displayCondition ?? '';
    draftNotes = screen.notes ?? '';

    if (hasOwnScreenName) {
      draftScreenName = screen.screenName ?? screen.name;
      const ownRoute = (screen.routeHint ?? '').trim();
      const matchedDef = definedScreens.find(
        (d) => d.key === draftScreenName.trim().toLowerCase(),
      );
      draftRoute = ownRoute || matchedDef?.routeHint || '';
      draftStateLabel = screen.stateLabel ?? '';
      autoCarriedFromPrev = false;
    } else if (carryScreenMeta && lastSavedScreenMeta && !isFrameAnnotated(screen)) {
      draftScreenName = lastSavedScreenMeta.screenName;
      draftRoute = lastSavedScreenMeta.routeHint;
      draftStateLabel =
        screen.stateLabel?.trim() ||
        extractStateHintFromRaw(rawFigmaFrameName(screen), lastSavedScreenMeta.screenName);
      autoCarriedFromPrev = true;
    } else {
      draftScreenName = rawFigmaFrameName(screen) || screen.name;
      draftRoute = screen.routeHint ?? '';
      draftStateLabel = screen.stateLabel ?? '';
      autoCarriedFromPrev = false;
    }
  });

  const isDirty = $derived.by(() => {
    if (!screen) return false;
    const origScreenName = screen.screenName?.trim() ? screen.screenName : screen.name;
    const origRole = effectiveFrameRole(screen);
    const origIsComp = origRole === 'component' || origRole === 'shared-component';
    return (
      autoCarriedFromPrev ||
      draftScreenName.trim() !== origScreenName.trim() ||
      draftRoute.trim() !== (screen.routeHint ?? '').trim() ||
      draftStateLabel.trim() !== (screen.stateLabel ?? '').trim() ||
      draftIsComp !== origIsComp ||
      draftComponentName.trim() !== (screen.componentName ?? '').trim() ||
      draftDisplayCondition.trim() !== (screen.displayCondition ?? '').trim() ||
      draftNotes !== (screen.notes ?? '')
    );
  });

  const graphSelectedScreen = $derived<Screen | null>(
    graphSelectedId ? (screens.find((s) => s.id === graphSelectedId) ?? null) : null,
  );

  interface DefinedScreenInfo {
    key: string;
    screenName: string;
    routeHint: string;
    rootId: string;
    count: number;
  }

  const definedScreens = $derived.by<DefinedScreenInfo[]>(() => {
    const map = new Map<string, DefinedScreenInfo>();
    for (const s of screens) {
      const sn = (s.screenName ?? '').trim();
      if (!sn) continue;
      const key = sn.toLowerCase();
      const existing = map.get(key);
      const r = (s.routeHint ?? '').trim();
      const isRoot = effectiveFrameRole(s) === 'screen';
      if (!existing) {
        map.set(key, { key, screenName: sn, routeHint: r, rootId: s.id, count: 1 });
      } else {
        existing.count += 1;
        if (!existing.routeHint && r) existing.routeHint = r;
        if (isRoot) existing.rootId = s.id;
      }
    }
    return [...map.values()];
  });

  const definedScreenNames = $derived(definedScreens.map((d) => d.screenName));
  const unassignedFramesCount = $derived(screens.filter((s) => !s.screenName?.trim()).length);
  const batchSelectedIds = $derived(screens.filter((s) => batchSelected[s.id]).map((s) => s.id));

  function applyScreenPreset(preset: DefinedScreenInfo): void {
    draftScreenName = preset.screenName;
    if (preset.routeHint) draftRoute = preset.routeHint;
    if (screen && !draftStateLabel.trim()) {
      const hint = extractStateHintFromRaw(rawFigmaFrameName(screen), preset.screenName);
      if (hint) draftStateLabel = hint;
    }
    autoCarriedFromPrev = false;
  }

  function onScreenNameInput(val: string): void {
    draftScreenName = val;
    autoCarriedFromPrev = false;
    const key = val.trim().toLowerCase();
    if (!key) return;
    const match = definedScreens.find((d) => d.key === key);
    if (match && match.routeHint) {
      draftRoute = match.routeHint;
    }
  }

  function startNewScreenOnCurrentFrame(): void {
    if (!screen) return;
    draftScreenName = rawFigmaFrameName(screen) || '';
    draftRoute = '';
    draftStateLabel = '';
    autoCarriedFromPrev = false;
    screenNameInputEl?.focus();
    screenNameInputEl?.select();
  }

  function toggleBatchPanel(): void {
    if (batchOpen) {
      batchOpen = false;
      return;
    }
    const initial: Record<string, boolean> = {};
    if (screen) initial[screen.id] = true;
    batchSelected = initial;
    batchLastIdx = curIdx;
    batchOpen = true;
  }

  function toggleBatchFrame(idx: number, shiftKey: boolean): void {
    const target = screens[idx];
    if (!target) return;
    const next = { ...batchSelected };
    if (shiftKey && batchLastIdx !== null) {
      const from = Math.min(batchLastIdx, idx);
      const to = Math.max(batchLastIdx, idx);
      const want = !batchSelected[target.id];
      for (let i = from; i <= to; i++) {
        next[screens[i].id] = want;
      }
    } else {
      next[target.id] = !next[target.id];
    }
    batchSelected = next;
    batchLastIdx = idx;
  }

  function selectBatchUnassigned(): void {
    const next: Record<string, boolean> = {};
    for (const s of screens) {
      if (!s.screenName?.trim() || s.id === screen?.id) next[s.id] = true;
    }
    batchSelected = next;
  }

  function selectBatchFromCurrentToEnd(): void {
    const next: Record<string, boolean> = {};
    for (let i = curIdx; i < screens.length; i++) {
      next[screens[i].id] = true;
    }
    batchSelected = next;
  }

  async function applyBatchScreenAssign(): Promise<void> {
    const sn = draftScreenName.trim();
    if (!sn) {
      toasts.error('Hãy nhập Tên màn hình trước khi gán hàng loạt.', { category: 'figma' });
      return;
    }
    const targetIds = batchSelectedIds;
    if (targetIds.length === 0 || batchApplying) return;
    batchApplying = true;
    try {
      const route = draftRoute.trim();
      const key = sn.toLowerCase();
      const existingRoot = screens.find(
        (s) =>
          (s.screenName ?? '').trim().toLowerCase() === key &&
          effectiveFrameRole(s) === 'screen',
      );
      const targetScreens = screens.filter((s) => batchSelected[s.id]);
      const rootId = existingRoot?.id ?? targetScreens[0]?.id ?? '';

      const updates = targetScreens.map((s) => {
        const isRoot = s.id === rootId;
        const role: FrameRole = isRoot ? 'screen' : 'state';
        const parentId = isRoot ? '' : rootId;
        const existingState = (s.stateLabel ?? '').trim();
        let stateLbl = existingState;
        if (!stateLbl) {
          stateLbl = extractStateHintFromRaw(rawFigmaFrameName(s), sn) || (isRoot ? 'Mặc định' : '');
        }
        const nextTitle = formatStructuredFrameTitle({
          ...s,
          screenName: sn,
          stateLabel: stateLbl,
          frameRole: role,
        });
        return {
          id: s.id,
          screenName: sn,
          routeHint: route,
          stateLabel: stateLbl,
          frameRole: role,
          parentScreenId: parentId,
          stateOfScreenId: parentId,
          name: nextTitle,
          included: true,
        };
      });

      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/organize-frames`, {
        method: 'POST',
        body: { updates },
      });
      if (res.task) tasks.upsert(res.task);

      const savedCopy = { ...sessionSavedIds };
      for (const sid of targetIds) savedCopy[sid] = true;
      sessionSavedIds = savedCopy;
      lastSavedScreenMeta = { screenName: sn, routeHint: route };
      autoCarriedFromPrev = false;
      batchOpen = false;
      batchSelected = {};

      toasts.success(`Đã gán "${sn}"${route ? ` (${route})` : ''} cho ${targetIds.length} frame.`, {
        category: 'figma',
      });

      // Jump straight to the next unassigned frame so user immediately works on the next screen
      const updatedScreens = res.task?.screens ?? screens;
      const nextTodo = updatedScreens.find((s) => !s.screenName?.trim());
      if (nextTodo) tasks.selectScreen(nextTodo.id);
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Gán nhiều frame' });
    } finally {
      batchApplying = false;
    }
  }

  // Single-line dropdown listing all frames in sequential order
  const frameSelectOptions = $derived<SelectOption[]>(
    screens.map((s, idx) => {
      const done = isFrameAnnotated(s);
      const title = s.screenName?.trim() || s.name;
      const state = s.stateLabel?.trim();
      const prefix = done ? `${idx + 1}. ✓ ` : `${idx + 1}. `;
      return {
        value: s.id,
        label: `${prefix}${title}`,
        hint: state || roleLabelVi(effectiveFrameRole(s)),
      };
    }),
  );

  const totalAssets = $derived(screens.reduce((acc, s) => acc + (s.assets?.length ?? 0), 0));
  const totalExportedAssets = $derived(screens.reduce((acc, s) => acc + (s.exportedAssets?.length ?? 0), 0));
  const screenExported = $derived(screen?.exportedAssets ?? []);
  const running = $derived(task.status === 'running');
  const selectedShared = $derived<string[]>(task.selectedSharedComponents ?? []);

  const tlnvFiles = $derived(task.tlnvFiles ?? []);
  const apiFiles = $derived(task.apiFiles ?? []);
  const totalDocs = $derived(tlnvFiles.length + apiFiles.length);
  const activeDocCategory = $derived<DocCategory>(docTab === 'api' ? 'api' : 'tlnv');
  const activeDocFiles = $derived(docTab === 'api' ? apiFiles : tlnvFiles);
  const dropHighlighted = $derived(htmlDragOver || (docTab !== 'prompt' && dragdrop.hover === activeDocCategory));

  const hasRepoPath = $derived(Boolean((task.repoPath || ui.appInfo.defaultRepoPath)?.trim()));
  const needsClustering = $derived(screens.length >= 6 && primaryScreens.length === screens.length);
  const missingRoutesCount = $derived(primaryScreens.filter((s) => !s.routeHint?.trim()).length);
  const hasDocsOrPrompt = $derived(
    totalDocs > 0 || Boolean(task.tlnvNote?.trim() || task.apiNote?.trim() || task.extraPrompt?.trim()),
  );

  const blockers = $derived.by<{ id: string; title: string; actionLabel?: string; action?: () => void }[]>(() => {
    const out: { id: string; title: string; actionLabel?: string; action?: () => void }[] = [];
    if (screens.length === 0) {
      out.push({ id: 'no-screens', title: 'Chưa có màn hình Figma nào', actionLabel: 'Import', action: importScreenIntoTask });
    }
    if (needsClustering) {
      out.push({ id: 'cluster', title: `${screens.length} frame đang để rời, nên gom theo màn hình`, actionLabel: 'Tự gom', action: () => void runAutoCluster() });
    }
    if (totalAssets > 0 && totalExportedAssets === 0) {
      out.push({ id: 'svg', title: `Có ${totalAssets} SVG/Assets chưa xuất vào Repo`, actionLabel: 'Quản lý SVG', action: () => (step = 3) });
    }
    if (!hasRepoPath) {
      out.push({ id: 'repo', title: 'Chưa chọn thư mục Repo đích', actionLabel: 'Cài đặt', action: () => ui.openSettings('workspace') });
    }
    return out;
  });

  const readinessPct = $derived.by(() => {
    let score = 0;
    if (screens.length > 0) score += 25;
    if (screens.length > 0 && !needsClustering) score += 20;
    if (totalAssets === 0 || totalExportedAssets > 0) score += 20;
    if (hasRepoPath) score += 15;
    if (primaryScreens.length > 0 && missingRoutesCount === 0) score += 10;
    if (hasDocsOrPrompt) score += 10;
    return Math.min(100, score);
  });

  const computedWaves = $derived.by<ExecutionWave[]>(() => {
    if (clusterData?.waves && clusterData.waves.length > 0) return clusterData.waves;
    const sharedIds = frameTree.sharedComponents.flatMap((sc) => [
      sc.component.id,
      ...sc.variants.map((v) => v.id),
    ]);
    const out: ExecutionWave[] = [];
    let curPrimaries: string[] = [];
    let curNames: string[] = [];
    let curScreenIds: string[] = [];
    for (const br of frameTree.screens) {
      const groupIds = br.allIds;
      if (curPrimaries.length > 0 && (curPrimaries.length >= 2 || curScreenIds.length + groupIds.length > 10)) {
        const waveIds = [...new Set([...curScreenIds, ...sharedIds])];
        out.push({
          waveIndex: out.length + 1,
          title: `Đợt ${out.length + 1}: ${curNames.join(' + ')}`,
          primaryIds: curPrimaries,
          screenIds: waveIds,
          screenCount: waveIds.length,
        });
        curPrimaries = [];
        curNames = [];
        curScreenIds = [];
      }
      curPrimaries.push(br.screen.id);
      curNames.push(br.screen.name);
      curScreenIds.push(...groupIds);
    }
    if (curPrimaries.length > 0) {
      const waveIds = [...new Set([...curScreenIds, ...sharedIds])];
      out.push({
        waveIndex: out.length + 1,
        title: `Đợt ${out.length + 1}: ${curNames.join(' + ')}`,
        primaryIds: curPrimaries,
        screenIds: waveIds,
        screenCount: waveIds.length,
      });
    }
    return out;
  });

  const refUrl = $derived(
    screen?.hasReferencePng
      ? taskFileUrl(task.id, `screens/${screen.id}/reference.png`, screen.updatedAt || task.updatedAt)
      : '',
  );

  function thumbUrl(s: Screen): string {
    return s.hasReferencePng
      ? taskFileUrl(task.id, `screens/${s.id}/reference.png`, s.updatedAt || task.updatedAt)
      : '';
  }

  async function saveCurrentFrame(showToast = true): Promise<boolean> {
    if (!screen || savingFrame) return false;
    savingFrame = true;
    try {
      const sn = draftScreenName.trim();
      const route = draftRoute.trim();
      const stateLbl = draftStateLabel.trim();
      const compName = draftComponentName.trim();
      const dispCond = draftDisplayCondition.trim();
      const notes = draftNotes;

      let nextParentId = '';
      let nextRole: FrameRole = draftIsComp ? 'shared-component' : 'screen';

      if (sn) {
        const matchRoot = screens.find(
          (other) =>
            other.id !== screen.id &&
            (other.screenName ?? '').trim().toLowerCase() === sn.toLowerCase() &&
            effectiveFrameRole(other) === 'screen',
        );
        if (matchRoot) {
          nextParentId = matchRoot.id;
          nextRole = draftIsComp ? 'component' : 'state';
        }
      }

      if (!nextParentId) {
        const existingPid = effectiveParentId(screen);
        if (existingPid && existingPid !== screen.id) {
          const parentObj = screens.find((other) => other.id === existingPid);
          const parentSn = (parentObj?.screenName ?? '').trim().toLowerCase();
          if (parentObj && (!sn || (parentSn && parentSn === sn.toLowerCase()))) {
            nextParentId = existingPid;
            nextRole = draftIsComp ? 'component' : 'state';
          }
        }
      }

      const nextName = formatStructuredFrameTitle({
        ...screen,
        screenName: sn,
        stateLabel: stateLbl,
        componentName: compName,
        frameRole: nextRole,
      });

      const currentUpdate = {
        id: screen.id,
        screenName: sn,
        routeHint: route,
        stateLabel: stateLbl,
        componentName: draftIsComp ? compName : '',
        displayCondition: draftIsComp ? dispCond : '',
        notes,
        frameRole: nextRole,
        parentScreenId: nextParentId,
        stateOfScreenId: nextParentId,
        name: nextName,
        included: true,
      };

      // Sync shared Route URL across all sibling frames of the same Screen in 1 atomic call
      const siblingRouteUpdates =
        sn && route
          ? screens
              .filter(
                (other) =>
                  other.id !== screen.id &&
                  (other.screenName ?? '').trim().toLowerCase() === sn.toLowerCase() &&
                  (other.routeHint ?? '').trim() !== route,
              )
              .map((other) => ({ id: other.id, routeHint: route }))
          : [];

      if (siblingRouteUpdates.length > 0) {
        const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/organize-frames`, {
          method: 'POST',
          body: { updates: [currentUpdate, ...siblingRouteUpdates] },
        });
        if (res.task) tasks.upsert(res.task);
      } else {
        await tasks.saveScreenPatch(screen.id, {
          screenName: sn,
          routeHint: route,
          stateLabel: stateLbl,
          componentName: draftIsComp ? compName : '',
          displayCondition: draftIsComp ? dispCond : '',
          notes,
          frameRole: nextRole,
          parentScreenId: nextParentId,
          stateOfScreenId: nextParentId,
          name: nextName,
          included: true,
        });
      }

      sessionSavedIds = { ...sessionSavedIds, [screen.id]: true };
      autoCarriedFromPrev = false;
      if (sn) {
        lastSavedScreenMeta = { screenName: sn, routeHint: route };
      }
      if (showToast) {
        const syncNote =
          siblingRouteUpdates.length > 0 ? ` (đồng bộ Route cho ${siblingRouteUpdates.length + 1} frame)` : '';
        toasts.success(`Đã lưu Frame ${curIdx + 1}/${screens.length}${syncNote}`, { category: 'figma' });
      }
      return true;
    } finally {
      savingFrame = false;
    }
  }

  async function goToFrame(targetId: string): Promise<void> {
    if (!screen || targetId === screen.id || savingFrame) return;
    if (isDirty) await saveCurrentFrame(false);
    tasks.selectScreen(targetId);
  }

  async function goPrevFrame(): Promise<void> {
    if (isFirstFrame || screens.length === 0 || savingFrame) return;
    if (isDirty) await saveCurrentFrame(false);
    tasks.selectScreen(screens[curIdx - 1].id);
  }

  async function goNextFrame(): Promise<void> {
    if (isLastFrame || screens.length === 0 || savingFrame) return;
    if (isDirty) await saveCurrentFrame(false);
    tasks.selectScreen(screens[curIdx + 1].id);
  }

  async function finishToDiagram(): Promise<void> {
    if (savingFrame) return;
    if (screen && (isDirty || !currentAnnotated)) {
      await saveCurrentFrame(false);
    }
    step = 2;
  }

  function jumpToScreen(screenId: string): void {
    tasks.selectScreen(screenId);
    rightTab = 'frame';
    step = 1;
  }

  function openGraphFrameZoom(frameId: string): void {
    const target = screens.find((s) => s.id === frameId);
    if (!target) return;
    const url = thumbUrl(target);
    if (url) ui.openLightbox(url);
  }

  async function renameScreenGroup(oldName: string, newName: string): Promise<void> {
    const oldKey = oldName.trim().toLowerCase();
    const next = newName.trim();
    if (!oldKey || !next || oldKey === next.toLowerCase()) return;
    const targets = screens.filter((s) => (s.screenName ?? '').trim().toLowerCase() === oldKey);
    if (targets.length === 0) return;
    for (const s of targets) {
      const updatedTitle = formatStructuredFrameTitle({ ...s, screenName: next });
      await tasks.saveScreenPatch(s.id, { screenName: next, name: updatedTitle });
    }
    toasts.success(`Đã đổi tên màn hình "${oldName}" → "${next}" (${targets.length} frame).`, {
      category: 'figma',
    });
  }

  async function clearScreenGroupByName(screenName: string): Promise<void> {
    const key = screenName.trim().toLowerCase();
    if (!key) return;
    const targets = screens.filter((s) => (s.screenName ?? '').trim().toLowerCase() === key);
    if (targets.length === 0) return;
    if (targets.length > 1) {
      const ok = await ui.confirm({
        title: `Gỡ nhóm màn hình "${screenName}"?`,
        message: `Tên màn hình và Route của ${targets.length} frame thuộc nhóm này sẽ được xoá về trạng thái chưa gán (không xoá ảnh/frame).`,
        confirmLabel: 'Gỡ nhóm',
        danger: true,
      });
      if (!ok) return;
    }
    try {
      const updates = targets.map((s) => ({
        id: s.id,
        screenName: '',
        routeHint: '',
        frameRole: 'screen' as FrameRole,
        parentScreenId: '',
        stateOfScreenId: '',
        name: rawFigmaFrameName(s) || s.name,
      }));
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/organize-frames`, {
        method: 'POST',
        body: { updates },
      });
      if (res.task) tasks.upsert(res.task);
      const nextSaved = { ...sessionSavedIds };
      for (const s of targets) delete nextSaved[s.id];
      sessionSavedIds = nextSaved;
      if (lastSavedScreenMeta?.screenName.trim().toLowerCase() === key) {
        lastSavedScreenMeta = null;
      }
      if (draftScreenName.trim().toLowerCase() === key) {
        draftScreenName = screen ? rawFigmaFrameName(screen) || '' : '';
        draftRoute = '';
        autoCarriedFromPrev = false;
      }
      toasts.success(`Đã gỡ nhóm màn hình "${screenName}" (${targets.length} frame).`, {
        category: 'figma',
      });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Gỡ nhóm màn hình' });
    }
  }

  function clearSharedComps(): void {
    if (selectedShared.length === 0) return;
    void tasks.savePatch({ selectedSharedComponents: [] });
  }

  function sharedCompLabel(relPath: string): string {
    const found = repoScan?.sharedComponents?.find((sc) => sc.relPath === relPath);
    if (found?.name) return found.name;
    const base = relPath.split('/').pop() ?? relPath;
    return base.replace(/\.component\.ts$|\.ts$/i, '');
  }

  function onWindowKeydown(e: KeyboardEvent): void {
    if (step !== 1 || screens.length === 0 || ui.lightboxSrc || previewOpen) return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's' && rightTab === 'frame') {
      e.preventDefault();
      void saveCurrentFrame(true);
      return;
    }
    if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && rightTab === 'frame') {
      e.preventDefault();
      if (isLastFrame) {
        void finishToDiagram();
      } else {
        void (async () => {
          const ok = await saveCurrentFrame(false);
          if (ok && !isLastFrame) tasks.selectScreen(screens[curIdx + 1].id);
        })();
      }
      return;
    }
    const tag = (e.target as HTMLElement | null)?.tagName ?? '';
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
    if (e.key === 'ArrowLeft' && !isFirstFrame) {
      e.preventDefault();
      void goPrevFrame();
    } else if (e.key === 'ArrowRight' && !isLastFrame) {
      e.preventDefault();
      void goNextFrame();
    }
  }

  $effect(() => {
    if (!codeOpen || !screen) return;
    const scr = screen;
    const rel = codeFiles[codeTab];
    const taskId = task.id;
    void scr.updatedAt;
    let cancelled = false;
    code = '';
    fetchTaskText(taskId, `screens/${scr.id}/${rel}`)
      .then((txt) => {
        if (!cancelled) {
          const LIMIT = 40000;
          code =
            txt.length > LIMIT
              ? `${txt.slice(0, LIMIT)}\n\n/* ... Đã rút gọn hiển thị (${formatKb(txt.length)} tổng) ... */`
              : txt;
        }
      })
      .catch(() => {
        if (!cancelled) code = `// Chưa có file ${rel} cho màn hình này.`;
      });
    return () => {
      cancelled = true;
    };
  });

  async function runAutoCluster(): Promise<void> {
    if (screens.length < 2) return;
    clustering = true;
    try {
      clusterData = await api<AutoClusterResponse>(`/api/tasks/${task.id}/auto-cluster`, { method: 'POST' });
      toasts.success(
        `Phân tích xong: ${clusterData.totalScreens} frame → gợi ý ${clusterData.clusterCount} cụm (${clusterData.suggestedVariantCount} trạng thái phụ).`,
        { category: 'figma' },
      );
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Tự gom nhóm Figma' });
    } finally {
      clustering = false;
    }
  }

  async function applyAutoCluster(): Promise<void> {
    if (!clusterData || applyingCluster) return;
    applyingCluster = true;
    try {
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/apply-cluster`, {
        method: 'POST',
        body: { assignments: clusterData.assignments },
      });
      if (res.task) tasks.upsert(res.task);
      toasts.success(`Đã gom ${clusterData.totalScreens} frame thành ${clusterData.clusterCount} màn hình.`, {
        category: 'figma',
      });
      clusterData = null;
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Áp dụng gom nhóm' });
    } finally {
      applyingCluster = false;
    }
  }

  async function scanRepo(): Promise<void> {
    if (!hasRepoPath) {
      ui.openSettings('workspace');
      return;
    }
    scanningRepo = true;
    try {
      repoScan = await api<RepoContextScanResponse>(`/api/tasks/${task.id}/scan-repo`, { method: 'POST' });
      if (repoScan.ok) {
        toasts.success(`Đã quét Repo (${repoScan.framework ?? 'Web'} · ${repoScan.sharedComponents?.length ?? 0} shared components).`, {
          category: 'system',
        });
      }
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system', title: 'Quét kiến trúc Repo' });
    } finally {
      scanningRepo = false;
    }
  }

  function toggleSharedComp(relPath: string): void {
    const exists = selectedShared.includes(relPath);
    const next = exists ? selectedShared.filter((x) => x !== relPath) : [...selectedShared, relPath];
    void tasks.savePatch({ selectedSharedComponents: next });
  }

  async function activateWave(screenIds: string[], waveLabel: string, includeAll = false): Promise<void> {
    applyingWave = true;
    try {
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/apply-wave`, {
        method: 'POST',
        body: { screenIds, waveLabel, includeAll },
      });
      if (res.task) tasks.upsert(res.task);
      toasts.success(includeAll ? 'Đã chọn toàn bộ màn hình.' : `Đã chọn ${waveLabel}.`, {
        category: 'antigravity',
      });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'antigravity', title: 'Chia đợt code' });
    } finally {
      applyingWave = false;
    }
  }

  async function handleCopyContext(): Promise<void> {
    if (copyingCtx) return;
    copyingCtx = true;
    try {
      await copyAntigravityContext('accept-edits');
    } finally {
      copyingCtx = false;
    }
  }

  async function openContextPreview(): Promise<void> {
    previewOpen = true;
    previewLoading = true;
    previewPrompt = '';
    try {
      const res = await api<{ ok: boolean; prompt: string }>(`/api/tasks/${task.id}/agent-preview-prompt`, {
        method: 'POST',
        body: { mode: 'accept-edits', followupPrompt: '', resetConversation: true },
      });
      previewPrompt = res.prompt;
    } catch (err) {
      previewPrompt = `// Không thể dựng Context: ${errMessage(err)}`;
    } finally {
      previewLoading = false;
    }
  }

  async function copyPreviewPrompt(): Promise<void> {
    if (!previewPrompt) return;
    await copyText(previewPrompt);
    toasts.success('Đã copy trọn bộ Context cho Antigravity.', {
      category: 'antigravity',
      title: 'Antigravity Context',
    });
  }

  async function chooseDocs(): Promise<void> {
    const category = activeDocCategory;
    const isTlnv = category === 'tlnv';
    uploading = true;
    try {
      if (hasNativeDialogs) {
        const paths = await pickFiles({
          multiple: true,
          filters: isTlnv
            ? [{ name: 'Tài liệu đặc tả (.md, .docx, .txt)', extensions: ['md', 'markdown', 'docx', 'txt'] }]
            : [{ name: 'API Spec (.json, .yaml, .yml, .md, .txt)', extensions: ['json', 'yaml', 'yml', 'md', 'txt'] }],
        });
        if (paths.length > 0) await tasks.addLocalDocPaths(category, paths);
      } else {
        const chosen = await chooseBrowserFiles(
          isTlnv ? '.md,.markdown,.docx,.txt,text/markdown' : '.json,.yaml,.yml,.md,.txt',
          true,
        );
        await tasks.uploadDocFiles(category, chosen);
      }
    } finally {
      uploading = false;
    }
  }

  async function attachPath(): Promise<void> {
    const ok = await tasks.addLocalDocPaths(activeDocCategory, [pathValue]);
    if (ok) {
      pathValue = '';
      showPathInput = false;
    }
  }

  function askAiAboutScreen(): void {
    if (!screen) return;
    const role = roleLabelVi(effectiveFrameRole(screen));
    const size = screenSize(screen);
    const assetNames = (screen.assets ?? []).slice(0, 12).map((a) => a.fileName);
    const lines: string[] = [
      `Mình đang xem màn hình Figma "${screen.name}" trong Feature "${task.title}":`,
      `- Vai trò frame: ${role}${size ? ` (${size})` : ''}`,
    ];
    if (screen.routeHint?.trim()) lines.push(`- Route / vị trí dự kiến: ${screen.routeHint.trim()}`);
    if (screen.componentName?.trim()) lines.push(`- Component: ${screen.componentName.trim()}`);
    if (screen.displayCondition?.trim()) lines.push(`- Điều kiện hiển thị: ${screen.displayCondition.trim()}`);
    if (screen.notes?.trim()) lines.push(`- Ghi chú thiết kế: ${screen.notes.trim()}`);
    if (assetNames.length > 0) {
      const more = (screen.assets?.length ?? 0) > assetNames.length ? ` (+${(screen.assets?.length ?? 0) - assetNames.length} tệp)` : '';
      lines.push(`- Assets (${screen.assets?.length ?? 0}): ${assetNames.join(', ')}${more}`);
    }
    if (task.targetFeatureDir?.trim()) lines.push(`- Thư mục code đích: ${task.targetFeatureDir.trim()}`);
    lines.push('', 'Hãy hỗ trợ mình phân tích cấu trúc component, trạng thái và lưu ý khi triển khai màn hình này.');
    ui.sendToAgentChat({
      contextLabel: `Figma · ${screen.name}`,
      sourceTab: 'inputs',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

  function onDrop(e: DragEvent): void {
    e.preventDefault();
    htmlDragOver = false;
    const dropped = Array.from(e.dataTransfer?.files ?? []);
    if (dropped.length > 0) void tasks.uploadDocFiles(activeDocCategory, dropped);
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<div class="flex min-h-0 flex-col bg-bg @min-[960px]:h-full">
  <!-- Clean 3-Step Top Flow Bar -->
  <div class="flex h-11 shrink-0 items-center justify-between gap-3 border-b border-line px-4">
    <nav aria-label="Quy trình Figma → Code" class="flex min-w-0 items-center gap-1 overflow-x-auto">
      {#each [
        { id: 1 as FlowStep, label: '1. Gán thông tin', badge: '' },
        { id: 2 as FlowStep, label: '2. Sơ đồ Graph', badge: '' },
        { id: 3 as FlowStep, label: '3. Quản lý SVG', badge: totalAssets > 0 ? String(totalAssets) : '' },
        { id: 4 as FlowStep, label: '4. AI Code', badge: '' },
      ] as item, idx (item.id)}
        {#if idx > 0}
          <ChevronRight size={12} class="shrink-0 text-muted/45" aria-hidden="true" />
        {/if}
        <button
          type="button"
          onclick={() => (step = item.id)}
          aria-current={step === item.id ? 'step' : undefined}
          class={cx(
            'inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors',
            step === item.id
              ? 'bg-fg-strong text-bg'
              : 'text-muted hover:bg-surface-2 hover:text-fg-strong',
          )}
        >
          {item.label}
          {#if item.badge}
            <span
              class={cx(
                'rounded-[3px] px-1 font-mono text-[10px] tabular-nums',
                step === item.id ? 'bg-bg/20 text-bg' : 'border border-line bg-bg text-muted',
              )}
            >
              {item.badge}
            </span>
          {/if}
        </button>
      {/each}
    </nav>

    <div class="flex shrink-0 items-center gap-1.5">
      <Button size="xs" variant="soft" icon={FileJson} onclick={importScreenIntoTask}>
        + Thêm Figma
      </Button>
    </div>
  </div>

  <!-- ===================================================================== -->
  <!-- STEP 1: SEQUENTIAL FRAME ANNOTATION (Frame 1 -> N with Save & Arrows) -->
  <!-- ===================================================================== -->
  {#if step === 1}
    {#if screens.length === 0}
      <div class="flex flex-1 flex-col items-center justify-center gap-3.5 p-8 text-center">
        <MonitorSmartphone size={28} strokeWidth={1.5} class="text-muted" aria-hidden="true" />
        <div class="max-w-md space-y-1">
          <p class="text-[14px] font-medium text-fg-strong">Chưa có màn hình Figma nào</p>
          <p class="text-[12px] leading-relaxed text-muted">
            Chọn các Frame trên <strong class="font-medium text-fg">Figma Desktop</strong> rồi gửi sang từ Plugin Kounter, hoặc import tệp <code class="font-mono text-fg">.json</code>.
          </p>
        </div>
        <Button size="sm" variant="primary" icon={FileJson} onclick={importScreenIntoTask}>
          Import màn hình Figma (.json)
        </Button>
      </div>
    {:else}
      <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[860px]:grid-cols-[minmax(0,1.45fr)_minmax(350px,0.85fr)] @min-[860px]:divide-x @min-[860px]:divide-y-0">
        <!-- LEFT: Clean Full-Height Sequential Frame Preview -->
        <section class="flex min-h-0 flex-col overflow-hidden bg-bg">
          <!-- Single 1-Line Frame Selector + Quick Arrows -->
          <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-3.5">
            <div class="flex min-w-0 flex-1 items-center gap-2">
              <span class="shrink-0 font-mono text-[11px] font-medium tabular-nums text-fg-strong">
                Frame {curIdx + 1}/{screens.length}
              </span>

              <Select
                inputSize="sm"
                class="min-w-[160px] max-w-[340px] flex-1"
                minMenuWidth={280}
                ariaLabel="Chọn nhanh Frame"
                options={frameSelectOptions}
                value={screen?.id ?? ''}
                onvaluechange={(id) => void goToFrame(id)}
              />
            </div>

            <div class="flex shrink-0 items-center gap-1.5">
              {#if screen}
                <span class="hidden font-mono text-[10.5px] text-muted @min-[1000px]:inline">{screenSize(screen)}</span>
                <Button
                  size="xs"
                  variant="outline"
                  icon={MessageSquare}
                  title="Đưa ngữ cảnh màn hình Figma này sang Antigravity Chat"
                  onclick={askAiAboutScreen}
                >
                  Hỏi AI
                </Button>
              {/if}
              {#if screens.length > 1}
                <div class="inline-flex items-center gap-0.5">
                  <button
                    type="button"
                    disabled={isFirstFrame || savingFrame}
                    aria-label="Frame trước"
                    title="Frame trước (←)"
                    onclick={() => void goPrevFrame()}
                    class="flex size-7 items-center justify-center rounded-md border border-line bg-bg text-fg transition-colors hover:border-line-strong hover:bg-surface-2 disabled:opacity-35"
                  >
                    <ChevronLeft size={14} />
                  </button>
                  <button
                    type="button"
                    disabled={isLastFrame || savingFrame}
                    aria-label="Frame tiếp theo"
                    title="Frame tiếp theo (→)"
                    onclick={() => void goNextFrame()}
                    class="flex size-7 items-center justify-center rounded-md border border-line bg-bg text-fg transition-colors hover:border-line-strong hover:bg-surface-2 disabled:opacity-35"
                  >
                    <ChevronRight size={14} />
                  </button>
                </div>
              {/if}
            </div>
          </div>

          <!-- Pure Unobstructed Image Canvas (Click -> Fullscreen Fit) -->
          {#if screen}
            <div class="group relative flex min-h-[280px] flex-1 items-center justify-center overflow-hidden bg-surface/20 p-4">
              {#if refUrl}
                <button
                  type="button"
                  onclick={() => ui.openLightbox(refUrl)}
                  class="flex size-full cursor-zoom-in items-center justify-center"
                  title="Bấm vào ảnh để phóng to vừa màn hình"
                >
                  <img src={refUrl} alt={screen.name} class="max-h-full max-w-full rounded-[4px] object-contain" />
                </button>
              {:else}
                <div class="flex flex-col items-center gap-2 text-[12px] text-muted">
                  <ImageOff size={20} /> Chưa có ảnh reference.png
                </div>
              {/if}

              <!-- Delete Frame Button -->
              <button
                type="button"
                onclick={() => tasks.deleteScreen(screen)}
                title="Xóa frame này"
                aria-label="Xóa frame"
                class="absolute top-2.5 right-2.5 flex size-7 items-center justify-center rounded-md border border-line bg-bg/95 text-muted opacity-70 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 hover:border-danger/50 hover:text-danger focus-visible:opacity-100"
              >
                <Trash2 size={12} aria-hidden="true" />
              </button>
            </div>

            <!-- Quiet Collapsed Assets & IR Footer Strip -->
            <div class="shrink-0 border-t border-line bg-bg">
              <div class="flex h-8.5 items-center justify-between gap-2 px-3.5">
                <button
                  type="button"
                  onclick={() => (codeOpen = !codeOpen)}
                  class={cx(
                    'inline-flex items-center gap-1 text-[11px] font-medium transition-colors',
                    codeOpen ? 'text-fg-strong' : 'text-muted hover:text-fg-strong',
                  )}
                >
                  <ChevronRight size={12} class={cx('transition-transform', codeOpen && 'rotate-90')} />
                  <CodeXml size={11.5} aria-hidden="true" />
                  Assets ({screen.assets?.length ?? 0}) &amp; Mã IR
                </button>

                {#if (screen.assets?.length ?? 0) > 0}
                  <button
                    type="button"
                    onclick={() => (step = 3)}
                    class={cx(
                      'inline-flex h-6 items-center gap-1 rounded-[4px] border px-2 text-[10.5px] font-medium transition-colors',
                      screenExported.length > 0
                        ? 'border-success/40 bg-success-soft text-success'
                        : 'border-line bg-surface text-fg hover:border-line-strong',
                    )}
                  >
                    <Download size={10.5} />
                    {screenExported.length > 0 ? `Đã xuất ${screenExported.length}` : 'Quản lý SVG'}
                  </button>
                {/if}
              </div>

              {#if codeOpen}
                <div class="flex flex-col gap-2 border-t border-line bg-surface/40 p-3">
                  {#if (screen.assets?.length ?? 0) > 0}
                    <div class="flex gap-1.5 overflow-x-auto pb-0.5">
                      {#each screen.assets ?? [] as a (a.fileName)}
                        {@const url = taskFileUrl(task.id, `screens/${screen.id}/assets/${a.fileName}`, screen.updatedAt)}
                        <button
                          type="button"
                          onclick={() => ui.openLightbox(url)}
                          title={a.fileName}
                          class="flex size-11 shrink-0 items-center justify-center rounded-[4px] border border-line bg-bg p-1 transition-colors hover:border-line-strong"
                        >
                          <img src={url} alt={a.fileName} loading="lazy" class="max-h-full max-w-full object-contain" />
                        </button>
                      {/each}
                    </div>
                  {/if}
                  <Tabs
                    variant="pill"
                    ariaLabel="Mã Figma"
                    class="self-start"
                    value={codeTab}
                    onchange={(id) => (codeTab = id)}
                    items={[
                      { id: 'summary', label: 'design-summary.md' },
                      { id: 'html', label: 'raw.html' },
                      { id: 'css', label: 'raw.css' },
                      { id: 'ir', label: 'design-ir.json' },
                      { id: 'variants', label: 'variants.json' },
                    ]}
                  />
                  <CodeViewer class="h-[180px]" title={codeFiles[codeTab]} content={code} />
                </div>
              {/if}
            </div>
          {/if}
        </section>

        <!-- RIGHT: Sequential Frame Metadata Panel + Docs/Prompt Tab -->
        <section class="flex min-h-0 flex-col overflow-hidden bg-bg">
          <!-- Right Panel Top Switcher -->
          <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-3.5">
            <Tabs
              variant="pill"
              ariaLabel="Chế độ thanh bên phải"
              value={rightTab}
              onchange={(id) => (rightTab = id)}
              items={[
                { id: 'frame', label: 'Gán Frame', badge: `${annotatedCount}/${screens.length}` },
                { id: 'docs', label: 'Tài liệu & Prompt', badge: totalDocs || '' },
              ]}
            />
            {#if rightTab === 'frame' && screens.length >= 3}
              <Button size="xs" variant="ghost" icon={Wand} loading={clustering} onclick={runAutoCluster}>
                Tự gom nhóm
              </Button>
            {/if}
          </div>

          {#if rightTab === 'frame' && screen}
            <!-- Progress Bar + Save Status Strip -->
            <div class="shrink-0 border-b border-line bg-bg px-4 py-2.5">
              <div class="flex items-center justify-between gap-2 text-[11.5px]">
                <span class="font-medium text-fg-strong">
                  Frame {curIdx + 1} / {screens.length}
                </span>
                {#if isDirty}
                  <span class="text-[11px] font-medium text-warning">● Chưa lưu</span>
                {:else if currentAnnotated}
                  <span class="inline-flex items-center gap-1 text-[11px] font-medium text-success">
                    <Check size={11.5} aria-hidden="true" /> Đã lưu
                  </span>
                {:else}
                  <span class="text-[11px] text-muted">Chưa gán thông tin</span>
                {/if}
              </div>
              <div class="mt-2 h-1 w-full overflow-hidden rounded-full bg-surface-2">
                <div
                  class="h-full rounded-full bg-fg-strong transition-[width] duration-200"
                  style={`width: ${progressPct}%;`}
                ></div>
              </div>
            </div>

            <!-- Scrollable Frame Info Form -->
            <div class="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
              {#if clusterData}
                <div class="flex flex-col gap-2 rounded-md border border-line-strong bg-surface p-2.5 text-[11px]">
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-medium text-fg-strong">
                      Gợi ý: {clusterData.totalScreens} frame → {clusterData.clusterCount} màn
                    </span>
                    <div class="flex items-center gap-1">
                      <Button size="xs" variant="primary" icon={Check} loading={applyingCluster} onclick={applyAutoCluster}>
                        Áp dụng
                      </Button>
                      <button
                        type="button"
                        aria-label="Đóng gợi ý"
                        onclick={() => (clusterData = null)}
                        class="p-1 text-muted hover:text-fg-strong"
                      >
                        <X size={12} />
                      </button>
                    </div>
                  </div>
                  <div class="max-h-[110px] space-y-1 overflow-y-auto text-muted">
                    {#each clusterData.clusters as c, ci (c.primaryId)}
                      <div class="truncate">
                        <span class="font-mono text-fg">{ci + 1}. {c.primaryName}</span>
                        <span class="ml-1 text-[10px]">({c.totalScreens} frame)</span>
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}

              <div class="flex flex-col gap-1.5">
                <div class="flex items-center justify-between gap-2">
                  <label for="frame-screen-name" class="label">Tên màn hình</label>
                  <div class="flex items-center gap-2">
                    {#if autoCarriedFromPrev}
                      <span class="font-mono text-[10px] text-success">Tự giữ từ frame trước</span>
                    {/if}
                    <button
                      type="button"
                      onclick={startNewScreenOnCurrentFrame}
                      title="Xóa màn tự điền để nhập một màn hình mới"
                      class="inline-flex items-center gap-0.5 text-[10.5px] font-medium text-muted hover:text-fg-strong"
                    >
                      <Plus size={10.5} aria-hidden="true" /> Màn mới
                    </button>
                  </div>
                </div>
                <input
                  bind:this={screenNameInputEl}
                  id="frame-screen-name"
                  type="text"
                  list="kounter-defined-screen-names"
                  value={draftScreenName}
                  oninput={(e) => onScreenNameInput(e.currentTarget.value)}
                  placeholder="VD: Tương tác bài viết"
                  class="ctl h-8 px-2.5 text-[12px]"
                />
                <datalist id="kounter-defined-screen-names">
                  {#each definedScreenNames as sn (sn)}
                    <option value={sn}></option>
                  {/each}
                </datalist>

                <!-- 1-Click Presets of Defined Screens (auto-fills BOTH Screen Name + Route URL, with × to remove mistyped group) -->
                {#if definedScreens.length > 0}
                  <div class="flex flex-wrap items-center gap-1 pt-0.5">
                    {#each definedScreens as ds (ds.key)}
                      {@const isActivePreset = draftScreenName.trim().toLowerCase() === ds.key}
                      <div
                        role="group"
                        class={cx(
                          'inline-flex max-w-[205px] items-center overflow-hidden rounded-[4px] border text-[10.5px] transition-colors',
                          isActivePreset
                            ? 'border-fg-strong bg-fg-strong text-bg'
                            : 'border-line bg-surface text-fg hover:border-line-strong',
                        )}
                      >
                        <button
                          type="button"
                          onclick={() => applyScreenPreset(ds)}
                          title={ds.routeHint ? `${ds.screenName} · ${ds.routeHint}` : ds.screenName}
                          class="inline-flex min-w-0 items-center gap-1 py-0.5 pr-1.5 pl-2"
                        >
                          <span class="truncate">{ds.screenName}</span>
                          <span class={cx('shrink-0 font-mono text-[9.5px]', isActivePreset ? 'opacity-80' : 'text-muted')}>
                            {ds.count}
                          </span>
                        </button>
                        <button
                          type="button"
                          onclick={() => void clearScreenGroupByName(ds.screenName)}
                          title={`Gỡ nhóm màn hình "${ds.screenName}"`}
                          aria-label={`Gỡ nhóm màn hình ${ds.screenName}`}
                          class={cx(
                            'flex h-full shrink-0 items-center justify-center border-l px-1 py-0.5 transition-colors',
                            isActivePreset
                              ? 'border-bg/20 text-bg/75 hover:bg-bg/15 hover:text-bg'
                              : 'border-line text-muted hover:bg-danger-soft hover:text-danger',
                          )}
                        >
                          <X size={9.5} aria-hidden="true" />
                        </button>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>

              <div class="flex flex-col gap-1">
                <div class="flex items-center justify-between gap-2">
                  <label for="frame-route-url" class="label">Route URL</label>
                  {#if screens.length > 1}
                    <button
                      type="button"
                      onclick={toggleBatchPanel}
                      class={cx(
                        'inline-flex items-center gap-1 rounded-[4px] border px-1.5 py-0.5 text-[10.5px] font-medium transition-colors',
                        batchOpen
                          ? 'border-fg-strong bg-fg-strong text-bg'
                          : 'border-line bg-surface text-fg hover:border-line-strong',
                      )}
                    >
                      <Layers size={10.5} aria-hidden="true" />
                      Gán nhiều frame
                    </button>
                  {/if}
                </div>
                <Input
                  id="frame-route-url"
                  inputSize="sm"
                  mono
                  bind:value={draftRoute}
                  placeholder="/oa/analytics (tự đồng bộ cả nhóm màn)"
                />
              </div>

              <!-- Inline Batch Assign Drawer: Apply current Screen + Route to N frames in 1 click -->
              {#if batchOpen}
                <div class="flex flex-col gap-2 rounded-[6px] border border-line-strong bg-surface/60 p-2.5 text-[11px]">
                  <div class="flex items-center justify-between gap-2">
                    <span class="truncate font-medium text-fg-strong">
                      Gán "{draftScreenName.trim() || 'chưa nhập tên'}" cho nhiều frame
                    </span>
                    <button
                      type="button"
                      aria-label="Đóng gán hàng loạt"
                      onclick={() => (batchOpen = false)}
                      class="rounded-[4px] p-0.5 text-muted hover:text-fg-strong"
                    >
                      <X size={12} />
                    </button>
                  </div>

                  <div class="flex flex-wrap items-center gap-1 text-[10px]">
                    <button
                      type="button"
                      onclick={selectBatchUnassigned}
                      class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-fg hover:border-line-strong"
                    >
                      Chưa gán ({unassignedFramesCount})
                    </button>
                    <button
                      type="button"
                      onclick={selectBatchFromCurrentToEnd}
                      class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-fg hover:border-line-strong"
                    >
                      Từ #{curIdx + 1} → #{screens.length}
                    </button>
                    <button
                      type="button"
                      onclick={() => (batchSelected = Object.fromEntries(screens.map((s) => [s.id, true])))}
                      class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-muted hover:text-fg-strong"
                    >
                      Tất cả
                    </button>
                    <button
                      type="button"
                      onclick={() => (batchSelected = {})}
                      class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-muted hover:text-fg-strong"
                    >
                      Bỏ chọn
                    </button>
                  </div>

                  <div class="max-h-[168px] divide-y divide-line overflow-y-auto rounded-[4px] border border-line bg-bg">
                    {#each screens as s, idx (s.id)}
                      {@const picked = !!batchSelected[s.id]}
                      {@const tUrl = thumbUrl(s)}
                      <button
                        type="button"
                        onclick={(e) => toggleBatchFrame(idx, e.shiftKey)}
                        class={cx(
                          'flex w-full items-center gap-2 px-2 py-1.5 text-left transition-colors',
                          picked ? 'bg-surface-2/80' : 'hover:bg-surface/60',
                        )}
                      >
                        <span
                          class={cx(
                            'flex size-3.5 shrink-0 items-center justify-center rounded-[3px] border transition-colors',
                            picked
                              ? 'border-fg-strong bg-fg-strong text-bg'
                              : 'border-line-strong bg-bg text-transparent',
                          )}
                          aria-hidden="true"
                        >
                          <Check size={9.5} />
                        </span>
                        <span class="w-5 shrink-0 font-mono text-[10px] text-muted">#{idx + 1}</span>
                        {#if tUrl}
                          <img src={tUrl} alt={s.name} loading="lazy" class="h-6 w-8 shrink-0 rounded-[2px] border border-line bg-surface object-contain" />
                        {/if}
                        <span class="min-w-0 flex-1 truncate text-[11px] text-fg-strong">
                          {rawFigmaFrameName(s) || s.name}
                        </span>
                        {#if s.screenName?.trim()}
                          <span class="max-w-[90px] shrink-0 truncate rounded-[3px] border border-line bg-surface px-1 font-mono text-[9.5px] text-muted">
                            {s.screenName}
                          </span>
                        {/if}
                      </button>
                    {/each}
                  </div>

                  <div class="flex items-center justify-between gap-2">
                    <span class="text-[10px] text-muted">Shift+Click để chọn nhanh dải liên tiếp</span>
                    <Button
                      size="xs"
                      variant="primary"
                      icon={Check}
                      loading={batchApplying}
                      disabled={!draftScreenName.trim() || batchSelectedIds.length === 0}
                      onclick={applyBatchScreenAssign}
                    >
                      Áp dụng ({batchSelectedIds.length})
                    </Button>
                  </div>
                </div>
              {/if}

              <div class="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
                <div class="flex flex-col gap-1">
                  <label for="frame-state-label" class="label">Trạng thái</label>
                  <Input
                    id="frame-state-label"
                    inputSize="sm"
                    bind:value={draftStateLabel}
                    placeholder="Mặc định, Trống, Lỗi, Đang lọc…"
                  />
                </div>

                <div class="inline-flex h-8 rounded-md border border-line bg-surface p-0.5 text-[11px]" role="group" aria-label="Loại frame">
                  <button
                    type="button"
                    disabled={curScreenRole === 'reference'}
                    onclick={() => (draftIsComp = false)}
                    class={cx(
                      'rounded-[4px] px-2.5 font-medium transition-colors',
                      !draftIsComp ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    Màn hình
                  </button>
                  <button
                    type="button"
                    disabled={curScreenRole === 'reference'}
                    onclick={() => (draftIsComp = true)}
                    class={cx(
                      'inline-flex items-center gap-1 rounded-[4px] px-2.5 font-medium transition-colors',
                      draftIsComp ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    <Box size={10.5} aria-hidden="true" /> Comp
                  </button>
                </div>
              </div>

              {#if draftIsComp}
                <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  <div class="flex flex-col gap-1">
                    <label for="frame-comp-name" class="label">Tên Component</label>
                    <Input
                      id="frame-comp-name"
                      inputSize="sm"
                      bind:value={draftComponentName}
                      placeholder="VD: Modal xác nhận"
                    />
                  </div>
                  <div class="flex flex-col gap-1">
                    <label for="frame-disp-cond" class="label">Hiển thị khi nào?</label>
                    <Input
                      id="frame-disp-cond"
                      inputSize="sm"
                      bind:value={draftDisplayCondition}
                      placeholder="VD: Khi bấm nút Xóa"
                    />
                  </div>
                </div>
              {/if}

              <div class="flex flex-col gap-1">
                <label for="frame-notes" class="label">Ghi chú cho frame</label>
                <Textarea
                  id="frame-notes"
                  rows={3}
                  bind:value={draftNotes}
                  placeholder="Mô tả nghiệp vụ, tương tác hoặc edge case riêng cho frame này (tuỳ chọn)…"
                />
              </div>

              <div class="flex items-center justify-between gap-2 pt-0.5 text-[11px]">
                <label class="flex cursor-pointer items-center gap-1.5 text-muted hover:text-fg-strong">
                  <input type="checkbox" bind:checked={carryScreenMeta} class="size-3.5 accent-fg-strong" />
                  <span>Tự giữ Tên màn &amp; Route sang frame sau</span>
                </label>
                <span class="shrink-0 text-[10px] text-muted">
                  <kbd class="rounded border border-line px-1 font-mono">⌘↵</kbd> Lưu &amp; Tiếp
                </span>
              </div>
            </div>

            <!-- Sticky Sequential Action Bar: [ ← Trước ] [ Lưu ] [ Tiếp → | Xong & Xem sơ đồ ] -->
            <div class="flex shrink-0 items-center gap-2 border-t border-line bg-bg px-3.5 py-2.5">
              <Button
                size="sm"
                variant="secondary"
                icon={ArrowLeft}
                disabled={isFirstFrame || savingFrame}
                title="Quay lại frame trước để xem hoặc sửa lại thông tin"
                onclick={() => void goPrevFrame()}
              >
                Trước
              </Button>

              <Button
                size="sm"
                variant={isDirty || !currentAnnotated ? 'primary' : 'secondary'}
                icon={isDirty || !currentAnnotated ? Save : Check}
                loading={savingFrame}
                onclick={() => void saveCurrentFrame(true)}
                class="min-w-[84px]"
              >
                {#if !isDirty && currentAnnotated}
                  Đã lưu
                {:else}
                  Lưu
                {/if}
              </Button>

              {#if isLastFrame}
                <Button
                  size="sm"
                  variant="primary"
                  disabled={savingFrame}
                  onclick={() => void finishToDiagram()}
                  class="flex-1"
                >
                  Xong &amp; Xem sơ đồ
                  <ArrowRight size={13} aria-hidden="true" />
                </Button>
              {:else}
                <Button
                  size="sm"
                  variant={!isDirty && currentAnnotated ? 'primary' : 'secondary'}
                  disabled={savingFrame}
                  onclick={() => void goNextFrame()}
                  class="flex-1"
                >
                  Tiếp ({curIdx + 2}/{screens.length})
                  <ArrowRight size={13} aria-hidden="true" />
                </Button>
              {/if}
            </div>
          {:else}
            <!-- Docs & Prompt Tab -->
            <div class="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
              <div class="flex items-center justify-between gap-2">
                <span class="text-[11.5px] font-medium text-fg-strong">Tài liệu &amp; Prompt bổ sung</span>
                <Tabs
                  variant="pill"
                  ariaLabel="Loại tài liệu"
                  value={docTab}
                  onchange={(id) => (docTab = id)}
                  items={[
                    { id: 'tlnv', label: 'Đặc tả', badge: tlnvFiles.length || '' },
                    { id: 'api', label: 'API', badge: apiFiles.length || '' },
                    { id: 'prompt', label: 'Prompt' },
                  ]}
                />
              </div>

              {#if docTab === 'prompt'}
                <Input
                  inputSize="sm"
                  value={task.tlnvScope}
                  placeholder="Phạm vi ưu tiên (để trống nếu làm toàn bộ)…"
                  aria-label="Phạm vi ưu tiên"
                  onchange={(e) => tasks.savePatch({ tlnvScope: e.currentTarget.value.trim() })}
                />
                <Textarea
                  rows={6}
                  value={task.extraPrompt}
                  placeholder="Yêu cầu thêm gửi cho Antigravity (VD: Dựng Angular 20 trong src/app/features/...)…"
                  aria-label="Yêu cầu bổ sung"
                  onchange={(e) => tasks.savePatch({ extraPrompt: e.currentTarget.value })}
                />
              {:else}
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    data-drop-category={activeDocCategory}
                    onclick={chooseDocs}
                    ondragover={(e) => {
                      e.preventDefault();
                      htmlDragOver = true;
                    }}
                    ondragleave={() => (htmlDragOver = false)}
                    ondrop={onDrop}
                    disabled={uploading}
                    class={cx(
                      'flex h-9 flex-1 items-center justify-center gap-2 rounded-md border border-dashed text-[11.5px] transition-colors',
                      dropHighlighted
                        ? 'border-fg-strong bg-surface-2 text-fg-strong'
                        : 'border-line-strong text-muted hover:border-fg/50 hover:text-fg-strong',
                    )}
                  >
                    <Upload size={12.5} />
                    {docTab === 'tlnv' ? 'Đính kèm tài liệu (.md, .docx)' : 'Đính kèm API (.json, .yaml)'}
                  </button>

                  <button
                    type="button"
                    onclick={() => (showPathInput = !showPathInput)}
                    title="Dán đường dẫn file trên máy"
                    aria-label="Dán đường dẫn file"
                    class={cx(
                      'flex size-9 shrink-0 items-center justify-center rounded-md border transition-colors',
                      showPathInput ? 'border-line-strong bg-surface-2 text-fg-strong' : 'border-line bg-surface text-muted hover:text-fg-strong',
                    )}
                  >
                    <Link2 size={12.5} />
                  </button>
                </div>

                {#if showPathInput}
                  <div class="flex gap-1.5">
                    <Input
                      inputSize="sm"
                      mono
                      bind:value={pathValue}
                      placeholder="Dán đường dẫn file rồi nhấn Enter…"
                      onkeydown={(e) => {
                        if (e.key === 'Enter' && !isImeComposing(e)) void attachPath();
                      }}
                    />
                    <Button size="sm" variant="secondary" disabled={!pathValue.trim()} onclick={attachPath}>Gắn</Button>
                  </div>
                {/if}

                {#if activeDocFiles.length > 0}
                  <div class="flex flex-col divide-y divide-line rounded-md border border-line bg-surface/40">
                    {#each activeDocFiles as f (f.absPath)}
                      <div class="flex items-center gap-2 px-2.5 py-1.5" title={f.absPath}>
                        {#if docTab === 'tlnv'}
                          <FileText size={12.5} class="shrink-0 text-muted" />
                        {:else}
                          <FileCode size={12.5} class="shrink-0 text-muted" />
                        {/if}
                        <span class="min-w-0 flex-1 truncate text-[11.5px] font-medium text-fg-strong">{f.name}</span>
                        {#if f.sizeBytes}
                          <span class="shrink-0 font-mono text-[10px] text-muted">{formatKb(f.sizeBytes)}</span>
                        {/if}
                        <button
                          type="button"
                          aria-label={`Gỡ ${f.name}`}
                          onclick={() => tasks.removeDoc(activeDocCategory, f.absPath)}
                          class="rounded-[4px] p-0.5 text-muted hover:bg-danger-soft hover:text-danger"
                        >
                          <X size={11.5} />
                        </button>
                      </div>
                    {/each}
                  </div>
                {/if}

                {#if docTab === 'tlnv'}
                  <Textarea
                    rows={5}
                    value={task.tlnvNote}
                    placeholder="Ghi chú nghiệp vụ, edge case hoặc luồng tương tác chung…"
                    aria-label="Ghi chú nghiệp vụ"
                    onchange={(e) => tasks.savePatch({ tlnvNote: e.currentTarget.value })}
                  />
                {:else}
                  <Textarea
                    rows={5}
                    mono
                    value={task.apiNote}
                    placeholder="Dán nhanh endpoint / JSON payload mẫu…"
                    aria-label="Ghi chú API"
                    onchange={(e) => tasks.savePatch({ apiNote: e.currentTarget.value })}
                  />
                {/if}
              {/if}
            </div>

            <div class="flex shrink-0 items-center gap-2 border-t border-line bg-bg px-3.5 py-2.5">
              <Button size="sm" variant="secondary" icon={ArrowLeft} onclick={() => (rightTab = 'frame')}>
                Quay lại gán Frame
              </Button>
              <Button size="sm" variant="primary" icon={ArrowRight} onclick={() => (step = 2)} class="flex-1">
                Xem sơ đồ &amp; Chốt
              </Button>
            </div>
          {/if}
        </section>
      </div>
    {/if}

  <!-- ===================================================================== -->
  <!-- STEP 2: XEM SƠ ĐỒ DẠNG GRAPH & CHỐT TRƯỚC KHI CODE                    -->
  <!-- ===================================================================== -->
  {:else if step === 2}
    <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[860px]:grid-cols-[minmax(0,1fr)_330px] @min-[860px]:divide-x @min-[860px]:divide-y-0">
      <!-- Left: Full Interactive LearnHarness Graph -->
      <section class="flex min-h-0 flex-col overflow-hidden bg-bg">
        {#if clusterData}
          <div class="flex shrink-0 flex-col gap-2 border-b border-line bg-surface px-3.5 py-2.5 text-[11.5px]">
            <div class="flex items-center justify-between gap-2">
              <span class="font-medium text-fg-strong">
                Đề xuất gom: {clusterData.totalScreens} frame → {clusterData.clusterCount} màn hình ({clusterData.suggestedVariantCount} trạng thái phụ)
              </span>
              <div class="flex items-center gap-1.5">
                <Button size="xs" variant="primary" icon={Check} loading={applyingCluster} onclick={applyAutoCluster}>
                  Áp dụng gom nhóm
                </Button>
                <button type="button" aria-label="Đóng" onclick={() => (clusterData = null)} class="p-1 text-muted hover:text-fg-strong">
                  <X size={13} />
                </button>
              </div>
            </div>
            <div class="flex flex-wrap gap-1.5">
              {#each clusterData.clusters as c, ci (c.primaryId)}
                <span class="rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10.5px] text-fg">
                  {ci + 1}. {c.primaryName} ({c.totalScreens})
                </span>
              {/each}
            </div>
          </div>
        {/if}

        <FrameGraphView
          taskId={task.id}
          taskTitle={task.title}
          {screens}
          selectedFrameId={graphSelectedId}
          {clustering}
          onselect={(fid) => (graphSelectedId = fid)}
          onzoom={openGraphFrameZoom}
          onrenameScreen={renameScreenGroup}
          onclearScreenGroup={(label) => void clearScreenGroupByName(label)}
          onautocluster={runAutoCluster}
        />
      </section>

      <!-- Right: Selected Node Quick Info + Pre-Code Readiness Checklist -->
      <aside class="flex min-h-0 flex-col overflow-hidden bg-bg">
        <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-4">
          <span class="text-[11.5px] font-medium text-fg-strong">Chốt trước khi Code</span>
          <span class={cx('font-mono text-[11px] font-medium tabular-nums', readinessPct >= 85 ? 'text-success' : 'text-warning')}>
            {readinessPct}%
          </span>
        </div>

        <div class="min-h-0 flex-1 divide-y divide-line overflow-y-auto">
          {#if graphSelectedScreen}
            {@const selThumb = thumbUrl(graphSelectedScreen)}
            <div class="flex flex-col gap-2.5 bg-surface/40 p-3.5 text-[11.5px]">
              <div class="flex items-start justify-between gap-2">
                <div class="flex min-w-0 items-center gap-2">
                  {#if selThumb}
                    <button
                      type="button"
                      onclick={() => ui.openLightbox(selThumb)}
                      title="Phóng to vừa màn hình"
                      class="flex h-10 w-14 shrink-0 cursor-zoom-in items-center justify-center overflow-hidden rounded-[4px] border border-line bg-bg p-0.5 hover:border-line-strong"
                    >
                      <img src={selThumb} alt={graphSelectedScreen.name} class="max-h-full max-w-full object-contain" />
                    </button>
                  {/if}
                  <div class="min-w-0">
                    <div class="truncate font-medium text-fg-strong">
                      {graphSelectedScreen.screenName || graphSelectedScreen.name}
                    </div>
                    <div class="truncate font-mono text-[10px] text-muted">
                      {graphSelectedScreen.stateLabel?.trim() || roleLabelVi(effectiveFrameRole(graphSelectedScreen))}
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  aria-label="Bỏ chọn node"
                  onclick={() => (graphSelectedId = null)}
                  class="rounded-[4px] p-1 text-muted hover:bg-surface-2 hover:text-fg-strong"
                >
                  <X size={12} />
                </button>
              </div>

              <Input
                mono
                inputSize="sm"
                value={graphSelectedScreen.routeHint ?? ''}
                placeholder="Route URL (VD: /oa/analytics)"
                aria-label="Route URL cho frame đang chọn"
                onchange={(e) => tasks.saveScreenPatch(graphSelectedScreen.id, { routeHint: e.currentTarget.value.trim() })}
              />

              <div class="flex items-center gap-1.5">
                <Button size="xs" variant="secondary" icon={Pencil} onclick={() => jumpToScreen(graphSelectedScreen.id)} class="flex-1">
                  Sửa ở Bước 1
                </Button>
                {#if selThumb}
                  <Button size="xs" variant="ghost" icon={Maximize2} onclick={() => ui.openLightbox(selThumb)}>
                    Phóng to
                  </Button>
                {/if}
                <Button
                  size="xs"
                  variant="ghost"
                  icon={Trash2}
                  title="Xoá frame này khỏi Feature"
                  onclick={() => void tasks.deleteScreen(graphSelectedScreen)}
                  class="text-muted hover:text-danger"
                />
              </div>
            </div>
          {/if}
          <!-- Check 1: SVG / Assets -->
          <div class="flex items-center justify-between gap-2 p-3.5 text-[11.5px]">
            <div class="min-w-0">
              <div class="font-medium text-fg-strong">SVG &amp; Assets (SHA-256)</div>
              <div class="text-[11px] text-muted">
                {#if totalAssets === 0}
                  Không có asset cần xuất
                {:else if totalExportedAssets > 0}
                  Đã xuất {totalExportedAssets} asset vào Repo
                {:else}
                  {totalAssets} asset chưa kiểm duyệt
                {/if}
              </div>
            </div>
            {#if totalAssets > 0}
              <Button size="xs" variant={totalExportedAssets > 0 ? 'ghost' : 'soft'} icon={Download} onclick={() => (step = 3)}>
                {totalExportedAssets > 0 ? 'Quản lý SVG' : 'Kiểm tra SVG'}
              </Button>
            {/if}
          </div>

          <!-- Check 2: Repo & Target Dir -->
          <div class="flex flex-col gap-2 p-3.5 text-[11.5px]">
            <div class="flex items-center justify-between gap-2">
              <span class="font-medium text-fg-strong">Repo &amp; Kiến trúc</span>
              <Button size="xs" variant="ghost" icon={ScanSearch} loading={scanningRepo} onclick={scanRepo}>
                Quét Repo
              </Button>
            </div>

            {#if !hasRepoPath}
              <button
                type="button"
                onclick={() => ui.openSettings('workspace')}
                class="flex items-center justify-between gap-2 rounded-[4px] border border-warning/40 bg-warning-soft px-2.5 py-1.5 text-[11px] text-warning"
              >
                <span>Chưa chọn Repo đích</span>
                <span class="font-medium underline">Mở Cài đặt</span>
              </button>
            {:else}
              <Input
                mono
                inputSize="sm"
                value={task.targetFeatureDir ?? ''}
                placeholder="Thư mục Feature (VD: src/app/features/...)"
                aria-label="Thư mục Feature mục tiêu"
                onchange={(e) => tasks.savePatch({ targetFeatureDir: e.currentTarget.value.trim() })}
              />
            {/if}

            {#if (repoScan?.ok && (repoScan.sharedComponents?.length ?? 0) > 0) || selectedShared.length > 0}
              <div class="flex flex-col gap-1.5">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[10.5px] text-muted">Shared Components tái sử dụng ({selectedShared.length}):</span>
                  {#if selectedShared.length > 0}
                    <button
                      type="button"
                      onclick={clearSharedComps}
                      class="text-[10px] text-muted hover:text-danger hover:underline"
                    >
                      Xoá hết
                    </button>
                  {/if}
                </div>
                {#if repoScan?.ok && (repoScan.sharedComponents?.length ?? 0) > 0}
                  <div class="flex max-h-[84px] flex-wrap gap-1 overflow-y-auto">
                    {#each repoScan.sharedComponents ?? [] as sc (sc.relPath)}
                      {@const picked = selectedShared.includes(sc.relPath)}
                      <button
                        type="button"
                        title={picked ? `Bấm để gỡ ${sc.relPath}` : `Bấm để chọn ${sc.relPath}`}
                        onclick={() => toggleSharedComp(sc.relPath)}
                        class={cx(
                          'inline-flex items-center gap-1 rounded-[4px] border px-1.5 py-0.5 font-mono text-[10px] transition-colors',
                          picked ? 'border-line-strong bg-fg-strong text-bg' : 'border-line bg-surface text-muted hover:text-fg-strong',
                        )}
                      >
                        <span>{sc.name}</span>
                        {#if picked}
                          <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                        {/if}
                      </button>
                    {/each}
                  </div>
                {:else}
                  <div class="flex max-h-[84px] flex-wrap gap-1 overflow-y-auto">
                    {#each selectedShared as relPath (relPath)}
                      <button
                        type="button"
                        title={`Bấm để gỡ ${relPath}`}
                        onclick={() => toggleSharedComp(relPath)}
                        class="inline-flex items-center gap-1 rounded-[4px] border border-line-strong bg-fg-strong px-1.5 py-0.5 font-mono text-[10px] text-bg transition-colors hover:opacity-85"
                      >
                        <span>{sharedCompLabel(relPath)}</span>
                        <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}
          </div>

          <!-- Check 3: Blockers / Ready Summary -->
          <div class="p-3.5 text-[11.5px]">
            {#if blockers.length === 0}
              <div class="flex items-center gap-2 rounded-md border border-success/40 bg-success-soft/50 px-3 py-2 text-success">
                <CheckCircle2 size={14} class="shrink-0" />
                <span>Đã đầy đủ thông tin, sẵn sàng sang bước AI Code.</span>
              </div>
            {:else}
              <div class="flex flex-col gap-1.5">
                <span class="text-[11px] font-medium text-warning">Mục nên bổ sung ({blockers.length}):</span>
                {#each blockers as b (b.id)}
                  <div class="flex items-center justify-between gap-2 rounded-[4px] border border-line bg-surface/60 px-2.5 py-1.5 text-[11px]">
                    <span class="min-w-0 flex-1 text-fg">{b.title}</span>
                    {#if b.action && b.actionLabel}
                      <button
                        type="button"
                        onclick={b.action}
                        class="shrink-0 font-medium text-fg-strong underline-offset-2 hover:underline"
                      >
                        {b.actionLabel}
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        </div>

        <div class="flex shrink-0 items-center gap-2 border-t border-line bg-bg px-3.5 py-2.5">
          <Button size="sm" variant="ghost" icon={ArrowLeft} onclick={() => (step = 1)}>
            Quay lại
          </Button>
          {#if totalAssets > 0}
            <Button size="sm" variant="primary" onclick={() => (step = 3)} class="flex-1">
              Quản lý SVG
              <ArrowRight size={13} aria-hidden="true" />
            </Button>
          {:else}
            <Button size="sm" variant="primary" onclick={() => (step = 4)} class="flex-1">
              Chốt &amp; AI Code
              <ArrowRight size={13} aria-hidden="true" />
            </Button>
          {/if}
        </div>
      </aside>
    </div>

  <!-- ===================================================================== -->
  <!-- STEP 3: QUẢN LÝ SVG (Check trùng SHA-256 & Tên + Đặt tên + Repo)      -->
  <!-- ===================================================================== -->
  {:else if step === 3}
    <SvgManagerView
      {task}
      onback={() => (step = 2)}
      onnext={() => (step = 4)}
    />

  <!-- ===================================================================== -->
  <!-- STEP 4: CHẠY AI CODE (Focused Distraction-Free Launchpad)             -->
  <!-- ===================================================================== -->
  {:else}
    <div class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-6">
      <div class="flex w-full max-w-[600px] flex-col gap-5">
        <div class="space-y-1">
          <h2 class="font-title text-[20px] text-fg-strong">Sẵn sàng cho AI Code</h2>
          <p class="text-[12px] text-muted">
            {frameTree.screens.length} màn hình chính · {screens.length} frame · {totalDocs} tài liệu · Độ chuẩn {readinessPct}%
          </p>
        </div>

        {#if blockers.length > 0}
          <div class="flex items-center justify-between gap-3 rounded-md border border-warning/40 bg-warning-soft/50 px-3.5 py-2.5 text-[11.5px] text-warning">
            <span class="inline-flex items-center gap-2">
              <AlertTriangle size={14} class="shrink-0" />
              Còn {blockers.length} mục khuyến nghị chưa chốt ({blockers[0].title}).
            </span>
            <button
              type="button"
              onclick={() => (step = 2)}
              class="shrink-0 font-medium text-fg-strong underline"
            >
              Xem lại
            </button>
          </div>
        {:else}
          <div class="flex items-center gap-2 rounded-md border border-success/40 bg-success-soft/45 px-3.5 py-2.5 text-[12px] text-success">
            <ShieldCheck size={15} class="shrink-0" />
            <span>Sơ đồ &amp; ngữ cảnh đã chốt sạch — copy gửi Antigravity hoặc chạy CLI ngay.</span>
          </div>
        {/if}

        <!-- Optional Execution Wave Selector (Only for large multi-screen features) -->
        {#if computedWaves.length > 1}
          <div class="flex flex-col gap-2 rounded-md border border-line bg-surface/40 p-3.5">
            <span class="text-[11px] font-medium text-muted">Phạm vi code (chia đợt để tránh quá tải ngữ cảnh):</span>
            <div class="flex flex-wrap gap-1.5">
              <button
                type="button"
                disabled={applyingWave}
                onclick={() => void activateWave([], '', true)}
                class={cx(
                  'rounded-[4px] border px-2.5 py-1 text-[11px] font-medium transition-colors',
                  !task.activeWaveLabel
                    ? 'border-line-strong bg-fg-strong text-bg'
                    : 'border-line bg-bg text-muted hover:text-fg-strong',
                )}
              >
                Toàn bộ ({screens.length} frame)
              </button>
              {#each computedWaves as w (w.waveIndex)}
                {@const isCur = task.activeWaveLabel === w.title}
                <button
                  type="button"
                  disabled={applyingWave}
                  onclick={() => void activateWave(w.screenIds, w.title, false)}
                  class={cx(
                    'rounded-[4px] border px-2.5 py-1 text-[11px] font-medium transition-colors',
                    isCur
                      ? 'border-line-strong bg-fg-strong text-bg'
                      : 'border-line bg-bg text-muted hover:text-fg-strong',
                  )}
                >
                  {w.title} ({w.screenCount})
                </button>
              {/each}
            </div>
          </div>
        {/if}

        <!-- Primary Action -->
        <div class="flex items-center gap-2">
          <Button
            variant="primary"
            icon={ClipboardCopy}
            loading={copyingCtx}
            onclick={handleCopyContext}
            class="h-10 flex-1 text-[13px]"
          >
            Copy Context cho Antigravity
          </Button>
          <Button
            variant="secondary"
            icon={Eye}
            onclick={openContextPreview}
            class="h-10 px-3.5"
          >
            Xem Prompt
          </Button>
        </div>

        <!-- Direct CLI Runner -->
        <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-4">
          <button
            type="button"
            onclick={() => (step = 3)}
            class="inline-flex items-center gap-1.5 text-[11.5px] text-muted hover:text-fg-strong"
          >
            <ArrowLeft size={12} /> Quay lại Quản lý SVG
          </button>

          <div class="flex items-center gap-2">
            <Button size="sm" variant="secondary" icon={Play} disabled={running} onclick={runPlan}>
              Chạy Plan (CLI)
            </Button>
            {#if running}
              <Button size="sm" variant="danger" icon={Square} onclick={() => tasks.stop()}>
                Dừng CLI
              </Button>
            {:else}
              <Button size="sm" variant="soft" icon={Code} onclick={runCode}>
                Chạy Code (CLI)
              </Button>
            {/if}
          </div>
        </div>
      </div>
    </div>
  {/if}
</div>

<!-- Context Packet Preview Modal -->
<Dialog
  open={previewOpen}
  onclose={() => (previewOpen = false)}
  label="Xem trước Context cho Antigravity"
  class="flex max-h-[84vh] w-[780px] max-w-[94vw] flex-col overflow-hidden"
>
  <header class="flex shrink-0 items-center justify-between gap-3 border-b border-line px-4 py-3">
    <div>
      <h3 class="font-title text-[14px] text-fg-strong">Antigravity Context Packet</h3>
      <p class="text-[11px] text-muted">
        {#if previewLoading}
          Đang tổng hợp Figma IR, đường dẫn Assets &amp; đặc tả…
        {:else}
          {formatKb(previewPrompt.length)} · ~{Math.max(1, Math.round(previewPrompt.length / 4)).toLocaleString()} tokens ước tính
        {/if}
      </p>
    </div>
    <button
      type="button"
      aria-label="Đóng"
      onclick={() => (previewOpen = false)}
      class="flex size-7 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
    >
      <X size={14} />
    </button>
  </header>
  <div class="min-h-0 flex-1 overflow-hidden">
    <CodeViewer
      flush
      class="h-[60vh]"
      title={`context-${task.id}.md`}
      content={previewLoading ? 'Đang dựng Context Packet…' : previewPrompt}
      wrap
      copyLabel="Copy tất cả"
      oncopy={copyPreviewPrompt}
    />
  </div>
</Dialog>
