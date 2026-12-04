<script lang="ts">
  import {
    AlertCircle,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    Columns2,
    Component,
    EyeOff,
    FileText,
    GitBranch,
    Grid3x3,
    ImageOff,
    LayoutGrid,
    Maximize2,
    Monitor,
    Network,
    PanelRightClose,
    PanelRightOpen,
    Pencil,
    RotateCcw,
    SlidersHorizontal,
    Sparkles,
    Square,
    Wand,
    X,
    Zap,
    ZoomIn,
    ZoomOut,
  } from '@lucide/svelte';
  import { focusTrap } from '../actions/focusTrap';
  import { api, taskFileUrl } from '../api';
  import {
    effectiveFrameRole,
    effectiveParentId,
    formatStructuredFrameTitle,
    rawFigmaFrameName,
  } from '../frameTree';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import type { AutoClusterResponse, FrameRole, Screen, StateDiffResponse, Task } from '../types';
  import { cx, errMessage, screenSize } from '../utils';
  import FrameGraphView from './FrameGraphView.svelte';
  import Button from './ui/Button.svelte';
  import Dialog from './ui/Dialog.svelte';
  import Input from './ui/Input.svelte';
  import Textarea from './ui/Textarea.svelte';

  interface Props {
    open: boolean;
    task: Task;
    onclose: () => void;
  }

  type FrameScope = 'screen' | 'shared' | 'reference';
  type OrganizerTab = 'classify' | 'graph';
  type GridDensity = 'compact' | 'large' | 'wide';
  type ZoomMode = 'fit' | 'actual';

  interface DraftFrame {
    id: string;
    rawFigmaName: string;
    scope: FrameScope;
    screenName: string;
    isComponent: boolean;
    componentName: string;
    displayCondition: string;
    stateLabel: string;
    notes: string;
    routeHint: string;
    captureSelector: string;
    sharedInScreenIds: string[];
    included: boolean;
    wasRoot: boolean;
    wasCompBase: boolean;
  }

  let { open, task, onclose }: Props = $props();

  const COMP_EDGE_STATE_RE = /trống|empty|không có|hết hạn|lỗi|error|disable|rỗng|loading|cảnh báo/i;
  let pinnedCompBaseByKey = $state<Record<string, string>>({});

  function compKeyForDraft(d: DraftFrame): string {
    const cn = d.componentName.trim().toLowerCase();
    if (!cn) return '';
    const snKey = d.scope === 'shared' ? '__shared__' : d.screenName.trim().toLowerCase();
    return `${snKey}::${cn}`;
  }

  function pinAsComponentBase(draft: DraftFrame): void {
    const key = compKeyForDraft(draft);
    if (!key) return;
    pinnedCompBaseByKey = { ...pinnedCompBaseByKey, [key]: draft.id };
  }

  function componentSubStateCount(compId: string): number {
    return compiledScreens.filter((s) => s.parentScreenId === compId).length;
  }
  const STATE_PRESETS = [
    'Mặc định (Có data)',
    'Trống (Empty)',
    'Tìm kiếm rỗng',
    'Hết hạn',
    'Lỗi (Error)',
    'Đang lọc',
    'Mobile / Responsive',
  ];

  const ZOOM_STEPS = [0.5, 0.75, 1, 1.25, 1.5, 2];

  let activeTab = $state<OrganizerTab>('classify');
  let drafts = $state<Record<string, DraftFrame>>({});
  let preAutoDrafts = $state<Record<string, DraftFrame> | null>(null);
  let selectedIds = $state<string[]>([]);
  let lastClickedId = $state<string | null>(null);
  let activeFilter = $state<string>('all'); // 'all' | 'unassigned' | 'missing-state' | 'components' | 'reference' | `screen:${key}`
  let search = $state('');

  // Progressive disclosure: hide technical fields (Route, CSS Selector, Shared/Ref, Notes) by default
  let advancedOpen = $state(false);

  // Graph tab slide-over inspector state
  let graphSelectedId = $state<string | null>(null);
  let graphInspectorOpen = $state(false);

  // Inline screen rename inside Classify tab
  let renamingScreenChip = $state<string | null>(null);
  let renameChipValue = $state('');

  // Streamlined 3-mode 1-click Bulk Group state (used when selectedIds.length > 1)
  type BatchActionMode = 'screen' | 'component' | 'other';
  let batchMode = $state<BatchActionMode>('component');
  let batchScreenName = $state('');
  let batchComponentName = $state('');
  let batchDisplayCondition = $state('');
  let batchSharedName = $state('');

  let saving = $state(false);
  let autoSuggesting = $state(false);

  // Cached automatic IR diff vs baseline frame of the same Screen/Component
  let diffCache = $state<Record<string, StateDiffResponse>>({});
  let diffExpanded = $state<boolean>(false);

  // Grid preview size & Fullscreen Screen-Size Viewer state
  let gridDensity = $state<GridDensity>('large');
  let fullscreenFrameId = $state<string | null>(null);
  let fullscreenZoomMode = $state<ZoomMode>('fit');
  let fullscreenZoom = $state<number>(1);
  let fullscreenShowDock = $state<boolean>(true);
  let naturalImgWidth = $state<number>(0);
  let naturalImgHeight = $state<number>(0);

  const rawScreens = $derived<Screen[]>(task.screens ?? []);

  // Re-initialize drafts whenever modal opens
  $effect(() => {
    if (!open) {
      fullscreenFrameId = null;
      return;
    }
    const list = task.screens ?? [];
    const byId = new Map<string, Screen>(list.map((s) => [s.id, s]));
    const parentsWithChildren = new Set<string>();
    for (const s of list) {
      const pid = effectiveParentId(s);
      if (pid && pid !== s.id && byId.has(pid)) {
        parentsWithChildren.add(pid);
      }
    }

    const resolveInitialScreenName = (s: Screen, scope: FrameScope): string => {
      if (scope !== 'screen') return '';
      const explicit = (s.screenName ?? '').trim();
      if (explicit) return explicit;
      const pid = effectiveParentId(s);
      if (pid && pid !== s.id) {
        const parent = byId.get(pid);
        if (parent) {
          const pExplicit = (parent.screenName ?? '').trim();
          if (pExplicit) return pExplicit;
          const gpId = effectiveParentId(parent);
          const grandParent = gpId ? byId.get(gpId) : undefined;
          if (grandParent) {
            return (grandParent.screenName ?? '').trim() || grandParent.name.trim();
          }
          return parent.name.trim();
        }
      }
      // If Figma plugin captured an enclosing SECTION name, use it automatically!
      const figmaSec = typeof s.meta?.sectionName === 'string' ? s.meta.sectionName.trim() : '';
      if (figmaSec) return figmaSec;
      // Preserve intentional parent groupings from older saves; leave raw standalone frames unassigned
      // so raw Figma frame titles do not pollute the Screen list!
      if (parentsWithChildren.has(s.id)) {
        return s.name.trim();
      }
      return '';
    };

    const map: Record<string, DraftFrame> = {};
    for (const s of list) {
      const role = effectiveFrameRole(s);
      const pid = effectiveParentId(s);
      const parent = pid ? byId.get(pid) : undefined;
      const parentRole = parent ? effectiveFrameRole(parent) : null;
      const isChildOfSharedComp = parentRole === 'shared-component';
      const isChildOfComp = parentRole === 'component';

      let scope: FrameScope = 'screen';
      if (role === 'reference') scope = 'reference';
      else if (role === 'shared-component' || isChildOfSharedComp) scope = 'shared';

      const inheritedCompName =
        (s.componentName ?? '').trim() ||
        (isChildOfComp || isChildOfSharedComp ? (parent?.componentName ?? '').trim() : '');
      const isComponent =
        role === 'component' ||
        role === 'shared-component' ||
        isChildOfComp ||
        isChildOfSharedComp ||
        Boolean(inheritedCompName);

      map[s.id] = {
        id: s.id,
        rawFigmaName: rawFigmaFrameName(s),
        scope,
        screenName: resolveInitialScreenName(s, scope),
        isComponent,
        componentName: inheritedCompName,
        displayCondition: s.displayCondition ?? '',
        stateLabel: s.stateLabel ?? '',
        notes: s.notes ?? '',
        routeHint: s.routeHint ?? '',
        captureSelector: s.captureSelector ?? '',
        sharedInScreenIds: [...(s.sharedInScreenIds ?? [])],
        included: role === 'reference' ? false : s.included !== false,
        wasRoot: role === 'screen' && !pid,
        wasCompBase: role === 'component' || role === 'shared-component',
      };
    }

    drafts = map;
    preAutoDrafts = null;
    pinnedCompBaseByKey = {};
    advancedOpen = false;
    activeTab = 'classify';
    selectedIds = list.length > 0 ? [list[0].id] : [];
    lastClickedId = list[0]?.id ?? null;
    graphSelectedId = list[0]?.id ?? null;
    graphInspectorOpen = false;
    activeFilter = 'all';
    search = '';
    renamingScreenChip = null;
    fullscreenFrameId = null;
    fullscreenZoomMode = 'fit';
    fullscreenZoom = 1;
    diffCache = {};
    diffExpanded = false;
    resetBatchForm();
  });

  function resetBatchForm(): void {
    batchMode = 'component';
    batchScreenName = '';
    batchComponentName = '';
    batchDisplayCondition = '';
    batchSharedName = '';
  }

  function undoAutoSuggest(): void {
    if (!preAutoDrafts) return;
    drafts = preAutoDrafts;
    preAutoDrafts = null;
    pinnedCompBaseByKey = {};
    toasts.show('Đã hoàn tác về cách gom trước đó.');
  }

  /** User-defined Screen groups (preserving first-seen casing & order). */
  const definedScreens = $derived.by(() => {
    const map = new Map<
      string,
      { key: string; name: string; count: number; routeHint: string; rootId: string }
    >();
    for (const s of rawScreens) {
      const d = drafts[s.id];
      if (!d || d.scope !== 'screen') continue;
      const sn = d.screenName.trim();
      if (!sn) continue;
      const key = sn.toLowerCase();
      const existing = map.get(key);
      if (!existing) {
        map.set(key, {
          key,
          name: sn,
          count: 1,
          routeHint: d.routeHint.trim(),
          rootId: d.id,
        });
      } else {
        existing.count += 1;
        if (!existing.routeHint && d.routeHint.trim()) {
          existing.routeHint = d.routeHint.trim();
        }
      }
    }
    return Array.from(map.values());
  });

  function computeRoleForDraft(d: DraftFrame, isElectedRoot: boolean): FrameRole {
    if (d.scope === 'reference') return 'reference';
    if (d.scope === 'shared') return 'shared-component';
    if (d.isComponent) return 'component';
    if (isElectedRoot) return 'screen';
    if (/mobile|tablet|responsive/i.test(d.stateLabel)) return 'responsive';
    return 'state';
  }

  /**
   * Compile user-authored drafts into canonical `Screen[]` objects with:
   * - 1 elected primary root per unique `screenName`
   * - Same `(screenName, componentName)` frames automatically nested as 1 base Component + child states (`↳↳`)
   * - Same `shared` + `componentName` frames nested under 1 Shared Component
   * - Structured display `name` (`Màn hình: A - B` / `Màn hình A - Component B - C`)
   */
  const compiledScreens = $derived.by<Screen[]>(() => {
    // 1. Elect 1 root frame ID per unique normalized screenName
    const rootByScreenKey = new Map<string, string>();
    const routeByScreenKey = new Map<string, string>();
    const groupDraftsByKey = new Map<string, DraftFrame[]>();

    for (const s of rawScreens) {
      const d = drafts[s.id];
      if (!d || d.scope !== 'screen') continue;
      const sn = d.screenName.trim();
      if (!sn) continue;
      const key = sn.toLowerCase();
      const arr = groupDraftsByKey.get(key) ?? [];
      arr.push(d);
      groupDraftsByKey.set(key, arr);
      if (d.routeHint.trim() && !routeByScreenKey.has(key)) {
        routeByScreenKey.set(key, d.routeHint.trim());
      }
    }

    for (const [key, items] of groupDraftsByKey.entries()) {
      const nonComps = items.filter((d) => !d.isComponent);
      const elected =
        nonComps.find((d) => d.wasRoot) ??
        nonComps.find((d) => /có data|filled|mặc định|default/i.test(d.stateLabel)) ??
        nonComps[0] ??
        items[0];
      if (elected) {
        rootByScreenKey.set(key, elected.id);
      }
    }

    // 2. Smartly elect 1 base Component frame per unique `(scope + screenKey + componentName)`
    //    Prefer explicit pin -> filled/default state -> non-edge state -> previously saved base -> first frame
    const compDraftsByKey = new Map<string, DraftFrame[]>();
    for (const s of rawScreens) {
      const d = drafts[s.id];
      if (!d || d.scope === 'reference') continue;
      if (!(d.isComponent || d.scope === 'shared')) continue;
      const compKey = compKeyForDraft(d);
      if (!compKey) continue;
      const arr = compDraftsByKey.get(compKey) ?? [];
      arr.push(d);
      compDraftsByKey.set(compKey, arr);
    }

    const baseCompByKey = new Map<string, string>();
    for (const [compKey, items] of compDraftsByKey.entries()) {
      const pinnedId = pinnedCompBaseByKey[compKey];
      const pinned = pinnedId ? items.find((d) => d.id === pinnedId) : undefined;
      const nonResp = items.filter((d) => !/mobile|tablet|responsive/i.test(d.stateLabel));
      const pool = nonResp.length > 0 ? nonResp : items;
      const elected =
        pinned ??
        pool.find((d) => d.wasCompBase && !COMP_EDGE_STATE_RE.test(d.stateLabel)) ??
        pool.find((d) => /có data|filled|mặc định|default|đầy đủ/i.test(d.stateLabel)) ??
        pool.find((d) => !COMP_EDGE_STATE_RE.test(d.stateLabel)) ??
        pool.find((d) => d.wasCompBase) ??
        pool[0];
      if (elected) {
        baseCompByKey.set(compKey, elected.id);
      }
    }

    // 3. Materialize preview Screen list
    return rawScreens.map((s) => {
      const d = drafts[s.id];
      if (!d) return s;

      const sn = d.scope === 'screen' ? d.screenName.trim() : '';
      const key = sn.toLowerCase();
      const cnTrim = d.isComponent || d.scope === 'shared' ? d.componentName.trim() : '';
      const compKey = cnTrim
        ? `${d.scope === 'shared' ? '__shared__' : key}::${cnTrim.toLowerCase()}`
        : '';
      const baseCompId = compKey ? (baseCompByKey.get(compKey) ?? '') : '';
      const isNestedCompState = Boolean(baseCompId && baseCompId !== d.id);

      const electedRootId = sn ? (rootByScreenKey.get(key) ?? '') : '';
      const isRoot = !sn ? !d.isComponent : electedRootId === d.id;

      let frameRole: FrameRole;
      let parentId = '';
      if (d.scope === 'reference') {
        frameRole = 'reference';
      } else if (isNestedCompState) {
        frameRole = /mobile|tablet|responsive/i.test(d.stateLabel) ? 'responsive' : 'state';
        parentId = baseCompId;
      } else if (d.scope === 'shared') {
        frameRole = 'shared-component';
      } else {
        frameRole = computeRoleForDraft(d, isRoot);
        if (sn && electedRootId && electedRootId !== d.id) {
          parentId = electedRootId;
        }
      }

      const groupRoute = sn ? (d.routeHint.trim() || routeByScreenKey.get(key) || '') : d.routeHint.trim();

      const nextScreen: Screen = {
        ...s,
        screenName: sn,
        frameRole,
        parentScreenId: parentId,
        stateOfScreenId: parentId,
        componentName: cnTrim,
        displayCondition: d.isComponent || d.scope === 'shared' ? d.displayCondition.trim() : '',
        stateLabel: d.stateLabel.trim(),
        notes: d.notes.trim(),
        routeHint: isRoot && !isNestedCompState ? groupRoute : '',
        captureSelector: d.captureSelector.trim(),
        sharedInScreenIds: d.scope === 'shared' && !isNestedCompState ? d.sharedInScreenIds : [],
        included: d.scope === 'reference' ? false : d.included,
      };
      nextScreen.name = formatStructuredFrameTitle(nextScreen);
      return nextScreen;
    });
  });

  /** Existing component names within the same screen/scope for 1-click sub-state grouping. */
  function existingComponentNamesFor(draft: DraftFrame): string[] {
    const targetScope = draft.scope;
    const targetScreenKey = draft.screenName.trim().toLowerCase();
    const seen = new Set<string>();
    const out: string[] = [];
    for (const other of Object.values(drafts)) {
      if (other.scope !== targetScope) continue;
      if (targetScope === 'screen' && other.screenName.trim().toLowerCase() !== targetScreenKey) {
        continue;
      }
      const cn = other.componentName.trim();
      if (!cn) continue;
      const k = cn.toLowerCase();
      if (!seen.has(k)) {
        seen.add(k);
        out.push(cn);
      }
    }
    return out;
  }

  const screenById = $derived.by(() => {
    const m = new Map<string, Screen>();
    for (const s of compiledScreens) m.set(s.id, s);
    return m;
  });

  const unassignedCount = $derived(
    compiledScreens.filter((s) => {
      const r = effectiveFrameRole(s);
      return r !== 'reference' && r !== 'shared-component' && !s.screenName?.trim();
    }).length,
  );
  const missingStateCount = $derived(
    compiledScreens.filter((s) => effectiveFrameRole(s) !== 'reference' && !s.stateLabel?.trim()).length,
  );
  const componentCount = $derived(
    compiledScreens.filter((s) => {
      const r = effectiveFrameRole(s);
      return r === 'component' || r === 'shared-component';
    }).length,
  );
  const referenceCount = $derived(
    compiledScreens.filter((s) => effectiveFrameRole(s) === 'reference').length,
  );

  const filteredScreens = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return compiledScreens.filter((s) => {
      const role = effectiveFrameRole(s);
      const sn = (s.screenName ?? '').trim();
      if (activeFilter === 'unassigned') {
        if (role === 'reference' || role === 'shared-component' || Boolean(sn)) return false;
      } else if (activeFilter === 'missing-state') {
        if (role === 'reference' || Boolean(s.stateLabel?.trim())) return false;
      } else if (activeFilter === 'components') {
        if (role !== 'component' && role !== 'shared-component') return false;
      } else if (activeFilter === 'reference') {
        if (role !== 'reference') return false;
      } else if (activeFilter.startsWith('screen:')) {
        const key = activeFilter.slice('screen:'.length);
        if (role === 'reference' || role === 'shared-component' || sn.toLowerCase() !== key) {
          return false;
        }
      }
      if (q) {
        const raw = rawFigmaFrameName(s);
        const hay = `${s.name} ${raw} ${sn} ${s.stateLabel ?? ''} ${s.componentName ?? ''} ${s.displayCondition ?? ''} ${s.notes ?? ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  const selectedSet = $derived(new Set(selectedIds));
  const singleId = $derived(selectedIds.length === 1 ? selectedIds[0] : null);
  const singleDraft = $derived<DraftFrame | null>(singleId ? (drafts[singleId] ?? null) : null);
  const singleScreen = $derived<Screen | null>(singleId ? (screenById.get(singleId) ?? null) : null);

  const graphDraft = $derived<DraftFrame | null>(
    graphSelectedId ? (drafts[graphSelectedId] ?? null) : null,
  );
  const graphScreen = $derived<Screen | null>(
    graphSelectedId ? (screenById.get(graphSelectedId) ?? null) : null,
  );

  const fullscreenScreen = $derived<Screen | null>(
    fullscreenFrameId ? (screenById.get(fullscreenFrameId) ?? null) : null,
  );

  // Automatically fetch cached IR diff for whichever frame is currently being inspected
  $effect(() => {
    if (!open) return;
    const inspectedIds = [fullscreenFrameId, activeTab === 'graph' ? graphSelectedId : singleId].filter(
      (x): x is string => Boolean(x),
    );
    for (const fid of inspectedIds) {
      const comp = screenById.get(fid);
      const baseId = comp?.parentScreenId?.trim() ?? '';
      if (!baseId || baseId === fid) continue;
      const cacheKey = `${fid}::${baseId}`;
      if (diffCache[cacheKey]) continue;
      const url = `/api/tasks/${encodeURIComponent(task.id)}/screens/${encodeURIComponent(fid)}/state-diff?baseId=${encodeURIComponent(baseId)}`;
      void api<StateDiffResponse>(url)
        .then((res) => {
          if (res?.ok) {
            diffCache = { ...diffCache, [cacheKey]: res };
          }
        })
        .catch(() => {
          // ignore offline / missing IR file gracefully
        });
    }
  });
  const fullscreenDraft = $derived<DraftFrame | null>(
    fullscreenFrameId ? (drafts[fullscreenFrameId] ?? null) : null,
  );
  const fullscreenList = $derived<Screen[]>(
    filteredScreens.length > 0 ? filteredScreens : compiledScreens,
  );
  const fullscreenIdx = $derived<number>(
    fullscreenFrameId ? fullscreenList.findIndex((s) => s.id === fullscreenFrameId) : -1,
  );
  const fullscreenThumbUrl = $derived<string>(
    fullscreenScreen?.hasReferencePng
      ? taskFileUrl(task.id, `screens/${fullscreenScreen.id}/reference.png`, fullscreenScreen.updatedAt)
      : '',
  );

  function viewportKindLabel(s: Screen | null | undefined): string {
    const w = s?.meta?.width;
    if (!w || w <= 0) return '';
    if (w <= 520) return 'Mobile';
    if (w <= 1024) return 'Tablet';
    return 'Desktop';
  }

  function screenDimensionsText(s: Screen | null | undefined): string {
    if (!s) return '? × ?';
    const w = s.meta?.width;
    const h = s.meta?.height;
    if (w && h) return `${Math.round(w)} × ${Math.round(h)} px`;
    if (naturalImgWidth > 0 && naturalImgHeight > 0) {
      return `${naturalImgWidth} × ${naturalImgHeight} px`;
    }
    return screenSize(s);
  }

  const fullscreenImgStyle = $derived.by(() => {
    if (fullscreenZoomMode === 'fit') return '';
    const baseW = fullscreenScreen?.meta?.width || naturalImgWidth;
    if (baseW && baseW > 0) {
      return `width: ${Math.round(baseW * fullscreenZoom)}px; max-width: none; height: auto;`;
    }
    return `max-width: none; transform: scale(${fullscreenZoom}); transform-origin: top center;`;
  });

  function openFullscreen(frameId: string): void {
    fullscreenFrameId = frameId;
    fullscreenZoomMode = 'fit';
    fullscreenZoom = 1;
    naturalImgWidth = 0;
    naturalImgHeight = 0;
    if (selectedIds.length <= 1) {
      selectedIds = [frameId];
      lastClickedId = frameId;
    }
  }

  function closeFullscreen(): void {
    fullscreenFrameId = null;
  }

  function stepFullscreen(delta: number): void {
    if (!fullscreenFrameId || fullscreenList.length === 0) return;
    const idx = fullscreenList.findIndex((s) => s.id === fullscreenFrameId);
    if (idx === -1) return;
    const nextIdx = (idx + delta + fullscreenList.length) % fullscreenList.length;
    const nextId = fullscreenList[nextIdx].id;
    fullscreenFrameId = nextId;
    naturalImgWidth = 0;
    naturalImgHeight = 0;
    if (selectedIds.length <= 1) {
      selectedIds = [nextId];
      lastClickedId = nextId;
    }
  }

  function setActualZoom(scale: number): void {
    fullscreenZoomMode = 'actual';
    fullscreenZoom = Math.min(2.5, Math.max(0.25, Math.round(scale * 100) / 100));
  }

  function zoomIn(): void {
    if (fullscreenZoomMode === 'fit') {
      setActualZoom(1);
      return;
    }
    const next = ZOOM_STEPS.find((z) => z > fullscreenZoom + 0.01);
    setActualZoom(next ?? Math.min(2.5, fullscreenZoom + 0.25));
  }

  function zoomOut(): void {
    if (fullscreenZoomMode === 'fit') {
      setActualZoom(0.75);
      return;
    }
    const prev = [...ZOOM_STEPS].reverse().find((z) => z < fullscreenZoom - 0.01);
    setActualZoom(prev ?? Math.max(0.25, fullscreenZoom - 0.25));
  }

  function toggleFitActual(): void {
    if (fullscreenZoomMode === 'fit') {
      fullscreenZoomMode = 'actual';
      fullscreenZoom = 1;
    } else {
      fullscreenZoomMode = 'fit';
      fullscreenZoom = 1;
    }
  }

  function onFullscreenImgLoad(e: Event): void {
    if (e.currentTarget instanceof HTMLImageElement) {
      naturalImgWidth = e.currentTarget.naturalWidth;
      naturalImgHeight = e.currentTarget.naturalHeight;
    }
  }

  function handleDialogClose(): void {
    if (fullscreenFrameId) {
      closeFullscreen();
      return;
    }
    onclose();
  }

  function isEditableEl(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
  }

  function onOrganizerKeydown(e: KeyboardEvent): void {
    if (!open) return;
    if (fullscreenFrameId) {
      if (isEditableEl(e.target)) return;
      if (e.key === 'ArrowLeft') {
        e.preventDefault();
        stepFullscreen(-1);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        stepFullscreen(1);
      } else if (e.key === '+' || e.key === '=') {
        e.preventDefault();
        zoomIn();
      } else if (e.key === '-') {
        e.preventDefault();
        zoomOut();
      } else if (e.key === '0' || e.key.toLowerCase() === 'f') {
        e.preventDefault();
        fullscreenZoomMode = 'fit';
        fullscreenZoom = 1;
      } else if (e.key === '1') {
        e.preventDefault();
        setActualZoom(1);
      } else if (e.key.toLowerCase() === 'i') {
        e.preventDefault();
        fullscreenShowDock = !fullscreenShowDock;
      }
      return;
    }
    if (
      activeTab === 'classify' &&
      e.key === ' ' &&
      singleId &&
      !isEditableEl(e.target) &&
      !(e.target instanceof HTMLButtonElement)
    ) {
      e.preventDefault();
      openFullscreen(singleId);
    }
  }

  function patchFrame(frameId: string, patch: Partial<DraftFrame>): void {
    const cur = drafts[frameId];
    if (!cur) return;
    drafts = {
      ...drafts,
      [frameId]: { ...cur, ...patch },
    };
  }

  function setFrameScope(frameId: string, scope: FrameScope): void {
    if (scope === 'reference') {
      patchFrame(frameId, { scope: 'reference', included: false });
      return;
    }
    if (scope === 'shared') {
      patchFrame(frameId, { scope: 'shared', isComponent: true, included: true });
      return;
    }
    patchFrame(frameId, { scope: 'screen', included: true });
  }

  function toggleFrameSharedScreen(frameId: string, rootId: string): void {
    const draft = drafts[frameId];
    if (!draft) return;
    const cur = draft.sharedInScreenIds;
    const next = cur.includes(rootId) ? cur.filter((x) => x !== rootId) : [...cur, rootId];
    patchFrame(frameId, { sharedInScreenIds: next });
  }

  /** Rename a user-defined Screen across ALL frames belonging to it. */
  function renameScreenGroup(oldName: string, newName: string): void {
    const oldKey = oldName.trim().toLowerCase();
    const cleaned = newName.trim();
    if (!oldKey || !cleaned || oldKey === cleaned.toLowerCase()) return;

    const next = { ...drafts };
    let changed = 0;
    for (const [id, d] of Object.entries(next)) {
      if (d.scope === 'screen' && d.screenName.trim().toLowerCase() === oldKey) {
        next[id] = { ...d, screenName: cleaned };
        changed += 1;
      }
    }
    if (changed > 0) {
      drafts = next;
      if (activeFilter === `screen:${oldKey}`) {
        activeFilter = `screen:${cleaned.toLowerCase()}`;
      }
      toasts.show(`Đã đổi tên màn "${oldName}" → "${cleaned}" (${changed} frame)`);
    }
  }

  function toggleSelect(id: string, shiftKey: boolean, multiToggle: boolean): void {
    if (shiftKey && lastClickedId) {
      const ids = filteredScreens.map((s) => s.id);
      const a = ids.indexOf(lastClickedId);
      const b = ids.indexOf(id);
      if (a !== -1 && b !== -1) {
        const [lo, hi] = a < b ? [a, b] : [b, a];
        selectedIds = [...new Set([...selectedIds, ...ids.slice(lo, hi + 1)])];
        lastClickedId = id;
        return;
      }
    }
    if (multiToggle) {
      if (selectedIds.includes(id)) {
        selectedIds = selectedIds.filter((x) => x !== id);
      } else {
        selectedIds = [...selectedIds, id];
      }
      lastClickedId = id;
      return;
    }
    selectedIds = [id];
    lastClickedId = id;
  }

  function selectAllFiltered(): void {
    selectedIds = filteredScreens.map((s) => s.id);
  }

  function clearSelection(): void {
    selectedIds = [];
    resetBatchForm();
  }

  function applyBatchToScreen(): void {
    if (selectedIds.length < 2) return;
    const targetScreen = batchScreenName.trim();
    if (!targetScreen) {
      toasts.error('Hãy nhập hoặc chọn tên Màn hình cần gom vào.', { category: 'figma' });
      return;
    }
    const next = { ...drafts };
    for (const sid of selectedIds) {
      const cur = next[sid];
      if (!cur) continue;
      next[sid] = {
        ...cur,
        scope: 'screen',
        screenName: targetScreen,
        isComponent: false,
        componentName: '',
        included: true,
      };
    }
    drafts = next;
    toasts.success(`Đã gom ${selectedIds.length} frame vào màn "${targetScreen}"!`);
    selectedIds = [selectedIds[0]];
    resetBatchForm();
  }

  function applyBatchToComponent(): void {
    if (selectedIds.length < 2) return;
    const compName = batchComponentName.trim();
    if (!compName) {
      toasts.error('Hãy nhập tên Modal / Component chung (VD: Modal chi tiết hạn mức).', { category: 'figma' });
      return;
    }
    const trimmedScreen = batchScreenName.trim();
    const trimmedCond = batchDisplayCondition.trim();
    // Fallback screen name from first selected frame that already has one
    const fallbackScreen =
      trimmedScreen ||
      selectedIds.map((id) => drafts[id]?.screenName?.trim() ?? '').find(Boolean) ||
      definedScreens[0]?.name ||
      '';
    const next = { ...drafts };
    for (let idx = 0; idx < selectedIds.length; idx++) {
      const sid = selectedIds[idx];
      const cur = next[sid];
      if (!cur) continue;
      next[sid] = {
        ...cur,
        scope: 'screen',
        screenName: fallbackScreen || cur.screenName,
        isComponent: true,
        componentName: compName,
        // Set trigger condition cleanly (base inherits trigger, sub-states keep their own data condition if already set)
        displayCondition: idx === 0 && trimmedCond ? trimmedCond : cur.displayCondition || trimmedCond,
        included: true,
      };
    }
    drafts = next;
    toasts.success(
      `Đã gom ${selectedIds.length} frame thành 1 Component "${compName}" (tự bầu 1 bản gốc + ${selectedIds.length - 1} biến thể DATA)!`,
      { category: 'figma' },
    );
    selectedIds = [selectedIds[0]];
    resetBatchForm();
  }

  function applyBatchToShared(): void {
    if (selectedIds.length < 2) return;
    const compName = batchSharedName.trim();
    if (!compName) {
      toasts.error('Hãy nhập tên Component dùng chung.', { category: 'figma' });
      return;
    }
    const next = { ...drafts };
    for (const sid of selectedIds) {
      const cur = next[sid];
      if (!cur) continue;
      next[sid] = {
        ...cur,
        scope: 'shared',
        screenName: '',
        isComponent: true,
        componentName: compName,
        included: true,
      };
    }
    drafts = next;
    toasts.success(`Đã gom ${selectedIds.length} frame thành 1 Shared Component "${compName}"!`);
    selectedIds = [selectedIds[0]];
    resetBatchForm();
  }

  function applyBatchToReference(): void {
    if (selectedIds.length < 2) return;
    const next = { ...drafts };
    for (const sid of selectedIds) {
      const cur = next[sid];
      if (!cur) continue;
      next[sid] = {
        ...cur,
        scope: 'reference',
        included: false,
      };
    }
    drafts = next;
    toasts.show(`Đã đánh dấu ${selectedIds.length} frame là ảnh Tham khảo (bỏ qua khi code).`);
    selectedIds = [selectedIds[0]];
    resetBatchForm();
  }

  async function runAutoSuggest(): Promise<void> {
    if (autoSuggesting || rawScreens.length < 2) return;
    autoSuggesting = true;
    try {
      const res = await api<AutoClusterResponse>(`/api/tasks/${task.id}/auto-cluster`, {
        method: 'POST',
      });
      const clusterNameByPrimaryId = new Map<string, string>();
      for (const cl of res.clusters ?? []) {
        clusterNameByPrimaryId.set(cl.primaryId, cl.primaryName);
      }

      // Save undo snapshot before applying Auto-Group 2.0
      const snapshot: Record<string, DraftFrame> = {};
      for (const [k, v] of Object.entries(drafts)) {
        snapshot[k] = { ...v, sharedInScreenIds: [...v.sharedInScreenIds] };
      }
      preAutoDrafts = snapshot;

      const next = { ...drafts };
      let compGroups = new Set<string>();
      for (const a of res.assignments ?? []) {
        const cur = next[a.screenId];
        if (!cur) continue;
        const pid = a.parentScreenId || a.stateOfScreenId || a.screenId;
        const role = a.frameRole ?? (a.stateOfScreenId ? 'state' : 'screen');
        const nextScope: FrameScope = role === 'shared-component' ? 'shared' : 'screen';
        const compName = (a.componentName ?? '').trim();
        const isComp = role === 'component' || role === 'shared-component' || Boolean(compName);
        const suggestedScreen =
          nextScope === 'shared'
            ? ''
            : (a.screenName ?? '').trim() || clusterNameByPrimaryId.get(pid) || cur.rawFigmaName;
        const suggestedState = (a.stateLabel ?? '').trim();
        const suggestedDisplayCond = (a.displayCondition ?? '').trim() || cur.displayCondition.trim();

        if (isComp && compName) {
          compGroups.add(`${suggestedScreen.toLowerCase()}::${compName.toLowerCase()}`);
        }

        next[a.screenId] = {
          ...cur,
          scope: nextScope,
          screenName: suggestedScreen,
          isComponent: isComp,
          componentName: compName,
          displayCondition: suggestedDisplayCond,
          stateLabel: suggestedState,
          included: true,
          wasRoot: role === 'screen',
          wasCompBase: role === 'component' || role === 'shared-component',
        };
      }
      drafts = next;
      pinnedCompBaseByKey = {};
      activeFilter = 'all';
      toasts.success(
        `✨ Đã tự gom ${res.totalScreens} frame → ${res.clusterCount} Màn hình · ${compGroups.size} Component! Kiểm tra ở tab Sơ đồ Graph hoặc bấm Lưu tổ chức.`,
        { category: 'figma' },
      );
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma' });
    } finally {
      autoSuggesting = false;
    }
  }

  async function saveOrganization(): Promise<void> {
    if (saving) return;
    saving = true;
    try {
      const updates = compiledScreens.map((s) => ({
        id: s.id,
        name: s.name,
        screenName: s.screenName ?? '',
        frameRole: effectiveFrameRole(s),
        parentScreenId: s.parentScreenId ?? '',
        componentName: s.componentName ?? '',
        displayCondition: s.displayCondition ?? '',
        stateLabel: s.stateLabel ?? '',
        notes: s.notes ?? '',
        routeHint: s.routeHint ?? '',
        captureSelector: s.captureSelector ?? '',
        sharedInScreenIds: s.sharedInScreenIds ?? [],
        included: s.included !== false,
      }));
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/organize-frames`, {
        method: 'POST',
        body: { updates },
      });
      if (res.task) tasks.upsert(res.task);
      toasts.success(
        `Đã lưu tổ chức ${rawScreens.length} frame: ${definedScreens.length} Màn hình · ${componentCount} Component!`,
        { category: 'figma', title: 'Tổ chức Frame' },
      );
      onclose();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma' });
    } finally {
      saving = false;
    }
  }

  function gridColsCls(density: GridDensity): string {
    if (density === 'wide') return 'grid-cols-1';
    if (density === 'large') return 'grid-cols-1 sm:grid-cols-2';
    return 'grid-cols-2 sm:grid-cols-3';
  }

  function thumbHeightCls(density: GridDensity): string {
    if (density === 'wide') return 'h-[360px]';
    if (density === 'large') return 'h-[205px]';
    return 'h-[118px]';
  }
</script>

<svelte:window onkeydown={onOrganizerKeydown} />

{#snippet frameFields(draft: DraftFrame, idPrefix: string)}
  {@const compiled = screenById.get(draft.id)}
  {@const isRef = draft.scope === 'reference'}
  {@const isShared = draft.scope === 'shared'}
  {@const showCompDetails = !isRef && (draft.isComponent || isShared)}
  {@const advancedFilledCount =
    (isShared || isRef ? 1 : 0) +
    (draft.routeHint.trim() ? 1 : 0) +
    (draft.captureSelector.trim() ? 1 : 0) +
    (draft.notes.trim() ? 1 : 0)}

  <!-- Live formatted frame title preview -->
  {#if compiled}
    <div class="rounded-[10px] border border-accent/35 bg-accent-soft/45 px-2.5 py-1.5">
      <div class="flex items-center justify-between gap-2">
        <span class="text-[9.5px] font-semibold tracking-wide text-lavender uppercase">
          Tên sau khi gom
        </span>
        {#if isRef}
          <span class="rounded-full border border-line bg-surface px-1.5 py-0.2 text-[9.5px] text-subtle">Tham khảo (bỏ qua)</span>
        {:else if isShared}
          <span class="rounded-full border border-success/45 bg-success-soft px-1.5 py-0.2 text-[9.5px] font-semibold text-success">♻️ Dùng chung</span>
        {/if}
      </div>
      <p class="mt-0.5 text-[12px] font-semibold text-fg-strong break-words">
        {compiled.name}
      </p>
      {#if draft.rawFigmaName && draft.rawFigmaName !== compiled.name}
        <p class="mt-0.5 truncate font-mono text-[9.5px] text-subtle" title={draft.rawFigmaName}>
          Figma gốc: {draft.rawFigmaName}
        </p>
      {/if}
    </div>
  {/if}

  {#if !isRef}
    <!-- ① THUỘC MÀN HÌNH / COMPONENT NÀO? -->
    <div class="flex flex-col gap-2 rounded-[11px] border border-line/85 bg-surface/65 p-2.5">
      <div class="flex items-center justify-between gap-2">
        <label for={`${idPrefix}-screen-name`} class="flex items-center gap-1.5 text-[11px] font-semibold text-fg-strong">
          <span class="inline-flex size-4 items-center justify-center rounded-full bg-accent text-[9.5px] font-bold text-white">1</span>
          Thuộc nhóm nào?
        </label>

        <!-- Simple 2-way role toggle: Màn hình | Modal / Component -->
        {#if !isShared}
          <div class="inline-flex items-center rounded-full border border-line bg-surface p-0.5 text-[10px]">
            <button
              type="button"
              onclick={() => patchFrame(draft.id, { isComponent: false })}
              class={cx(
                'inline-flex items-center gap-1 rounded-full px-2 py-0.5 font-medium transition-colors',
                !draft.isComponent ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
              )}
            >
              <Monitor size={10} aria-hidden="true" /> Màn hình
            </button>
            <button
              type="button"
              onclick={() => patchFrame(draft.id, { isComponent: true })}
              class={cx(
                'inline-flex items-center gap-1 rounded-full px-2 py-0.5 font-medium transition-colors',
                draft.isComponent ? 'border border-indigo/55 bg-indigo-soft text-indigo font-semibold' : 'text-muted hover:text-fg-strong',
              )}
            >
              🧩 Modal / Comp
            </button>
          </div>
        {/if}
      </div>

      {#if draft.scope === 'screen'}
        <Input
          id={`${idPrefix}-screen-name`}
          inputSize="sm"
          value={draft.screenName}
          oninput={(e) => patchFrame(draft.id, { screenName: e.currentTarget.value })}
          placeholder="Tên Màn hình (VD: Quản lý hạn mức, Lịch sử gói…)"
          aria-label="Tên Màn hình"
        />

        {#if definedScreens.length > 0}
          <div class="flex flex-wrap gap-1">
            {#each definedScreens as ds (ds.key)}
              {@const active = draft.screenName.trim().toLowerCase() === ds.key}
              {#if renamingScreenChip === ds.key}
                <div class="inline-flex items-center gap-1 rounded-full border border-accent bg-surface px-1.5 py-0.5">
                  <input
                    type="text"
                    bind:value={renameChipValue}
                    onkeydown={(e) => {
                      if (e.key === 'Enter') {
                        renameScreenGroup(ds.name, renameChipValue);
                        renamingScreenChip = null;
                      } else if (e.key === 'Escape') {
                        renamingScreenChip = null;
                      }
                    }}
                    class="w-[130px] bg-transparent text-[10.5px] text-fg-strong outline-none"
                    aria-label="Tên màn hình mới"
                  />
                  <button
                    type="button"
                    onclick={() => {
                      renameScreenGroup(ds.name, renameChipValue);
                      renamingScreenChip = null;
                    }}
                    class="text-success"
                    aria-label="Lưu tên màn"
                  >
                    <Check size={11} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    onclick={() => (renamingScreenChip = null)}
                    class="text-muted"
                    aria-label="Hủy đổi tên"
                  >
                    <X size={11} aria-hidden="true" />
                  </button>
                </div>
              {:else}
                <span
                  class={cx(
                    'inline-flex items-center overflow-hidden rounded-full border text-[10px] transition-colors',
                    active
                      ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                      : 'border-line bg-surface text-muted hover:border-accent/45 hover:text-fg-strong',
                  )}
                >
                  <button
                    type="button"
                    onclick={() => patchFrame(draft.id, { screenName: ds.name })}
                    class="max-w-[165px] truncate px-2 py-0.5 text-left"
                    title={`Gán vào màn: ${ds.name}`}
                  >
                    {ds.name} ({ds.count})
                  </button>
                  <button
                    type="button"
                    onclick={(e) => {
                      e.stopPropagation();
                      renamingScreenChip = ds.key;
                      renameChipValue = ds.name;
                    }}
                    title={`Đổi tên màn "${ds.name}" cho toàn bộ ${ds.count} frame`}
                    aria-label={`Đổi tên màn ${ds.name}`}
                    class="border-l border-line/60 px-1.5 py-0.5 text-subtle hover:bg-accent hover:text-white"
                  >
                    <Pencil size={9.5} aria-hidden="true" />
                  </button>
                </span>
              {/if}
            {/each}
          </div>
        {/if}
      {/if}

      {#if showCompDetails}
        {@const existingComps = existingComponentNamesFor(draft)}
        {@const isCompSubState = Boolean(compiled && compiled.frameRole !== 'component' && compiled.frameRole !== 'shared-component' && draft.componentName.trim())}
        {@const subCount = compiled && !isCompSubState ? componentSubStateCount(draft.id) : 0}
        <div class="flex flex-col gap-1.5 border-t border-line/60 pt-2">
          <Input
            inputSize="sm"
            value={draft.componentName}
            oninput={(e) => patchFrame(draft.id, { componentName: e.currentTarget.value })}
            placeholder="Tên Modal / Component (đặt giống nhau để gom thành 1)"
            aria-label="Tên Component"
          />
          {#if existingComps.length > 0}
            <div class="flex flex-wrap items-center gap-1">
              {#each existingComps as cn (cn)}
                <button
                  type="button"
                  onclick={() => patchFrame(draft.id, { componentName: cn })}
                  class={cx(
                    'rounded-full border px-2 py-0.5 text-[10px] transition-colors',
                    draft.componentName.trim().toLowerCase() === cn.toLowerCase()
                      ? 'border-indigo/65 bg-indigo-soft text-indigo font-semibold'
                      : 'border-line bg-surface text-muted hover:border-indigo/50 hover:text-fg-strong',
                  )}
                >
                  🧩 {cn}
                </button>
              {/each}
            </div>
          {/if}
          {#if isCompSubState}
            <div class="flex flex-wrap items-center justify-between gap-1.5 rounded-[8px] border border-fuchsia/35 bg-fuchsia-soft/20 px-2 py-1 text-[10px] text-fuchsia">
              <span>↳ Biến thể DATA của <strong>{draft.componentName.trim()}</strong></span>
              <button
                type="button"
                onclick={() => pinAsComponentBase(draft)}
                class="rounded-full border border-indigo/50 bg-indigo-soft px-2 py-0.5 text-[9.5px] font-semibold text-indigo transition-colors hover:bg-indigo hover:text-white"
              >
                ★ Đặt làm bản gốc
              </button>
            </div>
          {:else if subCount > 0}
            <p class="rounded-[8px] border border-indigo/35 bg-indigo-soft/25 px-2 py-1 text-[10px] text-indigo">
              ★ Bản gốc · đang gom <strong>+{subCount}</strong> biến thể DATA vào 1 Component duy nhất
            </p>
          {/if}
          <label for={`${idPrefix}-display-cond`} class="flex items-center gap-1 text-[10px] font-semibold text-indigo">
            <Zap size={10.5} aria-hidden="true" />
            {isCompSubState ? 'Điều kiện DATA (tuỳ chọn)' : 'Hiển thị khi nào?'}
          </label>
          <Input
            id={`${idPrefix}-display-cond`}
            inputSize="sm"
            value={draft.displayCondition}
            oninput={(e) => patchFrame(draft.id, { displayCondition: e.currentTarget.value })}
            placeholder={isCompSubState
              ? 'VD: Khi không có Addon / Khi addon hết hạn…'
              : 'VD: Khi bấm Xem chi tiết / Khi bấm Bộ lọc…'}
            aria-label={isCompSubState ? 'Điều kiện DATA trạng thái con' : 'Hiển thị khi nào'}
          />
        </div>
      {/if}
    </div>

    <!-- ② TRẠNG THÁI / ĐIỂM KHÁC BIỆT (CÓ THỂ BỎ TRỐNG — KOUNTER TỰ DIFF) -->
    <div class="flex flex-col gap-1.5">
      <div class="flex items-center justify-between gap-2">
        <label for={`${idPrefix}-state-label`} class="flex items-center gap-1.5 text-[11px] font-semibold text-fg-strong">
          <span class="inline-flex size-4 items-center justify-center rounded-full bg-fuchsia text-[9.5px] font-bold text-white">2</span>
          Trạng thái / Điểm khác biệt
        </label>
        <span class="text-[9.5px] text-subtle">Có thể bỏ trống</span>
      </div>
      <Input
        id={`${idPrefix}-state-label`}
        inputSize="sm"
        value={draft.stateLabel}
        oninput={(e) => patchFrame(draft.id, { stateLabel: e.currentTarget.value })}
        placeholder="VD: Mặc định, Trống, Gói chính hết hạn, Meeting…"
        aria-label="Trạng thái của frame"
      />
      <div class="flex flex-wrap gap-1">
        {#each STATE_PRESETS as p (p)}
          <button
            type="button"
            onclick={() => patchFrame(draft.id, { stateLabel: p })}
            class={cx(
              'rounded-full border px-2 py-0.5 text-[10px] transition-colors',
              draft.stateLabel === p
                ? 'border-fuchsia/60 bg-fuchsia-soft text-fuchsia font-semibold'
                : 'border-line bg-surface text-muted hover:border-accent/50 hover:text-fg-strong',
            )}
          >
            {p}
          </button>
        {/each}
      </div>
    </div>
  {/if}

  <!-- Automatic Component/Style/Text Diff detected vs baseline frame -->
  {#if compiled && compiled.parentScreenId}
    {@const diffKey = `${draft.id}::${compiled.parentScreenId}`}
    {@const diffData = diffCache[diffKey]}
    {@const baseFrame = screenById.get(compiled.parentScreenId)}
    {#if diffData && diffData.totalChangeCount > 0}
      <div class="rounded-[10px] border border-fuchsia/35 bg-fuchsia-soft/20 p-2 text-[10.5px]">
        <button
          type="button"
          onclick={() => (diffExpanded = !diffExpanded)}
          class="flex w-full items-center justify-between gap-2 text-left"
        >
          <span class="flex items-center gap-1.5 font-semibold text-fuchsia">
            <Sparkles size={11.5} aria-hidden="true" />
            Tự phát hiện {diffData.totalChangeCount} thay đổi so với bản gốc
          </span>
          <span class="shrink-0 text-[10px] font-medium text-lavender">
            {diffExpanded ? 'Thu gọn' : 'Chi tiết'}
          </span>
        </button>

        <p class="mt-0.5 truncate text-[9.5px] text-muted" title={baseFrame?.name ?? diffData.baseScreenName}>
          So với: {baseFrame?.name ?? diffData.baseScreenName}
        </p>

        {#if diffExpanded}
          <div class="mt-2 flex flex-col gap-1.5 border-t border-fuchsia/20 pt-2 text-[10px]">
            {#if diffData.variantChanges.length > 0}
              <div>
                <span class="font-semibold text-indigo">🧩 Component đổi Variant:</span>
                <ul class="mt-0.5 space-y-0.5 pl-3 text-fg/90">
                  {#each diffData.variantChanges.slice(0, 5) as item (item)}
                    <li class="truncate" title={item}>• {item}</li>
                  {/each}
                </ul>
              </div>
            {/if}
            {#if diffData.styleChanges.length > 0}
              <div>
                <span class="font-semibold text-fuchsia">🎨 Đổi màu / Style CSS:</span>
                <ul class="mt-0.5 space-y-0.5 pl-3 text-fg/90">
                  {#each diffData.styleChanges.slice(0, 5) as item (item)}
                    <li class="truncate" title={item}>• {item}</li>
                  {/each}
                </ul>
              </div>
            {/if}
            {#if diffData.assetChanges.length > 0}
              <div>
                <span class="font-semibold text-success">🖼 Đổi Icon / Asset:</span>
                <ul class="mt-0.5 space-y-0.5 pl-3 text-fg/90">
                  {#each diffData.assetChanges.slice(0, 4) as item (item)}
                    <li class="truncate" title={item}>• {item}</li>
                  {/each}
                </ul>
              </div>
            {/if}
            {#if diffData.addedTexts.length > 0}
              <p class="truncate text-fg/90" title={diffData.addedTexts.join(' | ')}>
                <strong class="text-success">+ Text mới:</strong> {diffData.addedTexts.slice(0, 5).join(' · ')}
              </p>
            {/if}
            {#if diffData.removedTexts.length > 0}
              <p class="truncate text-muted" title={diffData.removedTexts.join(' | ')}>
                <strong class="text-warning">− Text ẩn:</strong> {diffData.removedTexts.slice(0, 4).join(' · ')}
              </p>
            {/if}
            {#if diffData.addedNodes.length > 0}
              <p class="truncate text-fg/90" title={diffData.addedNodes.join(', ')}>
                <strong class="text-lavender">+ Hiện thêm:</strong> {diffData.addedNodes.slice(0, 5).join(', ')}
              </p>
            {/if}
            {#if diffData.removedNodes.length > 0}
              <p class="truncate text-muted" title={diffData.removedNodes.join(', ')}>
                <strong class="text-subtle">− Ẩn đi:</strong> {diffData.removedNodes.slice(0, 5).join(', ')}
              </p>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  {/if}

  <!-- COLLAPSIBLE ADVANCED OPTIONS (Progressive Disclosure: hidden by default to eliminate clutter) -->
  <div class="rounded-[10px] border border-line/80 bg-surface/45">
    <button
      type="button"
      onclick={() => (advancedOpen = !advancedOpen)}
      class="flex w-full items-center justify-between gap-2 px-2.5 py-2 text-left text-[10.5px] font-medium text-muted transition-colors hover:text-fg-strong"
    >
      <span class="inline-flex items-center gap-1.5">
        <SlidersHorizontal size={11.5} aria-hidden="true" class="text-orchid" />
        Tùy chọn nâng cao (Ghi chú, Route, Dùng chung, Tham khảo)
        {#if advancedFilledCount > 0}
          <span class="rounded-full bg-accent-soft px-1.5 py-0.2 font-mono text-[9.5px] font-semibold text-lavender">
            {advancedFilledCount}
          </span>
        {/if}
      </span>
      {#if advancedOpen}
        <ChevronUp size={13} aria-hidden="true" />
      {:else}
        <ChevronDown size={13} aria-hidden="true" />
      {/if}
    </button>

    {#if advancedOpen}
      <div class="flex flex-col gap-2 border-t border-line/65 p-2.5">
        <div class="flex flex-col gap-1">
          <span class="text-[10px] font-semibold text-muted">Phạm vi đặc biệt</span>
          <div class="grid grid-cols-3 gap-1 text-[10px]">
            <button
              type="button"
              onclick={() => setFrameScope(draft.id, 'screen')}
              class={cx(
                'rounded-[8px] border px-2 py-1 font-medium transition-colors',
                draft.scope === 'screen' ? 'glass-seg-active' : 'border-line bg-surface text-muted hover:text-fg-strong',
              )}
            >
              Màn thường
            </button>
            <button
              type="button"
              onclick={() => setFrameScope(draft.id, 'shared')}
              class={cx(
                'rounded-[8px] border px-2 py-1 font-medium transition-colors',
                isShared ? 'border-success/55 bg-success-soft text-success' : 'border-line bg-surface text-muted hover:text-fg-strong',
              )}
            >
              ♻️ Dùng chung
            </button>
            <button
              type="button"
              onclick={() => setFrameScope(draft.id, 'reference')}
              class={cx(
                'rounded-[8px] border px-2 py-1 font-medium transition-colors',
                isRef ? 'border-line-strong bg-surface-3 text-fg-strong' : 'border-line bg-surface text-muted hover:text-fg-strong',
              )}
            >
              👁️ Tham khảo
            </button>
          </div>
        </div>

        {#if isShared && definedScreens.length > 0}
          <div class="flex flex-col gap-1">
            <span class="text-[10px] text-muted">Xuất hiện ở màn nào (bỏ trống = toàn Feature):</span>
            <div class="flex flex-wrap gap-1">
              {#each definedScreens as ds (ds.key)}
                {@const active = draft.sharedInScreenIds.includes(ds.rootId)}
                <button
                  type="button"
                  onclick={() => toggleFrameSharedScreen(draft.id, ds.rootId)}
                  class={cx(
                    'rounded-full border px-2 py-0.5 text-[10px] transition-colors',
                    active
                      ? 'border-success/55 bg-success-soft text-success'
                      : 'border-line bg-surface text-muted hover:text-fg-strong',
                  )}
                >
                  {ds.name}
                </button>
              {/each}
            </div>
          </div>
        {/if}

        {#if draft.scope === 'screen'}
          <Input
            mono
            inputSize="sm"
            value={draft.routeHint}
            oninput={(e) => patchFrame(draft.id, { routeHint: e.currentTarget.value })}
            placeholder="Route đích của màn (VD: /subscription/manage)"
            aria-label="Route đích"
          />
        {/if}

        {#if showCompDetails}
          <Input
            mono
            inputSize="sm"
            value={draft.captureSelector}
            oninput={(e) => patchFrame(draft.id, { captureSelector: e.currentTarget.value })}
            placeholder="CSS Selector soi live (VD: .detail-modal)"
            aria-label="CSS Selector soi live"
          />
        {/if}

        <Textarea
          id={`${idPrefix}-frame-notes`}
          rows={2}
          value={draft.notes}
          oninput={(e) => patchFrame(draft.id, { notes: e.currentTarget.value })}
          placeholder="Ghi chú chi tiết về dữ liệu, tương tác cho AI (tuỳ chọn)…"
          aria-label="Mô tả cho frame"
        />
      </div>
    {/if}
  </div>
{/snippet}

<Dialog
  {open}
  onclose={handleDialogClose}
  label="Tổ chức Frame Figma theo Màn hình & Trạng thái"
  class="flex h-[94vh] max-h-[95vh] w-[1440px] max-w-[97vw] flex-col overflow-hidden"
>
  <!-- Top Header with Prominent 2-Tab Switcher -->
  <header class="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-line px-5 py-3">
    <div class="flex min-w-0 items-center gap-2.5">
      <span class="flex size-8.5 shrink-0 items-center justify-center rounded-full border border-accent/45 bg-accent-soft text-orchid">
        <GitBranch size={15} aria-hidden="true" />
      </span>
      <div class="min-w-0">
        <h3 class="truncate text-[14px] font-semibold tracking-tight text-fg-strong">
          Tổ chức Frame theo Màn hình &amp; Trạng thái ({rawScreens.length} frame)
        </h3>
        <p class="truncate text-[11px] text-muted">
          Bấm Tự gom thông minh để xếp sẵn, hoặc tick nhiều ảnh để gom thành 1 Màn hình / Modal trong 1 click
        </p>
      </div>
    </div>

    <!-- Primary 2-Tab Switcher: Phân loại Frame | Sơ đồ Graph Màn hình -->
    <div
      class="inline-flex items-center rounded-full border border-line-strong bg-surface-2/85 p-1"
      role="tablist"
      aria-label="Chế độ xem Tổ chức Frame"
    >
      <button
        type="button"
        role="tab"
        aria-selected={activeTab === 'classify'}
        onclick={() => (activeTab = 'classify')}
        class={cx(
          'inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11.5px] font-semibold transition-all',
          activeTab === 'classify'
            ? 'glass-seg-active shadow-sm'
            : 'text-muted hover:text-fg-strong',
        )}
      >
        <LayoutGrid size={13} aria-hidden="true" />
        Phân loại Frame ({rawScreens.length})
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={activeTab === 'graph'}
        onclick={() => (activeTab = 'graph')}
        class={cx(
          'inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11.5px] font-semibold transition-all',
          activeTab === 'graph'
            ? 'glass-seg-active shadow-sm'
            : 'text-muted hover:text-fg-strong',
        )}
      >
        <Network size={13} aria-hidden="true" />
        Sơ đồ Graph Màn hình
        <span class="rounded-full bg-white/12 px-1.5 py-0.2 font-mono text-[10px]">
          {definedScreens.length} màn · {componentCount} comp
        </span>
      </button>
    </div>

    <div class="flex items-center gap-2">
      {#if preAutoDrafts}
        <Button size="xs" variant="ghost" icon={RotateCcw} onclick={undoAutoSuggest}>
          Hoàn tác
        </Button>
      {/if}
      <Button
        size="xs"
        variant="primary"
        icon={Wand}
        loading={autoSuggesting}
        disabled={rawScreens.length < 2}
        onclick={runAutoSuggest}
      >
        Tự gom thông minh
      </Button>
      <button
        type="button"
        aria-label="Đóng bảng tổ chức Frame"
        onclick={onclose}
        class="flex size-7.5 items-center justify-center rounded-full border border-line bg-surface-2/80 text-subtle transition-colors hover:text-fg-strong"
      >
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  </header>

  <!-- TAB 1: CLASSIFY GRID + DEDICATED FULL-HEIGHT INSPECTOR -->
  {#if activeTab === 'classify'}
    <div class="grid min-h-0 flex-1 grid-cols-1 gap-3 overflow-hidden p-4 lg:grid-cols-[minmax(0,1.45fr)_minmax(390px,430px)]">
      <!-- LEFT PANE: Visual Frame Grid filtered by User-Defined Screen / Unassigned / Missing State -->
      <section class="flex min-h-0 flex-col gap-2.5 overflow-hidden">
        <!-- Filter Pills -->
        <div class="flex flex-wrap items-center gap-1">
          <button
            type="button"
            onclick={() => (activeFilter = 'all')}
            class={cx(
              'rounded-full border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap transition-colors',
              activeFilter === 'all'
                ? 'glass-seg-active'
                : 'border-line bg-surface-2/60 text-muted hover:text-fg-strong',
            )}
          >
            Tất cả ({rawScreens.length})
          </button>

          {#if unassignedCount > 0}
            <button
              type="button"
              onclick={() => (activeFilter = 'unassigned')}
              class={cx(
                'inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap transition-colors',
                activeFilter === 'unassigned'
                  ? 'border-warning bg-warning-soft text-warning'
                  : 'border-warning/45 bg-warning-soft/45 text-warning hover:border-warning',
              )}
            >
              <AlertCircle size={11} aria-hidden="true" />
              Chưa đặt tên màn ({unassignedCount})
            </button>
          {/if}

          {#if missingStateCount > 0}
            <button
              type="button"
              onclick={() => (activeFilter = 'missing-state')}
              class={cx(
                'rounded-full border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap transition-colors',
                activeFilter === 'missing-state'
                  ? 'border-fuchsia bg-fuchsia-soft text-fuchsia'
                  : 'border-fuchsia/35 bg-fuchsia-soft/35 text-fuchsia hover:border-fuchsia',
              )}
            >
              Chưa đặt trạng thái ({missingStateCount})
            </button>
          {/if}

          {#each definedScreens as ds, idx (ds.key)}
            {@const tabKey = `screen:${ds.key}`}
            <button
              type="button"
              onclick={() => (activeFilter = tabKey)}
              class={cx(
                'max-w-[190px] truncate rounded-full border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap transition-colors',
                activeFilter === tabKey
                  ? 'glass-seg-active'
                  : 'border-line bg-surface-2/60 text-muted hover:text-fg-strong',
              )}
              title={ds.name}
            >
              Màn {idx + 1}: {ds.name} ({ds.count})
            </button>
          {/each}

          {#if componentCount > 0}
            <button
              type="button"
              onclick={() => (activeFilter = 'components')}
              class={cx(
                'rounded-full border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap transition-colors',
                activeFilter === 'components'
                  ? 'glass-seg-active'
                  : 'border-line bg-surface-2/60 text-muted hover:text-fg-strong',
              )}
            >
              Component ({componentCount})
            </button>
          {/if}

          {#if referenceCount > 0}
            <button
              type="button"
              onclick={() => (activeFilter = 'reference')}
              class={cx(
                'rounded-full border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap transition-colors',
                activeFilter === 'reference'
                  ? 'glass-seg-active'
                  : 'border-line bg-surface-2/60 text-muted hover:text-fg-strong',
              )}
            >
              Tham khảo ({referenceCount})
            </button>
          {/if}
        </div>

        <!-- Search + Grid Size + Bulk Select -->
        <div class="flex flex-wrap items-center gap-2">
          <div class="min-w-[180px] flex-1">
            <Input
              inputSize="sm"
              bind:value={search}
              placeholder="Tìm theo tên màn, trạng thái, component, tên Figma gốc, mô tả…"
              aria-label="Tìm frame"
            />
          </div>

          <div
            class="inline-flex shrink-0 items-center rounded-full border border-line bg-surface-2/75 p-0.5"
            role="group"
            aria-label="Kích thước ảnh lưới"
          >
            <button
              type="button"
              onclick={() => (gridDensity = 'compact')}
              title="Hiển thị 3 cột nhỏ"
              class={cx(
                'inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] font-medium transition-colors',
                gridDensity === 'compact' ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
              )}
            >
              <Grid3x3 size={11} aria-hidden="true" /> 3 cột
            </button>
            <button
              type="button"
              onclick={() => (gridDensity = 'large')}
              title="Hiển thị 2 cột lớn (dễ đọc chi tiết)"
              class={cx(
                'inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] font-medium transition-colors',
                gridDensity === 'large' ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
              )}
            >
              <Columns2 size={11} aria-hidden="true" /> 2 cột lớn
            </button>
            <button
              type="button"
              onclick={() => (gridDensity = 'wide')}
              title="Hiển thị 1 cột to tràn khung"
              class={cx(
                'inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] font-medium transition-colors',
                gridDensity === 'wide' ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
              )}
            >
              <Square size={11} aria-hidden="true" /> 1 cột to
            </button>
          </div>

          <button
            type="button"
            onclick={selectAllFiltered}
            class="shrink-0 rounded-full border border-line bg-surface-2/70 px-2.5 py-1 text-[11px] font-medium text-muted transition-colors hover:border-accent/45 hover:text-fg-strong"
            title="Chọn tất cả frame đang hiển thị để gán hàng loạt"
          >
            Chọn nhiều ({filteredScreens.length})
          </button>
          {#if selectedIds.length > 1}
            <button
              type="button"
              onclick={clearSelection}
              class="shrink-0 rounded-full border border-line bg-surface-2/70 px-2.5 py-1 text-[11px] font-medium text-muted transition-colors hover:text-fg-strong"
            >
              Bỏ chọn
            </button>
          {/if}
        </div>

        <!-- Frame Cards Grid -->
        {#if filteredScreens.length === 0}
          <div class="clay-well flex flex-1 items-center justify-center p-8 text-[12px] text-muted">
            Không có frame nào khớp bộ lọc hiện tại.
          </div>
        {:else}
          <div class={cx('grid min-h-0 flex-1 auto-rows-max gap-2.5 overflow-y-auto pr-1', gridColsCls(gridDensity))}>
            {#each filteredScreens as s (s.id)}
              {@const role = effectiveFrameRole(s)}
              {@const isComp = role === 'component' || role === 'shared-component'}
              {@const sn = (s.screenName ?? '').trim()}
              {@const rawName = rawFigmaFrameName(s)}
              {@const picked = selectedSet.has(s.id)}
              {@const thumb = s.hasReferencePng ? taskFileUrl(task.id, `screens/${s.id}/reference.png`, s.updatedAt) : ''}
              <div
                role="button"
                tabindex="0"
                onclick={(e) => toggleSelect(s.id, e.shiftKey, e.metaKey || e.ctrlKey)}
                ondblclick={(e) => {
                  e.stopPropagation();
                  openFullscreen(s.id);
                }}
                onkeydown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    toggleSelect(s.id, e.shiftKey, false);
                  }
                }}
                class={cx(
                  'group flex cursor-pointer flex-col overflow-hidden rounded-[13px] border text-left transition-colors',
                  picked
                    ? 'border-accent bg-accent-soft/65 shadow-[0_0_0_1px_var(--accent)]'
                    : 'border-line bg-surface-2/65 hover:border-accent/45',
                  role === 'reference' && 'opacity-65',
                )}
              >
                <div class={cx('relative flex w-full items-center justify-center overflow-hidden bg-bg/75 p-1.5', thumbHeightCls(gridDensity))}>
                  {#if thumb}
                    <img src={thumb} alt={s.name} loading="lazy" class="max-h-full max-w-full rounded object-contain" />
                  {:else}
                    <ImageOff size={18} aria-hidden="true" class="text-subtle opacity-50" />
                  {/if}

                  <!-- Multi-select checkbox -->
                  <button
                    type="button"
                    aria-label={`Tick chọn nhiều: ${s.name}`}
                    onclick={(e) => {
                      e.stopPropagation();
                      toggleSelect(s.id, e.shiftKey, true);
                    }}
                    class={cx(
                      'absolute top-1.5 left-1.5 flex size-5 items-center justify-center rounded-[6px] border text-white transition-colors',
                      picked
                        ? 'border-accent bg-accent'
                        : 'border-line-strong bg-surface/90 text-transparent hover:border-accent',
                    )}
                    title="Bấm ô tick để chọn nhiều frame cùng lúc (hoặc Shift+Click)"
                  >
                    <Check size={11} aria-hidden="true" strokeWidth={3} />
                  </button>

                  {#if isComp}
                    <span class="absolute top-1.5 right-1.5 rounded-full border border-indigo/50 bg-indigo-soft/95 px-1.5 py-0.5 text-[9.5px] font-semibold text-indigo backdrop-blur-xs">
                      🧩 Component
                    </span>
                  {:else if role === 'reference'}
                    <span class="absolute top-1.5 right-1.5 rounded-full border border-line bg-surface/90 px-1.5 py-0.5 text-[9.5px] font-medium text-subtle">
                      Tham khảo
                    </span>
                  {:else if !sn}
                    <span class="absolute top-1.5 right-1.5 rounded-full border border-warning/55 bg-warning-soft/95 px-1.5 py-0.5 text-[9.5px] font-semibold text-warning backdrop-blur-xs">
                      Chưa đặt tên màn
                    </span>
                  {/if}

                  {#if thumb}
                    <button
                      type="button"
                      aria-label={`Xem toàn màn hình: ${s.name}`}
                      onclick={(e) => {
                        e.stopPropagation();
                        openFullscreen(s.id);
                      }}
                      title="Xem ảnh kích thước màn hình (hoặc double-click vào thẻ)"
                      class="absolute bottom-1.5 left-1.5 inline-flex items-center gap-1 rounded-full border border-white/20 bg-black/75 px-2 py-0.5 text-[10px] font-medium text-white backdrop-blur-xs transition-colors hover:border-accent hover:bg-accent"
                    >
                      <Maximize2 size={10} aria-hidden="true" /> Phóng to
                    </button>
                  {/if}

                  <span class="absolute right-1.5 bottom-1.5 rounded-full bg-black/70 px-1.5 py-0.5 font-mono text-[9.5px] text-white/90">
                    {screenSize(s)}
                  </span>
                </div>

                <div class="flex flex-col gap-1 p-2">
                  <!-- Ordered canonical title: Màn hình: A - B / Màn hình A - Component B -->
                  <span class="truncate text-[11.5px] font-semibold text-fg-strong" title={s.name}>
                    {s.name}
                  </span>

                  {#if rawName !== s.name}
                    <span class="truncate font-mono text-[9.5px] text-subtle" title={`Figma gốc: ${rawName}`}>
                      Figma: {rawName}
                    </span>
                  {/if}

                  <div class="flex flex-wrap items-center gap-1">
                    {#if role === 'shared-component'}
                      <span class="max-w-full truncate rounded-full border border-success/45 bg-success-soft px-1.5 py-0.5 text-[9.5px] font-semibold text-success">
                        ♻️ Dùng chung
                      </span>
                    {:else if sn}
                      <span class="max-w-[140px] truncate rounded-full border border-accent/35 bg-accent-soft/75 px-1.5 py-0.5 text-[9.5px] font-medium text-lavender" title={`Màn hình: ${sn}`}>
                        Màn: {sn}
                      </span>
                    {/if}

                    {#if role !== 'reference'}
                      {#if s.stateLabel?.trim()}
                        <span class="max-w-full truncate rounded-full border border-fuchsia/40 bg-fuchsia-soft/75 px-1.5 py-0.5 text-[9.5px] font-semibold text-fuchsia" title={`Trạng thái: ${s.stateLabel}`}>
                          {s.stateLabel}
                        </span>
                      {:else}
                        <span class="rounded-full border border-dashed border-warning/50 bg-warning-soft/40 px-1.5 py-0.5 text-[9.5px] text-warning">
                          Chưa đặt trạng thái
                        </span>
                      {/if}
                    {/if}
                  </div>

                  {#if isComp && s.displayCondition?.trim()}
                    <span class="truncate text-[10px] text-indigo" title={`Hiển thị khi: ${s.displayCondition}`}>
                      ⚡ Khi: {s.displayCondition}
                    </span>
                  {/if}
                  {#if s.notes?.trim()}
                    <span class="truncate text-[10px] text-subtle" title={s.notes}>
                      📝 {s.notes}
                    </span>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <!-- RIGHT PANE: Dedicated 100% Full-Height Live Inspector (Single OR Multi-Batch) -->
      <aside class="flex min-h-0 flex-col gap-3 overflow-y-auto pr-0.5">
        {#if singleDraft}
          {@const singleThumb = singleScreen?.hasReferencePng ? taskFileUrl(task.id, `screens/${singleScreen.id}/reference.png`, singleScreen.updatedAt) : ''}
          {@const singleViewport = viewportKindLabel(singleScreen)}

          <div class="clay-card-hero flex flex-col gap-3 p-3.5">
            <div class="flex items-center justify-between gap-2 border-b border-line/70 pb-2">
              <div class="flex items-center gap-1.5">
                <span class="rounded-full border border-accent/40 bg-accent-soft px-2 py-0.2 text-[9.5px] font-semibold text-lavender">
                  Đang chỉnh 1 frame
                </span>
                <span class="text-[10px] text-success">● Tự cập nhật trực tiếp</span>
              </div>
              <span class="shrink-0 font-mono text-[10px] text-subtle">
                {screenDimensionsText(singleScreen)}{singleViewport ? ` · ${singleViewport}` : ''}
              </span>
            </div>

            {#if singleThumb}
              <button
                type="button"
                onclick={() => openFullscreen(singleDraft.id)}
                title="Bấm để xem ảnh kích thước toàn màn hình (hoặc nhấn phím Space)"
                class="group relative flex h-[175px] w-full items-center justify-center overflow-hidden rounded-[11px] border border-line bg-[#080a10] p-1.5 transition-colors hover:border-accent/65"
              >
                <img
                  src={singleThumb}
                  alt={singleScreen?.name ?? singleDraft.rawFigmaName}
                  class="max-h-full max-w-full rounded object-contain transition-transform duration-150 group-hover:scale-[1.01]"
                />
                <span class="absolute right-2 bottom-2 inline-flex items-center gap-1 rounded-full border border-accent/60 bg-black/80 px-2.5 py-1 text-[10.5px] font-medium text-white shadow backdrop-blur-xs transition-colors group-hover:bg-accent">
                  <Maximize2 size={11} aria-hidden="true" /> Xem toàn màn hình (Space)
                </span>
              </button>
            {/if}

            {@render frameFields(singleDraft, 'org')}
          </div>
        {:else if selectedIds.length > 1}
          <!-- STREAMLINED 3-MODE 1-CLICK BULK GROUPER -->
          <div class="clay-card-hero flex flex-col gap-3 p-3.5">
            <div class="flex items-center justify-between gap-2 border-b border-line/70 pb-2">
              <span class="flex items-center gap-1.5 text-[12.5px] font-semibold text-fg-strong">
                <Sparkles size={13} class="text-orchid" />
                Gom nhanh {selectedIds.length} frame đã chọn
              </span>
              <button
                type="button"
                onclick={clearSelection}
                class="text-[10.5px] font-medium text-muted hover:text-fg-strong"
              >
                Bỏ chọn
              </button>
            </div>

            <!-- 3 dead-simple action tabs -->
            <div class="grid grid-cols-3 gap-1" role="tablist" aria-label="Chọn kiểu gom hàng loạt">
              <button
                type="button"
                role="tab"
                aria-selected={batchMode === 'component'}
                onclick={() => (batchMode = 'component')}
                class={cx(
                  'rounded-[9px] border px-2 py-1.5 text-[10.5px] font-semibold transition-colors',
                  batchMode === 'component'
                    ? 'border-indigo/65 bg-indigo-soft text-indigo'
                    : 'border-line bg-surface text-muted hover:text-fg-strong',
                )}
              >
                🧩 1 Modal / Comp
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={batchMode === 'screen'}
                onclick={() => (batchMode = 'screen')}
                class={cx(
                  'rounded-[9px] border px-2 py-1.5 text-[10.5px] font-semibold transition-colors',
                  batchMode === 'screen'
                    ? 'glass-seg-active'
                    : 'border-line bg-surface text-muted hover:text-fg-strong',
                )}
              >
                🖥️ 1 Màn hình
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={batchMode === 'other'}
                onclick={() => (batchMode = 'other')}
                class={cx(
                  'rounded-[9px] border px-2 py-1.5 text-[10.5px] font-semibold transition-colors',
                  batchMode === 'other'
                    ? 'border-line-strong bg-surface-3 text-fg-strong'
                    : 'border-line bg-surface text-muted hover:text-fg-strong',
                )}
              >
                👁️ Khác
              </button>
            </div>

            {#if batchMode === 'component'}
              <p class="rounded-[8px] border border-indigo/30 bg-indigo-soft/20 px-2.5 py-1.5 text-[10px] leading-relaxed text-indigo">
                Gom cả <strong>{selectedIds.length} ảnh</strong> thành <strong>1 Modal / Component Data-Driven duy nhất</strong>. Kounter tự chọn bản đủ data làm gốc và diff riêng từng biến thể.
              </p>

              <div class="flex flex-col gap-1.5">
                <label for="batch-comp-screen" class="text-[11px] font-semibold text-fg-strong">
                  1. Thuộc Màn hình nào?
                </label>
                <Input
                  id="batch-comp-screen"
                  inputSize="sm"
                  bind:value={batchScreenName}
                  placeholder="Chọn bên dưới hoặc nhập tên Màn hình…"
                />
                {#if definedScreens.length > 0}
                  <div class="flex flex-wrap gap-1">
                    {#each definedScreens as ds (ds.key)}
                      <button
                        type="button"
                        onclick={() => (batchScreenName = ds.name)}
                        class={cx(
                          'rounded-full border px-2 py-0.5 text-[10px] transition-colors',
                          batchScreenName.trim().toLowerCase() === ds.key
                            ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                            : 'border-line bg-surface text-muted hover:border-accent/50 hover:text-fg-strong',
                        )}
                      >
                        {ds.name} ({ds.count})
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>

              <div class="flex flex-col gap-1.5">
                <label for="batch-comp-name" class="text-[11px] font-semibold text-fg-strong">
                  2. Tên Modal / Component chung
                </label>
                <Input
                  id="batch-comp-name"
                  inputSize="sm"
                  bind:value={batchComponentName}
                  placeholder="VD: Modal chi tiết hạn mức, Bộ lọc…"
                />
              </div>

              <div class="flex flex-col gap-1.5">
                <label for="batch-comp-cond" class="flex items-center gap-1 text-[11px] font-semibold text-indigo">
                  <Zap size={11} aria-hidden="true" />
                  3. Mở / hiển thị khi nào? (tuỳ chọn)
                </label>
                <Input
                  id="batch-comp-cond"
                  inputSize="sm"
                  bind:value={batchDisplayCondition}
                  placeholder="VD: Khi bấm nút Xem chi tiết / Khi bấm Bộ lọc…"
                />
              </div>

              <Button size="sm" variant="primary" icon={Check} onclick={applyBatchToComponent} class="w-full">
                Gom {selectedIds.length} ảnh thành 1 Component
              </Button>
            {:else if batchMode === 'screen'}
              <p class="text-[10.5px] text-muted">
                Gom cả <strong>{selectedIds.length} ảnh</strong> thành các trạng thái của cùng <strong>1 Màn hình</strong> (VD: Mặc định, Trống, Hết hạn…).
              </p>

              <div class="flex flex-col gap-1.5">
                <label for="batch-screen-name" class="text-[11px] font-semibold text-fg-strong">
                  Tên Màn hình
                </label>
                <Input
                  id="batch-screen-name"
                  inputSize="sm"
                  bind:value={batchScreenName}
                  placeholder="VD: Quản lý hạn mức, Lịch sử gói…"
                />
                {#if definedScreens.length > 0}
                  <div class="flex flex-wrap gap-1">
                    {#each definedScreens as ds (ds.key)}
                      <button
                        type="button"
                        onclick={() => (batchScreenName = ds.name)}
                        class={cx(
                          'rounded-full border px-2 py-0.5 text-[10px] transition-colors',
                          batchScreenName.trim().toLowerCase() === ds.key
                            ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                            : 'border-line bg-surface text-muted hover:border-accent/50 hover:text-fg-strong',
                        )}
                      >
                        {ds.name} ({ds.count})
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>

              <Button size="sm" variant="primary" icon={Check} onclick={applyBatchToScreen} class="w-full">
                Gom {selectedIds.length} ảnh vào Màn hình này
              </Button>
            {:else}
              <div class="flex flex-col gap-2.5">
                <div class="flex flex-col gap-1.5 rounded-[10px] border border-success/35 bg-success-soft/15 p-2.5">
                  <label for="batch-shared-name" class="text-[11px] font-semibold text-success">
                    ♻️ Gom thành Component dùng chung nhiều màn
                  </label>
                  <Input
                    id="batch-shared-name"
                    inputSize="sm"
                    bind:value={batchSharedName}
                    placeholder="VD: Modal cảnh báo hạn mức, Dropdown trạng thái…"
                  />
                  <Button size="xs" variant="secondary" icon={Check} onclick={applyBatchToShared} class="w-full">
                    Gom {selectedIds.length} ảnh thành Shared Component
                  </Button>
                </div>

                <div class="flex flex-col gap-1.5 rounded-[10px] border border-line bg-surface/65 p-2.5">
                  <span class="text-[11px] font-semibold text-fg-strong">👁️ Ảnh tham khảo (bỏ qua khi sinh code)</span>
                  <p class="text-[10px] text-muted">Không đưa vào prompt code nhưng vẫn lưu trong dự án.</p>
                  <Button size="xs" variant="ghost" icon={EyeOff} onclick={applyBatchToReference} class="w-full">
                    Đánh dấu {selectedIds.length} ảnh là Tham khảo
                  </Button>
                </div>
              </div>
            {/if}
          </div>
        {:else}
          <div class="clay-card-hero flex flex-col items-center gap-2 p-6 text-center text-[11.5px] text-muted">
            <FileText size={18} class="text-orchid" />
            <span>Bấm <strong>Tự gom thông minh</strong> ở góc trên để Kounter tự xếp sẵn, hoặc chọn nhiều ảnh (ô tick / Shift+Click) để gom thành 1 Màn hình / Modal trong 1 click.</span>
          </div>
        {/if}

        <!-- Quick jump banner to the full-space Graph tab -->
        <button
          type="button"
          onclick={() => (activeTab = 'graph')}
          class="flex items-center justify-between gap-2 rounded-[12px] border border-accent/40 bg-accent-soft/45 px-3.5 py-2.5 text-left transition-colors hover:border-accent hover:bg-accent-soft/75"
        >
          <div class="flex min-w-0 items-center gap-2">
            <Network size={15} class="shrink-0 text-orchid" aria-hidden="true" />
            <div class="min-w-0">
              <span class="block text-[11.5px] font-semibold text-fg-strong">
                Xem Sơ đồ Graph Màn hình &amp; Trạng thái
              </span>
              <span class="block text-[10px] text-muted">
                {definedScreens.length} màn · {componentCount} component{unassignedCount > 0 ? ` · ${unassignedCount} chưa đặt tên màn` : ''}
              </span>
            </div>
          </div>
          <span class="shrink-0 text-[11px] font-semibold text-lavender">Mở tab →</span>
        </button>
      </aside>
    </div>
  {:else}
    <!-- TAB 2: FULL-SPACE INTERACTIVE VISUAL GRAPH -->
    <FrameGraphView
      taskId={task.id}
      taskTitle={task.title || 'Feature'}
      screens={compiledScreens}
      selectedFrameId={graphSelectedId}
      onselect={(frameId) => {
        graphSelectedId = frameId;
        graphInspectorOpen = true;
      }}
      onzoom={(frameId) => openFullscreen(frameId)}
      onrenameScreen={renameScreenGroup}
      showInspector={graphInspectorOpen && Boolean(graphDraft)}
      oncloseInspector={() => (graphInspectorOpen = false)}
    >
      {#snippet inspector()}
        {#if graphDraft && graphScreen}
          {@const gThumb = graphScreen.hasReferencePng
            ? taskFileUrl(task.id, `screens/${graphScreen.id}/reference.png`, graphScreen.updatedAt)
            : ''}
          {#if gThumb}
            <button
              type="button"
              onclick={() => openFullscreen(graphDraft.id)}
              title="Xem ảnh kích thước toàn màn hình"
              class="group relative flex h-[155px] w-full shrink-0 items-center justify-center overflow-hidden rounded-[10px] border border-line bg-[#080a10] p-1.5 hover:border-accent"
            >
              <img src={gThumb} alt={graphScreen.name} class="max-h-full max-w-full rounded object-contain" />
              <span class="absolute right-2 bottom-2 inline-flex items-center gap-1 rounded-full bg-black/80 px-2 py-0.5 text-[10px] font-medium text-white group-hover:bg-accent">
                <Maximize2 size={10} aria-hidden="true" /> Toàn màn hình
              </span>
            </button>
          {/if}
          {@render frameFields(graphDraft, 'gr')}
        {/if}
      {/snippet}
    </FrameGraphView>
  {/if}

  <footer class="flex shrink-0 items-center justify-between gap-3 border-t border-line px-5 py-3">
    <span class="text-[11px] text-muted">
      Tổng: <strong class="text-fg-strong">{definedScreens.length} Màn hình</strong> ·
      <strong class="text-indigo">{componentCount} Component</strong>
      {#if unassignedCount > 0}
        · <strong class="text-warning">{unassignedCount} frame chưa đặt tên màn</strong>
      {/if}
      {#if missingStateCount > 0}
        · <strong class="text-fuchsia">{missingStateCount} chưa đặt trạng thái</strong>
      {/if}
    </span>
    <div class="flex items-center gap-2">
      <Button size="sm" variant="ghost" onclick={onclose}>Đóng</Button>
      <Button size="sm" variant="primary" icon={Check} loading={saving} onclick={saveOrganization}>
        Lưu tổ chức ({rawScreens.length} frame)
      </Button>
    </div>
  </footer>
</Dialog>

<!-- FULL-VIEWPORT SCREEN-SIZE FRAME VIEWER (sits outside Dialog to avoid fixed containing-block trap) -->
{#if open && fullscreenScreen && fullscreenDraft}
  {@const fsViewport = viewportKindLabel(fullscreenScreen)}
  {@const fsPicked = selectedSet.has(fullscreenScreen.id)}
  <div
    use:focusTrap={true}
    role="dialog"
    aria-modal="true"
    aria-label={`Xem toàn màn hình: ${fullscreenScreen.name}`}
    tabindex="-1"
    class="fixed inset-0 z-[80] flex flex-col bg-[#06080e]/96 text-fg backdrop-blur-md animate-fade-in"
  >
    <header class="flex shrink-0 flex-wrap items-center justify-between gap-2.5 border-b border-line/80 bg-surface/92 px-4 py-2.5">
      <div class="flex min-w-0 items-center gap-2">
        <div class="inline-flex shrink-0 items-center overflow-hidden rounded-full border border-line bg-surface-2">
          <button
            type="button"
            onclick={() => stepFullscreen(-1)}
            disabled={fullscreenList.length < 2}
            title="Frame trước (Phím ←)"
            aria-label="Frame trước"
            class="flex h-7 w-7 items-center justify-center text-muted transition-colors hover:bg-accent-soft hover:text-fg-strong disabled:opacity-35"
          >
            <ChevronLeft size={14} aria-hidden="true" />
          </button>
          <span class="px-2 font-mono text-[11px] font-semibold text-fg-strong">
            {fullscreenIdx >= 0 ? fullscreenIdx + 1 : 1} / {fullscreenList.length}
          </span>
          <button
            type="button"
            onclick={() => stepFullscreen(1)}
            disabled={fullscreenList.length < 2}
            title="Frame tiếp theo (Phím →)"
            aria-label="Frame tiếp theo"
            class="flex h-7 w-7 items-center justify-center text-muted transition-colors hover:bg-accent-soft hover:text-fg-strong disabled:opacity-35"
          >
            <ChevronRight size={14} aria-hidden="true" />
          </button>
        </div>

        <div class="min-w-0">
          <div class="flex items-center gap-2">
            <h4 class="max-w-[34vw] truncate text-[13px] font-semibold text-fg-strong" title={fullscreenScreen.name}>
              {fullscreenScreen.name}
            </h4>
            <span class="shrink-0 rounded-full border border-accent/45 bg-accent-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-lavender">
              {screenDimensionsText(fullscreenScreen)}{fsViewport ? ` · ${fsViewport}` : ''}
            </span>
          </div>
        </div>
      </div>

      <div class="flex flex-wrap items-center gap-1.5">
        <div class="inline-flex items-center rounded-full border border-line bg-surface-2 p-0.5">
          <button
            type="button"
            onclick={() => {
              fullscreenZoomMode = 'fit';
              fullscreenZoom = 1;
            }}
            title="Vừa khít kích thước màn hình (Phím F hoặc 0)"
            class={cx(
              'rounded-full px-2.5 py-0.5 text-[11px] font-medium transition-colors',
              fullscreenZoomMode === 'fit' ? 'glass-seg-active' : 'text-muted hover:text-fg-strong',
            )}
          >
            Fit màn hình
          </button>
          <button
            type="button"
            onclick={() => setActualZoom(1)}
            title="Xem đúng kích thước màn hình thiết kế 1:1 (Phím 1)"
            class={cx(
              'rounded-full px-2.5 py-0.5 text-[11px] font-medium transition-colors',
              fullscreenZoomMode === 'actual' && Math.abs(fullscreenZoom - 1) < 0.01
                ? 'glass-seg-active'
                : 'text-muted hover:text-fg-strong',
            )}
          >
            1:1 Thực tế
          </button>
        </div>

        <div class="inline-flex items-center rounded-full border border-line bg-surface-2 px-1 py-0.5">
          <button
            type="button"
            onclick={zoomOut}
            title="Thu nhỏ (-)"
            aria-label="Thu nhỏ"
            class="flex size-6 items-center justify-center rounded-full text-muted hover:bg-surface-3 hover:text-fg-strong"
          >
            <ZoomOut size={12.5} aria-hidden="true" />
          </button>
          <span class="min-w-[42px] text-center font-mono text-[10.5px] font-medium text-fg-strong">
            {fullscreenZoomMode === 'fit' ? 'Fit' : `${Math.round(fullscreenZoom * 100)}%`}
          </span>
          <button
            type="button"
            onclick={zoomIn}
            title="Phóng to (+)"
            aria-label="Phóng to"
            class="flex size-6 items-center justify-center rounded-full text-muted hover:bg-surface-3 hover:text-fg-strong"
          >
            <ZoomIn size={12.5} aria-hidden="true" />
          </button>
        </div>

        <button
          type="button"
          onclick={() => toggleSelect(fullscreenScreen.id, false, true)}
          class={cx(
            'inline-flex h-7 items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
            fsPicked
              ? 'border-accent bg-accent text-white'
              : 'border-line bg-surface-2 text-muted hover:border-accent/50 hover:text-fg-strong',
          )}
          title="Đánh dấu chọn nhiều frame này để gán hàng loạt"
        >
          <Check size={11.5} aria-hidden="true" strokeWidth={2.8} />
          {fsPicked ? `Đã chọn (${selectedIds.length})` : 'Tick chọn nhiều'}
        </button>

        <button
          type="button"
          onclick={() => (fullscreenShowDock = !fullscreenShowDock)}
          title="Ẩn/Hiện bảng phân nhóm bên phải (Phím I)"
          class={cx(
            'inline-flex h-7 items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
            fullscreenShowDock
              ? 'border-accent/50 bg-accent-soft text-lavender'
              : 'border-line bg-surface-2 text-muted hover:text-fg-strong',
          )}
        >
          {#if fullscreenShowDock}
            <PanelRightClose size={12.5} aria-hidden="true" /> Ẩn bảng gom nhóm
          {:else}
            <PanelRightOpen size={12.5} aria-hidden="true" /> Hiện bảng gom nhóm
          {/if}
        </button>

        <button
          type="button"
          onclick={closeFullscreen}
          title="Quay lại Tổ chức Frame (Esc)"
          class="inline-flex h-7 items-center gap-1 rounded-full border border-line-strong bg-surface-2 px-2.5 text-[11px] font-medium text-fg-strong transition-colors hover:border-danger/60 hover:text-danger"
        >
          <X size={13} aria-hidden="true" /> Đóng (Esc)
        </button>
      </div>
    </header>

    <div class="flex min-h-0 flex-1 overflow-hidden">
      <div
        class={cx(
          'relative min-h-0 flex-1 overflow-auto bg-[#07090f]',
          fullscreenZoomMode === 'fit' ? 'flex items-center justify-center p-3' : '',
        )}
      >
        {#if fullscreenThumbUrl}
          {#if fullscreenZoomMode === 'fit'}
            <img
              src={fullscreenThumbUrl}
              alt={fullscreenScreen.name}
              ondblclick={toggleFitActual}
              onload={onFullscreenImgLoad}
              title="Double-click để chuyển nhanh giữa Fit màn hình ↔ 1:1 Thực tế"
              class="max-h-full max-w-full cursor-zoom-in rounded-lg object-contain shadow-[0_24px_80px_rgba(0,0,0,0.75)]"
            />
          {:else}
            <div class="inline-flex min-h-full min-w-full items-start justify-center p-6">
              <img
                src={fullscreenThumbUrl}
                alt={fullscreenScreen.name}
                style={fullscreenImgStyle}
                ondblclick={toggleFitActual}
                onload={onFullscreenImgLoad}
                title="Double-click để chuyển nhanh về Fit màn hình"
                class="block cursor-zoom-out rounded-lg shadow-[0_24px_80px_rgba(0,0,0,0.75)]"
              />
            </div>
          {/if}
        {:else}
          <div class="flex size-full flex-col items-center justify-center gap-2 text-subtle">
            <ImageOff size={28} aria-hidden="true" />
            <span class="text-[12.5px]">Frame này chưa có ảnh reference.png</span>
          </div>
        {/if}

        <div class="pointer-events-none fixed bottom-3 left-4 rounded-full border border-white/10 bg-black/70 px-3 py-1 text-[10.5px] text-white/80 backdrop-blur-xs">
          Phím tắt: ← / → chuyển frame · Double-click đổi Fit / 1:1 · +/- zoom · I ẩn/hiện bảng · Esc đóng
        </div>
      </div>

      {#if fullscreenShowDock}
        <aside class="flex w-[385px] shrink-0 flex-col border-l border-line bg-surface/96">
          <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3.5">
            <div class="flex items-center justify-between gap-2 border-b border-line/70 pb-2">
              <span class="text-[11.5px] font-semibold text-fg-strong">Phân nhóm trực tiếp frame này</span>
              <span class="text-[10px] text-success">● Tự cập nhật</span>
            </div>

            {@render frameFields(fullscreenDraft, 'fs')}
          </div>

          <div class="flex shrink-0 items-center justify-between gap-2 border-t border-line bg-surface-2/60 p-3">
            <Button
              size="xs"
              variant="secondary"
              icon={ChevronLeft}
              disabled={fullscreenList.length < 2}
              onclick={() => stepFullscreen(-1)}
            >
              Frame trước
            </Button>
            <Button
              size="xs"
              variant="primary"
              disabled={fullscreenList.length < 2}
              onclick={() => stepFullscreen(1)}
            >
              Frame tiếp →
            </Button>
          </div>
        </aside>
      {/if}
    </div>
  </div>
{/if}
