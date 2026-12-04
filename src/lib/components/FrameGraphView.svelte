<script lang="ts">
  import type { Snippet } from 'svelte';
  import {
    AlertCircle,
    Check,
    Component,
    EyeOff,
    ImageOff,
    Layers,
    Maximize2,
    Monitor,
    Network,
    Pencil,
    RotateCcw,
    Share2,
    Smartphone,
    X,
    Zap,
    ZoomIn,
    ZoomOut,
  } from '@lucide/svelte';
  import { taskFileUrl } from '../api';
  import {
    effectiveFrameRole,
    effectiveParentId,
    formatStructuredFrameTitle,
    rawFigmaFrameName,
  } from '../frameTree';
  import type { Screen } from '../types';
  import { cx, screenSize } from '../utils';

  interface Props {
    taskId: string;
    taskTitle: string;
    screens: Screen[];
    selectedFrameId: string | null;
    onselect: (frameId: string) => void;
    onzoom: (frameId: string) => void;
    onrenameScreen: (oldScreenName: string, newScreenName: string) => void;
    inspector?: Snippet;
    showInspector?: boolean;
    oncloseInspector?: () => void;
  }

  let {
    taskId,
    taskTitle,
    screens,
    selectedFrameId,
    onselect,
    onzoom,
    onrenameScreen,
    inspector,
    showInspector = false,
    oncloseInspector,
  }: Props = $props();

  type GraphCategory = 'screen' | 'shared' | 'unassigned' | 'reference';
  type ChildKind = 'state' | 'responsive' | 'component' | 'shared' | 'unassigned' | 'reference';

  interface LayoutChildNode {
    frame: Screen;
    kind: ChildKind;
    title: string;
    subtitle: string;
    x: number;
    y: number;
    w: number;
    h: number;
    subNodes: LayoutChildNode[];
  }

  interface LayoutGroupNode {
    key: string;
    category: GraphCategory;
    label: string;
    routeHint: string;
    primaryFrame: Screen | null;
    stateCount: number;
    componentCount: number;
    x: number;
    y: number;
    w: number;
    h: number;
    children: LayoutChildNode[];
  }

  interface LayoutEdge {
    id: string;
    d: string;
    x1: number;
    y1: number;
    x2: number;
    y2: number;
    tone: 'screen' | 'state' | 'responsive' | 'component' | 'shared' | 'unassigned' | 'reference';
    dashed: boolean;
    highlighted: boolean;
  }

  const COL0_X = 36;
  const ROOT_W = 250;
  const ROOT_H = 128;

  const COL1_X = 358;
  const GROUP_W = 290;
  const GROUP_H = 104;

  const COL2_X = 732;
  const CHILD_W = 368;
  const COL3_X = 1172;
  const SUB_W = 332;
  const STATE_NODE_H = 86;
  const COMP_NODE_H = 104;

  const CHILD_GAP = 14;
  const SUB_GAP = 12;
  const GROUP_GAP = 34;
  const TOP_PAD = 36;
  const BOTTOM_PAD = 56;
  const RIGHT_PAD = 56;

  let graphFilter = $state<string>('all'); // 'all' | `screen:${key}` | 'shared' | 'unassigned' | 'reference'
  let zoom = $state<number>(0.92);
  let viewportEl = $state<HTMLDivElement | null>(null);
  let dragging = $state(false);
  let dragStartX = 0;
  let dragStartY = 0;
  let scrollStartLeft = 0;
  let scrollStartTop = 0;

  let renamingKey = $state<string | null>(null);
  let renameDraft = $state('');

  const groupedRaw = $derived.by(() => {
    const byId = new Map<string, Screen>(screens.map((s) => [s.id, s]));
    const subStatesByCompId = new Map<string, Screen[]>();
    const nestedSubIds = new Set<string>();

    for (const s of screens) {
      const role = effectiveFrameRole(s);
      if (role !== 'state' && role !== 'responsive') continue;
      const pid = effectiveParentId(s);
      if (!pid || pid === s.id) continue;
      const parent = byId.get(pid);
      if (!parent) continue;
      const pRole = effectiveFrameRole(parent);
      if (pRole === 'component' || pRole === 'shared-component') {
        const arr = subStatesByCompId.get(pid) ?? [];
        arr.push(s);
        subStatesByCompId.set(pid, arr);
        nestedSubIds.add(s.id);
      }
    }

    const namedMap = new Map<
      string,
      {
        key: string;
        screenName: string;
        routeHint: string;
        stateFrames: Screen[];
        componentFrames: Screen[];
      }
    >();
    const sharedFrames: Screen[] = [];
    const unassignedFrames: Screen[] = [];
    const referenceFrames: Screen[] = [];

    for (const s of screens) {
      if (nestedSubIds.has(s.id)) continue;
      const role = effectiveFrameRole(s);
      if (role === 'reference') {
        referenceFrames.push(s);
        continue;
      }
      if (role === 'shared-component') {
        sharedFrames.push(s);
        continue;
      }
      const sn = (s.screenName ?? '').trim();
      if (!sn) {
        unassignedFrames.push(s);
        continue;
      }
      const key = sn.toLowerCase();
      let entry = namedMap.get(key);
      if (!entry) {
        entry = {
          key,
          screenName: sn,
          routeHint: (s.routeHint ?? '').trim(),
          stateFrames: [],
          componentFrames: [],
        };
        namedMap.set(key, entry);
      } else if (!entry.routeHint && s.routeHint?.trim()) {
        entry.routeHint = s.routeHint.trim();
      }
      if (role === 'component') {
        entry.componentFrames.push(s);
      } else {
        entry.stateFrames.push(s);
      }
    }

    return {
      named: Array.from(namedMap.values()),
      sharedFrames,
      unassignedFrames,
      referenceFrames,
      subStatesByCompId,
    };
  });

  function bezierPath(x1: number, y1: number, x2: number, y2: number): string {
    const dx = Math.max(48, (x2 - x1) * 0.52);
    return `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`;
  }

  function childHeightFor(frame: Screen, kind: ChildKind): number {
    if (kind === 'component' || kind === 'shared') {
      return frame.displayCondition?.trim() ? COMP_NODE_H : STATE_NODE_H + 8;
    }
    return STATE_NODE_H;
  }

  function edgeToneForChild(kind: ChildKind): LayoutEdge['tone'] {
    if (kind === 'component') return 'component';
    if (kind === 'responsive') return 'responsive';
    if (kind === 'shared') return 'shared';
    if (kind === 'unassigned') return 'unassigned';
    if (kind === 'reference') return 'reference';
    return 'state';
  }

  const graphLayout = $derived.by(() => {
    const groups: LayoutGroupNode[] = [];
    const edges: LayoutEdge[] = [];
    let curY = TOP_PAD;
    let hasSubNodes = false;

    const addGroupBlock = (params: {
      key: string;
      category: GraphCategory;
      label: string;
      routeHint: string;
      primaryFrame: Screen | null;
      stateCount: number;
      componentCount: number;
      childSpecs: { frame: Screen; kind: ChildKind }[];
    }) => {
      const rowMetrics = params.childSpecs.map((c) => {
        const ownH = childHeightFor(c.frame, c.kind);
        const rawSubs = groupedRaw.subStatesByCompId.get(c.frame.id) ?? [];
        const subHeights = rawSubs.map((sub) =>
          childHeightFor(sub, effectiveFrameRole(sub) === 'responsive' ? 'responsive' : 'state'),
        );
        const totalSubH =
          subHeights.length > 0
            ? subHeights.reduce((acc, h) => acc + h, 0) + (subHeights.length - 1) * SUB_GAP
            : 0;
        const rowH = Math.max(ownH, totalSubH);
        return { ownH, rawSubs, subHeights, totalSubH, rowH };
      });

      const totalChildrenH =
        rowMetrics.length > 0
          ? rowMetrics.reduce((acc, m) => acc + m.rowH, 0) + (rowMetrics.length - 1) * CHILD_GAP
          : GROUP_H;
      const blockH = Math.max(GROUP_H, totalChildrenH);
      const groupY = curY + (blockH - GROUP_H) / 2;

      const children: LayoutChildNode[] = [];
      let rowY = curY + (blockH - totalChildrenH) / 2;
      for (let i = 0; i < params.childSpecs.length; i++) {
        const spec = params.childSpecs[i];
        const m = rowMetrics[i];
        const title = formatStructuredFrameTitle(spec.frame);
        const raw = rawFigmaFrameName(spec.frame);
        const subtitle = raw !== title ? `Figma: ${raw}` : screenSize(spec.frame);
        const nodeY = rowY + (m.rowH - m.ownH) / 2;

        const subNodes: LayoutChildNode[] = [];
        if (m.rawSubs.length > 0) {
          hasSubNodes = true;
          let subY = rowY + (m.rowH - m.totalSubH) / 2;
          for (let j = 0; j < m.rawSubs.length; j++) {
            const subFrame = m.rawSubs[j];
            const subKind: ChildKind =
              effectiveFrameRole(subFrame) === 'responsive' ? 'responsive' : 'state';
            const subH = m.subHeights[j];
            const subTitle = formatStructuredFrameTitle(subFrame);
            const subRaw = rawFigmaFrameName(subFrame);
            subNodes.push({
              frame: subFrame,
              kind: subKind,
              title: subTitle,
              subtitle: subRaw !== subTitle ? `Figma: ${subRaw}` : screenSize(subFrame),
              x: COL3_X,
              y: subY,
              w: SUB_W,
              h: subH,
              subNodes: [],
            });
            subY += subH + SUB_GAP;
          }
        }

        children.push({
          frame: spec.frame,
          kind: spec.kind,
          title,
          subtitle,
          x: COL2_X,
          y: nodeY,
          w: CHILD_W,
          h: m.ownH,
          subNodes,
        });
        rowY += m.rowH + CHILD_GAP;
      }

      groups.push({
        key: params.key,
        category: params.category,
        label: params.label,
        routeHint: params.routeHint,
        primaryFrame: params.primaryFrame,
        stateCount: params.stateCount,
        componentCount: params.componentCount,
        x: COL1_X,
        y: groupY,
        w: GROUP_W,
        h: GROUP_H,
        children,
      });

      curY += blockH + GROUP_GAP;
    };

    for (const g of groupedRaw.named) {
      const filterKey = `screen:${g.key}`;
      if (graphFilter !== 'all' && graphFilter !== filterKey) continue;
      const specs: { frame: Screen; kind: ChildKind }[] = [
        ...g.stateFrames.map((frame) => ({
          frame,
          kind: (effectiveFrameRole(frame) === 'responsive' ? 'responsive' : 'state') as ChildKind,
        })),
        ...g.componentFrames.map((frame) => ({ frame, kind: 'component' as ChildKind })),
      ];
      addGroupBlock({
        key: filterKey,
        category: 'screen',
        label: g.screenName,
        routeHint: g.routeHint,
        primaryFrame: g.stateFrames[0] ?? g.componentFrames[0] ?? null,
        stateCount: g.stateFrames.length,
        componentCount: g.componentFrames.length,
        childSpecs: specs,
      });
    }

    if (groupedRaw.sharedFrames.length > 0 && (graphFilter === 'all' || graphFilter === 'shared')) {
      addGroupBlock({
        key: 'shared',
        category: 'shared',
        label: 'Component dùng chung',
        routeHint: '',
        primaryFrame: groupedRaw.sharedFrames[0] ?? null,
        stateCount: 0,
        componentCount: groupedRaw.sharedFrames.length,
        childSpecs: groupedRaw.sharedFrames.map((frame) => ({ frame, kind: 'shared' })),
      });
    }

    if (groupedRaw.unassignedFrames.length > 0 && (graphFilter === 'all' || graphFilter === 'unassigned')) {
      addGroupBlock({
        key: 'unassigned',
        category: 'unassigned',
        label: 'Chưa đặt tên màn hình',
        routeHint: '',
        primaryFrame: groupedRaw.unassignedFrames[0] ?? null,
        stateCount: groupedRaw.unassignedFrames.length,
        componentCount: 0,
        childSpecs: groupedRaw.unassignedFrames.map((frame) => ({ frame, kind: 'unassigned' })),
      });
    }

    if (groupedRaw.referenceFrames.length > 0 && (graphFilter === 'all' || graphFilter === 'reference')) {
      addGroupBlock({
        key: 'reference',
        category: 'reference',
        label: 'Chỉ tham khảo (bỏ qua code)',
        routeHint: '',
        primaryFrame: groupedRaw.referenceFrames[0] ?? null,
        stateCount: groupedRaw.referenceFrames.length,
        componentCount: 0,
        childSpecs: groupedRaw.referenceFrames.map((frame) => ({ frame, kind: 'reference' })),
      });
    }

    const totalH = Math.max(460, curY - GROUP_GAP + BOTTOM_PAD);
    const totalW = hasSubNodes ? COL3_X + SUB_W + RIGHT_PAD : COL2_X + CHILD_W + RIGHT_PAD;

    // Position Feature Root Hub nicely aligned near upper-middle of groups
    let rootY = TOP_PAD;
    if (groups.length > 0) {
      const firstMid = groups[0].y + groups[0].h / 2;
      const lastMid = groups[groups.length - 1].y + groups[groups.length - 1].h / 2;
      rootY = Math.max(TOP_PAD, Math.min((firstMid + lastMid) / 2 - ROOT_H / 2, totalH - ROOT_H - BOTTOM_PAD));
    }

    const rootOutX = COL0_X + ROOT_W;
    const rootOutY = rootY + ROOT_H / 2;

    for (const grp of groups) {
      const grpInX = grp.x;
      const grpInY = grp.y + grp.h / 2;
      const grpHasSelected = grp.children.some(
        (c) => c.frame.id === selectedFrameId || c.subNodes.some((sub) => sub.frame.id === selectedFrameId),
      );
      let grpTone: LayoutEdge['tone'] = 'screen';
      let grpDashed = false;
      if (grp.category === 'shared') {
        grpTone = 'shared';
      } else if (grp.category === 'unassigned') {
        grpTone = 'unassigned';
        grpDashed = true;
      } else if (grp.category === 'reference') {
        grpTone = 'reference';
        grpDashed = true;
      }

      edges.push({
        id: `root-${grp.key}`,
        d: bezierPath(rootOutX, rootOutY, grpInX, grpInY),
        x1: rootOutX,
        y1: rootOutY,
        x2: grpInX,
        y2: grpInY,
        tone: grpTone,
        dashed: grpDashed,
        highlighted: grpHasSelected,
      });

      const grpOutX = grp.x + grp.w;
      const grpOutY = grp.y + grp.h / 2;
      for (const ch of grp.children) {
        const chInX = ch.x;
        const chInY = ch.y + ch.h / 2;
        const chSelected =
          ch.frame.id === selectedFrameId || ch.subNodes.some((sub) => sub.frame.id === selectedFrameId);
        edges.push({
          id: `${grp.key}-${ch.frame.id}`,
          d: bezierPath(grpOutX, grpOutY, chInX, chInY),
          x1: grpOutX,
          y1: grpOutY,
          x2: chInX,
          y2: chInY,
          tone: edgeToneForChild(ch.kind),
          dashed: ch.kind === 'responsive' || ch.kind === 'unassigned' || ch.kind === 'reference',
          highlighted: chSelected,
        });

        // COL 2 -> COL 3 edges (Component -> Nested Component Sub-States)
        const chOutX = ch.x + ch.w;
        const chOutY = ch.y + ch.h / 2;
        for (const sub of ch.subNodes) {
          const subInX = sub.x;
          const subInY = sub.y + sub.h / 2;
          edges.push({
            id: `${ch.frame.id}-${sub.frame.id}`,
            d: bezierPath(chOutX, chOutY, subInX, subInY),
            x1: chOutX,
            y1: chOutY,
            x2: subInX,
            y2: subInY,
            tone: sub.kind === 'responsive' ? 'responsive' : 'state',
            dashed: sub.kind === 'responsive',
            highlighted: sub.frame.id === selectedFrameId,
          });
        }
      }
    }

    return { groups, edges, rootY, totalW, totalH };
  });

  const totalCompCount = $derived(
    screens.filter((s) => {
      const r = effectiveFrameRole(s);
      return r === 'component' || r === 'shared-component';
    }).length,
  );
  const totalStateCount = $derived(
    screens.filter((s) => {
      const r = effectiveFrameRole(s);
      return r !== 'component' && r !== 'shared-component' && r !== 'reference' && Boolean(s.screenName?.trim());
    }).length,
  );

  function edgeStrokeColor(tone: LayoutEdge['tone'], highlighted: boolean): string {
    if (tone === 'screen') return highlighted ? '#a78bfa' : 'rgba(139, 92, 246, 0.58)';
    if (tone === 'state') return highlighted ? '#f472b6' : 'rgba(232, 121, 249, 0.52)';
    if (tone === 'component') return highlighted ? '#818cf8' : 'rgba(99, 102, 241, 0.58)';
    if (tone === 'responsive') return highlighted ? '#fbbf24' : 'rgba(245, 158, 11, 0.58)';
    if (tone === 'shared') return highlighted ? '#34d399' : 'rgba(16, 185, 129, 0.58)';
    if (tone === 'unassigned') return highlighted ? '#fbbf24' : 'rgba(245, 158, 11, 0.48)';
    return highlighted ? '#94a3b8' : 'rgba(148, 163, 184, 0.35)';
  }

  function childAccentCls(kind: ChildKind, selected: boolean): string {
    if (selected) {
      return 'border-accent bg-accent-soft/85 shadow-[0_0_0_2px_var(--accent),0_12px_32px_rgba(99,102,241,0.28)]';
    }
    if (kind === 'component') {
      return 'border-indigo/50 bg-[#12162a]/92 hover:border-indigo shadow-[0_8px_24px_rgba(0,0,0,0.34)]';
    }
    if (kind === 'shared') {
      return 'border-success/50 bg-[#0d1e1b]/92 hover:border-success shadow-[0_8px_24px_rgba(0,0,0,0.34)]';
    }
    if (kind === 'responsive' || kind === 'unassigned') {
      return 'border-warning/45 bg-[#1e1810]/92 hover:border-warning shadow-[0_8px_24px_rgba(0,0,0,0.34)]';
    }
    if (kind === 'reference') {
      return 'border-line bg-surface-2/80 opacity-75 hover:opacity-100';
    }
    return 'border-fuchsia/40 bg-[#181224]/92 hover:border-fuchsia/80 shadow-[0_8px_24px_rgba(0,0,0,0.34)]';
  }

  function groupHeaderCls(category: GraphCategory): string {
    if (category === 'shared') return 'border-success/55 bg-gradient-to-br from-[#0e2620] to-[#0c1518]';
    if (category === 'unassigned') return 'border-dashed border-warning/60 bg-gradient-to-br from-[#271d0f] to-[#141114]';
    if (category === 'reference') return 'border-line bg-surface-2/85 opacity-80';
    return 'border-accent/60 bg-gradient-to-br from-[#1d1638] to-[#111528] shadow-[0_10px_30px_rgba(99,102,241,0.18)]';
  }

  function zoomFit(): void {
    if (!viewportEl) {
      zoom = 0.85;
      return;
    }
    const availW = Math.max(320, viewportEl.clientWidth - 28);
    const fit = Math.min(1.05, Math.max(0.55, availW / graphLayout.totalW));
    zoom = Math.round(fit * 100) / 100;
  }

  function stepZoom(delta: number): void {
    zoom = Math.min(1.4, Math.max(0.5, Math.round((zoom + delta) * 100) / 100));
  }

  function onCanvasWheel(e: WheelEvent): void {
    if (!(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    stepZoom(e.deltaY < 0 ? 0.08 : -0.08);
  }

  function onCanvasMouseDown(e: MouseEvent): void {
    if (e.button !== 0 || !viewportEl) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('[data-graph-node="true"]')) return;
    dragging = true;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    scrollStartLeft = viewportEl.scrollLeft;
    scrollStartTop = viewportEl.scrollTop;
  }

  function onWindowMouseMove(e: MouseEvent): void {
    if (!dragging || !viewportEl) return;
    viewportEl.scrollLeft = scrollStartLeft - (e.clientX - dragStartX);
    viewportEl.scrollTop = scrollStartTop - (e.clientY - dragStartY);
  }

  function onWindowMouseUp(): void {
    dragging = false;
  }

  function startRename(grp: LayoutGroupNode): void {
    renamingKey = grp.key;
    renameDraft = grp.label;
  }

  function commitRename(oldLabel: string): void {
    const next = renameDraft.trim();
    if (next && next !== oldLabel) {
      onrenameScreen(oldLabel, next);
    }
    renamingKey = null;
  }
</script>

<svelte:window onmousemove={onWindowMouseMove} onmouseup={onWindowMouseUp} />

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
  <!-- Graph Toolbar: Filter pills + Legend + Zoom Controls -->
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line/80 bg-surface-2/40 px-4 py-2">
    <div class="flex flex-wrap items-center gap-1">
      <button
        type="button"
        onclick={() => (graphFilter = 'all')}
        class={cx(
          'rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors',
          graphFilter === 'all' ? 'glass-seg-active' : 'border-line bg-surface text-muted hover:text-fg-strong',
        )}
      >
        Tất cả ({screens.length})
      </button>

      {#each groupedRaw.named as g, idx (g.key)}
        {@const fk = `screen:${g.key}`}
        <button
          type="button"
          onclick={() => (graphFilter = fk)}
          class={cx(
            'max-w-[200px] truncate rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors',
            graphFilter === fk ? 'glass-seg-active' : 'border-line bg-surface text-muted hover:text-fg-strong',
          )}
          title={g.screenName}
        >
          Màn {idx + 1}: {g.screenName} ({g.stateFrames.length + g.componentFrames.length})
        </button>
      {/each}

      {#if groupedRaw.sharedFrames.length > 0}
        <button
          type="button"
          onclick={() => (graphFilter = 'shared')}
          class={cx(
            'rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors',
            graphFilter === 'shared'
              ? 'border-success bg-success-soft text-success'
              : 'border-success/35 bg-success-soft/40 text-success hover:border-success',
          )}
        >
          ♻️ Dùng chung ({groupedRaw.sharedFrames.length})
        </button>
      {/if}

      {#if groupedRaw.unassignedFrames.length > 0}
        <button
          type="button"
          onclick={() => (graphFilter = 'unassigned')}
          class={cx(
            'rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition-colors',
            graphFilter === 'unassigned'
              ? 'border-warning bg-warning-soft text-warning'
              : 'border-warning/40 bg-warning-soft/45 text-warning hover:border-warning',
          )}
        >
          ⚠️ Chưa đặt tên màn ({groupedRaw.unassignedFrames.length})
        </button>
      {/if}
    </div>

    <div class="flex items-center gap-2">
      <!-- Legend -->
      <div class="hidden items-center gap-2.5 text-[10.5px] text-muted xl:flex">
        <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-accent"></span>Màn hình</span>
        <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-fuchsia"></span>Trạng thái</span>
        <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-indigo"></span>Component</span>
        <span class="inline-flex items-center gap-1"><span class="size-2 rounded-full bg-success"></span>Dùng chung</span>
      </div>

      <!-- Zoom controls -->
      <div class="inline-flex items-center rounded-full border border-line bg-surface px-1 py-0.5">
        <button
          type="button"
          onclick={() => stepZoom(-0.1)}
          title="Thu nhỏ sơ đồ"
          aria-label="Thu nhỏ sơ đồ"
          class="flex size-6 items-center justify-center rounded-full text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <ZoomOut size={12.5} aria-hidden="true" />
        </button>
        <span class="min-w-[40px] text-center font-mono text-[10.5px] font-medium text-fg-strong">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          onclick={() => stepZoom(0.1)}
          title="Phóng to sơ đồ"
          aria-label="Phóng to sơ đồ"
          class="flex size-6 items-center justify-center rounded-full text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <ZoomIn size={12.5} aria-hidden="true" />
        </button>
        <button
          type="button"
          onclick={zoomFit}
          title="Vừa chiều ngang màn hình"
          class="ml-0.5 inline-flex h-6 items-center gap-1 rounded-full px-2 text-[10.5px] font-medium text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <RotateCcw size={10.5} aria-hidden="true" /> Fit
        </button>
      </div>
    </div>
  </div>

  <!-- Main Graph Canvas + Optional Slide-Over Live Editor -->
  <div class="relative flex min-h-0 flex-1 overflow-hidden">
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      bind:this={viewportEl}
      role="region"
      aria-label="Sơ đồ Graph Màn hình và Trạng thái"
      onwheel={onCanvasWheel}
      onmousedown={onCanvasMouseDown}
      class={cx(
        'frame-graph-canvas relative min-h-0 flex-1 overflow-auto',
        dragging ? 'cursor-grabbing select-none' : 'cursor-grab',
      )}
    >
      <!-- Scaled canvas wrapper -->
      <div
        class="relative"
        style={`width: ${Math.round(graphLayout.totalW * zoom)}px; height: ${Math.round(graphLayout.totalH * zoom)}px;`}
      >
        <div
          class="relative origin-top-left"
          style={`width: ${graphLayout.totalW}px; height: ${graphLayout.totalH}px; transform: scale(${zoom});`}
        >
          <!-- SVG Bézier Connectors Layer -->
          <svg
            width={graphLayout.totalW}
            height={graphLayout.totalH}
            class="pointer-events-none absolute inset-0 overflow-visible"
            aria-hidden="true"
          >
            {#each graphLayout.edges as edge (edge.id)}
              {@const stroke = edgeStrokeColor(edge.tone, edge.highlighted)}
              <path
                d={edge.d}
                fill="none"
                {stroke}
                stroke-width={edge.highlighted ? 2.8 : 1.9}
                stroke-dasharray={edge.dashed ? '6 5' : undefined}
                stroke-linecap="round"
              />
              <circle cx={edge.x1} cy={edge.y1} r={edge.highlighted ? 4 : 3} fill={stroke} />
              <circle cx={edge.x2} cy={edge.y2} r={edge.highlighted ? 4.5 : 3.2} fill={stroke} />
            {/each}
          </svg>

          <!-- COL 0: Feature Root Hub -->
          <div
            data-graph-node="true"
            style={`left: ${COL0_X}px; top: ${graphLayout.rootY}px; width: ${ROOT_W}px; height: ${ROOT_H}px;`}
            class="absolute flex flex-col justify-between rounded-[16px] border border-accent/65 bg-gradient-to-br from-[#231942] via-[#171330] to-[#0f1322] p-3.5 shadow-[0_14px_38px_rgba(99,102,241,0.28)]"
          >
            <div class="flex items-center gap-2">
              <span class="flex size-7 shrink-0 items-center justify-center rounded-full border border-accent/50 bg-accent-soft text-orchid">
                <Network size={14} aria-hidden="true" />
              </span>
              <span class="text-[10px] font-semibold tracking-wider text-lavender uppercase">Feature Root</span>
            </div>
            <p class="line-clamp-2 text-[13.5px] font-bold tracking-tight text-white" title={taskTitle}>
              {taskTitle}
            </p>
            <div class="flex flex-wrap items-center gap-1.5 text-[10px]">
              <span class="rounded-full border border-accent/45 bg-accent-soft px-2 py-0.5 font-semibold text-lavender">
                {groupedRaw.named.length} Màn
              </span>
              <span class="rounded-full border border-fuchsia/40 bg-fuchsia-soft/75 px-2 py-0.5 font-semibold text-fuchsia">
                {totalStateCount} Trạng thái
              </span>
              <span class="rounded-full border border-indigo/45 bg-indigo-soft/80 px-2 py-0.5 font-semibold text-indigo">
                {totalCompCount} Comp
              </span>
            </div>
          </div>

          <!-- COL 1 & COL 2: Screen Groups + State / Component Child Nodes -->
          {#each graphLayout.groups as grp, gIdx (grp.key)}
            {@const primaryThumb = grp.primaryFrame?.hasReferencePng
              ? taskFileUrl(taskId, `screens/${grp.primaryFrame.id}/reference.png`, grp.primaryFrame.updatedAt)
              : ''}

            <!-- COL 1: Logical Screen / Category Hub Node -->
            <div
              data-graph-node="true"
              style={`left: ${grp.x}px; top: ${grp.y}px; width: ${grp.w}px; height: ${grp.h}px;`}
              class={cx(
                'absolute flex items-center gap-2.5 rounded-[15px] border p-2.5 transition-colors',
                groupHeaderCls(grp.category),
              )}
            >
              <div class="flex h-[78px] w-[72px] shrink-0 items-center justify-center overflow-hidden rounded-[9px] border border-white/10 bg-[#080a10] p-1">
                {#if primaryThumb}
                  <img src={primaryThumb} alt={grp.label} loading="lazy" class="max-h-full max-w-full rounded object-contain" />
                {:else if grp.category === 'shared'}
                  <Share2 size={20} class="text-success" aria-hidden="true" />
                {:else if grp.category === 'unassigned'}
                  <AlertCircle size={20} class="text-warning" aria-hidden="true" />
                {:else if grp.category === 'reference'}
                  <EyeOff size={20} class="text-subtle" aria-hidden="true" />
                {:else}
                  <Monitor size={20} class="text-orchid" aria-hidden="true" />
                {/if}
              </div>

              <div class="flex min-w-0 flex-1 flex-col gap-1">
                <div class="flex items-center justify-between gap-1">
                  {#if grp.category === 'screen'}
                    <span class="text-[9.5px] font-semibold tracking-wide text-lavender uppercase">
                      Màn hình {gIdx + 1}
                    </span>
                    {#if renamingKey !== grp.key}
                      <button
                        type="button"
                        onclick={() => startRename(grp)}
                        title="Đổi tên màn hình này cho tất cả frame trực thuộc"
                        class="inline-flex items-center gap-0.5 rounded-full border border-white/15 bg-white/5 px-1.5 py-0.5 text-[9.5px] text-lavender transition-colors hover:border-accent hover:bg-accent hover:text-white"
                      >
                        <Pencil size={9.5} aria-hidden="true" /> Đổi tên
                      </button>
                    {/if}
                  {:else if grp.category === 'shared'}
                    <span class="text-[9.5px] font-semibold tracking-wide text-success uppercase">♻️ Toàn Feature</span>
                  {:else if grp.category === 'unassigned'}
                    <span class="text-[9.5px] font-semibold tracking-wide text-warning uppercase">⚠️ Cần đặt tên màn</span>
                  {:else}
                    <span class="text-[9.5px] font-semibold tracking-wide text-subtle uppercase">🙈 Không code</span>
                  {/if}
                </div>

                {#if renamingKey === grp.key}
                  <div class="flex items-center gap-1">
                    <input
                      type="text"
                      bind:value={renameDraft}
                      onkeydown={(e) => {
                        if (e.key === 'Enter') commitRename(grp.label);
                        if (e.key === 'Escape') renamingKey = null;
                      }}
                      class="ctl h-6.5 min-w-0 flex-1 px-1.5 text-[11px]"
                      aria-label="Tên màn hình mới"
                    />
                    <button
                      type="button"
                      onclick={() => commitRename(grp.label)}
                      class="flex size-6 items-center justify-center rounded-md bg-accent text-white"
                      aria-label="Lưu tên màn hình"
                    >
                      <Check size={11} aria-hidden="true" />
                    </button>
                  </div>
                {:else}
                  <p class="truncate text-[12.5px] font-bold text-white" title={grp.label}>
                    {grp.label}
                  </p>
                {/if}

                <div class="flex flex-wrap items-center gap-1 text-[9.5px]">
                  {#if grp.category === 'screen'}
                    <span class="rounded-full bg-fuchsia/18 px-1.5 py-0.2 font-medium text-fuchsia">
                      {grp.stateCount} trạng thái
                    </span>
                    {#if grp.componentCount > 0}
                      <span class="rounded-full bg-indigo/20 px-1.5 py-0.2 font-medium text-indigo">
                        {grp.componentCount} comp
                      </span>
                    {/if}
                    {#if grp.routeHint}
                      <span class="max-w-[100px] truncate font-mono text-subtle" title={grp.routeHint}>
                        {grp.routeHint}
                      </span>
                    {/if}
                  {:else}
                    <span class="text-muted">{grp.children.length} frame</span>
                  {/if}
                </div>
              </div>
            </div>

            <!-- COL 2 & COL 3: Frame / State / Component Nodes + Nested Component Sub-States -->
            {#each grp.children as node (node.frame.id)}
              {@render graphFrameNode(node)}
              {#each node.subNodes as sub (sub.frame.id)}
                {@render graphFrameNode(sub)}
              {/each}
            {/each}
          {/each}
        </div>
      </div>
    </div>

    {#snippet graphFrameNode(node: LayoutChildNode)}
      {@const isSel = selectedFrameId === node.frame.id}
      {@const thumb = node.frame.hasReferencePng
        ? taskFileUrl(taskId, `screens/${node.frame.id}/reference.png`, node.frame.updatedAt)
        : ''}
      {@const protoCount = node.frame.meta?.prototypeLinks?.length ?? 0}
      <div
        data-graph-node="true"
        role="button"
        tabindex="0"
        onclick={() => onselect(node.frame.id)}
        ondblclick={(e) => {
          e.stopPropagation();
          onzoom(node.frame.id);
        }}
        onkeydown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            onselect(node.frame.id);
          }
        }}
        style={`left: ${node.x}px; top: ${node.y}px; width: ${node.w}px; height: ${node.h}px;`}
        class={cx(
          'group absolute flex cursor-pointer items-center gap-2.5 rounded-[13px] border p-2 text-left transition-all',
          childAccentCls(node.kind, isSel),
        )}
      >
        <div class="relative flex h-full w-[86px] shrink-0 items-center justify-center overflow-hidden rounded-[8px] border border-white/10 bg-[#07090f] p-1">
          {#if thumb}
            <img src={thumb} alt={node.title} loading="lazy" class="max-h-full max-w-full rounded object-contain" />
            <button
              type="button"
              aria-label={`Phóng to: ${node.title}`}
              onclick={(e) => {
                e.stopPropagation();
                onzoom(node.frame.id);
              }}
              title="Xem ảnh toàn màn hình"
              class="absolute right-1 bottom-1 flex size-5.5 items-center justify-center rounded-full border border-white/25 bg-black/80 text-white opacity-85 transition-colors hover:bg-accent group-hover:opacity-100"
            >
              <Maximize2 size={10} aria-hidden="true" />
            </button>
          {:else}
            <ImageOff size={15} class="text-subtle opacity-60" aria-hidden="true" />
          {/if}
        </div>

        <div class="flex min-w-0 flex-1 flex-col gap-1">
          <div class="flex items-center gap-1.5">
            {#if node.kind === 'component' || node.kind === 'shared'}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-indigo/45 bg-indigo-soft px-1.5 py-0.2 text-[9px] font-semibold text-indigo">
                <Component size={9} aria-hidden="true" /> Component
              </span>
            {:else if node.kind === 'responsive'}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-warning/45 bg-warning-soft px-1.5 py-0.2 text-[9px] font-semibold text-warning">
                <Smartphone size={9} aria-hidden="true" /> Responsive
              </span>
            {:else if node.kind === 'unassigned'}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-warning/45 bg-warning-soft px-1.5 py-0.2 text-[9px] font-semibold text-warning">
                Chưa gán màn
              </span>
            {:else if node.kind === 'reference'}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-line bg-surface-2 px-1.5 py-0.2 text-[9px] text-subtle">
                Tham khảo
              </span>
            {:else}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-fuchsia/40 bg-fuchsia-soft/80 px-1.5 py-0.2 text-[9px] font-semibold text-fuchsia">
                <Layers size={9} aria-hidden="true" /> Trạng thái
              </span>
            {/if}

            {#if node.frame.stateLabel?.trim()}
              <span class="truncate rounded-full bg-white/8 px-1.5 py-0.2 text-[9px] font-medium text-fg-strong">
                {node.frame.stateLabel}
              </span>
            {:else if node.kind !== 'reference'}
              <span class="truncate text-[9px] text-warning/90 italic">Chưa đặt trạng thái</span>
            {/if}

            {#if protoCount > 0}
              <span class="ml-auto shrink-0 rounded-full border border-accent/35 bg-accent-soft/70 px-1.5 py-0.2 font-mono text-[8.5px] text-lavender" title={`Có ${protoCount} liên kết Prototype từ Figma`}>
                ⚡{protoCount}
              </span>
            {/if}
          </div>

          <p class="truncate text-[11.5px] font-semibold text-fg-strong" title={node.title}>
            {node.title}
          </p>

          {#if (node.kind === 'component' || node.kind === 'shared') && node.frame.displayCondition?.trim()}
            <p
              class="flex items-center gap-1 truncate text-[10px] font-medium text-indigo"
              title={`Hiển thị khi: ${node.frame.displayCondition}`}
            >
              <Zap size={10} class="shrink-0" aria-hidden="true" />
              <span class="truncate">Khi: {node.frame.displayCondition}</span>
            </p>
          {:else if node.frame.notes?.trim()}
            <p class="truncate text-[10px] text-muted" title={node.frame.notes}>
              📝 {node.frame.notes}
            </p>
          {:else}
            <p class="truncate font-mono text-[9.5px] text-subtle" title={node.subtitle}>
              {node.subtitle}
            </p>
          {/if}
        </div>
      </div>
    {/snippet}

    <!-- Optional Slide-Over Live Editor when user clicks a node on the Graph -->
    {#if showInspector && inspector}
      <aside class="flex w-[375px] shrink-0 flex-col border-l border-line bg-surface/96 shadow-2xl">
        <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line/80 px-3.5 py-2.5">
          <span class="text-[11.5px] font-semibold text-fg-strong">Chỉnh trực tiếp trên Graph</span>
          {#if oncloseInspector}
            <button
              type="button"
              onclick={oncloseInspector}
              aria-label="Đóng bảng chỉnh"
              class="flex size-6 items-center justify-center rounded-full text-subtle hover:bg-surface-2 hover:text-fg-strong"
            >
              <X size={13} aria-hidden="true" />
            </button>
          {/if}
        </div>
        <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3.5">
          {@render inspector()}
        </div>
      </aside>
    {/if}
  </div>
</div>

<style>
  .frame-graph-canvas {
    background-color: #070a12;
    background-image: radial-gradient(rgba(148, 163, 184, 0.16) 1px, transparent 1px);
    background-size: 22px 22px;
  }
</style>
