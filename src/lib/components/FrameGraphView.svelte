<script lang="ts">
  import {
    AlertTriangle,
    Box,
    Check,
    EyeOff,
    ImageOff,
    Layers,
    Maximize2,
    Minus,
    Monitor,
    Network,
    Pencil,
    Plus,
    RotateCcw,
    Share2,
    Smartphone,
    Wand,
    X,
    Zap,
  } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { taskFileUrl } from '../api';
  import {
    effectiveFrameRole,
    effectiveParentId,
    formatStructuredFrameTitle,
    rawFigmaFrameName,
  } from '../frameTree';
  import type { Screen } from '../types';
  import { cx, screenSize } from '../utils';
  import Button from './ui/Button.svelte';
  import Select, { type SelectOption } from './ui/Select.svelte';

  interface Props {
    taskId: string;
    taskTitle: string;
    screens: Screen[];
    selectedFrameId: string | null;
    clustering?: boolean;
    onselect: (frameId: string) => void;
    onzoom: (frameId: string) => void;
    onrenameScreen: (oldScreenName: string, newScreenName: string) => void;
    onclearScreenGroup?: (screenName: string) => void;
    onautocluster?: () => void;
  }

  let {
    taskId,
    taskTitle,
    screens,
    selectedFrameId,
    clustering = false,
    onselect,
    onzoom,
    onrenameScreen,
    onclearScreenGroup,
    onautocluster,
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

  const COL0_X = 32;
  const ROOT_W = 228;
  const ROOT_H = 114;

  const COL1_X = 320;
  const GROUP_W = 276;
  const GROUP_H = 94;

  const COL2_X = 668;
  const CHILD_W = 340;
  const COL3_X = 1072;
  const SUB_W = 312;
  const STATE_NODE_H = 80;
  const COMP_NODE_H = 96;

  const CHILD_GAP = 12;
  const SUB_GAP = 10;
  const GROUP_GAP = 28;
  const TOP_PAD = 32;
  const BOTTOM_PAD = 48;
  const RIGHT_PAD = 48;

  let graphFilter = $state<string>('all');
  let zoom = $state<number>(0.9);
  let hasAutoFit = $state(false);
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

  const filterOptions = $derived.by<SelectOption[]>(() => {
    const opts: SelectOption[] = [{ value: 'all', label: `Tất cả (${screens.length} frame)` }];
    groupedRaw.named.forEach((g, idx) => {
      opts.push({
        value: `screen:${g.key}`,
        label: `Màn ${idx + 1}: ${g.screenName}`,
        hint: `${g.stateFrames.length + g.componentFrames.length} frame`,
      });
    });
    if (groupedRaw.sharedFrames.length > 0) {
      opts.push({
        value: 'shared',
        label: 'Component dùng chung',
        hint: `${groupedRaw.sharedFrames.length} frame`,
      });
    }
    if (groupedRaw.unassignedFrames.length > 0) {
      opts.push({
        value: 'unassigned',
        label: 'Chưa đặt tên màn hình',
        hint: `${groupedRaw.unassignedFrames.length} frame`,
      });
    }
    if (groupedRaw.referenceFrames.length > 0) {
      opts.push({
        value: 'reference',
        label: 'Chỉ tham khảo',
        hint: `${groupedRaw.referenceFrames.length} frame`,
      });
    }
    return opts;
  });

  // Reset invalid filter if screens change
  $effect(() => {
    if (graphFilter !== 'all' && !filterOptions.some((o) => o.value === graphFilter)) {
      graphFilter = 'all';
    }
  });

  function bezierPath(x1: number, y1: number, x2: number, y2: number): string {
    const dx = Math.max(40, (x2 - x1) * 0.5);
    return `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`;
  }

  function childHeightFor(frame: Screen, kind: ChildKind): number {
    if (kind === 'component' || kind === 'shared') {
      return frame.displayCondition?.trim() ? COMP_NODE_H : STATE_NODE_H + 6;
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
        label: 'Chỉ tham khảo',
        routeHint: '',
        primaryFrame: groupedRaw.referenceFrames[0] ?? null,
        stateCount: groupedRaw.referenceFrames.length,
        componentCount: 0,
        childSpecs: groupedRaw.referenceFrames.map((frame) => ({ frame, kind: 'reference' })),
      });
    }

    const totalH = Math.max(420, curY - GROUP_GAP + BOTTOM_PAD);
    const totalW = hasSubNodes ? COL3_X + SUB_W + RIGHT_PAD : COL2_X + CHILD_W + RIGHT_PAD;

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

  // LearnHarness CSS-variable edge colors (100% theme-aware across all 11 light & dark themes)
  function edgeStrokeColor(tone: LayoutEdge['tone'], highlighted: boolean): string {
    if (highlighted) return 'var(--fg-strong)';
    if (tone === 'shared') return 'var(--success)';
    if (tone === 'unassigned' || tone === 'responsive') return 'var(--warning)';
    if (tone === 'reference') return 'var(--line)';
    return 'var(--line-strong)';
  }

  function childCardCls(kind: ChildKind, selected: boolean): string {
    if (selected) {
      return 'border-fg-strong bg-surface-2';
    }
    if (kind === 'shared') {
      return 'border-success/45 bg-surface hover:border-success';
    }
    if (kind === 'unassigned' || kind === 'responsive') {
      return 'border-warning/45 bg-surface hover:border-warning';
    }
    if (kind === 'reference') {
      return 'border-line bg-surface/65 opacity-75 hover:opacity-100';
    }
    return 'border-line bg-surface hover:border-line-strong hover:bg-surface-2/40';
  }

  function groupCardCls(category: GraphCategory): string {
    if (category === 'shared') return 'border-success/50 bg-surface';
    if (category === 'unassigned') return 'border-dashed border-warning/60 bg-surface';
    if (category === 'reference') return 'border-line bg-surface/65 opacity-80';
    return 'border-line-strong bg-surface';
  }

  function zoomFit(): void {
    if (!viewportEl) {
      zoom = 0.85;
      return;
    }
    const availW = Math.max(320, viewportEl.clientWidth - 28);
    const fit = Math.min(1, Math.max(0.55, availW / graphLayout.totalW));
    zoom = Math.round(fit * 100) / 100;
  }

  $effect(() => {
    if (!hasAutoFit && viewportEl && graphLayout.totalW > 0) {
      hasAutoFit = true;
      void tick().then(() => zoomFit());
    }
  });

  function stepZoom(delta: number): void {
    zoom = Math.min(1.4, Math.max(0.45, Math.round((zoom + delta) * 100) / 100));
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

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-bg">
  <!-- Single 1-Line LearnHarness Graph Toolbar -->
  <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-3.5">
    <div class="flex min-w-0 flex-1 items-center gap-2">
      <Select
        inputSize="sm"
        class="min-w-[160px] max-w-[260px]"
        minMenuWidth={240}
        ariaLabel="Lọc sơ đồ theo màn hình"
        options={filterOptions}
        value={graphFilter}
        onvaluechange={(val) => (graphFilter = val)}
      />

      {#if onautocluster && screens.length >= 2}
        <Button size="xs" variant="soft" icon={Wand} loading={clustering} onclick={onautocluster}>
          Tự gom nhóm
        </Button>
      {/if}
    </div>

    <div class="flex shrink-0 items-center gap-3">
      <!-- Subtle Architectural Legend -->
      <div class="hidden items-center gap-3 text-[10.5px] text-muted xl:flex">
        <span class="inline-flex items-center gap-1.5">
          <span class="size-2 rounded-[2px] border border-line-strong bg-surface-2"></span>Màn / Trạng thái
        </span>
        <span class="inline-flex items-center gap-1.5">
          <span class="size-2 rounded-[2px] bg-success"></span>Dùng chung
        </span>
        <span class="inline-flex items-center gap-1.5">
          <span class="size-2 rounded-[2px] bg-warning"></span>Chưa đặt tên
        </span>
      </div>

      <!-- Flat Zoom Controls -->
      <div class="inline-flex items-center rounded-[5px] border border-line bg-bg p-0.5">
        <button
          type="button"
          onclick={() => stepZoom(-0.1)}
          title="Thu nhỏ sơ đồ"
          aria-label="Thu nhỏ sơ đồ"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <Minus size={12} aria-hidden="true" />
        </button>
        <span class="min-w-[38px] text-center font-mono text-[10.5px] font-medium tabular-nums text-fg-strong">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          onclick={() => stepZoom(0.1)}
          title="Phóng to sơ đồ"
          aria-label="Phóng to sơ đồ"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <Plus size={12} aria-hidden="true" />
        </button>
        <span class="mx-0.5 h-3.5 w-px bg-line"></span>
        <button
          type="button"
          onclick={zoomFit}
          title="Vừa chiều ngang khung xem"
          class="inline-flex h-6 items-center gap-1 rounded-[4px] px-1.5 text-[10.5px] font-medium text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <RotateCcw size={10.5} aria-hidden="true" /> Fit
        </button>
      </div>
    </div>
  </div>

  <!-- Main Graph Canvas -->
  {#if screens.length === 0}
    <div class="flex flex-1 items-center justify-center p-8 text-[12.5px] text-muted">
      Chưa có màn hình Figma nào để hiển thị sơ đồ.
    </div>
  {:else}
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
                stroke-width={edge.highlighted ? 2.2 : 1.4}
                stroke-dasharray={edge.dashed ? '5 4' : undefined}
                stroke-linecap="round"
              />
              <circle cx={edge.x1} cy={edge.y1} r={edge.highlighted ? 3.5 : 2.5} fill={stroke} />
              <circle cx={edge.x2} cy={edge.y2} r={edge.highlighted ? 3.5 : 2.5} fill={stroke} />
            {/each}
          </svg>

          <!-- COL 0: Feature Root Hub (Flat LearnHarness Architectural Card) -->
          <div
            data-graph-node="true"
            style={`left: ${COL0_X}px; top: ${graphLayout.rootY}px; width: ${ROOT_W}px; height: ${ROOT_H}px;`}
            class="absolute flex flex-col justify-between rounded-[8px] border border-fg-strong bg-surface p-3"
          >
            <div class="flex items-center justify-between gap-2">
              <span class="inline-flex items-center gap-1.5 font-mono text-[10.5px] font-medium text-muted">
                <Network size={12} class="text-fg-strong" aria-hidden="true" />
                Feature
              </span>
              <span class="font-mono text-[10px] tabular-nums text-muted">{screens.length} frame</span>
            </div>

            <p class="font-title line-clamp-2 text-[14px] leading-snug font-semibold text-fg-strong" title={taskTitle}>
              {taskTitle}
            </p>

            <div class="flex flex-wrap items-center gap-1.5 font-mono text-[10px] text-muted">
              <span class="rounded-[4px] border border-line bg-bg px-1.5 py-0.5 text-fg">
                {groupedRaw.named.length} màn
              </span>
              <span class="rounded-[4px] border border-line bg-bg px-1.5 py-0.5">
                {totalStateCount} trạng thái
              </span>
              {#if totalCompCount > 0}
                <span class="rounded-[4px] border border-line bg-bg px-1.5 py-0.5">
                  {totalCompCount} comp
                </span>
              {/if}
            </div>
          </div>

          <!-- COL 1 & COL 2: Screen Groups + Frame Child Nodes -->
          {#each graphLayout.groups as grp, gIdx (grp.key)}
            {@const primaryThumb = grp.primaryFrame?.hasReferencePng
              ? taskFileUrl(taskId, `screens/${grp.primaryFrame.id}/reference.png`, grp.primaryFrame.updatedAt)
              : ''}

            <!-- COL 1: Logical Screen / Category Node -->
            <div
              data-graph-node="true"
              style={`left: ${grp.x}px; top: ${grp.y}px; width: ${grp.w}px; height: ${grp.h}px;`}
              class={cx(
                'group absolute flex items-center gap-2.5 rounded-[8px] border p-2.5 transition-colors',
                groupCardCls(grp.category),
              )}
            >
              <div class="flex h-[70px] w-[66px] shrink-0 items-center justify-center overflow-hidden rounded-[4px] border border-line bg-bg p-1">
                {#if primaryThumb}
                  <img src={primaryThumb} alt={grp.label} loading="lazy" class="max-h-full max-w-full object-contain" />
                {:else if grp.category === 'shared'}
                  <Share2 size={18} class="text-success" aria-hidden="true" />
                {:else if grp.category === 'unassigned'}
                  <AlertTriangle size={18} class="text-warning" aria-hidden="true" />
                {:else if grp.category === 'reference'}
                  <EyeOff size={18} class="text-muted" aria-hidden="true" />
                {:else}
                  <Monitor size={18} class="text-muted" aria-hidden="true" />
                {/if}
              </div>

              <div class="flex min-w-0 flex-1 flex-col gap-1">
                <div class="flex items-center justify-between gap-1">
                  {#if grp.category === 'screen'}
                    <span class="font-mono text-[10px] font-medium text-muted">
                      Màn hình {gIdx + 1}
                    </span>
                    {#if renamingKey !== grp.key}
                      <div class="flex items-center gap-1">
                        <button
                          type="button"
                          onclick={() => startRename(grp)}
                          title="Đổi tên màn hình cho tất cả frame trực thuộc"
                          class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 text-[9.5px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                        >
                          <Pencil size={9.5} aria-hidden="true" /> Đổi tên
                        </button>
                        {#if onclearScreenGroup}
                          <button
                            type="button"
                            onclick={() => onclearScreenGroup(grp.label)}
                            title="Gỡ tên nhóm màn hình này khỏi các frame trực thuộc"
                            aria-label={`Gỡ nhóm màn hình ${grp.label}`}
                            class="flex size-5 items-center justify-center rounded-[4px] border border-line bg-bg text-muted transition-colors hover:border-danger/50 hover:text-danger"
                          >
                            <X size={9.5} aria-hidden="true" />
                          </button>
                        {/if}
                      </div>
                    {/if}
                  {:else if grp.category === 'shared'}
                    <span class="font-mono text-[10px] font-medium text-success">Dùng chung</span>
                  {:else if grp.category === 'unassigned'}
                    <span class="font-mono text-[10px] font-medium text-warning">Chưa đặt tên</span>
                  {:else}
                    <span class="font-mono text-[10px] text-muted">Tham khảo</span>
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
                      class="flex size-6 items-center justify-center rounded-[4px] bg-fg-strong text-bg"
                      aria-label="Lưu tên màn hình"
                    >
                      <Check size={11} aria-hidden="true" />
                    </button>
                  </div>
                {:else}
                  <p class="font-prose truncate text-[13px] font-semibold text-fg-strong" title={grp.label}>
                    {grp.label}
                  </p>
                {/if}

                <div class="flex flex-wrap items-center gap-1.5 font-mono text-[10px] text-muted">
                  {#if grp.category === 'screen'}
                    <span>{grp.stateCount} trạng thái</span>
                    {#if grp.componentCount > 0}
                      <span>· {grp.componentCount} comp</span>
                    {/if}
                    {#if grp.routeHint}
                      <span class="max-w-[110px] truncate text-fg" title={grp.routeHint}>· {grp.routeHint}</span>
                    {/if}
                  {:else}
                    <span>{grp.children.length} frame</span>
                  {/if}
                </div>
              </div>
            </div>

            <!-- COL 2 & COL 3: Child Frame Nodes -->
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
          'group absolute flex cursor-pointer items-center gap-2.5 rounded-[6px] border p-2 text-left transition-colors',
          childCardCls(node.kind, isSel),
        )}
      >
        <div class="relative flex h-full w-[78px] shrink-0 items-center justify-center overflow-hidden rounded-[4px] border border-line bg-bg p-1">
          {#if thumb}
            <img src={thumb} alt={node.title} loading="lazy" class="max-h-full max-w-full object-contain" />
            <button
              type="button"
              aria-label={`Phóng to: ${node.title}`}
              onclick={(e) => {
                e.stopPropagation();
                onzoom(node.frame.id);
              }}
              title="Phóng to vừa màn hình"
              class="absolute right-1 bottom-1 flex size-5 items-center justify-center rounded-[4px] border border-line bg-bg/95 text-fg-strong opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100"
            >
              <Maximize2 size={9.5} aria-hidden="true" />
            </button>
          {:else}
            <ImageOff size={14} class="text-muted opacity-60" aria-hidden="true" />
          {/if}
        </div>

        <div class="flex min-w-0 flex-1 flex-col gap-1">
          <div class="flex items-center gap-1.5">
            {#if node.kind === 'component' || node.kind === 'shared'}
              <span class={cx(
                'inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border px-1.5 py-0.2 font-mono text-[9px] font-medium',
                node.kind === 'shared'
                  ? 'border-success/40 bg-success-soft text-success'
                  : 'border-line-strong bg-surface-2 text-fg-strong',
              )}>
                <Box size={9} aria-hidden="true" /> Comp
              </span>
            {:else if node.kind === 'responsive'}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border border-warning/40 bg-warning-soft px-1.5 py-0.2 font-mono text-[9px] font-medium text-warning">
                <Smartphone size={9} aria-hidden="true" /> Resp
              </span>
            {:else if node.kind === 'unassigned'}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border border-warning/40 bg-warning-soft px-1.5 py-0.2 font-mono text-[9px] font-medium text-warning">
                Chưa gán
              </span>
            {:else if node.kind === 'reference'}
              <span class="inline-flex shrink-0 items-center rounded-[4px] border border-line bg-bg px-1.5 py-0.2 font-mono text-[9px] text-muted">
                Tham khảo
              </span>
            {:else}
              <span class="inline-flex shrink-0 items-center gap-0.5 rounded-[4px] border border-line bg-bg px-1.5 py-0.2 font-mono text-[9px] text-muted">
                <Layers size={9} aria-hidden="true" /> Trạng thái
              </span>
            {/if}

            {#if node.frame.stateLabel?.trim()}
              <span class="truncate font-mono text-[9.5px] font-medium text-fg">
                {node.frame.stateLabel}
              </span>
            {:else if node.kind !== 'reference'}
              <span class="truncate text-[9.5px] text-muted italic">Chưa có trạng thái</span>
            {/if}

            {#if protoCount > 0}
              <span class="ml-auto inline-flex shrink-0 items-center gap-0.5 font-mono text-[9px] text-muted" title={`Có ${protoCount} liên kết Prototype từ Figma`}>
                <Zap size={9} aria-hidden="true" />{protoCount}
              </span>
            {/if}
          </div>

          <p class="font-prose truncate text-[12px] font-semibold text-fg-strong" title={node.title}>
            {node.title}
          </p>

          {#if (node.kind === 'component' || node.kind === 'shared') && node.frame.displayCondition?.trim()}
            <p class="truncate text-[10px] text-fg" title={`Hiển thị khi: ${node.frame.displayCondition}`}>
              Khi: {node.frame.displayCondition}
            </p>
          {:else if node.frame.notes?.trim()}
            <p class="truncate text-[10px] text-muted" title={node.frame.notes}>
              {node.frame.notes}
            </p>
          {:else}
            <p class="truncate font-mono text-[9.5px] text-muted" title={node.subtitle}>
              {node.subtitle}
            </p>
          {/if}
        </div>
      </div>
    {/snippet}
  {/if}
</div>

<style>
  .frame-graph-canvas {
    background-color: var(--bg);
    background-image: radial-gradient(color-mix(in srgb, var(--line) 55%, transparent) 1px, transparent 1px);
    background-size: 24px 24px;
  }
</style>
