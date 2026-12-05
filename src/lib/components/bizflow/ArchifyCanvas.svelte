<script lang="ts">
  import {
    Activity,
    BookOpen,
    ChevronLeft,
    ChevronRight,
    Compass,
    Layers,
    Map as MapIcon,
    Maximize2,
    Minus,
    Pause,
    Play,
    Plus,
    Route as RouteIcon,
    Search,
    Sparkles,
    X,
  } from '@lucide/svelte';
  import { onDestroy } from 'svelte';
  import {
    computeShortestRoute,
    getReachableTargets,
    SEMANTIC_META,
    STATUS_META,
    statusOf,
    truncate,
    type BizGraphEdge,
    type BizGraphNode,
    type BizGraphScene,
    type BizPreset,
    type BizReachResult,
    type BizRouteResult,
    type BizSelection,
    type BizStory,
    type SemanticKind,
  } from '../../bizflow';
  import { PRESET_PALETTES } from '../../bizflowHtmlExport';

  interface Props {
    scene: BizGraphScene;
    stories: BizStory[];
    preset: BizPreset;
    liveMotion: boolean;
    selected: BizSelection | null;
    reach: BizReachResult | null;
    hoveredEdgeId?: string | null;
    routeMode: 'idle' | 'source' | 'target' | 'result';
    routeFrom: string | null;
    routeResult: BizRouteResult | null;
    onselect: (sel: BizSelection) => void;
    onclear: () => void;
    onpreset: (p: BizPreset) => void;
    onlivemotion: (v: boolean) => void;
    onroutemode: (m: 'idle' | 'source' | 'target' | 'result') => void;
    onroutefrom: (id: string | null) => void;
    onrouteresult: (r: BizRouteResult | null) => void;
    onopenfinder: () => void;
  }

  let {
    scene,
    stories,
    preset,
    liveMotion,
    selected,
    reach,
    hoveredEdgeId = null,
    routeMode,
    routeFrom,
    routeResult,
    onselect,
    onclear,
    onpreset,
    onlivemotion,
    onroutemode,
    onroutefrom,
    onrouteresult,
    onopenfinder,
  }: Props = $props();

  const pal = $derived(PRESET_PALETTES[preset]);

  // Camera state (pan + zoom)
  let stageEl: HTMLDivElement | undefined = $state();
  let stageW = $state(860);
  let stageH = $state(520);
  let camX = $state(24);
  let camY = $state(24);
  let camK = $state(1);
  let dragging = $state<{ sx: number; sy: number; ox: number; oy: number } | null>(null);
  let showRadar = $state(true);
  let showCards = $state(false);

  // Semantic Lens (highlight by semantic kind)
  let lensKind = $state<SemanticKind | null>(null);

  // Route Journey playback
  let routeHopIdx = $state(-1); // -1 = full overview of route
  let routePlaying = $state(false);
  let routeTimer: ReturnType<typeof setInterval> | null = null;

  // Guided Story Walkthrough
  let storyOpen = $state(false);
  let storyId = $state('');
  let storyIdx = $state(0);
  let storyPlaying = $state(false);
  let storyTimer: ReturnType<typeof setInterval> | null = null;

  const activeStory = $derived(stories.find((s) => s.id === storyId) ?? stories[0] ?? null);
  const currentStoryStep = $derived(storyOpen && activeStory ? activeStory.steps[storyIdx] ?? null : null);

  // Hover intent preview
  let hoverNodeId = $state<string | null>(null);
  let hoverEdgeIdLocal = $state<string | null>(null);
  const effectiveHoverEdge = $derived(hoveredEdgeId ?? hoverEdgeIdLocal);

  const presentKinds = $derived.by<SemanticKind[]>(() => {
    const order: SemanticKind[] = ['frontend', 'backend', 'database', 'cloud', 'security', 'messagebus', 'external'];
    const set = new Set(scene.nodes.map((n) => n.semantic));
    return order.filter((k) => set.has(k));
  });

  const reachableFromRoute = $derived(
    routeMode === 'target' && routeFrom ? getReachableTargets(scene, routeFrom) : null,
  );

  // Active highlighted set (single bounded attention owner: Story > Route > Reach > Lens > Focus/Hover)
  const attention = $derived.by<{ nodes: Set<string> | null; edges: Set<string> | null; tone?: 'up' | 'down' | 'route' | 'story' }>(() => {
    if (currentStoryStep) {
      const nSet = new Set<string>([currentStoryStep.targetId]);
      const eSet = new Set<string>();
      if (currentStoryStep.focusEdgeId) {
        eSet.add(currentStoryStep.focusEdgeId);
        const edge = scene.edges.find((e) => e.id === currentStoryStep.focusEdgeId);
        if (edge) {
          nSet.add(edge.from);
          nSet.add(edge.to);
        }
      }
      return { nodes: nSet, edges: eSet, tone: 'story' };
    }
    if (routeMode === 'target' && routeFrom && reachableFromRoute) {
      const nSet = new Set<string>([routeFrom, ...reachableFromRoute]);
      const eSet = new Set(scene.edges.filter((e) => nSet.has(e.from) && nSet.has(e.to)).map((e) => e.id));
      return { nodes: nSet, edges: eSet, tone: 'route' };
    }
    if (routeResult) {
      if (routeHopIdx >= 0 && routeHopIdx < routeResult.edgeIds.length) {
        const eid = routeResult.edgeIds[routeHopIdx];
        const nSet = new Set([routeResult.nodeIds[routeHopIdx], routeResult.nodeIds[routeHopIdx + 1]]);
        return { nodes: nSet, edges: new Set([eid]), tone: 'route' };
      }
      return { nodes: new Set(routeResult.nodeIds), edges: new Set(routeResult.edgeIds), tone: 'route' };
    }
    if (reach) {
      return { nodes: reach.nodeIds, edges: reach.edgeIds, tone: reach.direction === 'upstream' ? 'up' : 'down' };
    }
    if (lensKind) {
      const matched = new Set(scene.nodes.filter((n) => n.semantic === lensKind).map((n) => n.id));
      const eSet = new Set(scene.edges.filter((e) => matched.has(e.from) || matched.has(e.to)).map((e) => e.id));
      return { nodes: matched, edges: eSet };
    }
    if (effectiveHoverEdge) {
      const e = scene.edges.find((x) => x.id === effectiveHoverEdge);
      if (e) return { nodes: new Set([e.from, e.to]), edges: new Set([e.id]) };
    }
    const focusId = selected && scene.nodes.some((n) => n.id === selected.id) ? selected.id : hoverNodeId;
    if (focusId) {
      const nSet = new Set<string>([focusId]);
      const eSet = new Set<string>();
      for (const e of scene.edges) {
        if (e.from === focusId || e.to === focusId) {
          eSet.add(e.id);
          nSet.add(e.from);
          nSet.add(e.to);
        }
      }
      return { nodes: nSet, edges: eSet };
    }
    return { nodes: null, edges: null };
  });

  function fitView(): void {
    if (!stageEl || scene.width <= 0 || scene.height <= 0) return;
    const rect = stageEl.getBoundingClientRect();
    stageW = Math.max(320, rect.width);
    stageH = Math.max(260, rect.height);
    const padX = 40;
    const padY = 58;
    const k = Math.min(1.12, Math.max(0.32, Math.min((stageW - padX) / scene.width, (stageH - padY) / scene.height)));
    camK = k;
    camX = (stageW - scene.width * k) / 2;
    camY = Math.max(36, (stageH - scene.height * k) / 2);
  }

  function panToNode(id: string): void {
    const n = scene.nodes.find((x) => x.id === id);
    if (!n || !stageEl) return;
    const rect = stageEl.getBoundingClientRect();
    stageW = rect.width;
    stageH = rect.height;
    const targetK = Math.max(camK, 0.92);
    camK = targetK;
    camX = stageW / 2 - (n.x + n.w / 2) * targetK;
    camY = stageH / 2 - (n.y + n.h / 2) * targetK;
  }

  // Auto-fit whenever scene geometry changes
  let lastSceneSig = '';
  $effect(() => {
    const sig = `${scene.kind}:${scene.title}:${scene.nodes.length}:${scene.width}x${scene.height}`;
    if (sig !== lastSceneSig) {
      lastSceneSig = sig;
      lensKind = null;
      stopStory();
      stopRoutePlayback();
      requestAnimationFrame(fitView);
    }
  });

  // Track stage size for Semantic Radar
  $effect(() => {
    if (!stageEl) return;
    const ro = new ResizeObserver((entries) => {
      const r = entries[0]?.contentRect;
      if (r && r.width > 0) {
        stageW = r.width;
        stageH = r.height;
      }
    });
    ro.observe(stageEl);
    return () => ro.disconnect();
  });

  function zoomBy(factor: number, cx?: number, cy?: number): void {
    const nextK = Math.min(2.2, Math.max(0.3, camK * factor));
    const px = cx ?? stageW / 2;
    const py = cy ?? stageH / 2;
    const ratio = nextK / camK;
    camX = px - (px - camX) * ratio;
    camY = py - (py - camY) * ratio;
    camK = nextK;
  }

  function onWheel(e: WheelEvent): void {
    e.preventDefault();
    if (!stageEl) return;
    const rect = stageEl.getBoundingClientRect();
    const factor = e.deltaY < 0 ? 1.1 : 0.91;
    zoomBy(factor, e.clientX - rect.left, e.clientY - rect.top);
  }

  function onPointerDown(e: PointerEvent): void {
    if ((e.target as HTMLElement).closest('[data-interactive]')) return;
    dragging = { sx: e.clientX, sy: e.clientY, ox: camX, oy: camY };
  }

  function onPointerMove(e: PointerEvent): void {
    if (!dragging) return;
    camX = dragging.ox + (e.clientX - dragging.sx);
    camY = dragging.oy + (e.clientY - dragging.sy);
  }

  function onPointerUp(): void {
    dragging = null;
  }

  function onRadarClick(e: MouseEvent): void {
    const el = e.currentTarget as SVGSVGElement;
    const r = el.getBoundingClientRect();
    const rx = (e.clientX - r.left) / r.width;
    const ry = (e.clientY - r.top) / r.height;
    const worldX = rx * scene.width;
    const worldY = ry * scene.height;
    camX = stageW / 2 - worldX * camK;
    camY = stageH / 2 - worldY * camK;
  }

  function handleNodeClick(n: BizGraphNode): void {
    if (routeMode === 'source') {
      onroutefrom(n.id);
      onroutemode('target');
      onselect({ kind: n.selectKind, id: n.id });
      return;
    }
    if (routeMode === 'target' && routeFrom) {
      const res = computeShortestRoute(scene, routeFrom, n.id);
      if (res) {
        onrouteresult(res);
        onroutemode('result');
        routeHopIdx = -1;
        onselect({ kind: n.selectKind, id: n.id });
      }
      return;
    }
    stopStory();
    onselect({ kind: n.selectKind, id: n.id });
  }

  function toggleRouteMode(): void {
    stopStory();
    stopRoutePlayback();
    if (routeMode !== 'idle') {
      onroutemode('idle');
      onroutefrom(null);
      onrouteresult(null);
    } else if (selected && scene.nodes.some((n) => n.id === selected.id)) {
      onroutefrom(selected.id);
      onroutemode('target');
      onrouteresult(null);
    } else {
      onroutefrom(null);
      onroutemode('source');
      onrouteresult(null);
    }
  }

  function stopRoutePlayback(): void {
    routePlaying = false;
    routeHopIdx = -1;
    if (routeTimer) {
      clearInterval(routeTimer);
      routeTimer = null;
    }
  }

  function toggleRoutePlay(): void {
    if (!routeResult || routeResult.edgeIds.length === 0) return;
    if (routePlaying) {
      routePlaying = false;
      if (routeTimer) clearInterval(routeTimer);
      routeTimer = null;
      return;
    }
    routePlaying = true;
    if (routeHopIdx < 0 || routeHopIdx >= routeResult.edgeIds.length - 1) routeHopIdx = 0;
    panToNode(routeResult.nodeIds[routeHopIdx + 1]);
    routeTimer = setInterval(() => {
      if (!routeResult) return;
      if (routeHopIdx + 1 >= routeResult.edgeIds.length) {
        stopRoutePlayback();
        fitView();
        return;
      }
      routeHopIdx += 1;
      panToNode(routeResult.nodeIds[routeHopIdx + 1]);
    }, 1800);
  }

  // Story Walkthrough controls
  function openStory(id?: string): void {
    onroutemode('idle');
    onroutefrom(null);
    onrouteresult(null);
    lensKind = null;
    storyOpen = true;
    storyId = id || stories[0]?.id || '';
    storyIdx = 0;
    const st = stories.find((s) => s.id === storyId) ?? stories[0];
    if (st && st.steps[0]) {
      const n = scene.nodes.find((x) => x.id === st.steps[0].targetId);
      if (n) {
        onselect({ kind: n.selectKind, id: n.id });
        panToNode(n.id);
      }
    }
  }

  function stopStory(): void {
    storyPlaying = false;
    storyOpen = false;
    if (storyTimer) {
      clearInterval(storyTimer);
      storyTimer = null;
    }
  }

  function goStoryStep(nextIdx: number): void {
    if (!activeStory || activeStory.steps.length === 0) return;
    const clamped = Math.max(0, Math.min(activeStory.steps.length - 1, nextIdx));
    storyIdx = clamped;
    const targetId = activeStory.steps[clamped].targetId;
    const n = scene.nodes.find((x) => x.id === targetId);
    if (n) {
      onselect({ kind: n.selectKind, id: n.id });
      panToNode(n.id);
    }
  }

  function toggleStoryPlay(): void {
    if (!activeStory) return;
    if (storyPlaying) {
      storyPlaying = false;
      if (storyTimer) clearInterval(storyTimer);
      storyTimer = null;
      return;
    }
    storyPlaying = true;
    storyTimer = setInterval(() => {
      if (!activeStory) return;
      if (storyIdx + 1 >= activeStory.steps.length) {
        storyPlaying = false;
        if (storyTimer) clearInterval(storyTimer);
        storyTimer = null;
        return;
      }
      goStoryStep(storyIdx + 1);
    }, 2600);
  }

  onDestroy(() => {
    if (routeTimer) clearInterval(routeTimer);
    if (storyTimer) clearInterval(storyTimer);
  });

  function edgeColor(e: BizGraphEdge, highlighted: boolean): string {
    if (highlighted && attention.tone === 'up') return '#a78bfa';
    if (highlighted && attention.tone === 'down') return '#34d399';
    if (highlighted && attention.tone === 'route') return pal.kinds.frontend.stroke;
    if (e.variant === 'emphasis') return pal.arrowEmphasis;
    if (e.variant === 'security') return pal.arrowSecurity;
    if (e.variant === 'dashed') return pal.arrowDashed;
    return pal.arrow;
  }

  function markerId(e: BizGraphEdge, highlighted: boolean): string {
    if (highlighted && attention.tone === 'up') return 'bf-mk-up';
    if (highlighted && attention.tone === 'down') return 'bf-mk-down';
    if (highlighted && attention.tone === 'route') return 'bf-mk-route';
    return `bf-mk-${e.variant}`;
  }

  function splitTwoLines(text: string, maxChars: number): [string, string] {
    const t = text.trim();
    if (t.length <= maxChars) return [t, ''];
    const cut = t.lastIndexOf(' ', maxChars);
    const idx = cut > maxChars * 0.45 ? cut : maxChars;
    return [t.slice(0, idx).trim(), truncate(t.slice(idx).trim(), maxChars)];
  }

  const uid = `bf-${Math.random().toString(36).slice(2, 6)}`;

  function onWindowKeydown(e: KeyboardEvent): void {
    const tag = (document.activeElement?.tagName || '').toLowerCase();
    if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
    if (e.key === '/') {
      e.preventDefault();
      onopenfinder();
    } else if (e.key === 'f' || e.key === 'F') {
      fitView();
    } else if (e.key === 'm' || e.key === 'M') {
      showRadar = !showRadar;
    } else if (e.key === 'r' || e.key === 'R') {
      toggleRouteMode();
    } else if (e.key === 'Escape') {
      stopStory();
      stopRoutePlayback();
      lensKind = null;
      onclear();
    } else if (storyOpen && e.key === 'ArrowRight') {
      goStoryStep(storyIdx + 1);
    } else if (storyOpen && e.key === 'ArrowLeft') {
      goStoryStep(storyIdx - 1);
    }
  }

  // Viewport rectangle in world coords for Semantic Radar
  const radarViewport = $derived({
    x: -camX / camK,
    y: -camY / camK,
    w: stageW / camK,
    h: stageH / camK,
  });

  const hasFilter = $derived(!!selected || !!reach || !!lensKind || routeMode !== 'idle' || storyOpen);
</script>

<svelte:window onkeydown={onWindowKeydown} onpointermove={onPointerMove} onpointerup={onPointerUp} />

<div
  class="relative flex h-full min-h-0 flex-col overflow-hidden rounded-[16px] border"
  style={`background: ${pal.bg}; border-color: ${pal.panelBorder}; color: ${pal.text};`}
>
  <!-- Top compact Archify Console Chrome -->
  <div
    class="z-20 flex shrink-0 flex-wrap items-center gap-1.5 border-b px-2.5 py-1.5"
    style={`background: ${pal.panel}; border-color: ${pal.panelBorder};`}
  >
    <!-- Preset switcher -->
    <div
      class="inline-flex rounded-[8px] border p-0.5 text-[10.5px]"
      style={`border-color: ${pal.panelBorder};`}
      role="group"
      aria-label="Giao diện sơ đồ"
    >
      {#each [
        { id: 'signal-flow' as const, label: 'Signal Flow' },
        { id: 'blueprint' as const, label: 'Blueprint' },
        { id: 'light' as const, label: 'Sáng' },
      ] as p (p.id)}
        <button
          type="button"
          onclick={() => onpreset(p.id)}
          class="rounded-[6px] px-2 py-0.5 font-medium transition-colors"
          style={preset === p.id
            ? `background: ${pal.kinds.frontend.fill}; color: ${pal.kinds.frontend.stroke};`
            : `color: ${pal.muted};`}
        >
          {p.label}
        </button>
      {/each}
    </div>

    <!-- Live / Still motion toggle -->
    <button
      type="button"
      onclick={() => onlivemotion(!liveMotion)}
      class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium transition-colors"
      style={liveMotion
        ? `border-color: ${pal.arrowEmphasis}; color: ${pal.arrowEmphasis}; background: ${pal.kinds.backend.fill};`
        : `border-color: ${pal.panelBorder}; color: ${pal.muted};`}
      title="Bật/tắt tín hiệu chạy dọc luồng (Live / Still)"
    >
      <Activity size={11} />
      {liveMotion ? 'Live' : 'Still'}
    </button>

    <!-- Route Probe -->
    <button
      type="button"
      onclick={toggleRouteMode}
      class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium transition-colors"
      style={routeMode !== 'idle'
        ? `border-color: ${pal.kinds.frontend.stroke}; color: ${pal.kinds.frontend.stroke}; background: ${pal.kinds.frontend.fill};`
        : `border-color: ${pal.panelBorder}; color: ${pal.muted};`}
      title="Dò đường đi ngắn nhất giữa 2 node (R)"
    >
      <RouteIcon size={11} />
      Dò luồng
    </button>

    <!-- Guided Story Walkthrough -->
    {#if stories.length > 0}
      <button
        type="button"
        onclick={() => (storyOpen ? stopStory() : openStory())}
        class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium transition-colors"
        style={storyOpen
          ? `border-color: ${pal.kinds.database.stroke}; color: ${pal.kinds.database.stroke}; background: ${pal.kinds.database.fill};`
          : `border-color: ${pal.panelBorder}; color: ${pal.muted};`}
        title="Trình chiếu luồng từng bước có thuyết minh"
      >
        <Sparkles size={11} />
        Kể chuyện
      </button>
    {/if}

    <!-- Node Finder trigger -->
    <button
      type="button"
      onclick={onopenfinder}
      class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium transition-colors"
      style={`border-color: ${pal.panelBorder}; color: ${pal.muted};`}
      title="Tìm node, UC, API, mã lỗi hoặc file code (/)"
    >
      <Search size={11} />
      Tìm <kbd class="ml-0.5 rounded px-1 font-mono text-[9.5px] opacity-70" style={`border: 1px solid ${pal.panelBorder};`}>/</kbd>
    </button>

    <div class="ml-auto flex items-center gap-1">
      {#if scene.cards.length > 0}
        <button
          type="button"
          onclick={() => (showCards = !showCards)}
          class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium"
          style={showCards
            ? `border-color: ${pal.kinds.frontend.stroke}; color: ${pal.kinds.frontend.stroke};`
            : `border-color: ${pal.panelBorder}; color: ${pal.muted};`}
          title="Hiện/ẩn thẻ tóm tắt kết luận"
        >
          <BookOpen size={11} />
          Tóm tắt
        </button>
      {/if}
      <button
        type="button"
        onclick={() => (showRadar = !showRadar)}
        class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium"
        style={showRadar
          ? `border-color: ${pal.kinds.frontend.stroke}; color: ${pal.kinds.frontend.stroke};`
          : `border-color: ${pal.panelBorder}; color: ${pal.muted};`}
        title="Bật/tắt bản đồ thu nhỏ Semantic Radar (M)"
      >
        <MapIcon size={11} />
      </button>
      <div class="inline-flex items-center rounded-[8px] border text-[10.5px]" style={`border-color: ${pal.panelBorder};`}>
        <button type="button" onclick={() => zoomBy(0.85)} class="px-1.5 py-1 hover:opacity-80" title="Thu nhỏ" style={`color: ${pal.muted};`}>
          <Minus size={11} />
        </button>
        <button
          type="button"
          onclick={fitView}
          class="px-1.5 py-0.5 font-mono text-[10px] tabular-nums hover:opacity-80"
          title="Vừa khung (F)"
          style={`color: ${pal.text};`}
        >
          {Math.round(camK * 100)}%
        </button>
        <button type="button" onclick={() => zoomBy(1.18)} class="px-1.5 py-1 hover:opacity-80" title="Phóng to" style={`color: ${pal.muted};`}>
          <Plus size={11} />
        </button>
        <button type="button" onclick={fitView} class="border-l px-1.5 py-1 hover:opacity-80" title="Fit toàn sơ đồ (F)" style={`border-color: ${pal.panelBorder}; color: ${pal.muted};`}>
          <Maximize2 size={10} />
        </button>
      </div>
      {#if hasFilter}
        <button
          type="button"
          onclick={() => {
            stopStory();
            stopRoutePlayback();
            lensKind = null;
            onclear();
          }}
          class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-medium"
          style={`border-color: ${pal.arrowSecurity}; color: ${pal.arrowSecurity};`}
          title="Xoá chọn / lọc (Esc)"
        >
          <X size={11} /> Xoá lọc
        </button>
      {/if}
    </div>
  </div>

  <!-- Inferred notice when no state machine mapped yet -->
  {#if scene.inferred}
    <div
      class="z-10 shrink-0 border-b px-3 py-1 text-[11px]"
      style={`background: ${pal.kinds.cloud.fill}; border-color: ${pal.panelBorder}; color: ${pal.kinds.cloud.stroke};`}
    >
      Đang hiển thị chuỗi UC theo TLNV. Bấm <b>AI map code</b> để dựng máy trạng thái màn hình thực tế &amp; gắn bằng chứng code (`SRC n`).
    </div>
  {/if}

  <!-- Main Interactive SVG Stage -->
  <div
    bind:this={stageEl}
    class="relative min-h-0 flex-1 overflow-hidden select-none"
    style={`cursor: ${dragging ? 'grabbing' : 'grab'};`}
    onwheel={onWheel}
    onpointerdown={onPointerDown}
    ondblclick={(e) => {
      if (!(e.target as HTMLElement).closest('[data-interactive]')) fitView();
    }}
    role="application"
    aria-label={scene.title}
  >
    <!-- Route Probe floating HUD -->
    {#if routeMode !== 'idle'}
      <div
        data-interactive
        class="absolute top-2.5 left-1/2 z-20 flex -translate-x-1/2 flex-wrap items-center gap-2 rounded-full border px-3 py-1 text-[11px] shadow-lg backdrop-blur"
        style={`background: ${pal.panel}; border-color: ${pal.kinds.frontend.stroke}; color: ${pal.text};`}
      >
        <RouteIcon size={12} style={`color: ${pal.kinds.frontend.stroke};`} />
        {#if routeMode === 'source'}
          <span>Chọn <b>node bắt đầu (A)</b> trên sơ đồ</span>
        {:else if routeMode === 'target'}
          <span>Từ <b class="font-mono">{routeFrom}</b> → chọn <b>node đích (B)</b> sáng trên sơ đồ</span>
          {#if reachableFromRoute && reachableFromRoute.size === 0}
            <span style={`color: ${pal.arrowSecurity};`}>(Không có nhánh đi ra)</span>
          {/if}
        {:else if routeResult}
          <span class="font-mono text-[10.5px]">
            <b>{routeResult.hops} chặng:</b> {routeResult.nodeIds.join(' → ')}
          </span>
          <button
            type="button"
            onclick={toggleRoutePlay}
            class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold"
            style={`border-color: ${pal.arrowEmphasis}; color: ${pal.arrowEmphasis};`}
          >
            {#if routePlaying}<Pause size={10} /> Dừng{:else}<Play size={10} /> Phát chặng{/if}
          </button>
          {#if routeHopIdx >= 0}
            <span class="font-mono text-[10px]" style={`color: ${pal.muted};`}>Chặng {routeHopIdx + 1}/{routeResult.hops}</span>
          {/if}
        {/if}
        <button type="button" onclick={toggleRouteMode} class="opacity-70 hover:opacity-100" aria-label="Đóng dò luồng"><X size={12} /></button>
      </div>
    {:else if reach}
      <!-- Authored Reachability banner -->
      <div
        data-interactive
        class="absolute top-2.5 left-1/2 z-20 flex -translate-x-1/2 items-center gap-2 rounded-full border px-3 py-1 text-[11px] shadow-lg backdrop-blur"
        style={`background: ${pal.panel}; border-color: ${reach.direction === 'upstream' ? '#a78bfa' : '#34d399'}; color: ${pal.text};`}
      >
        <Compass size={12} style={`color: ${reach.direction === 'upstream' ? '#a78bfa' : '#34d399'};`} />
        <span>
          <b>{reach.direction === 'upstream' ? '← Upstream' : 'Downstream →'}</b> từ <span class="font-mono">{reach.originId}</span>:
          <b>{Math.max(0, reach.nodeIds.size - 1)}</b> node · <b>{reach.edgeIds.size}</b> liên kết · tối đa <b>{reach.maxHops}</b> chặng
        </span>
        <button type="button" onclick={onclear} class="opacity-70 hover:opacity-100" aria-label="Đóng"><X size={12} /></button>
      </div>
    {/if}

    {#if scene.nodes.length === 0}
      <div class="flex h-full items-center justify-center text-[12px]" style={`color: ${pal.muted};`}>
        Chưa có dữ liệu sơ đồ.
      </div>
    {:else}
      <svg class="block h-full w-full" role="img" aria-label={scene.title}>
        <defs>
          <pattern id={`${uid}-grid`} width="24" height="24" patternUnits="userSpaceOnUse">
            {#if preset === 'blueprint'}
              <path d="M 24 0 L 0 0 0 24" fill="none" stroke={pal.grid} stroke-width="0.7" opacity="0.55" />
            {:else}
              <circle cx="12" cy="12" r="1.15" fill={pal.dot} />
            {/if}
          </pattern>
          {#each [
            ['bf-mk-default', pal.arrow],
            ['bf-mk-emphasis', pal.arrowEmphasis],
            ['bf-mk-security', pal.arrowSecurity],
            ['bf-mk-dashed', pal.arrowDashed],
            ['bf-mk-up', '#a78bfa'],
            ['bf-mk-down', '#34d399'],
            ['bf-mk-route', pal.kinds.frontend.stroke],
          ] as [mid, col] (mid)}
            <marker id={`${uid}-${mid}`} viewBox="0 0 10 10" refX="8.6" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">
              <path d="M 0 1.2 L 9 5 L 0 8.8 z" fill={col} />
            </marker>
          {/each}
          {#if pal.glow}
            <filter id={`${uid}-glow`} x="-25%" y="-25%" width="150%" height="150%">
              <feGaussianBlur stdDeviation="3.2" result="blur" />
              <feMerge>
                <feMergeNode in="blur" />
                <feMergeNode in="SourceGraphic" />
              </feMerge>
            </filter>
          {/if}
        </defs>

        <!-- Infinite grid background -->
        <rect width="100%" height="100%" fill={`url(#${uid}-grid)`} />

        <!-- Camera transform layer -->
        <g transform={`translate(${camX}, ${camY}) scale(${camK})`}>
          <!-- Swimlane bands (Workflow mode) -->
          {#each scene.lanes as lane (lane.id)}
            {@const isExc = lane.variant === 'exception'}
            {@const accent = pal.kinds[lane.kind]?.stroke ?? pal.arrow}
            {@const [l1, l2] = splitTwoLines(lane.label, 17)}
            <g>
              <rect
                x={lane.x}
                y={lane.y}
                width={lane.w}
                height={lane.h}
                rx={pal.radius}
                fill={isExc ? pal.excLaneFill : pal.laneFill}
                stroke={isExc ? pal.excLaneStroke : pal.laneStroke}
                stroke-width="1"
                stroke-dasharray={isExc ? '6 4' : undefined}
              />
              <rect x={lane.x + 8} y={lane.y + 10} width="3.5" height={lane.h - 20} rx="2" fill={accent} />
              <text
                x={lane.x + 20}
                y={l2 ? lane.y + lane.h / 2 - 4 : lane.y + lane.h / 2 + 4}
                font-size="11.5"
                font-weight="700"
                fill={isExc ? pal.arrowSecurity : pal.text}
              >
                {l1}
              </text>
              {#if l2}
                <text x={lane.x + 20} y={lane.y + lane.h / 2 + 12} font-size="11" font-weight="600" fill={isExc ? pal.arrowSecurity : pal.muted}>
                  {l2}
                </text>
              {/if}
            </g>
          {/each}

          <!-- Orthogonal Rounded Edges + Live Comet Tokens -->
          {#each scene.edges as e (e.id)}
            {@const isHit = !attention.edges || attention.edges.has(e.id)}
            {@const highlighted = !!attention.edges && attention.edges.has(e.id)}
            {@const col = edgeColor(e, highlighted)}
            {@const mk = markerId(e, highlighted)}
            {@const showComet = liveMotion && isHit && (highlighted || (!attention.edges && e.isMainPath))}
            <g
              role="presentation"
              opacity={isHit ? 0.96 : 0.14}
              style="transition: opacity 160ms ease;"
              data-interactive
              onmouseenter={() => (hoverEdgeIdLocal = e.id)}
              onmouseleave={() => (hoverEdgeIdLocal = null)}
            >
              <!-- Opaque halo mask so crossing arrows stay legible -->
              <path d={e.d} fill="none" stroke={pal.bg} stroke-width={e.isMainPath || highlighted ? 5.2 : 4} stroke-linecap="round" opacity="0.82" />
              <path
                id={`${uid}-ep-${e.id}`}
                d={e.d}
                fill="none"
                stroke={col}
                stroke-width={highlighted ? 2.4 : e.isMainPath ? 1.9 : 1.35}
                stroke-dasharray={e.variant === 'dashed' || e.isReturn ? '5 4' : undefined}
                stroke-linecap="round"
                marker-end={`url(#${uid}-${mk})`}
              />
              <!-- Wide invisible hit target for easy hover -->
              <path d={e.d} fill="none" stroke="transparent" stroke-width="12" />

              {#if showComet}
                <circle r={highlighted ? 3.6 : 2.8} fill={col} filter={pal.glow ? `url(#${uid}-glow)` : undefined}>
                  <animateMotion dur={`${highlighted ? 1.6 : 2.6 + (e.order % 4) * 0.35}s`} repeatCount="indefinite">
                    <mpath href={`#${uid}-ep-${e.id}`} />
                  </animateMotion>
                </circle>
              {/if}

              {#if e.label}
                {@const lbl = truncate(e.label, 28)}
                {@const pw = lbl.length * 5.7 + 14}
                <g transform={`translate(${e.lx}, ${e.ly})`}>
                  <rect
                    x={-pw / 2}
                    y="-9"
                    width={pw}
                    height="17"
                    rx="8.5"
                    fill={pal.mask}
                    stroke={col}
                    stroke-opacity={highlighted ? 0.85 : 0.4}
                    stroke-width="0.95"
                  />
                  <text text-anchor="middle" y="3" font-size="9.5" class="font-mono" fill={highlighted ? pal.text : pal.muted}>{lbl}</text>
                </g>
              {/if}
              <title>{e.from} → {e.to}{e.label ? `: ${e.label}` : ''}{e.guard ? ` [${e.guard}]` : ''}</title>
            </g>
          {/each}

          <!-- Nodes -->
          {#each scene.nodes as n (n.id)}
            {@const k = pal.kinds[n.semantic] ?? pal.kinds.frontend}
            {@const isDim = !!attention.nodes && !attention.nodes.has(n.id)}
            {@const isSel = selected?.id === n.id || routeFrom === n.id || currentStoryStep?.targetId === n.id}
            {@const reachDepth = reach?.depths.get(n.id)}
            {@const [l1, l2] = splitTwoLines(n.label, Math.floor((n.w - 30) / 6.6))}
            {@const stColor = n.status && n.status !== 'UNKNOWN' ? STATUS_META[statusOf(n.status)].color : null}
            <g
              data-interactive
              transform={`translate(${n.x}, ${n.y})`}
              opacity={isDim ? 0.18 : 1}
              style="cursor: pointer; transition: opacity 160ms ease;"
              role="button"
              tabindex="0"
              onclick={() => handleNodeClick(n)}
              onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && handleNodeClick(n)}
              onmouseenter={() => (hoverNodeId = n.id)}
              onmouseleave={() => (hoverNodeId = null)}
            >
              <!-- Active focus aura -->
              {#if isSel}
                <rect
                  x="-3"
                  y="-3"
                  width={n.w + 6}
                  height={n.h + 6}
                  rx={pal.radius + 3}
                  fill="none"
                  stroke={pal.kinds.frontend.stroke}
                  stroke-width="1.8"
                  opacity="0.7"
                  filter={pal.glow ? `url(#${uid}-glow)` : undefined}
                />
              {/if}

              <!-- Opaque mask + semantic fill -->
              <rect width={n.w} height={n.h} rx={pal.radius} fill={pal.mask} />
              <rect
                width={n.w}
                height={n.h}
                rx={pal.radius}
                fill={k.fill}
                stroke={isSel ? pal.kinds.frontend.stroke : k.stroke}
                stroke-width={isSel ? 2 : n.isMainPath ? 1.55 : 1.15}
              />
              <!-- Left semantic accent bar -->
              <rect x="8" y="10" width="4" height={n.h - 20} rx="2" fill={k.stroke} />

              <!-- Top-left badge / step index + status dot -->
              <text x="19" y="18" font-size="9.5" font-weight="700" class="font-mono" fill={k.stroke}>
                {truncate(n.badge || n.id, 14)}
              </text>
              {#if stColor}
                <circle cx={19 + Math.min(14, (n.badge || n.id).length) * 6 + 9} cy="14.5" r="3.2" fill={stColor} />
              {/if}

              <!-- Archify Verified Source Beacon (`SRC n`) in upper-right -->
              {#if n.srcCount > 0}
                <g transform={`translate(${n.w - 46}, 6)`}>
                  <rect width="39" height="14" rx="7" fill={pal.mask} stroke={pal.arrowEmphasis} stroke-opacity="0.65" stroke-width="0.9" />
                  <text x="19.5" y="10" text-anchor="middle" font-size="8.2" font-weight="700" class="font-mono" fill={pal.arrowEmphasis}>
                    SRC {n.srcCount}
                  </text>
                </g>
              {/if}

              <!-- Gap warning beacon -->
              {#if n.gapCount > 0}
                <g transform={`translate(${n.srcCount > 0 ? n.w - 74 : n.w - 30}, 6)`}>
                  <rect width="24" height="14" rx="7" fill={pal.kinds.security.fill} stroke={pal.arrowSecurity} stroke-width="0.9" />
                  <text x="12" y="10" text-anchor="middle" font-size="8.2" font-weight="700" class="font-mono" fill={pal.arrowSecurity}>
                    !{n.gapCount}
                  </text>
                </g>
              {/if}

              <!-- Reach hop pill (when Upstream/Downstream active) -->
              {#if reachDepth !== undefined && reachDepth > 0}
                <g transform={`translate(${n.w - 28}, ${n.h - 19})`}>
                  <rect
                    width="22"
                    height="13"
                    rx="6.5"
                    fill={pal.mask}
                    stroke={reach?.direction === 'upstream' ? '#a78bfa' : '#34d399'}
                    stroke-width="0.9"
                  />
                  <text x="11" y="9.5" text-anchor="middle" font-size="8" font-weight="700" class="font-mono" fill={reach?.direction === 'upstream' ? '#a78bfa' : '#34d399'}>
                    +{reachDepth}
                  </text>
                </g>
              {/if}

              <!-- Label (up to 2 lines, clean sans for Vietnamese diacritics) -->
              <text x="19" y="34" font-size="11.5" font-weight="600" fill={pal.text}>{l1}</text>
              {#if l2}
                <text x="19" y="48" font-size="11" font-weight="500" fill={pal.text} opacity="0.92">{l2}</text>
              {/if}

              <!-- Sublabel metadata -->
              {#if n.sublabel}
                <text x="19" y={n.h - 7} font-size="9" class="font-mono" fill={pal.muted}>
                  {truncate(n.sublabel, Math.floor((n.w - 28) / 5.7))}
                </text>
              {/if}
              <title>{n.id} — {n.label}{n.sublabel ? ` (${n.sublabel})` : ''}</title>
            </g>
          {/each}
        </g>
      </svg>
    {/if}

    <!-- Bottom-left Semantic Lens Legend -->
    {#if presentKinds.length > 0 && !storyOpen}
      <div
        data-interactive
        class="absolute bottom-2.5 left-2.5 z-20 flex max-w-[68%] flex-wrap items-center gap-1 rounded-[10px] border px-2 py-1 backdrop-blur"
        style={`background: ${pal.panel}; border-color: ${pal.panelBorder};`}
      >
        <Layers size={11} style={`color: ${pal.muted};`} class="mr-0.5 shrink-0" />
        {#each presentKinds as kind (kind)}
          {@const c = pal.kinds[kind]}
          {@const active = lensKind === kind}
          <button
            type="button"
            onclick={() => (lensKind = active ? null : kind)}
            class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors"
            style={active
              ? `border-color: ${c.stroke}; background: ${c.fill}; color: ${c.stroke};`
              : `border-color: transparent; color: ${pal.muted};`}
            title={`Lọc nhóm: ${SEMANTIC_META[kind].label}`}
          >
            <span class="size-2 rounded-full" style={`background: ${c.stroke};`}></span>
            {SEMANTIC_META[kind].label}
          </button>
        {/each}
      </div>
    {/if}

    <!-- Bottom-center Guided Story Player (Archify Story Mode) -->
    {#if storyOpen && activeStory}
      <div
        data-interactive
        class="absolute bottom-2.5 left-1/2 z-30 flex w-[min(660px,94%)] -translate-x-1/2 flex-col gap-1.5 rounded-[14px] border px-3 py-2 shadow-xl backdrop-blur"
        style={`background: ${pal.panel}; border-color: ${pal.kinds.database.stroke}; color: ${pal.text};`}
      >
        <div class="flex flex-wrap items-center gap-1.5">
          {#each stories as st (st.id)}
            <button
              type="button"
              onclick={() => openStory(st.id)}
              class="rounded-full border px-2 py-0.5 text-[10px] font-semibold transition-colors"
              style={st.id === activeStory.id
                ? `border-color: ${pal.kinds.database.stroke}; background: ${pal.kinds.database.fill}; color: ${pal.kinds.database.stroke};`
                : `border-color: ${pal.panelBorder}; color: ${pal.muted};`}
            >
              {st.title}
            </button>
          {/each}
          <div class="ml-auto flex items-center gap-1">
            <button
              type="button"
              onclick={() => goStoryStep(storyIdx - 1)}
              disabled={storyIdx <= 0}
              class="rounded-[6px] border p-1 disabled:opacity-35"
              style={`border-color: ${pal.panelBorder}; color: ${pal.text};`}
              aria-label="Bước trước"
            >
              <ChevronLeft size={12} />
            </button>
            <button
              type="button"
              onclick={toggleStoryPlay}
              class="inline-flex items-center gap-1 rounded-[6px] border px-2 py-0.5 text-[10.5px] font-semibold"
              style={`border-color: ${pal.arrowEmphasis}; color: ${pal.arrowEmphasis};`}
            >
              {#if storyPlaying}<Pause size={10} /> Dừng{:else}<Play size={10} /> Phát{/if}
            </button>
            <button
              type="button"
              onclick={() => goStoryStep(storyIdx + 1)}
              disabled={storyIdx >= activeStory.steps.length - 1}
              class="rounded-[6px] border p-1 disabled:opacity-35"
              style={`border-color: ${pal.panelBorder}; color: ${pal.text};`}
              aria-label="Bước sau"
            >
              <ChevronRight size={12} />
            </button>
            <span class="px-1 font-mono text-[10px] tabular-nums" style={`color: ${pal.muted};`}>
              {storyIdx + 1}/{activeStory.steps.length}
            </span>
            <button type="button" onclick={stopStory} class="p-0.5 opacity-75 hover:opacity-100" aria-label="Đóng">
              <X size={13} />
            </button>
          </div>
        </div>
        {#if currentStoryStep}
          <div class="flex items-center gap-2 text-[11.5px]">
            <span class="rounded-[6px] px-1.5 py-0.5 font-mono text-[10px] font-bold" style={`background: ${pal.kinds.frontend.fill}; color: ${pal.kinds.frontend.stroke};`}>
              {currentStoryStep.targetId}
            </span>
            <span class="min-w-0 flex-1 truncate" title={currentStoryStep.caption}>{currentStoryStep.caption}</span>
          </div>
          <!-- Progress dots -->
          <div class="flex items-center gap-1">
            {#each activeStory.steps as st, idx (idx)}
              <button
                type="button"
                onclick={() => goStoryStep(idx)}
                class="h-1.5 flex-1 rounded-full transition-opacity"
                style={`background: ${idx === storyIdx ? pal.kinds.frontend.stroke : idx < storyIdx ? pal.arrowEmphasis : pal.panelBorder}; opacity: ${idx === storyIdx ? 1 : 0.6};`}
                title={`${idx + 1}. ${st.targetId}`}
                aria-label={`Bước ${idx + 1}`}
              ></button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <!-- Bottom-right Semantic Radar Minimap -->
    {#if showRadar && scene.nodes.length > 0 && !storyOpen}
      <div
        data-interactive
        class="absolute right-2.5 bottom-2.5 z-20 overflow-hidden rounded-[10px] border p-1 shadow-lg backdrop-blur"
        style={`width: 156px; height: 96px; background: ${pal.panel}; border-color: ${pal.panelBorder};`}
        title="Semantic Radar — bấm để di chuyển camera"
      >
        <svg
          viewBox={`0 0 ${scene.width} ${scene.height}`}
          class="h-full w-full cursor-crosshair"
          onclick={onRadarClick}
          role="presentation"
        >
          {#each scene.edges as e (e.id)}
            <path d={e.d} fill="none" stroke={pal.dim} stroke-width="3" opacity="0.45" />
          {/each}
          {#each scene.nodes as n (n.id)}
            <rect
              x={n.x}
              y={n.y}
              width={n.w}
              height={n.h}
              rx="10"
              fill={pal.kinds[n.semantic]?.stroke ?? pal.arrow}
              opacity={!attention.nodes || attention.nodes.has(n.id) ? 0.85 : 0.2}
            />
          {/each}
          <!-- Current viewport box -->
          <rect
            x={radarViewport.x}
            y={radarViewport.y}
            width={radarViewport.w}
            height={radarViewport.h}
            fill="none"
            stroke={pal.kinds.frontend.stroke}
            stroke-width="6"
            stroke-dasharray="14 8"
            opacity="0.85"
          />
        </svg>
      </div>
    {/if}
  </div>

  <!-- Optional Archify Executive Summary Cards Strip -->
  {#if showCards && scene.cards.length > 0}
    <div
      class="z-10 grid shrink-0 grid-cols-1 gap-2 border-t px-3 py-2 min-[900px]:grid-cols-3"
      style={`background: ${pal.panel}; border-color: ${pal.panelBorder};`}
    >
      {#each scene.cards as c, i (i)}
        {@const col = pal.kinds[c.dot]?.stroke ?? pal.arrow}
        <div class="rounded-[10px] border px-2.5 py-1.5" style={`border-color: ${pal.panelBorder}; background: ${pal.bg};`}>
          <div class="flex items-center gap-1.5 text-[11px] font-semibold" style={`color: ${pal.text};`}>
            <span class="size-2 rounded-full" style={`background: ${col};`}></span>
            {c.title}
          </div>
          <ul class="mt-1 flex flex-col gap-0.5 text-[10.5px]" style={`color: ${pal.muted};`}>
            {#each c.items as it, j (j)}
              <li class="truncate" title={it}>• {it}</li>
            {/each}
          </ul>
        </div>
      {/each}
    </div>
  {/if}
</div>
