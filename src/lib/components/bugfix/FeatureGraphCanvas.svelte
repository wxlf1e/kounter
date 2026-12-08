<script lang="ts">
  import {
    Activity,
    ArrowRight,
    BarChart3,
    ChevronDown,
    Crown,
    ExternalLink,
    FileCode2,
    GitFork,
    Layers,
    Maximize2,
    MessageSquare,
    Network,
    RefreshCw,
    Route as RouteIcon,
    Search,
    SlidersHorizontal,
    Waypoints,
    X,
    ZoomIn,
    ZoomOut,
  } from '@lucide/svelte';
  import { onDestroy, tick } from 'svelte';
  import { api } from '../../api';
  import {
    computeClusterLayout,
    computeDirectionalBlastRadius,
    computeLayeredLayout,
    findShortestTracePath,
    formatTracePromptForChat,
    type CodeGraphLayoutMode,
    type TracePathResult,
  } from '../../codeGraphLayout';
  import { tasks } from '../../stores/tasks.svelte';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type {
    BugItem,
    CodeGraphSearchHit,
    CodeGraphSearchResponse,
    FeatureGraphPayload,
    GraphEdge,
    GraphNode,
  } from '../../types';
  import { cx, normalize } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';
  import CodeMapExplorer from './CodeMapExplorer.svelte';
  import ComponentInspectorCard from './ComponentInspectorCard.svelte';

  interface Props {
    taskId: string;
    repoPath: string;
    graph: FeatureGraphPayload | null;
    bugs: BugItem[];
    focusBugId?: string;
    rebuilding?: boolean;
    onRebuild: () => void;
    onSelectBug?: (bugId: string) => void;
  }

  let {
    taskId,
    repoPath,
    graph,
    bugs,
    focusBugId = $bindable(''),
    rebuilding = false,
    onRebuild,
    onSelectBug,
  }: Props = $props();

  const KIND_META: Record<string, { label: string; col: number; badgeClass: string }> = {
    route: { label: 'Route', col: 0, badgeClass: 'border-accent/50 bg-accent-soft text-fg-strong' },
    bug: { label: 'Bug', col: 0, badgeClass: 'border-danger/60 bg-danger-soft text-danger' },
    component: { label: 'Component', col: 1, badgeClass: 'border-info/50 bg-info-soft text-info' },
    store: { label: 'Store', col: 2, badgeClass: 'border-warning/55 bg-warning-soft text-warning' },
    service: { label: 'Service / API', col: 3, badgeClass: 'border-success/50 bg-success-soft text-success' },
    model: { label: 'Model', col: 4, badgeClass: 'border-line bg-surface-2 text-muted' },
    i18n: { label: 'i18n', col: 4, badgeClass: 'border-line-strong bg-surface-2 text-fg' },
  };

  const COLUMN_TITLES = [
    'Routes & Bugs',
    'Components & UI',
    'State Stores',
    'Services · API · Guards',
    'Models & i18n',
  ];

  const ALL_KINDS = ['route', 'component', 'store', 'service', 'model', 'i18n', 'bug'];

  const HULL_PALETTES = [
    'border-info/35 bg-info-soft/20',
    'border-success/35 bg-success-soft/20',
    'border-warning/35 bg-warning-soft/20',
    'border-accent/40 bg-accent-soft/20',
    'border-line-strong/60 bg-surface/50',
    'border-danger/40 bg-danger-soft/20',
  ];

  let viewTab = $state<'explorer' | 'canvas'>('explorer');
  let advancedOpen = $state(false);
  let advancedMenuEl = $state<HTMLDivElement | null>(null);

  let layoutMode = $state<CodeGraphLayoutMode>('layered');
  let searchQuery = $state('');
  let searchHits = $state<CodeGraphSearchHit[]>([]);
  let searchTotal = $state(0);
  let searching = $state(false);
  let selectedHit = $state<CodeGraphSearchHit | null>(null);
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  let searchSeq = 0;

  let hiddenKinds = $state<string[]>([]);
  let showInferred = $state(true);
  let spotlightBridges = $state(false);
  let traceDepth = $state<1 | 2 | 3>(2);
  let reportOpen = $state(false);

  // Interactive Shortest-Path Trace A -> B
  let tracePicking = $state(false);
  let traceFromId = $state<string | null>(null);
  let traceToId = $state<string | null>(null);

  let selectedNodeId = $state<string | null>(null);
  let hoveredNodeId = $state<string | null>(null);

  // Pan & Zoom state
  let zoom = $state(0.92);
  let panX = $state(20);
  let panY = $state(16);
  let panning = $state(false);
  let panStart = { x: 0, y: 0, ox: 0, oy: 0 };
  let canvasEl = $state<HTMLDivElement | null>(null);

  const focusedBug = $derived(focusBugId ? bugs.find((b) => b.id === focusBugId) ?? null : null);
  const directMatchIds = $derived(new Set<string>(focusedBug?.matchedNodeIds ?? []));
  const blastRadiusIds = $derived(new Set<string>(focusedBug?.blastRadiusNodeIds ?? []));

  const bugFilterOptions = $derived<SelectOption[]>([
    { value: '', label: 'Toàn bộ Bản đồ Feature' },
    ...bugs.map((b) => ({
      value: b.id,
      label: `${b.id}: ${b.title.slice(0, 32)}`,
      hint: b.status,
    })),
  ]);

  const visibleNodes = $derived.by(() => {
    const all = graph?.nodes ?? [];
    const q = normalize(searchQuery.trim());
    const hitNodeIds = new Set(
      searchHits.map((h) => h.primaryNodeId).filter((id): id is string => Boolean(id)),
    );
    return all.filter((n) => {
      if (hiddenKinds.includes(n.kind)) return false;
      if (q) {
        if (hitNodeIds.has(n.id)) return true;
        const hay = normalize(
          [
            n.label,
            n.relPath,
            n.selector ?? '',
            n.summary,
            n.communityLabel ?? '',
            ...n.classNames,
            ...n.symbols.map((s) => s.name),
          ].join(' '),
        );
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  const visibleNodeIdSet = $derived(new Set(visibleNodes.map((n) => n.id)));

  const visibleEdges = $derived.by(() => {
    const all = graph?.edges ?? [];
    return all.filter((e) => {
      if (!visibleNodeIdSet.has(e.from) || !visibleNodeIdSet.has(e.to)) return false;
      if (!showInferred && e.confidence === 'INFERRED') return false;
      return true;
    });
  });

  const priorityNodeIds = $derived.by(() => {
    const set = new Set<string>();
    for (const id of directMatchIds) set.add(id);
    for (const id of blastRadiusIds) set.add(id);
    if (focusedBug) set.add(`bug:${focusedBug.id}`);
    return set;
  });

  const layout = $derived.by(() => {
    if (layoutMode === 'cluster') {
      return computeClusterLayout(visibleNodes, graph?.communities ?? []);
    }
    return computeLayeredLayout(visibleNodes, visibleEdges, priorityNodeIds);
  });

  const selectedNode = $derived(
    selectedNodeId ? (graph?.nodes ?? []).find((n) => n.id === selectedNodeId) ?? null : null,
  );

  // Active shortest-path trace result
  const traceResult = $derived<TracePathResult | null>(
    traceFromId && traceToId ? findShortestTracePath(visibleNodes, visibleEdges, traceFromId, traceToId) : null,
  );
  const traceNodeSet = $derived(new Set<string>(traceResult?.nodeIds ?? []));
  const traceEdgeSet = $derived(new Set<string>(traceResult?.edgeIds ?? []));

  // Active multi-hop directional blast radius from selected (or hovered) node
  const activeFocusRoot = $derived(selectedNodeId ?? hoveredNodeId);
  const blast = $derived(
    !traceResult && activeFocusRoot
      ? computeDirectionalBlastRadius(visibleNodes, visibleEdges, activeFocusRoot, traceDepth)
      : null,
  );

  const selectedNeighbors = $derived.by(() => {
    if (!selectedNodeId) {
      return {
        incoming: [] as { edge: GraphEdge; node: GraphNode }[],
        outgoing: [] as { edge: GraphEdge; node: GraphNode }[],
      };
    }
    const nodeMap = new Map((graph?.nodes ?? []).map((n) => [n.id, n]));
    const incoming: { edge: GraphEdge; node: GraphNode }[] = [];
    const outgoing: { edge: GraphEdge; node: GraphNode }[] = [];
    for (const e of graph?.edges ?? []) {
      if (e.from === selectedNodeId) {
        const target = nodeMap.get(e.to);
        if (target) outgoing.push({ edge: e, node: target });
      } else if (e.to === selectedNodeId) {
        const src = nodeMap.get(e.from);
        if (src) incoming.push({ edge: e, node: src });
      }
    }
    return { incoming, outgoing };
  });

  const reportStats = $derived(graph?.report ?? null);
  const bridgeEdges = $derived((graph?.edges ?? []).filter((e) => e.isBridge));
  const godNodesList = $derived(
    (reportStats?.godNodes ?? [])
      .map((id) => (graph?.nodes ?? []).find((n) => n.id === id))
      .filter((n): n is GraphNode => Boolean(n)),
  );

  function toggleKind(kind: string): void {
    if (hiddenKinds.includes(kind)) {
      hiddenKinds = hiddenKinds.filter((k) => k !== kind);
    } else {
      hiddenKinds = [...hiddenKinds, kind];
    }
  }

  function fitCanvas(): void {
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const scaleX = (rect.width - 36) / Math.max(layout.width, 1);
    const scaleY = (rect.height - 36) / Math.max(layout.height, 1);
    zoom = Number(Math.max(0.35, Math.min(1.08, Math.min(scaleX, scaleY))).toFixed(2));
    panX = 16;
    panY = 14;
  }

  function focusNodeCenter(nodeId: string): void {
    selectedNodeId = nodeId;
    const pos = layout.byId.get(nodeId);
    if (!pos || !canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    panX = Math.round(rect.width / 2 - (pos.x + pos.w / 2) * zoom);
    panY = Math.round(rect.height / 2 - (pos.y + pos.h / 2) * zoom);
  }

  function clearTrace(): void {
    tracePicking = false;
    traceFromId = null;
    traceToId = null;
  }

  function handleNodeClick(node: GraphNode): void {
    if (tracePicking) {
      if (!traceFromId) {
        traceFromId = node.id;
        selectedNodeId = node.id;
        toasts.show(`Điểm đầu: ${node.label} — bấm chọn node đích để tìm tuyến trace.`);
      } else if (traceFromId === node.id) {
        clearTrace();
      } else {
        traceToId = node.id;
        tracePicking = false;
        selectedNodeId = node.id;
        const found = findShortestTracePath(visibleNodes, visibleEdges, traceFromId, node.id);
        if (!found) {
          toasts.error(`Không tìm thấy đường liên kết giữa ${traceFromId} và ${node.label}.`);
        }
      }
      return;
    }
    selectedNodeId = selectedNodeId === node.id ? null : node.id;
  }

  function traceFromRouteTo(targetId: string): void {
    const routes = visibleNodes.filter((n) => n.kind === 'route');
    for (const r of routes) {
      const p = findShortestTracePath(visibleNodes, visibleEdges, r.id, targetId);
      if (p) {
        tracePicking = false;
        traceFromId = r.id;
        traceToId = targetId;
        return;
      }
    }
    toasts.show('Không có Route nào kết nối tới node này trong phạm vi hiện tại.');
  }

  function traceFromNodeToApi(sourceId: string): void {
    const targets = visibleNodes.filter(
      (n) => n.id !== sourceId && (n.kind === 'service' || n.symbols.some((s) => s.kind === 'endpoint')),
    );
    let best: TracePathResult | null = null;
    for (const t of targets) {
      const p = findShortestTracePath(visibleNodes, visibleEdges, sourceId, t.id);
      if (p && (!best || p.hops.length < best.hops.length)) {
        best = p;
      }
    }
    if (best) {
      tracePicking = false;
      traceFromId = best.fromId;
      traceToId = best.toId;
    } else {
      toasts.show('Không tìm thấy Service/API nào nằm xuôi dòng từ node này.');
    }
  }

  function onPointerDown(e: PointerEvent): void {
    if ((e.target as HTMLElement)?.closest('[data-graph-node],[data-graph-overlay]')) return;
    panning = true;
    panStart = { x: e.clientX, y: e.clientY, ox: panX, oy: panY };
  }

  function onPointerMove(e: PointerEvent): void {
    if (!panning) return;
    panX = panStart.ox + (e.clientX - panStart.x);
    panY = panStart.oy + (e.clientY - panStart.y);
  }

  function onPointerUp(): void {
    panning = false;
  }

  function onWheel(e: WheelEvent): void {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const delta = e.deltaY > 0 ? -0.08 : 0.08;
      zoom = Number(Math.max(0.35, Math.min(1.8, zoom + delta)).toFixed(2));
    } else {
      e.preventDefault();
      panX -= e.deltaX;
      panY -= e.deltaY;
    }
  }

  function edgeGeometry(e: GraphEdge): { d: string; mx: number; my: number } | null {
    const src = layout.byId.get(e.from);
    const dst = layout.byId.get(e.to);
    if (!src || !dst) return null;

    if (layout.mode === 'cluster') {
      const sx = src.x + src.w / 2;
      const sy = src.y + src.h / 2;
      const tx = dst.x + dst.w / 2;
      const ty = dst.y + dst.h / 2;
      const dx = tx - sx;
      const dy = ty - sy;
      let x1 = sx;
      let y1 = sy;
      let x2 = tx;
      let y2 = ty;
      if (Math.abs(dx) >= Math.abs(dy)) {
        x1 = dx >= 0 ? src.x + src.w : src.x;
        x2 = dx >= 0 ? dst.x : dst.x + dst.w;
      } else {
        y1 = dy >= 0 ? src.y + src.h : src.y;
        y2 = dy >= 0 ? dst.y : dst.y + dst.h;
      }
      const cx1 = (x1 + x2) / 2;
      const cy1 = y1;
      const cx2 = (x1 + x2) / 2;
      const cy2 = y2;
      return {
        d: `M ${x1} ${y1} C ${cx1} ${cy1}, ${cx2} ${cy2}, ${x2} ${y2}`,
        mx: (x1 + x2) / 2,
        my: (y1 + y2) / 2,
      };
    }

    let x1: number;
    let y1: number;
    let x2: number;
    let y2: number;
    if (src.col < dst.col) {
      x1 = src.x + src.w;
      y1 = src.y + src.h / 2;
      x2 = dst.x;
      y2 = dst.y + dst.h / 2;
      const dx = Math.max(42, Math.abs(x2 - x1) * 0.44);
      return {
        d: `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`,
        mx: (x1 + x2) / 2,
        my: (y1 + y2) / 2,
      };
    }
    if (src.col > dst.col) {
      x1 = src.x;
      y1 = src.y + src.h / 2;
      x2 = dst.x + dst.w;
      y2 = dst.y + dst.h / 2;
      const dx = Math.max(42, Math.abs(x2 - x1) * 0.44);
      return {
        d: `M ${x1} ${y1} C ${x1 - dx} ${y1}, ${x2 + dx} ${y2}, ${x2} ${y2}`,
        mx: (x1 + x2) / 2,
        my: (y1 + y2) / 2,
      };
    }
    x1 = src.x + src.w;
    y1 = src.y + src.h / 2;
    x2 = dst.x + dst.w;
    y2 = dst.y + dst.h / 2;
    const bulge = 36;
    return {
      d: `M ${x1} ${y1} C ${x1 + bulge} ${y1}, ${x2 + bulge} ${y2}, ${x2} ${y2}`,
      mx: x1 + bulge * 0.78,
      my: (y1 + y2) / 2,
    };
  }

  function edgeVisualState(e: GraphEdge): 'trace' | 'upstream' | 'downstream' | 'bridge' | 'dim' | 'normal' {
    if (traceResult) {
      return traceEdgeSet.has(e.id) ? 'trace' : 'dim';
    }
    if (spotlightBridges) {
      return e.isBridge ? 'bridge' : 'dim';
    }
    if (blast) {
      if (blast.downstreamEdgeIds.has(e.id)) return 'downstream';
      if (blast.upstreamEdgeIds.has(e.id)) return 'upstream';
      return 'dim';
    }
    if (focusedBug) {
      const fHit = directMatchIds.has(e.from) || blastRadiusIds.has(e.from) || e.from === `bug:${focusedBug.id}`;
      const tHit = directMatchIds.has(e.to) || blastRadiusIds.has(e.to) || e.to === `bug:${focusedBug.id}`;
      return fHit && tHit ? 'downstream' : 'dim';
    }
    return e.isBridge ? 'bridge' : 'normal';
  }

  function isNodeDimmed(node: GraphNode): boolean {
    if (traceResult) return !traceNodeSet.has(node.id);
    if (spotlightBridges) {
      return !bridgeEdges.some((e) => e.from === node.id || e.to === node.id);
    }
    if (blast) {
      return (
        node.id !== blast.rootId &&
        !blast.upstreamNodeIds.has(node.id) &&
        !blast.downstreamNodeIds.has(node.id)
      );
    }
    if (focusedBug) {
      return !directMatchIds.has(node.id) && !blastRadiusIds.has(node.id) && node.id !== `bug:${focusedBug.id}`;
    }
    return false;
  }

  function nodeKindLabel(kind: string): string {
    return KIND_META[kind]?.label ?? kind;
  }

  function nodeKindBadgeClass(kind: string): string {
    return KIND_META[kind]?.badgeClass ?? 'border-line bg-surface text-muted';
  }

  function edgeShortLabel(e: GraphEdge): string {
    if (e.symbol) return e.symbol;
    if (e.label && e.label !== 'import' && e.label !== 'inject') return e.label;
    return e.kind;
  }

  function sendTraceToChat(): void {
    if (!traceResult) return;
    ui.sendToAgentChat({
      contextLabel: `Trace · ${traceResult.hops.length} bước`,
      sourceTab: 'bugfix',
      mode: 'plan',
      directChat: true,
      prompt: formatTracePromptForChat(traceResult, graph),
    });
  }

  function askChatAboutNode(node: GraphNode): void {
    const lines: string[] = [
      `Mình đang xem node "${node.label}" (${nodeKindLabel(node.kind)}${node.communityLabel ? `, cụm: ${node.communityLabel}` : ''}${node.isGodNode ? ', God Node trung tâm' : ''}) trên Bản đồ Code:`,
    ];
    if (node.relPath) lines.push(`- File: @${node.relPath}`);
    if (node.selector) lines.push(`- Selector: <${node.selector}>`);
    if (node.aiNote) lines.push(`- Tóm tắt AI Vault: ${node.aiNote}`);
    else if (node.summary) lines.push(`- Mô tả: ${node.summary}`);
    if ((node.symbols ?? []).length > 0) {
      lines.push(`- Symbols chính: ${node.symbols.slice(0, 10).map((s) => `${s.name} (L${s.line})`).join(', ')}`);
    }
    const inLabels = selectedNeighbors.incoming.slice(0, 8).map((x) => `${x.node.label} [${x.edge.kind}${x.edge.symbol ? `: ${x.edge.symbol}` : ''}]`);
    const outLabels = selectedNeighbors.outgoing.slice(0, 8).map((x) => `${x.node.label} [${x.edge.kind}${x.edge.symbol ? `: ${x.edge.symbol}` : ''}]`);
    if (inLabels.length > 0) lines.push(`- Upstream (được gọi bởi): ${inLabels.join(', ')}`);
    if (outLabels.length > 0) lines.push(`- Downstream (gọi / sửa đổi): ${outLabels.join(', ')}`);
    lines.push('', 'Hãy phân tích luồng chạy, vùng ảnh hưởng (blast radius) và các rủi ro cần chú ý khi sửa node này.');
    ui.sendToAgentChat({
      contextLabel: `Graph · ${node.label}`,
      sourceTab: 'bugfix',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

  async function openRepoFile(relPath: string): Promise<void> {
    if (!repoPath || !relPath) return;
    const abs = `${repoPath.replace(/\/$/, '')}/${relPath.replace(/^\//, '')}`;
    await tasks.openPath(abs, true);
  }

  function onMinimapClick(e: MouseEvent): void {
    if (!canvasEl) return;
    const target = e.currentTarget as SVGSVGElement;
    const mRect = target.getBoundingClientRect();
    const gx = ((e.clientX - mRect.left) / mRect.width) * layout.width;
    const gy = ((e.clientY - mRect.top) / mRect.height) * layout.height;
    const cRect = canvasEl.getBoundingClientRect();
    panX = Math.round(cRect.width / 2 - gx * zoom);
    panY = Math.round(cRect.height / 2 - gy * zoom);
  }

  async function runBackendSearch(qRaw: string): Promise<void> {
    const clean = qRaw.trim();
    if (!clean) {
      searchSeq += 1;
      searchHits = [];
      searchTotal = 0;
      searching = false;
      return;
    }
    const seq = ++searchSeq;
    searching = true;
    try {
      const res = await api<CodeGraphSearchResponse>(
        `/api/tasks/${encodeURIComponent(taskId)}/bugfix/graph/search`,
        { method: 'POST', body: { query: clean, limit: 28 } },
      );
      if (seq !== searchSeq) return;
      searchHits = res.hits ?? [];
      searchTotal = res.total ?? searchHits.length;
      if (searchHits.length > 0 && (!selectedHit || !searchHits.some((h) => h.id === selectedHit?.id))) {
        selectedHit = searchHits[0];
        selectedNodeId = searchHits[0].primaryNodeId ?? null;
      }
    } catch {
      if (seq === searchSeq) {
        searchHits = [];
        searchTotal = 0;
      }
    } finally {
      if (seq === searchSeq) searching = false;
    }
  }

  $effect(() => {
    const q = searchQuery;
    const _tid = taskId;
    const _built = graph?.builtAt;
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
    }
    if (!q.trim()) {
      searchSeq += 1;
      searchHits = [];
      searchTotal = 0;
      searching = false;
      return;
    }
    searchTimer = setTimeout(() => {
      searchTimer = null;
      void runBackendSearch(q);
    }, 140);
  });

  onDestroy(() => {
    if (searchTimer) clearTimeout(searchTimer);
  });

  function clearSearch(): void {
    searchQuery = '';
    selectedHit = null;
    searchHits = [];
    searchTotal = 0;
  }

  function handleWindowClick(e: MouseEvent): void {
    if (!advancedOpen || !advancedMenuEl) return;
    if (!advancedMenuEl.contains(e.target as Node)) {
      advancedOpen = false;
    }
  }

  function handleWindowKey(e: KeyboardEvent): void {
    if (advancedOpen && e.key === 'Escape') {
      advancedOpen = false;
    }
  }

  async function switchToCanvasFocus(nodeId?: string | null): Promise<void> {
    viewTab = 'canvas';
    advancedOpen = false;
    await tick();
    if (nodeId) {
      focusNodeCenter(nodeId);
    } else {
      fitCanvas();
    }
  }
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleWindowKey} />

<div class="flex h-full min-h-0 w-full flex-col overflow-hidden bg-bg">
  <!-- Clean Top Controls Bar: Search Input + View Switch (Tìm & Luồng | Bản đồ) + Nâng cao ▾ + Quét lại -->
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-surface px-3 py-2">
    <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
      <!-- Primary Search Input -->
      <div class="relative flex min-w-[200px] max-w-[480px] flex-1 items-center">
        <Search size={13} class="pointer-events-none absolute left-2.5 text-muted" aria-hidden="true" />
        <input
          type="text"
          bind:value={searchQuery}
          placeholder="Gõ chữ thấy trên UI, tên màn hình, hàm hoặc API… (không dấu ok)"
          aria-label="Tìm nhanh chữ trên giao diện, hàm hoặc thành phần"
          class="h-7 w-full rounded-[5px] border border-line bg-bg pr-7 pl-7.5 text-[11.5px] text-fg-strong placeholder:text-muted/70 focus:border-line-strong"
        />
        {#if searchQuery}
          <button
            type="button"
            onclick={clearSearch}
            aria-label="Xóa từ khóa tìm kiếm"
            class="absolute right-1.5 flex size-5 items-center justify-center rounded text-muted hover:text-fg-strong"
          >
            <X size={12} />
          </button>
        {/if}
      </div>

      <!-- 2-Mode View Switcher: Tìm & Luồng (default) | Bản đồ -->
      <div class="inline-flex shrink-0 rounded-[5px] border border-line bg-bg p-0.5 font-mono text-[10.5px]">
        <button
          type="button"
          onclick={() => (viewTab = 'explorer')}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[3px] px-2.5 transition-colors',
            viewTab === 'explorer' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <Search size={11} aria-hidden="true" />
          Tìm &amp; Luồng
        </button>
        <button
          type="button"
          onclick={() => void switchToCanvasFocus(selectedNodeId)}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[3px] px-2.5 transition-colors',
            viewTab === 'canvas' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <Network size={11} aria-hidden="true" />
          Bản đồ
        </button>
      </div>

      {#if bugs.length > 0}
        <div class="w-[170px] max-w-full shrink-0">
          <Select
            inputSize="xs"
            class="w-full"
            ariaLabel="Lọc theo Bug"
            options={bugFilterOptions}
            bind:value={focusBugId}
          />
        </div>
      {/if}
    </div>

    <div class="flex shrink-0 items-center gap-1.5">
      <!-- Popover Menu for Graphify Power Options -->
      <div bind:this={advancedMenuEl} class="relative">
        <button
          type="button"
          onclick={() => (advancedOpen = !advancedOpen)}
          aria-expanded={advancedOpen}
          aria-label="Tùy chọn nâng cao Bản đồ Code"
          class={cx(
            'inline-flex h-7 items-center gap-1 rounded-[5px] border px-2.5 font-mono text-[11px] transition-colors',
            advancedOpen
              ? 'border-line-strong bg-surface-2 text-fg-strong'
              : 'border-line bg-bg text-fg hover:border-line-strong hover:bg-surface-2',
          )}
        >
          <SlidersHorizontal size={11.5} aria-hidden="true" />
          <span>Nâng cao</span>
          <ChevronDown size={11} aria-hidden="true" class="text-muted" />
        </button>

        {#if advancedOpen}
          <div class="animate-pop-in absolute top-8.5 right-0 z-50 flex w-[280px] flex-col gap-3 rounded-[8px] border border-line-strong bg-surface p-3 shadow-(--shadow-pop)">
            <div class="flex flex-col gap-1.5">
              <span class="font-mono text-[10px] text-muted uppercase">Bố cục bản đồ</span>
              <div class="grid grid-cols-2 gap-1 rounded-[5px] border border-line bg-bg p-0.5 font-mono text-[10.5px]">
                <button
                  type="button"
                  onclick={() => {
                    layoutMode = 'layered';
                    void switchToCanvasFocus(selectedNodeId);
                  }}
                  class={cx(
                    'inline-flex h-6 items-center justify-center gap-1 rounded-[3px] transition-colors',
                    layoutMode === 'layered' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                  )}
                >
                  <Layers size={11} aria-hidden="true" /> Phân tầng
                </button>
                <button
                  type="button"
                  onclick={() => {
                    layoutMode = 'cluster';
                    void switchToCanvasFocus(selectedNodeId);
                  }}
                  class={cx(
                    'inline-flex h-6 items-center justify-center gap-1 rounded-[3px] transition-colors',
                    layoutMode === 'cluster' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                  )}
                >
                  <Waypoints size={11} aria-hidden="true" /> Cụm
                </button>
              </div>
            </div>

            <div class="flex items-center justify-between gap-2">
              <span class="font-mono text-[10.5px] text-muted">Độ sâu truy vết</span>
              <div class="inline-flex rounded-[5px] border border-line bg-bg p-0.5 font-mono text-[10.5px]" role="group" aria-label="Độ sâu truy vết Upstream/Downstream">
                {#each [1, 2, 3] as d (d)}
                  <button
                    type="button"
                    onclick={() => (traceDepth = d as 1 | 2 | 3)}
                    class={cx(
                      'rounded-[3px] px-2 py-0.5 transition-colors',
                      traceDepth === d ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
                    )}
                  >
                    {d}h
                  </button>
                {/each}
              </div>
            </div>

            <div class="flex flex-col gap-1 border-t border-line/70 pt-2 text-[11.5px]">
              <button
                type="button"
                onclick={() => {
                  if (tracePicking || traceResult) {
                    clearTrace();
                  } else {
                    tracePicking = true;
                    traceFromId = selectedNodeId;
                    traceToId = null;
                    spotlightBridges = false;
                    void switchToCanvasFocus(selectedNodeId);
                    toasts.show(
                      selectedNodeId
                        ? 'Đã chọn điểm đầu — hãy click node đích trên bản đồ.'
                        : 'Chế độ Trace A → B: click chọn node nguồn, rồi node đích.',
                    );
                  }
                  advancedOpen = false;
                }}
                class={cx(
                  'flex items-center justify-between rounded-[5px] px-2 py-1.5 text-left transition-colors hover:bg-surface-2',
                  (tracePicking || traceResult) && 'bg-warning-soft/50 text-fg-strong',
                )}
              >
                <span class="flex items-center gap-2"><RouteIcon size={12.5} /> Trace từ A → B</span>
                <span class="font-mono text-[10px] text-muted">{traceResult ? `${traceResult.hops.length} bước` : 'Mở'}</span>
              </button>

              {#if bridgeEdges.length > 0}
                <button
                  type="button"
                  onclick={() => {
                    spotlightBridges = !spotlightBridges;
                    if (spotlightBridges) clearTrace();
                    void switchToCanvasFocus(selectedNodeId);
                  }}
                  class={cx(
                    'flex items-center justify-between rounded-[5px] px-2 py-1.5 text-left transition-colors hover:bg-surface-2',
                    spotlightBridges && 'bg-danger-soft/50 text-danger',
                  )}
                >
                  <span class="flex items-center gap-2"><GitFork size={12.5} /> Chỉ hiện Bridges</span>
                  <span class="font-mono text-[10px] text-muted">{bridgeEdges.length}</span>
                </button>
              {/if}

              <button
                type="button"
                onclick={() => (showInferred = !showInferred)}
                class="flex items-center justify-between rounded-[5px] px-2 py-1.5 text-left transition-colors hover:bg-surface-2"
              >
                <span>Cạnh suy luận (Inferred)</span>
                <span class="font-mono text-[10px] text-muted">{showInferred ? 'Bật' : 'Tắt'}</span>
              </button>

              <button
                type="button"
                onclick={() => {
                  reportOpen = !reportOpen;
                  void switchToCanvasFocus(selectedNodeId);
                }}
                class="flex items-center justify-between rounded-[5px] px-2 py-1.5 text-left transition-colors hover:bg-surface-2"
              >
                <span class="flex items-center gap-2"><BarChart3 size={12.5} /> Báo cáo Graphify</span>
                <span class="font-mono text-[10px] text-muted">{reportStats?.communities.length ?? 0} cụm</span>
              </button>
            </div>
          </div>
        {/if}
      </div>

      <Button
        size="xs"
        variant="outline"
        icon={RefreshCw}
        loading={rebuilding}
        onclick={onRebuild}
        title="Quét lại mã nguồn và i18n cho Bản đồ Code"
        aria-label="Quét lại bản đồ code"
      >
        Quét lại
      </Button>
    </div>
  </div>

  {#if viewTab === 'explorer'}
    <CodeMapExplorer
      {taskId}
      {graph}
      {searchQuery}
      {searchHits}
      {searchTotal}
      {searching}
      {selectedHit}
      {selectedNodeId}
      {rebuilding}
      onSelectHit={(hit) => {
        selectedHit = hit;
        selectedNodeId = hit.primaryNodeId ?? null;
      }}
      onSelectNode={(nid) => {
        selectedHit = null;
        selectedNodeId = nid;
      }}
      onFocusNode={(nid) => {
        selectedNodeId = nid;
      }}
      onQuickSearch={(q) => {
        searchQuery = q;
      }}
      onSwitchToCanvas={(nid) => void switchToCanvasFocus(nid)}
      {onRebuild}
    />
  {:else}
  <!-- Layer Filter Strip + Compact Zoom Controls (shown in Bản đồ tab) -->
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line/70 bg-bg px-3 py-1 font-mono text-[10px] text-muted">
    <div class="flex flex-wrap items-center gap-1">
      {#each ALL_KINDS as kind (kind)}
        {@const active = !hiddenKinds.includes(kind)}
        <button
          type="button"
          onclick={() => toggleKind(kind)}
          class={cx(
            'rounded-[3px] border px-1.5 py-0 transition-colors',
            active
              ? 'border-line-strong bg-surface text-fg-strong'
              : 'border-line/50 bg-bg text-muted/50 line-through hover:text-muted',
          )}
        >
          {nodeKindLabel(kind)}
        </button>
      {/each}
    </div>
    <div class="flex flex-wrap items-center gap-2.5">
      <span class="inline-flex items-center gap-1"><span class="inline-block h-0.5 w-3 bg-info"></span> Upstream</span>
      <span class="inline-flex items-center gap-1"><span class="inline-block h-0.5 w-3 bg-warning"></span> Downstream</span>
      <span class="inline-flex items-center gap-1"><span class="inline-block h-0.5 w-3 border-t border-dashed border-danger"></span> Bridge</span>
      <div class="flex items-center rounded-[4px] border border-line bg-surface">
        <button
          type="button"
          onclick={() => (zoom = Number(Math.max(0.35, zoom - 0.12).toFixed(2)))}
          title="Thu nhỏ"
          aria-label="Thu nhỏ bản đồ"
          class="flex h-5 w-5 items-center justify-center text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <ZoomOut size={11} />
        </button>
        <span class="min-w-[34px] text-center font-mono text-[9.5px] text-muted">{Math.round(zoom * 100)}%</span>
        <button
          type="button"
          onclick={() => (zoom = Number(Math.min(1.8, zoom + 0.12).toFixed(2)))}
          title="Phóng to"
          aria-label="Phóng to bản đồ"
          class="flex h-5 w-5 items-center justify-center text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <ZoomIn size={11} />
        </button>
        <button
          type="button"
          onclick={fitCanvas}
          title="Vừa màn hình"
          aria-label="Vừa màn hình"
          class="flex h-5 w-5 items-center justify-center border-l border-line text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <Maximize2 size={10} />
        </button>
      </div>
    </div>
  </div>

  <!-- Main Canvas + Inspector Split (container-responsive) -->
  <div class="flex min-h-0 flex-1 flex-col overflow-hidden @min-[860px]:flex-row">
    <!-- Interactive Pan/Zoom Graph Canvas -->
    <div
      bind:this={canvasEl}
      role="region"
      aria-label="Bản đồ tri thức mã nguồn Feature"
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointerleave={onPointerUp}
      onwheel={onWheel}
      style="background-image: radial-gradient(color-mix(in srgb, var(--line) 42%, transparent) 1px, transparent 1px); background-size: 20px 20px;"
      class={cx(
        'relative min-h-[260px] min-w-0 flex-1 overflow-hidden bg-bg select-none',
        panning ? 'cursor-grabbing' : 'cursor-grab',
      )}
    >
      {#if !graph || visibleNodes.length === 0}
        <div class="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
          <Network size={28} class="text-muted/60" />
          <div class="max-w-sm">
            <p class="text-[13px] font-medium text-fg-strong">Chưa có node nào hiển thị trên Bản đồ Code</p>
            <p class="mt-1 text-[12px] text-muted">
              Hãy chọn thư mục Feature ở thanh trên rồi bấm “Quét lại” để Kounter phân tích Routes, Components, Stores, Services, Call-sites và i18n.
            </p>
          </div>
          <Button size="sm" variant="primary" icon={RefreshCw} loading={rebuilding} onclick={onRebuild}>
            Quét Bản đồ Code
          </Button>
        </div>
      {:else}
        <div
          style={`transform: translate(${panX}px, ${panY}px) scale(${zoom}); transform-origin: 0 0; width: ${layout.width}px; height: ${layout.height}px;`}
          class="relative"
        >
          <!-- Layered Column Headers -->
          {#if layout.mode === 'layered'}
            {#each COLUMN_TITLES as title, colIdx (title)}
              {@const count = layout.columns[colIdx]?.length ?? 0}
              <div
                style={`left: ${28 + colIdx * (220 + 84)}px; top: 16px; width: 220px;`}
                class="absolute flex items-center justify-between border-b border-line pb-1.5 text-[11px] font-medium text-muted"
              >
                <span>{title}</span>
                <span class="font-mono text-[10px] opacity-75">{count}</span>
              </div>
            {/each}
          {:else}
            <!-- Cluster Constellation Hull Islands -->
            {#each layout.hulls as hull (hull.id)}
              <div
                style={`left: ${hull.x}px; top: ${hull.y}px; width: ${hull.w}px; height: ${hull.h}px;`}
                class={cx('pointer-events-none absolute rounded-xl border', HULL_PALETTES[hull.colorIdx % HULL_PALETTES.length])}
              >
                <div class="flex items-center justify-between border-b border-line/40 px-3 py-1.5 font-mono text-[10.5px]">
                  <span class="truncate font-semibold text-fg-strong">{hull.label}</span>
                  <span class="shrink-0 text-muted">{hull.count} nodes</span>
                </div>
              </div>
            {/each}
          {/if}

          <!-- Edges SVG Layer -->
          <svg
            width={layout.width}
            height={layout.height}
            class="pointer-events-none absolute inset-0 overflow-visible"
            aria-hidden="true"
          >
            <defs>
              <marker id="k-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
                <path d="M 0 1 L 7 4 L 0 7 z" fill="var(--line-strong)" />
              </marker>
              <marker id="k-arrow-warn" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
                <path d="M 0 1 L 7 4 L 0 7 z" fill="var(--warning)" />
              </marker>
              <marker id="k-arrow-info" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
                <path d="M 0 1 L 7 4 L 0 7 z" fill="var(--info)" />
              </marker>
              <marker id="k-arrow-danger" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
                <path d="M 0 1 L 7 4 L 0 7 z" fill="var(--danger)" />
              </marker>
            </defs>
            {#each visibleEdges as edge (edge.id)}
              {@const geom = edgeGeometry(edge)}
              {#if geom}
                {@const st = edgeVisualState(edge)}
                {@const strokeColor =
                  st === 'trace' || st === 'downstream'
                    ? 'var(--warning)'
                    : st === 'upstream'
                      ? 'var(--info)'
                      : st === 'bridge'
                        ? 'var(--danger)'
                        : 'var(--line-strong)'}
                {@const markerEnd =
                  st === 'trace' || st === 'downstream'
                    ? 'url(#k-arrow-warn)'
                    : st === 'upstream'
                      ? 'url(#k-arrow-info)'
                      : st === 'bridge'
                        ? 'url(#k-arrow-danger)'
                        : 'url(#k-arrow)'}
                {@const strokeW = st === 'trace' ? '2.4' : st === 'upstream' || st === 'downstream' ? '1.8' : st === 'bridge' ? '1.5' : '1.1'}
                {@const strokeOp = st === 'dim' ? '0.12' : st === 'normal' ? '0.45' : '0.96'}
                {@const isDashed = edge.confidence === 'INFERRED' || edge.kind === 'displays_text' || st === 'bridge'}
                <path
                  d={geom.d}
                  fill="none"
                  stroke={strokeColor}
                  stroke-width={strokeW}
                  stroke-opacity={strokeOp}
                  stroke-dasharray={st === 'trace' && !ui.reduceMotion ? '7 4' : isDashed ? '4 3' : undefined}
                  class={st === 'trace' && !ui.reduceMotion ? 'k-trace-flow' : undefined}
                  marker-end={markerEnd}
                />
                {#if st === 'trace' || st === 'upstream' || st === 'downstream' || (spotlightBridges && st === 'bridge')}
                  {@const lbl = edgeShortLabel(edge)}
                  <g transform={`translate(${geom.mx}, ${geom.my})`}>
                    <rect
                      x={-(Math.min(lbl.length, 22) * 3.2 + 6)}
                      y="-8"
                      width={Math.min(lbl.length, 22) * 6.4 + 12}
                      height="16"
                      rx="3"
                      fill="var(--bg)"
                      stroke={strokeColor}
                      stroke-width="0.8"
                    />
                    <text
                      text-anchor="middle"
                      dominant-baseline="central"
                      fill="var(--fg-strong)"
                      font-size="9"
                      font-family="var(--font-mono)"
                    >
                      {lbl.length > 22 ? `${lbl.slice(0, 21)}…` : lbl}
                    </text>
                  </g>
                {/if}
              {/if}
            {/each}
          </svg>

          <!-- Graph Nodes -->
          {#each layout.positioned as item (item.node.id)}
            {@const n = item.node}
            {@const isSel = selectedNodeId === n.id}
            {@const isTraceNode = traceNodeSet.has(n.id)}
            {@const isTraceStart = traceFromId === n.id}
            {@const isUp = Boolean(blast?.upstreamNodeIds.has(n.id))}
            {@const isDown = Boolean(blast?.downstreamNodeIds.has(n.id))}
            {@const isDirect = directMatchIds.has(n.id)}
            {@const dimmed = isNodeDimmed(n)}
            <button
              type="button"
              data-graph-node
              onmouseenter={() => (hoveredNodeId = n.id)}
              onmouseleave={() => {
                if (hoveredNodeId === n.id) hoveredNodeId = null;
              }}
              onclick={() => handleNodeClick(n)}
              style={`left: ${item.x}px; top: ${item.y}px; width: ${item.w}px; height: ${item.h}px;`}
              class={cx(
                'absolute flex flex-col justify-between rounded-[7px] border px-2.5 py-2 text-left transition-colors',
                isSel || isTraceStart
                  ? 'border-fg-strong bg-surface-2 ring-1 ring-fg-strong/45'
                  : isTraceNode || isDirect
                    ? 'border-warning bg-warning-soft/55'
                    : isDown
                      ? 'border-warning/70 bg-surface-2'
                      : isUp
                        ? 'border-info/70 bg-info-soft/35'
                        : n.isGodNode
                          ? 'border-line-strong bg-surface shadow-sm'
                          : 'border-line bg-surface hover:border-line-strong hover:bg-surface-2',
                dimmed && 'opacity-20',
              )}
            >
              <div class="flex items-center justify-between gap-1">
                <span class={cx('rounded-[3px] border px-1.5 py-0 text-[9.5px] font-medium leading-4', nodeKindBadgeClass(n.kind))}>
                  {nodeKindLabel(n.kind)}
                </span>
                <div class="flex items-center gap-1">
                  {#if n.isGodNode}
                    <span
                      title={`God Node trung tâm (degree ${n.degree ?? 0}, score ${n.godScore ?? 0})`}
                      class="inline-flex items-center gap-0.5 rounded-[3px] border border-warning/50 bg-warning-soft px-1 text-[9px] font-semibold text-warning"
                    >
                      <Crown size={8.5} aria-hidden="true" /> Hub
                    </span>
                  {/if}
                  {#if isUp}
                    <span class="rounded-[3px] bg-info-soft px-1 font-mono text-[8.5px] text-info">▲ Up</span>
                  {:else if isDown}
                    <span class="rounded-[3px] bg-warning-soft px-1 font-mono text-[8.5px] text-warning">▼ Dn</span>
                  {/if}
                  {#if n.gitTouched}
                    <span title="Đang sửa trong nhánh Git hiện tại" class="rounded-[3px] border border-warning/45 bg-warning-soft px-1 text-[8.5px] text-warning">Git</span>
                  {/if}
                  {#if n.aiNote}
                    <span title="Đã làm giàu bằng AI" class="rounded-[3px] bg-success-soft px-1 text-[8.5px] text-success">AI</span>
                  {/if}
                </div>
              </div>

              <div class="truncate text-[11.5px] font-medium text-fg-strong" title={n.label}>
                {n.label}
              </div>

              <div class="flex items-center justify-between gap-2 text-[9.5px] text-muted">
                <span class="truncate font-mono" title={n.relPath || n.communityLabel}>
                  {layout.mode === 'layered' && n.communityLabel ? `${n.communityLabel} · ` : ''}{n.relPath.split('/').pop() || n.id}
                </span>
                <span class="shrink-0 font-mono opacity-80">
                  {n.degree ?? 0} link
                </span>
              </div>
            </button>
          {/each}
        </div>

        <!-- Graphify Report Floating Drawer -->
        {#if reportOpen && reportStats}
          <div
            data-graph-overlay
            class="absolute top-3 left-3 z-20 flex max-h-[calc(100%-24px)] w-[330px] max-w-[calc(100%-24px)] flex-col overflow-hidden rounded-xl border border-line-strong bg-surface/98 shadow-xl"
          >
            <div class="flex items-center justify-between border-b border-line px-3 py-2">
              <span class="flex items-center gap-1.5 text-[12px] font-semibold text-fg-strong">
                <BarChart3 size={13} /> Báo cáo Graphify
              </span>
              <button
                type="button"
                onclick={() => (reportOpen = false)}
                aria-label="Đóng báo cáo Graph"
                class="flex size-5 items-center justify-center rounded text-muted hover:bg-surface-2 hover:text-fg-strong"
              >
                <X size={12} />
              </button>
            </div>
            <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3 text-[11px]">
              <div class="grid grid-cols-3 gap-1.5 font-mono text-[10px]">
                <div class="rounded border border-line bg-bg p-1.5 text-center">
                  <div class="text-[13px] font-semibold text-fg-strong">{reportStats.communities.length}</div>
                  <div class="text-muted">Cụm</div>
                </div>
                <div class="rounded border border-line bg-bg p-1.5 text-center">
                  <div class="text-[13px] font-semibold text-warning">{godNodesList.length}</div>
                  <div class="text-muted">God Nodes</div>
                </div>
                <div class="rounded border border-line bg-bg p-1.5 text-center">
                  <div class="text-[13px] font-semibold text-danger">{bridgeEdges.length}</div>
                  <div class="text-muted">Bridges</div>
                </div>
              </div>

              {#if godNodesList.length > 0}
                <div class="flex flex-col gap-1">
                  <span class="font-mono text-[10px] tracking-wider text-muted uppercase">Top God Nodes (Trung tâm rủi ro)</span>
                  {#each godNodesList as gn (gn.id)}
                    <button
                      type="button"
                      onclick={() => focusNodeCenter(gn.id)}
                      class="flex items-center justify-between gap-2 rounded border border-line/70 bg-bg px-2 py-1 text-left hover:border-line-strong hover:bg-surface-2"
                    >
                      <span class="flex min-w-0 items-center gap-1.5 truncate font-medium text-fg-strong">
                        <Crown size={11} class="shrink-0 text-warning" />
                        <span class="truncate">{gn.label}</span>
                      </span>
                      <span class="shrink-0 font-mono text-[10px] text-muted">{gn.degree} deg</span>
                    </button>
                  {/each}
                </div>
              {/if}

              {#if bridgeEdges.length > 0}
                <div class="flex flex-col gap-1">
                  <span class="font-mono text-[10px] tracking-wider text-muted uppercase">Cross-Cluster Bridges</span>
                  {#each bridgeEdges.slice(0, 10) as br (br.id)}
                    {@const fromN = (graph?.nodes ?? []).find((x) => x.id === br.from)}
                    {@const toN = (graph?.nodes ?? []).find((x) => x.id === br.to)}
                    <button
                      type="button"
                      onclick={() => {
                        traceFromId = br.from;
                        traceToId = br.to;
                        tracePicking = false;
                        focusNodeCenter(br.from);
                      }}
                      class="flex flex-col gap-0.5 rounded border border-danger/35 bg-danger-soft/30 px-2 py-1 text-left hover:border-danger/60"
                    >
                      <span class="truncate font-medium text-fg-strong">
                        {fromN?.label ?? br.from} → {toN?.label ?? br.to}
                      </span>
                      <span class="truncate font-mono text-[9.5px] text-muted">
                        {br.kind}{br.symbol ? `: ${br.symbol}` : ''}{br.line ? ` (L${br.line})` : ''}
                      </span>
                    </button>
                  {/each}
                </div>
              {/if}

              <div class="border-t border-line pt-2 font-mono text-[10px] text-muted">
                SHA-256 cache: {reportStats.cacheHits} hit / {reportStats.cacheMisses} parse mới · {graph.buildMs}ms
              </div>
            </div>
          </div>
        {/if}

        <!-- Floating Minimap / Radar (bottom-right) -->
        {#if layout.positioned.length > 3}
          <div
            data-graph-overlay
            class={cx(
              'absolute right-3 z-10 hidden overflow-hidden rounded-lg border border-line-strong bg-surface/92 p-1 shadow-md @min-[700px]:block',
              traceResult ? 'bottom-20' : 'bottom-3',
            )}
          >
            <svg
              width="148"
              height="88"
              viewBox={`0 0 ${layout.width} ${layout.height}`}
              role="button"
              tabindex="0"
              aria-label="Minimap bản đồ code — click để di chuyển nhanh"
              onclick={onMinimapClick}
              onkeydown={(e) => {
                if (e.key === 'Enter') fitCanvas();
              }}
              class="cursor-pointer"
            >
              {#each layout.hulls as hull (hull.id)}
                <rect
                  x={hull.x}
                  y={hull.y}
                  width={hull.w}
                  height={hull.h}
                  rx="24"
                  fill="var(--surface-2)"
                  stroke="var(--line)"
                  stroke-width="6"
                />
              {/each}
              {#each layout.positioned as item (item.node.id)}
                <rect
                  x={item.x}
                  y={item.y}
                  width={item.w}
                  height={item.h}
                  rx="12"
                  fill={selectedNodeId === item.node.id || traceNodeSet.has(item.node.id)
                    ? 'var(--warning)'
                    : item.node.isGodNode
                      ? 'var(--fg-strong)'
                      : 'var(--line-strong)'}
                />
              {/each}
            </svg>
          </div>
        {/if}

        <!-- Bottom Trace Stepper Rail (when Trace A -> B is active) -->
        {#if traceResult}
          <div
            data-graph-overlay
            class="absolute inset-x-3 bottom-3 z-20 flex flex-col gap-1.5 rounded-xl border border-warning/55 bg-surface/98 px-3 py-2 shadow-xl"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2 font-mono text-[11px] text-fg-strong">
                <Activity size={13} class="text-warning" />
                <span>
                  Chuỗi Trace ngắn nhất ({traceResult.hops.length} bước · {traceResult.directed ? 'Có hướng' : 'Hai chiều'})
                </span>
              </div>
              <div class="flex items-center gap-1.5">
                <Button size="xs" variant="primary" icon={MessageSquare} onclick={sendTraceToChat}>
                  Gửi tuyến Trace sang Chat
                </Button>
                <button
                  type="button"
                  onclick={clearTrace}
                  aria-label="Đóng tuyến Trace"
                  class="flex size-6 items-center justify-center rounded text-muted hover:bg-surface-2 hover:text-fg-strong"
                >
                  <X size={13} />
                </button>
              </div>
            </div>

            <div class="flex items-center gap-1.5 overflow-x-auto pb-0.5 font-mono text-[10.5px]">
              {#each traceResult.hops as hop, idx (hop.edge.id + ':' + idx)}
                {#if idx === 0}
                  <button
                    type="button"
                    onclick={() => {
                      focusNodeCenter(hop.fromNode.id);
                      if (hop.fromNode.relPath) ui.openCodeFile(hop.fromNode.relPath, hop.edge.line);
                    }}
                    title="Click mở đúng vị trí trong Code Workbench"
                    class="shrink-0 rounded border border-line-strong bg-bg px-2 py-0.5 text-fg-strong hover:bg-surface-2"
                  >
                    1. {hop.fromNode.label}{hop.edge.line ? `:L${hop.edge.line}` : ''}
                  </button>
                {/if}
                <span class="inline-flex shrink-0 items-center gap-1 text-[9.5px] text-warning">
                  <ArrowRight size={10} class={hop.reversed ? 'rotate-180' : ''} />
                  <span class="rounded bg-warning-soft px-1">{edgeShortLabel(hop.edge)}</span>
                </span>
                <button
                  type="button"
                  onclick={() => {
                    focusNodeCenter(hop.toNode.id);
                    if (hop.toNode.relPath) ui.openCodeFile(hop.toNode.relPath);
                  }}
                  title="Click mở trong Code Workbench"
                  class="shrink-0 rounded border border-line-strong bg-bg px-2 py-0.5 text-fg-strong hover:bg-surface-2"
                >
                  {idx + 2}. {hop.toNode.label}
                </button>
              {/each}
            </div>
          </div>
        {/if}
      {/if}
    </div>

    <!-- Right / Bottom Node Detail Inspector (Interactive UI Preview + Trace) -->
    {#if selectedNode}
      <aside class="flex max-h-[50%] w-full shrink-0 flex-col border-t border-line bg-surface @min-[860px]:max-h-none @min-[860px]:w-[400px] @min-[1200px]:w-[440px] @min-[860px]:border-t-0 @min-[860px]:border-l">
        <div class="flex items-start justify-between gap-2 border-b border-line px-3.5 py-2.5">
          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <span class={cx('rounded-[3px] border px-1.5 py-0 text-[10px] font-medium leading-4', nodeKindBadgeClass(selectedNode.kind))}>
                {nodeKindLabel(selectedNode.kind)}
              </span>
              {#if selectedNode.isGodNode}
                <Badge tone="warning">God Node · deg {selectedNode.degree ?? 0}</Badge>
              {/if}
              {#if selectedNode.communityLabel}
                <Badge tone="neutral">{selectedNode.communityLabel}</Badge>
              {/if}
              {#if selectedNode.gitTouched}
                <Badge tone="warning">Git</Badge>
              {/if}
            </div>
            <h3 class="mt-1 truncate text-[13.5px] font-semibold text-fg-strong" title={selectedNode.label}>
              {selectedNode.label}
            </h3>
            {#if selectedNode.relPath}
              <p class="mt-0.5 truncate font-mono text-[10.5px] text-muted" title={selectedNode.relPath}>
                {selectedNode.relPath}
              </p>
            {/if}
          </div>
          <button
            type="button"
            onclick={() => (selectedNodeId = null)}
            aria-label="Đóng bảng chi tiết node"
            class="flex size-6 shrink-0 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
          >
            <X size={14} />
          </button>
        </div>

        <div class="flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto px-3.5 py-3 text-[11.5px]">
          {#if selectedNode.kind === 'component'}
            <ComponentInspectorCard {taskId} node={selectedNode} />
          {/if}

          <!-- Quick Actions -->
          <div class="flex flex-wrap items-center gap-1.5">
            <Button
              size="xs"
              variant="outline"
              icon={MessageSquare}
              title={`Đưa ngữ cảnh node này sang ${ui.agentLabel} Chat`}
              onclick={() => askChatAboutNode(selectedNode)}
            >
              Hỏi AI
            </Button>
            {#if selectedNode.relPath}
              <Button size="xs" variant="primary" icon={FileCode2} onclick={() => ui.openCodeFile(selectedNode.relPath)}>
                Mở Code
              </Button>
              <Button size="xs" variant="outline" icon={ExternalLink} onclick={() => void openRepoFile(selectedNode.relPath)}>
                Ngoài
              </Button>
            {/if}
            {#if selectedNode.kind === 'bug' && onSelectBug}
              <Button size="xs" variant="primary" onclick={() => onSelectBug(selectedNode.id.replace(/^bug:/, ''))}>
                Mở thẻ Bug
              </Button>
            {/if}
          </div>

          <!-- 1-Click Deep Trace Shortcuts -->
          <div class="flex flex-wrap items-center gap-1.5 border-y border-line/70 py-2">
            <Button
              size="xs"
              variant="ghost"
              icon={RouteIcon}
              onclick={() => {
                tracePicking = true;
                traceFromId = selectedNode.id;
                traceToId = null;
                toasts.show(`Điểm đầu: ${selectedNode.label} — click chọn node đích trên bản đồ.`);
              }}
            >
              Trace từ đây → …
            </Button>
            <Button size="xs" variant="ghost" onclick={() => traceFromRouteTo(selectedNode.id)}>
              Route → Node
            </Button>
            <Button size="xs" variant="ghost" onclick={() => traceFromNodeToApi(selectedNode.id)}>
              Node → API
            </Button>
          </div>

          <!-- AI Semantic Note -->
          {#if selectedNode.aiNote}
            <div class="rounded-[5px] border border-success/40 bg-success-soft/60 p-2.5">
              <div class="flex items-center gap-1.5 text-[10.5px] font-medium text-success">
                <span>Tóm tắt nghiệp vụ</span>
              </div>
              <p class="mt-1 leading-relaxed text-fg">{selectedNode.aiNote}</p>
            </div>
          {/if}

          <!-- Structural Summary -->
          {#if selectedNode.summary || selectedNode.selector}
            <div class="flex flex-col gap-1">
              <span class="text-[11px] font-medium text-muted">Cấu trúc</span>
              {#if selectedNode.selector}
                <div class="font-mono text-[11px] text-fg-strong">selector: &lt;{selectedNode.selector}&gt;</div>
              {/if}
              {#if selectedNode.summary}
                <p class="leading-relaxed text-fg">{selectedNode.summary}</p>
              {/if}
            </div>
          {/if}

          <!-- Downstream Callees & Mutations (with exact line jump) -->
          {#if selectedNeighbors.outgoing.length > 0}
            <div class="flex flex-col gap-1">
              <span class="text-[11px] font-medium text-warning">Downstream — Gọi / Phụ thuộc ({selectedNeighbors.outgoing.length})</span>
              <div class="flex flex-col gap-1">
                {#each selectedNeighbors.outgoing as { edge, node } (edge.id)}
                  <div class="flex items-center justify-between gap-1.5 rounded-[4px] border border-line/70 bg-bg px-2 py-1 text-[11px]">
                    <button
                      type="button"
                      onclick={() => focusNodeCenter(node.id)}
                      class="flex min-w-0 flex-1 items-center gap-1.5 text-left hover:text-fg-strong"
                    >
                      <span class="truncate font-medium text-fg-strong">{node.label}</span>
                      {#if edge.isBridge}
                        <span class="shrink-0 rounded bg-danger-soft px-1 font-mono text-[9px] text-danger">bridge</span>
                      {/if}
                    </button>
                    <button
                      type="button"
                      onclick={() => {
                        if (selectedNode.relPath) ui.openCodeFile(selectedNode.relPath, edge.line);
                      }}
                      title={edge.line ? `Nhảy tới dòng ${edge.line}` : edge.kind}
                      class="shrink-0 font-mono text-[9.5px] text-muted hover:text-fg-strong"
                    >
                      {edgeShortLabel(edge)}{edge.line ? `:L${edge.line}` : ''}
                    </button>
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <!-- Upstream Callers (Backlinks) -->
          {#if selectedNeighbors.incoming.length > 0}
            <div class="flex flex-col gap-1">
              <span class="text-[11px] font-medium text-info">Upstream — Được gọi bởi ({selectedNeighbors.incoming.length})</span>
              <div class="flex flex-col gap-1">
                {#each selectedNeighbors.incoming as { edge, node } (edge.id)}
                  <div class="flex items-center justify-between gap-1.5 rounded-[4px] border border-line/70 bg-bg px-2 py-1 text-[11px]">
                    <button
                      type="button"
                      onclick={() => focusNodeCenter(node.id)}
                      class="min-w-0 flex-1 truncate text-left font-medium text-fg-strong hover:underline"
                    >
                      {node.label}
                    </button>
                    <button
                      type="button"
                      onclick={() => {
                        if (node.relPath) ui.openCodeFile(node.relPath, edge.line);
                      }}
                      title={edge.line ? `Mở caller tại dòng ${edge.line}` : edge.kind}
                      class="shrink-0 font-mono text-[9.5px] text-muted hover:text-fg-strong"
                    >
                      {edgeShortLabel(edge)}{edge.line ? `:L${edge.line}` : ''}
                    </button>
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <!-- Clickable Symbols (Signals / Events / Methods / HTTP Endpoints) -->
          {#if selectedNode.symbols.length > 0}
            <div class="flex flex-col gap-1">
              <span class="text-[11px] font-medium text-muted">Symbols · Events · API ({selectedNode.symbols.length})</span>
              <div class="flex max-h-48 flex-col gap-0.5 overflow-y-auto rounded-[5px] border border-line bg-bg p-1.5 font-mono text-[10.5px]">
                {#each selectedNode.symbols.slice(0, 32) as sym (`${sym.kind}:${sym.name}:${sym.line}`)}
                  <button
                    type="button"
                    onclick={() => ui.openCodeFile(sym.file, sym.line)}
                    title={`Nhảy tới ${sym.file}:${sym.line}`}
                    class="flex items-center justify-between gap-2 rounded px-1.5 py-0.5 text-left hover:bg-surface-2"
                  >
                    <span class="truncate text-fg-strong">
                      <span class="text-muted">{sym.kind}</span> {sym.name}
                    </span>
                    <span class="shrink-0 text-[9.5px] text-muted">L{sym.line}</span>
                  </button>
                {/each}
              </div>
            </div>
          {/if}

        </div>
      </aside>
    {/if}
  </div>
  {/if}
</div>

<style>
  @keyframes kTraceFlow {
    from {
      stroke-dashoffset: 22;
    }
    to {
      stroke-dashoffset: 0;
    }
  }
  .k-trace-flow {
    animation: kTraceFlow 0.9s linear infinite;
  }
</style>
