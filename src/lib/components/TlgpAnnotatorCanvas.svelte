<script lang="ts">
  import {
    AlignHorizontalDistributeCenter,
    ArrowLeft,
    CheckCheck,
    ChevronRight,
    CornerDownRight,
    Crosshair,
    Focus,
    Magnet,
    Maximize2,
    MousePointer,
    Redo2,
    ScanSearch,
    Scissors,
    SlidersHorizontal,
    Trash2,
    Undo2,
    Wand,
    ZoomIn,
    ZoomOut,
  } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { toasts } from '../stores/toasts.svelte';
  import {
    autoAlignLevelBoxes,
    snapBoxesToImageContentAndAlign,
    snapBoundsWithGuides,
    type GuideLine,
  } from '../tlgpAlign';
  import {
    clampBoundsToArea,
    newUuid,
    recalculateWorkspaceTree,
    removeComponentSubtree,
    shiftAndClampChildren,
  } from '../tlgpOrdering';
  import type {
    TlgpBadgePlacement,
    TlgpBadgePosition,
    TlgpBadgeSize,
    TlgpBounds,
    TlgpBoxComponent,
    TlgpPillCorner,
    TlgpRenderStyle,
    TlgpWorkspace,
  } from '../types';
  import { cx, isImeComposing } from '../utils';
  import Button from './ui/Button.svelte';

  type ToolMode = 'draw' | 'select' | 'cut';
  type HandleDir = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w';

  interface PositionOption {
    id: TlgpBadgePosition;
    arrow: string;
    label: string;
  }

  const POSITION_OPTIONS: PositionOption[] = [
    { id: 'top_left', arrow: '↖', label: 'Trên - Trái' },
    { id: 'top_center', arrow: '↑', label: 'Trên - Giữa' },
    { id: 'top_right', arrow: '↗', label: 'Trên - Phải' },
    { id: 'middle_left', arrow: '←', label: 'Giữa - Trái' },
    { id: 'middle_right', arrow: '→', label: 'Giữa - Phải' },
    { id: 'bottom_left', arrow: '↙', label: 'Dưới - Trái' },
    { id: 'bottom_center', arrow: '↓', label: 'Dưới - Giữa' },
    { id: 'bottom_right', arrow: '↘', label: 'Dưới - Phải' },
  ];

  const PLACEMENT_OPTIONS: { id: TlgpBadgePlacement; label: string; hint: string }[] = [
    { id: 'edge', label: 'Đè viền', hint: 'Nhãn số nằm gọn ngay trên đường viền khung' },
    { id: 'outside', label: 'Ngoài khung', hint: 'Nhãn số nằm hẳn bên ngoài viền, không che UI bên trong' },
    { id: 'inside', label: 'Trong khung', hint: 'Nhãn số nằm gọn phía trong góc khung' },
  ];

  const STROKE_OPTIONS: { value: number; label: string }[] = [
    { value: 1, label: '1px' },
    { value: 1.5, label: '1.5px' },
    { value: 2, label: '2px' },
  ];

  const SIZE_OPTIONS: { id: TlgpBadgeSize; label: string }[] = [
    { id: 'xs', label: 'XS' },
    { id: 'sm', label: 'S' },
    { id: 'md', label: 'M' },
  ];

  interface Props {
    workspace: TlgpWorkspace;
    imageUrl: string;
    currentParentId: string | null;
    selectedBoxId: string | null;
    canSuggestFigma: boolean;
    hasMultipleImages?: boolean;
    suggesting?: boolean;
    saving?: boolean;
    onworkspacechange: (next: TlgpWorkspace) => void;
    onselect: (boxId: string | null) => void;
    ondrilldown: (parentId: string | null) => void;
    onsuggest: () => void;
    onscaffold: () => void;
    onapplystyleallimages?: (rs: TlgpRenderStyle) => void;
  }

  let {
    workspace,
    imageUrl,
    currentParentId,
    selectedBoxId,
    canSuggestFigma,
    hasMultipleImages = false,
    suggesting = false,
    saving = false,
    onworkspacechange,
    onselect,
    ondrilldown,
    onsuggest,
    onscaffold,
    onapplystyleallimages,
  }: Props = $props();

  let tool = $state<ToolMode>('draw');
  let zoom = $state(0.75);
  let spaceHeld = $state(false);
  let showStyleBar = $state(true);
  let magneticSnap = $state(true);
  let activeGuides = $state<GuideLine[]>([]);
  let viewportEl = $state<HTMLDivElement | null>(null);
  let stageImgEl = $state<HTMLImageElement | null>(null);
  let labelInputEl = $state<HTMLInputElement | null>(null);

  let undoStack = $state<string[]>([]);
  let redoStack = $state<string[]>([]);

  interface DragSession {
    kind: 'draw' | 'move' | 'resize' | 'pan';
    startClientX: number;
    startClientY: number;
    startImgX: number;
    startImgY: number;
    boxId?: string;
    handle?: HandleDir;
    origBounds?: TlgpBounds;
    draftBounds?: TlgpBounds;
    scrollLeft0?: number;
    scrollTop0?: number;
    mutated?: boolean;
    snapshotJson?: string;
  }

  let drag = $state<DragSession | null>(null);

  const renderStyle = $derived<TlgpRenderStyle>({
    strokeWidth: workspace.renderStyle?.strokeWidth ?? 1,
    badgeSize: workspace.renderStyle?.badgeSize ?? 'sm',
    defaultPosition: workspace.renderStyle?.defaultPosition ?? 'top_left',
    badgePlacement: workspace.renderStyle?.badgePlacement ?? 'edge',
  });

  const imgW = $derived(Math.max(1, workspace.image?.width || 1440));
  const imgH = $derived(Math.max(1, workspace.image?.height || 900));

  const parentComp = $derived<TlgpBoxComponent | null>(
    currentParentId ? (workspace.components[currentParentId] ?? null) : null,
  );

  const activeArea = $derived<TlgpBounds>(
    parentComp ? parentComp.bounds : { x: 0, y: 0, w: imgW, h: imgH },
  );

  const levelIds = $derived<string[]>(
    parentComp ? parentComp.childrenIds : workspace.rootComponents,
  );

  const levelBoxes = $derived<TlgpBoxComponent[]>(
    levelIds.map((id) => workspace.components[id]).filter((b): b is TlgpBoxComponent => Boolean(b)),
  );

  const selectedBox = $derived<TlgpBoxComponent | null>(
    selectedBoxId ? (workspace.components[selectedBoxId] ?? null) : null,
  );

  const breadcrumbs = $derived.by(() => {
    const chain: { id: string | null; label: string }[] = [{ id: null, label: 'Màn hình gốc' }];
    const stack: TlgpBoxComponent[] = [];
    let cur = parentComp;
    let guard = 0;
    while (cur && guard < 16) {
      stack.unshift(cur);
      cur = cur.parentId ? (workspace.components[cur.parentId] ?? null) : null;
      guard++;
    }
    for (const item of stack) {
      const text = item.label.trim() || `Khối #${item.number}`;
      chain.push({ id: item.id, label: `${item.number}. ${text}` });
    }
    return chain;
  });

  const handles: HandleDir[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];

  function toNearestPillCorner(pos: TlgpBadgePosition): TlgpPillCorner {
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

  function effectiveBoxPosition(box: TlgpBoxComponent): TlgpBadgePosition {
    if (box.style?.badgePosition) return box.style.badgePosition;
    if (box.style?.pillCorner && box.style.pillCorner !== 'top_left') {
      return box.style.pillCorner;
    }
    return renderStyle.defaultPosition;
  }

  function effectiveBoxPlacement(box: TlgpBoxComponent): TlgpBadgePlacement {
    return box.style?.badgePlacement ?? renderStyle.badgePlacement;
  }

  function cloneWs(ws: TlgpWorkspace): TlgpWorkspace {
    return JSON.parse(JSON.stringify(ws)) as TlgpWorkspace;
  }

  function pushHistory(snapJson: string): void {
    undoStack = [...undoStack.slice(-39), snapJson];
    redoStack = [];
  }

  // Clear undo/redo history when switching to a different image workspace so Ctrl+Z never leaks across images.
  let lastWsId = '';
  $effect(() => {
    const curWsId = workspace.workspaceId || imageUrl;
    if (curWsId !== lastWsId) {
      lastWsId = curWsId;
      undoStack = [];
      redoStack = [];
    }
  });

  function commitWorkspace(next: TlgpWorkspace, prevJson?: string): void {
    if (prevJson) pushHistory(prevJson);
    next.revision = (next.revision || 0) + 1;
    onworkspacechange(next);
  }

  function updateRenderStyle(patch: Partial<TlgpRenderStyle>): void {
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    next.renderStyle = {
      ...renderStyle,
      ...patch,
    };
    commitWorkspace(next, snap);
  }

  function setGlobalBadgePosition(pos: TlgpBadgePosition): void {
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    const pc = toNearestPillCorner(pos);
    next.renderStyle = {
      ...renderStyle,
      defaultPosition: pos,
    };
    for (const key of Object.keys(next.components)) {
      const comp = next.components[key];
      if (!comp) continue;
      comp.style = {
        ...comp.style,
        pillCorner: pc,
        badgePosition: pos,
      };
    }
    commitWorkspace(next, snap);
  }

  function setGlobalBadgePlacement(place: TlgpBadgePlacement): void {
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    next.renderStyle = {
      ...renderStyle,
      badgePlacement: place,
    };
    for (const key of Object.keys(next.components)) {
      const comp = next.components[key];
      if (!comp) continue;
      comp.style = {
        ...comp.style,
        badgePlacement: place,
      };
    }
    commitWorkspace(next, snap);
  }

  function undo(): void {
    if (undoStack.length === 0) return;
    const prevJson = undoStack[undoStack.length - 1];
    undoStack = undoStack.slice(0, -1);
    redoStack = [...redoStack.slice(-39), JSON.stringify(workspace)];
    const restored = JSON.parse(prevJson) as TlgpWorkspace;
    onworkspacechange(restored);
  }

  function redo(): void {
    if (redoStack.length === 0) return;
    const nextJson = redoStack[redoStack.length - 1];
    redoStack = redoStack.slice(0, -1);
    undoStack = [...undoStack.slice(-39), JSON.stringify(workspace)];
    const restored = JSON.parse(nextJson) as TlgpWorkspace;
    onworkspacechange(restored);
  }

  export function fitViewport(): void {
    if (!viewportEl) return;
    const pad = 44;
    const vw = Math.max(200, viewportEl.clientWidth - pad);
    const vh = Math.max(180, viewportEl.clientHeight - pad);
    const target = activeArea;
    const scaleX = vw / Math.max(1, target.w);
    const scaleY = vh / Math.max(1, target.h);
    const nextZoom = Math.max(0.15, Math.min(2.5, Math.min(scaleX, scaleY)));
    zoom = Number(nextZoom.toFixed(3));
    void tick().then(() => {
      if (!viewportEl) return;
      const cx = (target.x + target.w / 2) * zoom;
      const cy = (target.y + target.h / 2) * zoom;
      viewportEl.scrollLeft = Math.max(0, cx - viewportEl.clientWidth / 2 + 20);
      viewportEl.scrollTop = Math.max(0, cy - viewportEl.clientHeight / 2 + 20);
    });
  }

  function adjustZoom(delta: number): void {
    const next = Math.max(0.15, Math.min(3, zoom + delta));
    zoom = Number(next.toFixed(2));
  }

  $effect(() => {
    void imageUrl;
    void currentParentId;
    void tick().then(() => fitViewport());
  });

  function clientToImageCoords(clientX: number, clientY: number): { x: number; y: number } {
    if (!viewportEl) return { x: 0, y: 0 };
    const stage = viewportEl.querySelector('[data-stage-origin]') as HTMLElement | null;
    if (!stage) return { x: 0, y: 0 };
    const rect = stage.getBoundingClientRect();
    const x = (clientX - rect.left) / zoom;
    const y = (clientY - rect.top) / zoom;
    return { x, y };
  }

  function onStagePointerDown(e: PointerEvent): void {
    if (e.button === 1 || spaceHeld) {
      if (!viewportEl) return;
      e.preventDefault();
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      drag = {
        kind: 'pan',
        startClientX: e.clientX,
        startClientY: e.clientY,
        startImgX: 0,
        startImgY: 0,
        scrollLeft0: viewportEl.scrollLeft,
        scrollTop0: viewportEl.scrollTop,
      };
      return;
    }
    if (e.button !== 0) return;

    const pt = clientToImageCoords(e.clientX, e.clientY);

    if (tool === 'cut') {
      const yLine = Math.round(pt.y);
      if (yLine > 8 && yLine < imgH - 8) {
        const snap = JSON.stringify(workspace);
        const next = cloneWs(workspace);
        const existingIdx = next.cutLines.findIndex((y) => Math.abs(y - yLine) * zoom < 8);
        if (existingIdx >= 0) {
          next.cutLines.splice(existingIdx, 1);
        } else {
          next.cutLines = [...next.cutLines, yLine].sort((a, b) => a - b);
        }
        commitWorkspace(next, snap);
      }
      return;
    }

    if (tool === 'select') {
      onselect(null);
      return;
    }

    const clampedX = Math.max(activeArea.x, Math.min(Math.round(pt.x), activeArea.x + activeArea.w));
    const clampedY = Math.max(activeArea.y, Math.min(Math.round(pt.y), activeArea.y + activeArea.h));
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    drag = {
      kind: 'draw',
      startClientX: e.clientX,
      startClientY: e.clientY,
      startImgX: clampedX,
      startImgY: clampedY,
      draftBounds: { x: clampedX, y: clampedY, w: 0, h: 0 },
      snapshotJson: JSON.stringify(workspace),
    };
  }

  function onBoxPointerDown(e: PointerEvent, box: TlgpBoxComponent): void {
    if (spaceHeld || e.button === 1 || tool === 'cut') return;
    if (e.button !== 0) return;
    if (tool === 'draw' && e.shiftKey) return;

    e.stopPropagation();
    onselect(box.id);
    const stageEl = viewportEl?.querySelector('[data-stage-origin]') as HTMLElement | null;
    stageEl?.setPointerCapture(e.pointerId);
    const pt = clientToImageCoords(e.clientX, e.clientY);
    drag = {
      kind: 'move',
      boxId: box.id,
      startClientX: e.clientX,
      startClientY: e.clientY,
      startImgX: pt.x,
      startImgY: pt.y,
      origBounds: { ...box.bounds },
      snapshotJson: JSON.stringify(workspace),
    };
  }

  function onHandlePointerDown(e: PointerEvent, box: TlgpBoxComponent, handle: HandleDir): void {
    if (e.button !== 0) return;
    e.stopPropagation();
    onselect(box.id);
    const stageEl = viewportEl?.querySelector('[data-stage-origin]') as HTMLElement | null;
    stageEl?.setPointerCapture(e.pointerId);
    const pt = clientToImageCoords(e.clientX, e.clientY);
    drag = {
      kind: 'resize',
      boxId: box.id,
      handle,
      startClientX: e.clientX,
      startClientY: e.clientY,
      startImgX: pt.x,
      startImgY: pt.y,
      origBounds: { ...box.bounds },
      snapshotJson: JSON.stringify(workspace),
    };
  }

  function computeResizedBounds(orig: TlgpBounds, handle: HandleDir, dx: number, dy: number): TlgpBounds {
    let left = orig.x;
    let top = orig.y;
    let right = orig.x + orig.w;
    let bottom = orig.y + orig.h;

    if (handle.includes('w')) left = Math.min(right - 6, Math.max(activeArea.x, Math.round(orig.x + dx)));
    if (handle.includes('e')) right = Math.max(left + 6, Math.min(activeArea.x + activeArea.w, Math.round(orig.x + orig.w + dx)));
    if (handle.includes('n')) top = Math.min(bottom - 6, Math.max(activeArea.y, Math.round(orig.y + dy)));
    if (handle.includes('s')) bottom = Math.max(top + 6, Math.min(activeArea.y + activeArea.h, Math.round(orig.y + orig.h + dy)));

    return clampBoundsToArea(
      { x: left, y: top, w: right - left, h: bottom - top },
      activeArea,
      6,
    );
  }

  function onStagePointerMove(e: PointerEvent): void {
    if (!drag) return;

    if (drag.kind === 'pan') {
      if (!viewportEl) return;
      viewportEl.scrollLeft = (drag.scrollLeft0 ?? 0) - (e.clientX - drag.startClientX);
      viewportEl.scrollTop = (drag.scrollTop0 ?? 0) - (e.clientY - drag.startClientY);
      return;
    }

    const pt = clientToImageCoords(e.clientX, e.clientY);
    const snapDist = magneticSnap && !e.altKey ? Math.max(3, Math.round(6 / zoom)) : 0;

    if (drag.kind === 'draw') {
      const x1 = Math.max(activeArea.x, Math.min(Math.round(pt.x), activeArea.x + activeArea.w));
      const y1 = Math.max(activeArea.y, Math.min(Math.round(pt.y), activeArea.y + activeArea.h));
      const rawDraft: TlgpBounds = {
        x: Math.min(drag.startImgX, x1),
        y: Math.min(drag.startImgY, y1),
        w: Math.abs(x1 - drag.startImgX),
        h: Math.abs(y1 - drag.startImgY),
      };
      if (snapDist > 0 && rawDraft.w >= 8 && rawDraft.h >= 8) {
        const snapped = snapBoundsWithGuides(rawDraft, levelBoxes, null, snapDist, 'draw');
        drag.draftBounds = clampBoundsToArea(snapped.bounds, activeArea, 6);
        activeGuides = snapped.guides;
      } else {
        drag.draftBounds = rawDraft;
        activeGuides = [];
      }
      return;
    }

    if (drag.kind === 'move' && drag.boxId && drag.origBounds) {
      const dx = pt.x - drag.startImgX;
      const dy = pt.y - drag.startImgY;
      if (!drag.mutated && Math.hypot(e.clientX - drag.startClientX, e.clientY - drag.startClientY) < 3) {
        return;
      }
      drag.mutated = true;
      const next = cloneWs(workspace);
      const comp = next.components[drag.boxId];
      if (!comp) return;
      const prevB = { ...comp.bounds };
      const rawMove = clampBoundsToArea(
        {
          x: drag.origBounds.x + dx,
          y: drag.origBounds.y + dy,
          w: drag.origBounds.w,
          h: drag.origBounds.h,
        },
        activeArea,
        6,
      );
      let targetB = rawMove;
      if (snapDist > 0) {
        const snapped = snapBoundsWithGuides(rawMove, levelBoxes, drag.boxId, snapDist, 'move');
        targetB = clampBoundsToArea(snapped.bounds, activeArea, 6);
        activeGuides = snapped.guides;
      } else {
        activeGuides = [];
      }
      comp.bounds = targetB;
      shiftAndClampChildren(next, comp.id, targetB.x - prevB.x, targetB.y - prevB.y);
      onworkspacechange(next);
      return;
    }

    if (drag.kind === 'resize' && drag.boxId && drag.origBounds && drag.handle) {
      drag.mutated = true;
      const dx = pt.x - drag.startImgX;
      const dy = pt.y - drag.startImgY;
      const next = cloneWs(workspace);
      const comp = next.components[drag.boxId];
      if (!comp) return;
      const rawResized = computeResizedBounds(drag.origBounds, drag.handle, dx, dy);
      if (snapDist > 0) {
        const snapped = snapBoundsWithGuides(rawResized, levelBoxes, drag.boxId, snapDist, 'resize', drag.handle);
        comp.bounds = clampBoundsToArea(snapped.bounds, activeArea, 6);
        activeGuides = snapped.guides;
      } else {
        comp.bounds = rawResized;
        activeGuides = [];
      }
      shiftAndClampChildren(next, comp.id, 0, 0);
      onworkspacechange(next);
    }
  }

  function onStagePointerUp(): void {
    activeGuides = [];
    if (!drag) return;
    const session = drag;
    drag = null;

    if (session.kind === 'draw' && session.draftBounds) {
      if (session.draftBounds.w < 8 || session.draftBounds.h < 8) {
        onselect(null);
        return;
      }
      const next = cloneWs(workspace);
      const id = newUuid();
      const bounds = clampBoundsToArea(session.draftBounds, activeArea, 6);
      const pos = renderStyle.defaultPosition;
      const newComp: TlgpBoxComponent = {
        id,
        number: String(levelIds.length + 1),
        label: '',
        parentId: currentParentId,
        childrenIds: [],
        bounds,
        style: {
          pillCorner: toNearestPillCorner(pos),
          badgePosition: pos,
          badgePlacement: renderStyle.badgePlacement,
        },
      };
      next.components[id] = newComp;
      if (currentParentId && next.components[currentParentId]) {
        next.components[currentParentId].childrenIds.push(id);
      } else {
        next.rootComponents.push(id);
      }
      recalculateWorkspaceTree(next);
      commitWorkspace(next, session.snapshotJson);
      onselect(id);
      void tick().then(() => labelInputEl?.focus());
      return;
    }

    if ((session.kind === 'move' || session.kind === 'resize') && session.mutated) {
      const next = cloneWs(workspace);
      recalculateWorkspaceTree(next);
      commitWorkspace(next, session.snapshotJson);
    }
  }

  function onWheel(e: WheelEvent): void {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const step = e.deltaY < 0 ? 0.1 : -0.1;
      adjustZoom(step);
    }
  }

  function deleteSelected(): void {
    if (!selectedBoxId || !workspace.components[selectedBoxId]) return;
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    removeComponentSubtree(next, selectedBoxId);
    onselect(null);
    commitWorkspace(next, snap);
  }

  function updateSelectedLabel(val: string): void {
    if (!selectedBoxId || !workspace.components[selectedBoxId]) return;
    const next = cloneWs(workspace);
    const comp = next.components[selectedBoxId];
    if (!comp || comp.label === val) return;
    const snap = JSON.stringify(workspace);
    comp.label = val;
    commitWorkspace(next, snap);
  }

  function updateSelectedBadgePosition(pos: TlgpBadgePosition): void {
    if (!selectedBoxId || !workspace.components[selectedBoxId]) return;
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    const comp = next.components[selectedBoxId];
    if (!comp) return;
    comp.style = {
      ...comp.style,
      pillCorner: toNearestPillCorner(pos),
      badgePosition: pos,
    };
    commitWorkspace(next, snap);
  }

  function updateSelectedBadgePlacement(place: TlgpBadgePlacement): void {
    if (!selectedBoxId || !workspace.components[selectedBoxId]) return;
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    const comp = next.components[selectedBoxId];
    if (!comp) return;
    comp.style = {
      ...comp.style,
      badgePlacement: place,
    };
    commitWorkspace(next, snap);
  }

  function runAutoAlign(): void {
    if (levelBoxes.length <= 1) {
      toasts.show('Cần ít nhất 2 khung ở cấp hiện tại để căn thẳng hàng.');
      return;
    }
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    const res = autoAlignLevelBoxes(next, currentParentId, activeArea);
    commitWorkspace(next, snap);
    if (res.alignedCount > 0 || res.badgeMovedCount > 0) {
      const badgeMsg = res.badgeMovedCount > 0 ? ` & tách ${res.badgeMovedCount} số bị đè` : '';
      toasts.success(`Đã tự động căn thẳng hàng ${res.alignedCount} khung${badgeMsg}`);
    } else {
      toasts.show('Các khung đã thẳng hàng và đều cạnh sẵn.');
    }
  }

  function runPixelSnapAndAlign(): void {
    if (levelBoxes.length === 0) {
      toasts.show('Hãy khoanh ít nhất 1 khung trước khi bấm Bám viền UI.');
      return;
    }
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    const res = stageImgEl
      ? snapBoxesToImageContentAndAlign(next, currentParentId, activeArea, stageImgEl, 4)
      : autoAlignLevelBoxes(next, currentParentId, activeArea);
    commitWorkspace(next, snap);
    toasts.success(
      res.alignedCount > 0
        ? `Đã bám sát viền UI & căn thẳng ${res.alignedCount} khung`
        : 'Đã kiểm tra & căn chỉnh viền các khung',
    );
  }

  function removeCutLine(yLine: number): void {
    const snap = JSON.stringify(workspace);
    const next = cloneWs(workspace);
    next.cutLines = next.cutLines.filter((y) => y !== yLine);
    commitWorkspace(next, snap);
  }

  function onWindowKeyDown(e: KeyboardEvent): void {
    const t = e.target as HTMLElement | null;
    const inEditable = Boolean(
      t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable),
    );
    if (e.code === 'Space' && !inEditable) {
      spaceHeld = true;
    }
    if ((e.metaKey || e.ctrlKey) && !inEditable && e.key.toLowerCase() === 'z') {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
      return;
    }
    if (inEditable) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;

    const k = e.key.toLowerCase();
    if (k === 'b') tool = 'draw';
    else if (k === 'v') tool = 'select';
    else if (k === 'c') tool = 'cut';
    else if (k === 'a') {
      e.preventDefault();
      runAutoAlign();
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      if (selectedBoxId) {
        e.preventDefault();
        deleteSelected();
      }
    } else if (e.key === 'Escape') {
      if (selectedBoxId) onselect(null);
      else if (currentParentId) {
        const up = parentComp?.parentId ?? null;
        ondrilldown(up);
      }
    } else if (e.key === 'Enter' && selectedBoxId && !isImeComposing(e)) {
      e.preventDefault();
      labelInputEl?.focus();
    }
  }

  function onWindowKeyUp(e: KeyboardEvent): void {
    if (e.code === 'Space') spaceHeld = false;
  }

  function stageCursor(): string {
    if (spaceHeld || drag?.kind === 'pan') return 'cursor-grab';
    if (tool === 'draw') return 'cursor-crosshair';
    if (tool === 'cut') return 'cursor-row-resize';
    return 'cursor-default';
  }

  function badgeSizeClass(size: TlgpBadgeSize): string {
    switch (size) {
      case 'xs':
        return 'h-[12px] min-w-[12px] px-[3px] text-[8.5px]';
      case 'md':
        return 'h-[18px] min-w-[18px] px-1.5 text-[10.5px]';
      default:
        return 'h-[14px] min-w-[14px] px-1 text-[9.5px]';
    }
  }

  function badgeAnchorStyle(pos: TlgpBadgePosition, place: TlgpBadgePlacement): string {
    if (place === 'outside') {
      switch (pos) {
        case 'top_center':
          return 'top: auto; right: auto; bottom: calc(100% + 2px); left: 50%; transform: translateX(-50%);';
        case 'top_right':
          return 'top: auto; right: 0px; bottom: calc(100% + 2px); left: auto; transform: none;';
        case 'middle_left':
          return 'top: 50%; right: calc(100% + 2px); bottom: auto; left: auto; transform: translateY(-50%);';
        case 'middle_right':
          return 'top: 50%; right: auto; bottom: auto; left: calc(100% + 2px); transform: translateY(-50%);';
        case 'bottom_left':
          return 'top: calc(100% + 2px); right: auto; bottom: auto; left: 0px; transform: none;';
        case 'bottom_center':
          return 'top: calc(100% + 2px); right: auto; bottom: auto; left: 50%; transform: translateX(-50%);';
        case 'bottom_right':
          return 'top: calc(100% + 2px); right: 0px; bottom: auto; left: auto; transform: none;';
        default:
          return 'top: auto; right: auto; bottom: calc(100% + 2px); left: 0px; transform: none;';
      }
    }

    if (place === 'inside') {
      switch (pos) {
        case 'top_center':
          return 'top: 1px; right: auto; bottom: auto; left: 50%; transform: translateX(-50%);';
        case 'top_right':
          return 'top: 1px; right: 1px; bottom: auto; left: auto; transform: none;';
        case 'middle_left':
          return 'top: 50%; right: auto; bottom: auto; left: 1px; transform: translateY(-50%);';
        case 'middle_right':
          return 'top: 50%; right: 1px; bottom: auto; left: auto; transform: translateY(-50%);';
        case 'bottom_left':
          return 'top: auto; right: auto; bottom: 1px; left: 1px; transform: none;';
        case 'bottom_center':
          return 'top: auto; right: auto; bottom: 1px; left: 50%; transform: translateX(-50%);';
        case 'bottom_right':
          return 'top: auto; right: 1px; bottom: 1px; left: auto; transform: none;';
        default:
          return 'top: 1px; right: auto; bottom: auto; left: 1px; transform: none;';
      }
    }

    // Default: 'edge' (straddling the thin border line cleanly)
    switch (pos) {
      case 'top_center':
        return 'top: 0px; right: auto; bottom: auto; left: 50%; transform: translate(-50%, -50%);';
      case 'top_right':
        return 'top: 0px; right: 0px; bottom: auto; left: auto; transform: translate(50%, -50%);';
      case 'middle_left':
        return 'top: 50%; right: auto; bottom: auto; left: 0px; transform: translate(-50%, -50%);';
      case 'middle_right':
        return 'top: 50%; right: 0px; bottom: auto; left: auto; transform: translate(50%, -50%);';
      case 'bottom_left':
        return 'top: auto; right: auto; bottom: 0px; left: 0px; transform: translate(-50%, 50%);';
      case 'bottom_center':
        return 'top: auto; right: auto; bottom: 0px; left: 50%; transform: translate(-50%, 50%);';
      case 'bottom_right':
        return 'top: auto; right: 0px; bottom: 0px; left: auto; transform: translate(50%, 50%);';
      default:
        return 'top: 0px; right: auto; bottom: auto; left: 0px; transform: translate(-50%, -50%);';
    }
  }

  function boxInlineStyle(box: TlgpBoxComponent, isSelected: boolean): string {
    const geom = `left: ${box.bounds.x * zoom}px; top: ${box.bounds.y * zoom}px; width: ${box.bounds.w * zoom}px; height: ${box.bounds.h * zoom}px;`;
    if (isSelected) {
      const sw = Math.max(1.25, renderStyle.strokeWidth);
      return `${geom} border: ${sw}px solid #ef4444; background: rgba(239, 68, 68, 0.05); box-shadow: 0 0 0 1px rgba(255,255,255,0.8);`;
    }
    return `${geom} border: ${renderStyle.strokeWidth}px solid rgba(239, 68, 68, 0.92); background: rgba(239, 68, 68, 0.015);`;
  }

  function handleStyle(dir: HandleDir): string {
    switch (dir) {
      case 'nw':
        return '-top-1 -left-1 cursor-nwse-resize';
      case 'n':
        return '-top-1 left-1/2 -translate-x-1/2 cursor-ns-resize';
      case 'ne':
        return '-top-1 -right-1 cursor-nesw-resize';
      case 'e':
        return 'top-1/2 -right-1 -translate-y-1/2 cursor-ew-resize';
      case 'se':
        return '-right-1 -bottom-1 cursor-nwse-resize';
      case 's':
        return '-bottom-1 left-1/2 -translate-x-1/2 cursor-ns-resize';
      case 'sw':
        return '-bottom-1 -left-1 cursor-nesw-resize';
      case 'w':
        return 'top-1/2 -left-1 -translate-y-1/2 cursor-ew-resize';
    }
  }

  const MAX_UNITS = 20;
  const countOverLimit = $derived(levelBoxes.length > MAX_UNITS);
</script>

<svelte:window onkeydown={onWindowKeyDown} onkeyup={onWindowKeyUp} />

<div class="flex h-full min-h-[480px] flex-col overflow-hidden rounded-card border border-line bg-surface">
  <!-- Row 1: Primary Tools & Navigation -->
  <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line px-3 py-2">
    <!-- Left: Hierarchy Breadcrumb + Limit Badge -->
    <div class="flex min-w-0 items-center gap-1.5">
      {#if currentParentId}
        <button
          type="button"
          onclick={() => ondrilldown(parentComp?.parentId ?? null)}
          title="Lên cấp trên (Esc)"
          class="inline-flex h-7 items-center gap-1 rounded-full border border-line-strong bg-surface-2 px-2.5 text-[11.5px] font-medium text-fg hover:border-accent/50 hover:text-orchid"
        >
          <ArrowLeft size={12} /> Lên
        </button>
      {/if}

      <div class="flex min-w-0 items-center gap-1 overflow-x-auto text-[12px]">
        {#each breadcrumbs as crumb, idx (crumb.id ?? 'root')}
          {#if idx > 0}
            <ChevronRight size={12} class="shrink-0 text-subtle" />
          {/if}
          <button
            type="button"
            onclick={() => ondrilldown(crumb.id)}
            class={cx(
              'max-w-[160px] truncate rounded-md px-1.5 py-0.5 transition-colors',
              idx === breadcrumbs.length - 1
                ? 'bg-accent-soft font-semibold text-orchid'
                : 'text-muted hover:text-fg',
            )}
          >
            {crumb.label}
          </button>
        {/each}
      </div>

      <span
        title="Chuẩn TLGP Viettel OA tối đa 20 đơn vị thành phần mỗi component/bảng. Nếu > 20, hãy gom nhóm thành Khối con (double-click vào khung để khoanh con)."
        class={cx(
          'ml-1 shrink-0 rounded-full border px-2 py-0.5 font-mono text-[10.5px] font-medium tabular-nums',
          countOverLimit
            ? 'border-warning/45 bg-warning/15 text-warning'
            : 'border-line bg-surface-2 text-muted',
        )}
      >
        {levelBoxes.length}/{MAX_UNITS} khung
      </span>
    </div>

    <!-- Center: Tool Modes -->
    <div class="flex items-center gap-1 rounded-full border border-line bg-surface-2 p-0.5">
      <button
        type="button"
        onclick={() => (tool = 'draw')}
        title="Vẽ khung thành phần mới (Phím B)"
        class={cx(
          'inline-flex h-6.5 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium transition-colors',
          tool === 'draw' ? 'bg-accent text-white shadow-xs' : 'text-muted hover:text-fg',
        )}
      >
        <Crosshair size={12} /> Vẽ khung
      </button>
      <button
        type="button"
        onclick={() => (tool = 'select')}
        title="Chọn & Di chuyển khung (Phím V)"
        class={cx(
          'inline-flex h-6.5 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium transition-colors',
          tool === 'select' ? 'bg-accent text-white shadow-xs' : 'text-muted hover:text-fg',
        )}
      >
        <MousePointer size={12} /> Chọn
      </button>
      <button
        type="button"
        onclick={() => (tool = 'cut')}
        title="Đặt đường cắt ngang chia ảnh màn hình dài (Phím C)"
        class={cx(
          'inline-flex h-6.5 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium transition-colors',
          tool === 'cut' ? 'bg-accent text-white shadow-xs' : 'text-muted hover:text-fg',
        )}
      >
        <Scissors size={12} /> Cắt trang
      </button>
    </div>

    <!-- Right: Auto-Align + Pixel Snap + Style Toggle + Figma Suggest + Undo/Redo + Zoom -->
    <div class="flex items-center gap-1">
      <button
        type="button"
        disabled={levelBoxes.length <= 1}
        onclick={runAutoAlign}
        title="Tự động căn thẳng hàng, đều cạnh, tách khe hở & chống đè số thứ tự (Phím A)"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-accent/40 bg-accent-soft px-2 text-[11px] font-medium text-orchid transition-colors hover:border-accent hover:text-white disabled:opacity-35"
      >
        <AlignHorizontalDistributeCenter size={12} />
        Căn đẹp
      </button>

      <button
        type="button"
        disabled={levelBoxes.length === 0}
        onclick={runPixelSnapAndAlign}
        title="Bám sát viền control trên ảnh chụp & tự động căn thẳng hàng"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-line bg-surface-2 px-2 text-[11px] font-medium text-muted transition-colors hover:border-line-strong hover:text-fg disabled:opacity-35"
      >
        <Focus size={12} />
        Bám viền UI
      </button>

      <button
        type="button"
        onclick={() => (showStyleBar = !showStyleBar)}
        title="Tùy chỉnh cỡ số, độ dày viền & vị trí xuất hiện số thứ tự"
        class={cx(
          'inline-flex h-7 items-center gap-1 rounded-md border px-2 text-[11px] font-medium transition-colors',
          showStyleBar
            ? 'border-accent/45 bg-accent-soft text-orchid'
            : 'border-line bg-surface-2 text-muted hover:text-fg',
        )}
      >
        <SlidersHorizontal size={12} />
        Kiểu số &amp; Viền
      </button>

      {#if canSuggestFigma && !currentParentId}
        <Button size="xs" variant="soft" icon={ScanSearch} loading={suggesting} onclick={onsuggest}>
          Gợi ý từ Figma
        </Button>
      {/if}

      <button
        type="button"
        disabled={undoStack.length === 0}
        onclick={undo}
        title="Hoàn tác (⌘Z)"
        class="flex size-7 items-center justify-center rounded-md border border-line bg-surface-2 text-muted hover:text-fg disabled:opacity-35"
      >
        <Undo2 size={13} />
      </button>
      <button
        type="button"
        disabled={redoStack.length === 0}
        onclick={redo}
        title="Làm lại (⌘⇧Z)"
        class="flex size-7 items-center justify-center rounded-md border border-line bg-surface-2 text-muted hover:text-fg disabled:opacity-35"
      >
        <Redo2 size={13} />
      </button>

      <div class="mx-0.5 h-4 w-px bg-line"></div>

      <button
        type="button"
        onclick={() => adjustZoom(-0.15)}
        title="Thu nhỏ"
        class="flex size-7 items-center justify-center rounded-md border border-line bg-surface-2 text-muted hover:text-fg"
      >
        <ZoomOut size={13} />
      </button>
      <button
        type="button"
        onclick={fitViewport}
        title="Vừa khung nhìn"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-line bg-surface-2 px-2 font-mono text-[11px] text-muted hover:text-fg"
      >
        <Maximize2 size={11} />
        {Math.round(zoom * 100)}%
      </button>
      <button
        type="button"
        onclick={() => adjustZoom(0.15)}
        title="Phóng to"
        class="flex size-7 items-center justify-center rounded-md border border-line bg-surface-2 text-muted hover:text-fg"
      >
        <ZoomIn size={13} />
      </button>
    </div>
  </div>

  <!-- Row 2: Compact Appearance & Number Badge Position Bar -->
  {#if showStyleBar}
    <div class="flex flex-wrap items-center justify-between gap-2.5 border-b border-line bg-surface-2/55 px-3 py-1.5 text-[11px]">
      <!-- Thickness & Badge Size -->
      <div class="flex flex-wrap items-center gap-3">
        <div class="flex items-center gap-1">
          <span class="text-subtle">Viền:</span>
          <div class="flex items-center rounded-md border border-line bg-surface p-0.5">
            {#each STROKE_OPTIONS as opt (opt.value)}
              <button
                type="button"
                onclick={() => updateRenderStyle({ strokeWidth: opt.value })}
                class={cx(
                  'rounded px-1.5 py-0.5 font-mono text-[10.5px] transition-colors',
                  renderStyle.strokeWidth === opt.value
                    ? 'bg-accent text-white'
                    : 'text-muted hover:text-fg',
                )}
              >
                {opt.label}
              </button>
            {/each}
          </div>
        </div>

        <div class="flex items-center gap-1">
          <span class="text-subtle">Cỡ số:</span>
          <div class="flex items-center rounded-md border border-line bg-surface p-0.5">
            {#each SIZE_OPTIONS as sz (sz.id)}
              <button
                type="button"
                onclick={() => updateRenderStyle({ badgeSize: sz.id })}
                class={cx(
                  'rounded px-1.5 py-0.5 font-mono text-[10.5px] transition-colors',
                  renderStyle.badgeSize === sz.id
                    ? 'bg-accent text-white'
                    : 'text-muted hover:text-fg',
                )}
              >
                {sz.label}
              </button>
            {/each}
          </div>
        </div>

        <button
          type="button"
          onclick={() => (magneticSnap = !magneticSnap)}
          title="Nam châm gióng thẳng hàng với các khung lân cận khi vẽ/kéo (giữ phím Alt để tạm tắt)"
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-md border px-2 text-[10.5px] font-medium transition-colors',
            magneticSnap
              ? 'border-accent/45 bg-accent-soft text-orchid'
              : 'border-line bg-surface text-muted hover:text-fg',
          )}
        >
          <Magnet size={11} /> Nam châm
        </button>
      </div>

      <!-- Live Number Position (8 anchors + 3 placement modes) -->
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-subtle">Vị trí số:</span>

        <!-- 8-point position selector (applies live to all boxes on current image + new boxes) -->
        <div class="flex items-center gap-0.5 rounded-md border border-line bg-surface p-0.5">
          {#each POSITION_OPTIONS as pos (pos.id)}
            <button
              type="button"
              title={`Chuyển số của các khung sang: ${pos.label}`}
              onclick={() => setGlobalBadgePosition(pos.id)}
              class={cx(
                'flex size-5.5 items-center justify-center rounded text-[11px] transition-colors',
                renderStyle.defaultPosition === pos.id
                  ? 'bg-accent text-white'
                  : 'text-muted hover:text-fg',
              )}
            >
              {pos.arrow}
            </button>
          {/each}
        </div>

        <!-- Edge vs Outside vs Inside -->
        <div class="flex items-center rounded-md border border-line bg-surface p-0.5">
          {#each PLACEMENT_OPTIONS as pl (pl.id)}
            <button
              type="button"
              title={pl.hint}
              onclick={() => setGlobalBadgePlacement(pl.id)}
              class={cx(
                'rounded px-1.5 py-0.5 text-[10.5px] transition-colors',
                renderStyle.badgePlacement === pl.id
                  ? 'bg-accent text-white'
                  : 'text-muted hover:text-fg',
              )}
            >
              {pl.label}
            </button>
          {/each}
        </div>

        {#if hasMultipleImages && onapplystyleallimages}
          <button
            type="button"
            onclick={() => onapplystyleallimages(renderStyle)}
            title="Áp dụng kiểu viền, cỡ số & vị trí số này cho toàn bộ các ảnh trong Feature"
            class="inline-flex h-6 items-center gap-1 rounded-md border border-line-strong bg-surface px-2 text-[10.5px] font-medium text-muted hover:border-accent/50 hover:text-orchid"
          >
            <CheckCheck size={11} /> Đồng bộ mọi ảnh
          </button>
        {/if}
      </div>
    </div>
  {/if}

  {#if countOverLimit}
    <div class="flex items-center justify-between gap-2 border-b border-warning/30 bg-warning/10 px-3.5 py-1.5 text-[11.5px] text-warning">
      <span>
        Cấp hiện tại đang có <b>{levelBoxes.length} khung</b> (&gt; {MAX_UNITS} đơn vị tối đa của 1 bảng TLGP). Hãy gom các ô nhỏ vào 1 khung cha rồi <b>double-click vào khung cha</b> để đánh số phần tử con.
      </span>
    </div>
  {/if}

  <!-- Interactive Canvas Viewport -->
  <div
    bind:this={viewportEl}
    onwheel={onWheel}
    class="relative min-h-0 flex-1 overflow-auto bg-[#08080b] p-5 select-none"
    style="background-image: radial-gradient(rgba(255,255,255,0.06) 1px, transparent 1px); background-size: 18px 18px;"
  >
    <div
      data-stage-origin
      role="application"
      aria-label="Vùng khoanh thành phần TLGP"
      onpointerdown={onStagePointerDown}
      onpointermove={onStagePointerMove}
      onpointerup={onStagePointerUp}
      class={cx('relative mx-auto shadow-[0_18px_50px_rgba(0,0,0,0.65)] ring-1 ring-white/10', stageCursor())}
      style={`width: ${imgW * zoom}px; height: ${imgH * zoom}px;`}
    >
      <img
        bind:this={stageImgEl}
        crossorigin="anonymous"
        src={imageUrl}
        alt="Màn hình TLGP"
        draggable="false"
        class="pointer-events-none block h-full w-full select-none"
      />

      <!-- Live Magnetic Alignment Guide Lines (Figma-style) -->
      {#each activeGuides as g, gi (gi)}
        {#if g.axis === 'x'}
          <div
            class="pointer-events-none absolute z-40 border-l border-dashed border-[#c084fc] shadow-[0_0_6px_rgba(192,132,252,0.7)]"
            style={`left: ${g.coord * zoom}px; top: ${Math.max(0, g.from) * zoom}px; height: ${Math.max(8, g.to - g.from) * zoom}px;`}
          ></div>
        {:else}
          <div
            class="pointer-events-none absolute z-40 border-t border-dashed border-[#c084fc] shadow-[0_0_6px_rgba(192,132,252,0.7)]"
            style={`top: ${g.coord * zoom}px; left: ${Math.max(0, g.from) * zoom}px; width: ${Math.max(8, g.to - g.from) * zoom}px;`}
          ></div>
        {/if}
      {/each}

      <!-- Dim outside area when drilled down inside a parent container -->
      {#if parentComp}
        {@const pb = parentComp.bounds}
        <div
          class="pointer-events-none absolute top-0 left-0 bg-black/65"
          style={`width: ${imgW * zoom}px; height: ${pb.y * zoom}px;`}
        ></div>
        <div
          class="pointer-events-none absolute left-0 bg-black/65"
          style={`top: ${(pb.y + pb.h) * zoom}px; width: ${imgW * zoom}px; height: ${(imgH - pb.y - pb.h) * zoom}px;`}
        ></div>
        <div
          class="pointer-events-none absolute left-0 bg-black/65"
          style={`top: ${pb.y * zoom}px; width: ${pb.x * zoom}px; height: ${pb.h * zoom}px;`}
        ></div>
        <div
          class="pointer-events-none absolute bg-black/65"
          style={`top: ${pb.y * zoom}px; left: ${(pb.x + pb.w) * zoom}px; width: ${(imgW - pb.x - pb.w) * zoom}px; height: ${pb.h * zoom}px;`}
        ></div>
        <div
          class="pointer-events-none absolute border border-dashed border-orchid/85"
          style={`left: ${pb.x * zoom}px; top: ${pb.y * zoom}px; width: ${pb.w * zoom}px; height: ${pb.h * zoom}px;`}
        >
          <span class="absolute -top-5 left-0 rounded bg-orchid px-1.5 py-0.5 text-[10px] font-semibold text-white shadow">
            Bên trong #{parentComp.number} {parentComp.label || ''}
          </span>
        </div>
      {/if}

      <!-- Cut Lines for Long Screens -->
      {#each workspace.cutLines as cy (cy)}
        <div
          class="group/cut absolute right-0 left-0 border-t border-dashed border-warning/90"
          style={`top: ${cy * zoom}px;`}
        >
          <button
            type="button"
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => removeCutLine(cy)}
            class="absolute -top-3 right-2 inline-flex items-center gap-1 rounded bg-warning px-1.5 py-0.5 font-mono text-[10px] font-semibold text-black shadow hover:brightness-110"
          >
            <Scissors size={10} aria-hidden="true" /> Cắt y={cy} ×
          </button>
        </div>
      {/each}

      <!-- Numbered Annotation Boxes at Current Hierarchy Level -->
      {#each levelBoxes as box (box.id)}
        {@const isSelected = box.id === selectedBoxId}
        {@const childCount = box.childrenIds.length}
        {@const pos = effectiveBoxPosition(box)}
        {@const place = effectiveBoxPlacement(box)}
        <div
          role="button"
          tabindex="0"
          aria-label={`Khung số ${box.number} ${box.label}`}
          onpointerdown={(e) => onBoxPointerDown(e, box)}
          ondblclick={(e) => {
            e.stopPropagation();
            onselect(null);
            ondrilldown(box.id);
          }}
          onkeydown={(e) => {
            if (e.key === 'Enter' && !isImeComposing(e)) ondrilldown(box.id);
          }}
          class={cx('absolute transition-colors', isSelected ? 'z-20' : 'z-10 hover:bg-[#ef4444]/[0.04]')}
          style={boxInlineStyle(box, isSelected)}
        >
          <!-- Compact, crisp thin-outline number badge -->
          <span
            class={cx(
              'pointer-events-none absolute flex items-center justify-center rounded-full border border-[#dc2626] bg-white font-sans leading-none font-bold text-[#dc2626] shadow-xs',
              badgeSizeClass(renderStyle.badgeSize),
            )}
            style={badgeAnchorStyle(pos, place)}
          >
            {box.number}
          </span>

          {#if childCount > 0}
            <span
              title="Double-click để mở các phần tử con bên trong khối này"
              class="pointer-events-none absolute right-0.5 bottom-0.5 rounded bg-black/80 px-1 py-0.5 font-mono text-[9px] leading-none font-medium text-orchid ring-1 ring-orchid/40"
            >
              ↳{childCount}
            </span>
          {/if}

          {#if isSelected}
            {#each handles as h (h)}
              <span
                role="presentation"
                onpointerdown={(e) => onHandlePointerDown(e, box, h)}
                class={cx(
                  'absolute size-2 rounded-xs border border-[#dc2626] bg-white shadow-xs',
                  handleStyle(h),
                )}
              ></span>
            {/each}
          {/if}
        </div>
      {/each}

      <!-- Live Rubberband Box while Drawing -->
      {#if drag?.kind === 'draw' && drag.draftBounds && drag.draftBounds.w > 2 && drag.draftBounds.h > 2}
        <div
          class="pointer-events-none absolute z-30 border border-dashed border-[#ef4444] bg-[#ef4444]/[0.05]"
          style={`left: ${drag.draftBounds.x * zoom}px; top: ${drag.draftBounds.y * zoom}px; width: ${drag.draftBounds.w * zoom}px; height: ${drag.draftBounds.h * zoom}px;`}
        ></div>
      {/if}
    </div>
  </div>

  <!-- Bottom Quick Inspector (Per-Box Name & Number Position Override) -->
  <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line bg-surface-2/75 px-3 py-2">
    {#if selectedBox}
      {@const selPos = effectiveBoxPosition(selectedBox)}
      {@const selPlace = effectiveBoxPlacement(selectedBox)}
      <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
        <span class="inline-flex size-5 shrink-0 items-center justify-center rounded-full border border-[#dc2626] bg-white text-[10px] font-bold text-[#dc2626]">
          {selectedBox.number}
        </span>
        <input
          bind:this={labelInputEl}
          value={selectedBox.label}
          aria-label={`Tên thành phần số ${selectedBox.number}`}
          oninput={(e) => updateSelectedLabel((e.currentTarget as HTMLInputElement).value)}
          placeholder="Nhập tên thành phần (VD: Nút Thêm mới, Khối Bộ lọc…)"
          class="h-7 min-w-[160px] flex-1 rounded-ctl border border-line-strong bg-surface px-2.5 text-[12px] text-fg outline-none focus:border-accent focus:ring-2 focus:ring-accent/30"
        />

        <!-- Per-Box 8-Position Selector -->
        <div class="flex items-center gap-0.5 rounded-ctl border border-line bg-surface p-0.5" title="Vị trí số của riêng khung đang chọn">
          {#each POSITION_OPTIONS as pos (pos.id)}
            <button
              type="button"
              title={`Đặt số của khung #${selectedBox.number} ở: ${pos.label}`}
              onclick={() => updateSelectedBadgePosition(pos.id)}
              class={cx(
                'size-5.5 rounded text-[11px] transition-colors',
                selPos === pos.id ? 'bg-accent text-white' : 'text-muted hover:text-fg',
              )}
            >
              {pos.arrow}
            </button>
          {/each}
        </div>

        <!-- Per-Box Placement Mode -->
        <div class="flex items-center rounded-ctl border border-line bg-surface p-0.5" title="Cách đặt số so với đường viền khung này">
          {#each PLACEMENT_OPTIONS as pl (pl.id)}
            <button
              type="button"
              title={pl.hint}
              onclick={() => updateSelectedBadgePlacement(pl.id)}
              class={cx(
                'rounded px-1.5 py-0.5 text-[10.5px] transition-colors',
                selPlace === pl.id ? 'bg-accent text-white' : 'text-muted hover:text-fg',
              )}
            >
              {pl.label}
            </button>
          {/each}
        </div>

        <Button
          size="xs"
          variant="soft"
          icon={CornerDownRight}
          onclick={() => {
            const id = selectedBox.id;
            onselect(null);
            ondrilldown(id);
          }}
        >
          Khoanh con ({selectedBox.childrenIds.length})
        </Button>

        <Button size="xs" variant="danger" icon={Trash2} onclick={deleteSelected}>
          Xóa
        </Button>
      </div>
    {:else}
      <span class="text-[11.5px] text-muted">
        Kéo chuột để khoanh khung mảnh · Chỉnh <b class="text-fg">Viền / Cỡ số / Vị trí số</b> ở thanh trên (hoặc chọn từng khung để đặt vị trí riêng) · <b class="text-fg">Double-click</b> khoanh con
      </span>
    {/if}

    <Button
      size="xs"
      variant="primary"
      icon={Wand}
      loading={saving}
      disabled={countOverLimit}
      onclick={onscaffold}
    >
      Kết xuất ảnh &amp; Tạo bảng đặc tả
    </Button>
  </div>
</div>
