<script lang="ts">
  import {
    AlertTriangle,
    ArrowRight,
    Check,
    Copy,
    GitBranch,
    Image as ImageIcon,
    Layers,
    Maximize2,
    Workflow,
    X,
    ZoomIn,
    ZoomOut,
  } from '@lucide/svelte';
  import { onDestroy } from 'svelte';
  import {
    buildFlowchartMermaid,
    buildSequenceMermaid,
    type HandbookDiagramMode,
  } from '../../bizflowDiagram';
  import type { BusinessHandbook, HandbookFigmaScreenInfo } from '../../bizflowHandbook';
  import { copyCanvasPng, copyText } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import { errMessage, normalize } from '../../utils';
  import BrailleSpinner from '../BrailleSpinner.svelte';
  import Button from '../ui/Button.svelte';
  import EmptyState from '../ui/EmptyState.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';
  import HandbookVisualBoard from './HandbookVisualBoard.svelte';

  type VisualizeTabMode = 'storyboard' | 'flowchart' | 'sequence';

  interface Props {
    taskId: string;
    handbook: BusinessHandbook;
    figmaScreens: HandbookFigmaScreenInfo[];
    hasCodeMap: boolean;
    initialScreenId?: string;
    onJumpToAction: (screenId: string, actionId?: string) => void;
    onJumpToGaps?: () => void;
  }

  let {
    taskId,
    handbook,
    figmaScreens,
    hasCodeMap,
    initialScreenId = '',
    onJumpToAction,
    onJumpToGaps,
  }: Props = $props();

  let viewMode = $state<VisualizeTabMode>('storyboard');
  let mode = $state<HandbookDiagramMode>('flowchart');
  let selectedScreenId = $state('');
  let selectedActionId = $state('');
  let zoom = $state(1);
  let expanded = $state(false);
  let modalZoom = $state(1);

  let svgHtml = $state('');
  let rendering = $state(false);
  let renderError = $state('');
  let copiedMermaid = $state(false);
  let copiedImage = $state(false);
  let copyingImage = $state(false);
  let diagramContainerEl = $state<HTMLDivElement | null>(null);
  let copyMermaidTimer: ReturnType<typeof setTimeout> | null = null;
  let copyImageTimer: ReturnType<typeof setTimeout> | null = null;

  const uid = `hb-mmd-${Math.random().toString(36).slice(2, 9)}`;
  let renderSeq = 0;

  onDestroy(() => {
    if (copyMermaidTimer) clearTimeout(copyMermaidTimer);
    if (copyImageTimer) clearTimeout(copyImageTimer);
  });

  const screens = $derived(handbook.screens ?? []);

  // Keep selectedScreenId and selectedActionId valid whenever handbook or mode changes
  $effect(() => {
    if (screens.length === 0) {
      selectedScreenId = '';
      selectedActionId = '';
      return;
    }

    if (mode === 'sequence') {
      const exists = screens.some((s) => s.id === selectedScreenId);
      if (!exists) {
        const preferred = initialScreenId && screens.some((s) => s.id === initialScreenId);
        selectedScreenId = preferred ? initialScreenId : screens[0].id;
      }
    } else if (selectedScreenId && !screens.some((s) => s.id === selectedScreenId)) {
      selectedScreenId = '';
    }

    if (!selectedScreenId) {
      selectedActionId = '';
      return;
    }

    const activeScr = screens.find((s) => s.id === selectedScreenId);
    const actions = activeScr?.actions ?? [];
    if (selectedActionId && !actions.some((a) => a.id === selectedActionId)) {
      selectedActionId = '';
    }
  });

  const screenOptions = $derived.by<SelectOption[]>(() => {
    const opts: SelectOption[] = [];
    if (mode === 'flowchart' || mode === 'connection') {
      opts.push({ value: '', label: 'Toàn bộ Feature' });
    }
    for (const scr of screens) {
      opts.push({
        value: scr.id,
        label: scr.name || scr.id,
        hint: `${(scr.actions ?? []).length} thao tác`,
      });
    }
    return opts;
  });

  const activeScreen = $derived(screens.find((s) => s.id === selectedScreenId) ?? null);

  const actionOptions = $derived.by<SelectOption[]>(() => {
    if (!activeScreen) return [];
    const opts: SelectOption[] = [{ value: '', label: 'Tất cả thao tác' }];
    for (const act of activeScreen.actions ?? []) {
      opts.push({ value: act.id, label: act.name || act.id });
    }
    return opts;
  });

  const generated = $derived.by(() => {
    const scope = { screenId: selectedScreenId || undefined, actionId: selectedActionId || undefined };
    if (mode === 'sequence') {
      return buildSequenceMermaid(handbook, scope);
    }
    return buildFlowchartMermaid(handbook, scope);
  });

  // Render Mermaid SVG purely client-side with htmlLabels: false so WKWebView canvas PNG export never taints
  $effect(() => {
    if (viewMode === 'storyboard') {
      svgHtml = '';
      renderError = '';
      rendering = false;
      return;
    }
    const src = generated.chart.trim();
    const theme = ui.theme;
    if (!src) {
      svgHtml = '';
      renderError = '';
      rendering = false;
      return;
    }

    let cancelled = false;
    rendering = true;
    renderError = '';

    void (async () => {
      try {
        const mod = await import('mermaid');
        const mermaid = mod.default;
        const isDark = theme === 'dark';
        mermaid.initialize({
          startOnLoad: false,
          securityLevel: 'strict',
          htmlLabels: false,
          theme: 'base',
          fontFamily: 'Source Sans 3, system-ui, sans-serif',
          flowchart: {
            useMaxWidth: false,
            curve: 'basis',
            padding: 14,
            nodeSpacing: 34,
            rankSpacing: 44,
          },
          sequence: {
            mirrorActors: false,
            useMaxWidth: false,
            wrap: true,
            messageMargin: 32,
          },
          themeVariables: isDark
            ? {
                darkMode: true,
                background: '#141414',
                primaryColor: '#1c1c1c',
                primaryTextColor: '#e6e6e6',
                primaryBorderColor: '#5b5b5b',
                lineColor: '#8d8d8d',
                secondaryColor: '#242424',
                tertiaryColor: '#1a1a1a',
                textColor: '#e6e6e6',
                mainBkg: '#1c1c1c',
                nodeBorder: '#5b5b5b',
                clusterBkg: '#181818',
                clusterBorder: '#434343',
                edgeLabelBackground: '#141414',
                actorBkg: '#1c1c1c',
                actorBorder: '#5b5b5b',
                actorTextColor: '#e6e6e6',
                signalColor: '#a3a3a3',
                signalTextColor: '#e6e6e6',
                noteBkgColor: '#242424',
                noteBorderColor: '#5b5b5b',
                noteTextColor: '#e6e6e6',
              }
            : {
                darkMode: false,
                background: '#f5f5f3',
                primaryColor: '#ffffff',
                primaryTextColor: '#1c1c1c',
                primaryBorderColor: '#a3a3a3',
                lineColor: '#525252',
                secondaryColor: '#efefef',
                tertiaryColor: '#f5f5f3',
                textColor: '#1c1c1c',
                mainBkg: '#ffffff',
                nodeBorder: '#a3a3a3',
                clusterBkg: '#f9f9f7',
                clusterBorder: '#d4d4d4',
                edgeLabelBackground: '#f5f5f3',
                actorBkg: '#ffffff',
                actorBorder: '#a3a3a3',
                actorTextColor: '#1c1c1c',
                signalColor: '#525252',
                signalTextColor: '#1c1c1c',
                noteBkgColor: '#efefef',
                noteBorderColor: '#a3a3a3',
                noteTextColor: '#1c1c1c',
              },
        });
        renderSeq += 1;
        const renderId = `${uid}-${renderSeq}`;
        const { svg } = await mermaid.render(renderId, src);
        if (!cancelled) {
          svgHtml = svg;
          renderError = '';
        }
      } catch (err) {
        if (!cancelled) {
          svgHtml = '';
          renderError = errMessage(err);
        }
      } finally {
        if (!cancelled) {
          rendering = false;
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  });

  function switchMode(next: VisualizeTabMode): void {
    viewMode = next;
    if (next !== 'storyboard') {
      mode = next;
    }
    if (next === 'sequence' && !selectedScreenId && screens.length > 0) {
      const preferred = initialScreenId && screens.some((s) => s.id === initialScreenId);
      selectedScreenId = preferred ? initialScreenId : screens[0].id;
      selectedActionId = '';
    }
  }

  async function handleCopyMermaid(): Promise<void> {
    if (!generated.chart.trim()) return;
    try {
      await copyText(generated.chart);
      copiedMermaid = true;
      if (copyMermaidTimer) clearTimeout(copyMermaidTimer);
      copyMermaidTimer = setTimeout(() => {
        copiedMermaid = false;
      }, 1800);
      toasts.success('Đã copy mã Mermaid.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Copy Mermaid' });
    }
  }

  function resolveSvgDimensions(svgEl: SVGSVGElement): { width: number; height: number } {
    const vb = svgEl.viewBox?.baseVal;
    if (vb && vb.width > 0 && vb.height > 0) {
      return { width: Math.ceil(vb.width), height: Math.ceil(vb.height) };
    }
    const rect = svgEl.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      return { width: Math.ceil(rect.width), height: Math.ceil(rect.height) };
    }
    return { width: 960, height: 540 };
  }

  async function handleCopyPng(): Promise<void> {
    if (!diagramContainerEl || copyingImage) return;
    const rawSvg = diagramContainerEl.querySelector('svg');
    if (!rawSvg) return;

    copyingImage = true;
    try {
      const { width, height } = resolveSvgDimensions(rawSvg);
      const clone = rawSvg.cloneNode(true) as SVGSVGElement;
      clone.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
      clone.setAttribute('width', String(width));
      clone.setAttribute('height', String(height));
      if (!clone.getAttribute('viewBox')) {
        clone.setAttribute('viewBox', `0 0 ${width} ${height}`);
      }

      const serialized = new XMLSerializer().serializeToString(clone);
      const dataUrl = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(serialized)}`;

      const img = await new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error('Không thể render SVG thành ảnh PNG.'));
        el.src = dataUrl;
      });

      const pad = 24;
      const totalW = width + pad * 2;
      const totalH = height + pad * 2;
      const scale = Math.min(2, 8192 / Math.max(totalW, totalH, 1));
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.floor(totalW * scale));
      canvas.height = Math.max(1, Math.floor(totalH * scale));
      const ctx = canvas.getContext('2d');
      if (!ctx) {
        throw new Error('Không khởi tạo được canvas vẽ ảnh.');
      }

      ctx.scale(scale, scale);
      ctx.fillStyle = ui.theme === 'dark' ? '#141414' : '#f5f5f3';
      ctx.fillRect(0, 0, totalW, totalH);
      ctx.drawImage(img, pad, pad, width, height);

      const rawSlug = normalize(handbook.featureName || 'so-do-nghiep-vu')
        .replace(/[^a-z0-9_-]+/g, '-')
        .replace(/^-+|-+$/g, '');
      const safeFile = `${rawSlug || 'so-do-nghiep-vu'}.png`;
      const outcome = await copyCanvasPng(canvas, safeFile);

      copiedImage = true;
      if (copyImageTimer) clearTimeout(copyImageTimer);
      copyImageTimer = setTimeout(() => {
        copiedImage = false;
      }, 1800);

      if (outcome === 'clipboard') {
        toasts.success('Đã copy ảnh PNG — dán thẳng vào Slack / Teams / Jira.');
      } else {
        toasts.success(`Đã tải xuống ảnh ${safeFile}`);
      }
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Xuất ảnh sơ đồ' });
    } finally {
      copyingImage = false;
    }
  }

  function modeButtonClass(target: VisualizeTabMode): string {
    if (viewMode === target) return 'bg-fg-strong text-bg';
    return 'text-muted hover:text-fg-strong';
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (expanded && e.key === 'Escape') {
      expanded = false;
    }
  }}
/>

<div class="flex min-h-0 flex-1 flex-col gap-3">
  <!-- Toolbar -->
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[6px] border border-line bg-surface px-3 py-2">
    <div class="flex flex-wrap items-center gap-2">
      <!-- 3 Modes -->
      <div class="inline-flex items-center gap-0.5 rounded-[5px] border border-line bg-bg p-0.5 text-[11px]">
        <button
          type="button"
          onclick={() => switchMode('storyboard')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {modeButtonClass('storyboard')}"
        >
          <Layers size={12} aria-hidden="true" />
          <span>Ảnh Figma &amp; 3 bước</span>
        </button>

        <button
          type="button"
          onclick={() => switchMode('flowchart')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {modeButtonClass('flowchart')}"
        >
          <Workflow size={12} aria-hidden="true" />
          <span>Sơ đồ luồng</span>
        </button>

        <button
          type="button"
          onclick={() => switchMode('sequence')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {modeButtonClass('sequence')}"
        >
          <GitBranch size={12} aria-hidden="true" />
          <span>Trình tự User ↔ FE ↔ BE</span>
        </button>
      </div>

      {#if viewMode !== 'storyboard'}
        <!-- Screen Scope -->
        {#if screenOptions.length > 0}
          <Select
            inputSize="xs"
            class="w-[190px] max-w-[230px]"
            ariaLabel="Phạm vi màn hình"
            options={screenOptions}
            bind:value={selectedScreenId}
            onvaluechange={() => (selectedActionId = '')}
            placeholder="Chọn màn hình…"
          />
        {/if}

        <!-- Action Scope -->
        {#if selectedScreenId && actionOptions.length > 1}
          <Select
            inputSize="xs"
            class="w-[190px] max-w-[230px]"
            ariaLabel="Phạm vi thao tác"
            options={actionOptions}
            bind:value={selectedActionId}
            placeholder="Tất cả thao tác"
          />
        {/if}

        {#if selectedScreenId}
          <Button
            size="xs"
            variant="ghost"
            icon={ArrowRight}
            onclick={() => onJumpToAction(selectedScreenId, selectedActionId || undefined)}
          >
            Mở chi tiết
          </Button>
        {/if}
      {:else}
        <span class="text-[11px] text-muted">
          Bấm vào số trên ảnh Figma hoặc thẻ bước bên phải để đối chiếu 2 chiều.
        </span>
      {/if}
    </div>

    {#if viewMode !== 'storyboard'}
    <!-- Right Controls: Zoom + Copy PNG + Copy Mermaid + Expand -->
    <div class="flex flex-wrap items-center gap-1.5">
      <div class="inline-flex items-center rounded-[5px] border border-line bg-bg px-1 py-0.5">
        <button
          type="button"
          onclick={() => (zoom = Math.max(0.5, Number((zoom - 0.15).toFixed(2))))}
          aria-label="Thu nhỏ sơ đồ"
          class="flex size-5 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <ZoomOut size={12} aria-hidden="true" />
        </button>
        <span class="min-w-[40px] text-center font-mono text-[10.5px] text-fg tabular-nums">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          onclick={() => (zoom = Math.min(2.2, Number((zoom + 0.15).toFixed(2))))}
          aria-label="Phóng to sơ đồ"
          class="flex size-5 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <ZoomIn size={12} aria-hidden="true" />
        </button>
      </div>

      <Button
        size="xs"
        variant="primary"
        icon={copiedImage ? Check : ImageIcon}
        loading={copyingImage}
        disabled={!svgHtml}
        onclick={() => void handleCopyPng()}
      >
        {copiedImage ? 'Đã copy PNG' : 'Copy ảnh PNG'}
      </Button>

      <Button
        size="xs"
        variant="outline"
        icon={copiedMermaid ? Check : Copy}
        disabled={!generated.chart}
        onclick={() => void handleCopyMermaid()}
      >
        {copiedMermaid ? 'Đã copy' : 'Copy Mermaid'}
      </Button>

      <Button
        size="xs"
        variant="outline"
        icon={Maximize2}
        disabled={!svgHtml}
        onclick={() => {
          modalZoom = 1;
          expanded = true;
        }}
        title="Phóng to toàn màn hình"
      >
        Phóng to
      </Button>
    </div>
    {/if}
  </div>

  {#if viewMode === 'storyboard'}
    <HandbookVisualBoard
      {taskId}
      {handbook}
      {figmaScreens}
      {initialScreenId}
      {onJumpToAction}
      {onJumpToGaps}
    />
  {:else}
    <!-- Stage 1 Hint when Sequence lacks Stage 2 APIs -->
    {#if mode === 'sequence' && !generated.hasApis && !hasCodeMap && !generated.emptyReason}
      <div class="flex shrink-0 items-center gap-2 rounded-[6px] border border-warning/35 bg-warning-soft/45 px-3 py-1.5 text-[11.5px] text-fg">
        <AlertTriangle size={13} class="shrink-0 text-warning" aria-hidden="true" />
        <span>Đang vẽ theo TLNV — bấm <strong>Ghép Code &amp; API</strong> ở thanh trên để hiện thêm Endpoint &amp; tên trường thật.</span>
      </div>
    {/if}

    <!-- Canvas Container -->
    <div class="flex min-h-0 flex-1 flex-col rounded-[6px] border border-line bg-surface">
      {#if generated.title || generated.subtitle}
        <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line/70 px-3.5 py-2">
          <span class="text-[12px] font-semibold text-fg-strong">{generated.title}</span>
          {#if generated.subtitle}
            <span class="text-[11px] text-muted">{generated.subtitle}</span>
          {/if}
        </div>
      {/if}

      <div class="min-h-0 flex-1 overflow-auto p-4">
        {#if generated.emptyReason}
          <div class="flex h-full items-center justify-center py-8">
            <EmptyState compact icon={Workflow} title="Chưa thể vẽ sơ đồ" description={generated.emptyReason} />
          </div>
        {:else if rendering && !svgHtml}
          <div class="flex h-full items-center justify-center gap-2 py-8 font-mono text-[11.5px] text-muted">
            <BrailleSpinner label="Đang dựng sơ đồ" />
            <span>Đang dựng sơ đồ trực quan…</span>
          </div>
        {:else if renderError}
          <div class="rounded-[6px] border border-danger/40 bg-danger-soft/30 p-3">
            <p class="text-[12px] font-medium text-danger">Không thể dựng sơ đồ Mermaid: {renderError}</p>
            <pre class="mt-2 overflow-x-auto rounded-[4px] border border-line bg-bg p-2.5 font-mono text-[11px] text-fg">{generated.chart}</pre>
          </div>
        {:else if svgHtml && !expanded}
          <div bind:this={diagramContainerEl} class="inline-block min-w-full" style={`zoom: ${zoom};`}>
            {@html svgHtml}
          </div>
        {:else if svgHtml && expanded}
          <p class="py-6 text-center text-[11.5px] text-muted">Sơ đồ đang mở ở chế độ phóng to…</p>
        {/if}
      </div>
    </div>
  {/if}
</div>

<!-- Fullscreen Meeting View Modal -->
{#if expanded && svgHtml}
  <div
    role="dialog"
    aria-modal="true"
    aria-label={generated.title || 'Xem phóng to sơ đồ nghiệp vụ'}
    class="fixed inset-0 z-[70] flex flex-col bg-bg/95"
  >
    <div class="flex h-11 shrink-0 items-center justify-between border-b border-line px-4">
      <span class="text-[12.5px] font-semibold text-fg-strong">{generated.title}</span>
      <div class="flex items-center gap-1.5">
        <button
          type="button"
          onclick={() => (modalZoom = Math.max(0.5, Number((modalZoom - 0.15).toFixed(2))))}
          aria-label="Thu nhỏ sơ đồ"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted transition-colors hover:text-fg-strong"
        >
          <ZoomOut size={13} />
        </button>
        <span class="min-w-[42px] text-center font-mono text-[11px] text-fg tabular-nums">
          {Math.round(modalZoom * 100)}%
        </span>
        <button
          type="button"
          onclick={() => (modalZoom = Math.min(2.5, Number((modalZoom + 0.15).toFixed(2))))}
          aria-label="Phóng to sơ đồ"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted transition-colors hover:text-fg-strong"
        >
          <ZoomIn size={13} />
        </button>
        <Button
          size="xs"
          variant="primary"
          icon={copiedImage ? Check : ImageIcon}
          loading={copyingImage}
          onclick={() => void handleCopyPng()}
        >
          {copiedImage ? 'Đã copy PNG' : 'Copy PNG'}
        </Button>
        <Button
          size="xs"
          variant="outline"
          icon={copiedMermaid ? Check : Copy}
          onclick={() => void handleCopyMermaid()}
        >
          {copiedMermaid ? 'Đã copy' : 'Copy Mermaid'}
        </Button>
        <button
          type="button"
          onclick={() => (expanded = false)}
          aria-label="Đóng xem phóng to"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted transition-colors hover:text-fg-strong"
        >
          <X size={14} />
        </button>
      </div>
    </div>

    <div class="flex min-h-0 flex-1 overflow-auto p-8">
      <div bind:this={diagramContainerEl} class="m-auto" style={`zoom: ${modalZoom};`}>
        {@html svgHtml}
      </div>
    </div>
  </div>
{/if}
