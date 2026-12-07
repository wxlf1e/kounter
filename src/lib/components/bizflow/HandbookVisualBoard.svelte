<script lang="ts">
  import {
    AlertTriangle,
    ArrowRight,
    Check,
    CheckCircle2,
    Crosshair,
    Image as ImageIcon,
    ImageOff,
    Layers,
    Maximize2,
    RotateCcw,
    Server,
    X,
    ZoomIn,
    ZoomOut,
  } from '@lucide/svelte';
  import { onDestroy, untrack } from 'svelte';
  import { api, taskFileUrl } from '../../api';
  import type {
    BusinessHandbook,
    HandbookFigmaScreenInfo,
    HandbookScreen,
  } from '../../bizflowHandbook';
  import {
    buildActionStorySteps,
    buildScreenStoryboardSummaries,
    buildVisualPinsForScreen,
    resolveLinkedFigmaScreens,
    type BizflowVisualMapResponse,
    type FigmaScreenBoxes,
    type HandbookPinOverride,
    type VisualPin,
  } from '../../bizflowVisualMap';
  import { copyCanvasPng } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import { errMessage, normalize, type Tone } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';
  import EmptyState from '../ui/EmptyState.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';

  interface Props {
    taskId: string;
    handbook: BusinessHandbook;
    figmaScreens: HandbookFigmaScreenInfo[];
    initialScreenId?: string;
    onJumpToAction: (screenId: string, actionId?: string) => void;
    onJumpToGaps?: () => void;
  }

  let {
    taskId,
    handbook,
    figmaScreens,
    initialScreenId = '',
    onJumpToAction,
    onJumpToGaps,
  }: Props = $props();

  let loadingMap = $state(false);
  let pins = $state<HandbookPinOverride[]>([]);
  let figmaBoxesByScreen = $state<Record<string, FigmaScreenBoxes>>({});

  let selectedScreenId = $state('');
  let selectedFigmaId = $state('');
  let actionFilter = $state<'all' | 'on_load' | string>('all');
  let activePinKey = $state('');
  let placingPinKey = $state('');
  let savingPin = $state(false);

  let zoom = $state(1);
  let expanded = $state(false);
  let modalZoom = $state(1);
  let copyingImage = $state(false);
  let copiedImage = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  let stageImgEl = $state<HTMLImageElement | null>(null);
  let stepElById: Record<string, HTMLElement> = {};

  onDestroy(() => {
    if (copyTimer) clearTimeout(copyTimer);
  });

  const screens = $derived(handbook.screens ?? []);
  const storyboardSummaries = $derived(buildScreenStoryboardSummaries(handbook, figmaScreens));

  // Load Figma IR bounding boxes and manual pin overrides when taskId changes
  let loadedTaskId = '';
  $effect(() => {
    const tid = taskId;
    if (!tid) return;
    if (tid === loadedTaskId) return;
    loadedTaskId = tid;
    untrack(() => void loadVisualMap(tid));
  });

  async function loadVisualMap(tid: string): Promise<void> {
    loadingMap = true;
    try {
      const res = await api<BizflowVisualMapResponse>(`/api/tasks/${encodeURIComponent(tid)}/bizflow/visual-map`);
      if (tid !== taskId) return;
      pins = res.pins ?? [];
      figmaBoxesByScreen = res.figmaBoxesByScreen ?? {};
    } catch {
      if (tid === taskId) {
        pins = [];
        figmaBoxesByScreen = {};
      }
    } finally {
      if (tid === taskId) loadingMap = false;
    }
  }

  // Keep selectedScreenId valid
  $effect(() => {
    if (screens.length === 0) {
      selectedScreenId = '';
      return;
    }
    if (screens.some((s) => s.id === selectedScreenId)) return;
    const preferred = initialScreenId && screens.some((s) => s.id === initialScreenId);
    selectedScreenId = preferred ? initialScreenId : screens[0].id;
  });

  const activeScreen = $derived<HandbookScreen | null>(
    screens.find((s) => s.id === selectedScreenId) ?? screens[0] ?? null,
  );

  const linkedFigmaOptions = $derived.by<HandbookFigmaScreenInfo[]>(() => {
    if (!activeScreen) return [];
    const matched = resolveLinkedFigmaScreens(activeScreen, figmaScreens);
    if (matched.length > 0) return matched;
    return figmaScreens.filter((f) => Boolean(f.hasReferencePng));
  });

  const figmaSelectOptions = $derived.by<SelectOption[]>(() =>
    linkedFigmaOptions.map((f) => ({
      value: f.id,
      label: f.name || f.id,
      hint: f.frameRole || 'screen',
    })),
  );

  // Auto-select best matching Figma frame when activeScreen or options change
  $effect(() => {
    if (linkedFigmaOptions.length === 0) {
      selectedFigmaId = '';
      return;
    }
    if (linkedFigmaOptions.some((f) => f.id === selectedFigmaId)) return;
    const withImg = linkedFigmaOptions.find((f) => Boolean(f.hasReferencePng));
    selectedFigmaId = withImg?.id ?? linkedFigmaOptions[0].id;
  });

  const activeFigmaFrame = $derived<HandbookFigmaScreenInfo | null>(
    linkedFigmaOptions.find((f) => f.id === selectedFigmaId) ?? linkedFigmaOptions[0] ?? null,
  );

  const activeFigmaImgUrl = $derived.by(() => {
    if (!activeFigmaFrame || !activeFigmaFrame.hasReferencePng) return '';
    return taskFileUrl(taskId, `screens/${activeFigmaFrame.id}/reference.png`);
  });

  const activeBoxes = $derived(
    activeFigmaFrame ? (figmaBoxesByScreen[activeFigmaFrame.id]?.boxes ?? []) : [],
  );

  const screenPins = $derived.by<VisualPin[]>(() => {
    if (!activeScreen) return [];
    return buildVisualPinsForScreen(
      activeScreen,
      handbook.gaps ?? [],
      activeFigmaFrame?.id ?? '',
      activeBoxes,
      pins,
    );
  });

  const placedPins = $derived(screenPins.filter((p) => p.source !== 'unplaced'));
  const storySteps = $derived.by(() => {
    if (!activeScreen) return [];
    return buildActionStorySteps(activeScreen, screenPins, handbook.gaps ?? []);
  });

  const hasOnLoadSteps = $derived(storySteps.some((s) => s.isOnLoad));

  const visibleSteps = $derived.by(() => {
    if (actionFilter === 'all') return storySteps;
    if (actionFilter === 'on_load') return storySteps.filter((s) => s.isOnLoad);
    return storySteps.filter((s) => s.actionId === actionFilter);
  });

  const placingPinObj = $derived(
    placingPinKey ? (screenPins.find((p) => p.pinKey === placingPinKey) ?? null) : null,
  );

  function selectScreen(screenId: string): void {
    selectedScreenId = screenId;
    selectedFigmaId = '';
    actionFilter = 'all';
    activePinKey = '';
    placingPinKey = '';
  }

  function registerStepEl(node: HTMLElement, actionId: string) {
    stepElById[actionId] = node;
    return {
      destroy() {
        if (stepElById[actionId] === node) {
          delete stepElById[actionId];
        }
      },
    };
  }

  function highlightPin(pin: VisualPin, scrollRight = false): void {
    activePinKey = pin.pinKey;
    if (scrollRight && actionFilter !== 'all' && actionFilter !== pin.actionId) {
      if (!(actionFilter === 'on_load' && storySteps.find((s) => s.actionId === pin.actionId)?.isOnLoad)) {
        actionFilter = 'all';
      }
    }
    if (scrollRight) {
      const targetEl = stepElById[pin.actionId];
      if (targetEl) {
        targetEl.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
      }
    }
  }

  function startPlacingPin(pin: VisualPin): void {
    if (!activeFigmaFrame || !activeFigmaImgUrl) {
      toasts.error('Màn hình này chưa có ảnh Figma để ghim vị trí.');
      return;
    }
    activePinKey = pin.pinKey;
    placingPinKey = pin.pinKey;
  }

  async function handleImageStageClick(e: MouseEvent): Promise<void> {
    if (!placingPinKey || !activeFigmaFrame || !stageImgEl || savingPin) return;
    const rect = stageImgEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const clickX = Math.max(0, Math.min(0.94, (e.clientX - rect.left) / rect.width));
    const clickY = Math.max(0, Math.min(0.96, (e.clientY - rect.top) / rect.height));
    const pinW = 0.1;
    const pinH = 0.04;
    const boxX = Math.max(0, Math.min(1 - pinW, clickX - pinW / 2));
    const boxY = Math.max(0, Math.min(1 - pinH, clickY - pinH / 2));

    savingPin = true;
    const targetPinKey = placingPinKey;
    const targetFigmaId = activeFigmaFrame.id;
    try {
      const res = await api<{ ok: boolean; pins: HandbookPinOverride[] }>(
        `/api/tasks/${encodeURIComponent(taskId)}/bizflow/pins`,
        {
          method: 'PUT',
          body: {
            pinKey: targetPinKey,
            figmaScreenId: targetFigmaId,
            x: boxX,
            y: boxY,
            w: pinW,
            h: pinH,
            remove: false,
          },
        },
      );
      pins = res.pins ?? [];
      activePinKey = targetPinKey;
      placingPinKey = '';
      toasts.success('Đã ghim vị trí lên ảnh Figma.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Ghim vị trí trên Figma' });
    } finally {
      savingPin = false;
    }
  }

  async function resetManualPin(pin: VisualPin): Promise<void> {
    if (!activeFigmaFrame || savingPin) return;
    savingPin = true;
    try {
      const res = await api<{ ok: boolean; pins: HandbookPinOverride[] }>(
        `/api/tasks/${encodeURIComponent(taskId)}/bizflow/pins`,
        {
          method: 'PUT',
          body: {
            pinKey: pin.pinKey,
            figmaScreenId: activeFigmaFrame.id,
            remove: true,
          },
        },
      );
      pins = res.pins ?? [];
      toasts.success('Đã đưa về vị trí tự động.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Đặt lại ghim' });
    } finally {
      savingPin = false;
    }
  }

  function pinFillColor(pin: VisualPin): string {
    if (pin.kind === 'output') return 'rgba(22, 163, 74, 0.16)';
    return 'rgba(2, 132, 199, 0.16)';
  }

  function pinBorderColor(pin: VisualPin): string {
    if (pin.warningCount > 0) return '#d97706';
    if (pin.kind === 'output') return '#16a34a';
    return '#0284c7';
  }

  function pinBadgeBgClass(pin: VisualPin): string {
    if (pin.warningCount > 0) return 'bg-[#d97706] text-white';
    if (pin.kind === 'output') return 'bg-[#16a34a] text-white';
    return 'bg-[#0284c7] text-white';
  }

  function pinChipClass(pin: VisualPin): string {
    const isActive = activePinKey === pin.pinKey || placingPinKey === pin.pinKey;
    if (isActive) {
      return 'border-fg-strong bg-surface-2 ring-1 ring-fg-strong/40';
    }
    return 'border-line bg-bg hover:border-line-strong hover:bg-surface-2';
  }

  function responseStatusLabel(status: string): string {
    if (status === 'ok') return 'Khớp';
    if (status === 'missing') return 'Chưa có';
    if (status === 'mismatch') return 'Lệch';
    return 'Theo TL';
  }

  function responseStatusTone(status: string): Tone {
    if (status === 'ok') return 'success';
    if (status === 'missing') return 'warning';
    if (status === 'mismatch') return 'danger';
    return 'info';
  }

  function thumbUrl(frame: HandbookFigmaScreenInfo | null): string {
    if (!frame || !frame.hasReferencePng) return '';
    return taskFileUrl(taskId, `screens/${frame.id}/reference.png`);
  }

  async function loadSafeImageElement(url: string): Promise<HTMLImageElement> {
    const res = await fetch(url);
    if (!res.ok) throw new Error(`Không tải được ảnh tham chiếu (${res.status}).`);
    const blob = await res.blob();
    const dataUrl = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        if (typeof reader.result === 'string') resolve(reader.result);
        else reject(new Error('Không đọc được dữ liệu ảnh.'));
      };
      reader.onerror = () => reject(new Error('Lỗi đọc dữ liệu ảnh.'));
      reader.readAsDataURL(blob);
    });
    return new Promise<HTMLImageElement>((resolve, reject) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => reject(new Error('Không dựng được ảnh để xuất PNG.'));
      img.src = dataUrl;
    });
  }

  async function handleCopyAnnotatedPng(): Promise<void> {
    if (!activeFigmaImgUrl || copyingImage) return;
    copyingImage = true;
    try {
      const img = await loadSafeImageElement(activeFigmaImgUrl);
      const naturalW = img.naturalWidth || 1200;
      const naturalH = img.naturalHeight || 800;
      const targetImgW = Math.min(1400, Math.max(820, naturalW));
      const scaleRatio = targetImgW / naturalW;
      const targetImgH = Math.round(naturalH * scaleRatio);

      const legendRows = placedPins.slice(0, 16);
      const rowHeight = 26;
      const legendH = legendRows.length > 0 ? 36 + Math.ceil(legendRows.length / 2) * rowHeight + 16 : 0;

      const pad = 20;
      const canvas = document.createElement('canvas');
      canvas.width = targetImgW + pad * 2;
      canvas.height = targetImgH + legendH + pad * 2;
      const ctx = canvas.getContext('2d');
      if (!ctx) throw new Error('Không khởi tạo được canvas vẽ ảnh.');

      const isDark = ui.theme === 'dark';
      ctx.fillStyle = isDark ? '#141414' : '#f5f5f3';
      ctx.fillRect(0, 0, canvas.width, canvas.height);

      ctx.drawImage(img, pad, pad, targetImgW, targetImgH);

      for (const pin of placedPins) {
        const bx = pad + pin.x * targetImgW;
        const by = pad + pin.y * targetImgH;
        const bw = Math.max(pin.w * targetImgW, 24);
        const bh = Math.max(pin.h * targetImgH, 20);
        const color = pinBorderColor(pin);

        ctx.fillStyle = pinFillColor(pin);
        ctx.fillRect(bx, by, bw, bh);
        ctx.strokeStyle = color;
        ctx.lineWidth = 2.5;
        ctx.strokeRect(bx, by, bw, bh);

        const cx = Math.max(pad + 12, Math.min(pad + targetImgW - 12, bx));
        const cy = Math.max(pad + 12, Math.min(pad + targetImgH - 12, by));
        ctx.beginPath();
        ctx.arc(cx, cy, 12, 0, Math.PI * 2);
        ctx.fillStyle = color;
        ctx.fill();
        ctx.strokeStyle = '#ffffff';
        ctx.lineWidth = 2;
        ctx.stroke();

        ctx.fillStyle = '#ffffff';
        ctx.font = 'bold 12px system-ui, sans-serif';
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillText(String(pin.number), cx, cy + 0.5);
      }

      if (legendRows.length > 0) {
        const ly = pad + targetImgH + 14;
        ctx.fillStyle = isDark ? '#e6e6e6' : '#1c1c1c';
        ctx.font = '600 13px system-ui, sans-serif';
        ctx.textAlign = 'left';
        ctx.textBaseline = 'top';
        ctx.fillText(
          `Chú thích: ${activeScreen?.name || 'Màn hình'} (${legendRows.length} vị trí)`,
          pad,
          ly,
        );

        const halfW = (targetImgW - 16) / 2;
        for (let i = 0; i < legendRows.length; i++) {
          const pin = legendRows[i];
          const col = i % 2;
          const row = Math.floor(i / 2);
          const lx = pad + col * (halfW + 16);
          const itemY = ly + 26 + row * rowHeight;
          const fieldNote = pin.apiField ? ` (${pin.apiField})` : '';
          const txt = `${pin.number}. ${pin.label}${fieldNote}`;

          ctx.beginPath();
          ctx.arc(lx + 8, itemY + 7, 8, 0, Math.PI * 2);
          ctx.fillStyle = pinBorderColor(pin);
          ctx.fill();
          ctx.fillStyle = '#ffffff';
          ctx.font = 'bold 10px system-ui, sans-serif';
          ctx.textAlign = 'center';
          ctx.textBaseline = 'middle';
          ctx.fillText(String(pin.number), lx + 8, itemY + 7.5);

          ctx.fillStyle = isDark ? '#d4d4d8' : '#27272a';
          ctx.font = '12px system-ui, sans-serif';
          ctx.textAlign = 'left';
          ctx.textBaseline = 'middle';
          ctx.fillText(txt.slice(0, 62), lx + 22, itemY + 7.5, halfW - 26);
        }
      }

      const rawSlug = normalize(activeScreen?.name || handbook.featureName || 'anh-figma-chuthich')
        .replace(/[^a-z0-9_-]+/g, '-')
        .replace(/^-+|-+$/g, '');
      const outcome = await copyCanvasPng(canvas, `${rawSlug || 'figma-chuthich'}.png`);

      copiedImage = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedImage = false;
      }, 1800);

      if (outcome === 'clipboard') {
        toasts.success('Đã copy ảnh Figma gắn số chú thích vào clipboard.');
      } else {
        toasts.success('Đã tải xuống ảnh Figma chú thích.');
      }
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Xuất ảnh Figma chú thích' });
    } finally {
      copyingImage = false;
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === 'Escape') {
      if (placingPinKey) placingPinKey = '';
      if (expanded) expanded = false;
    }
  }}
/>

{#if screens.length === 0}
  <div class="flex flex-1 items-center justify-center rounded-[6px] border border-line bg-surface p-8">
    <EmptyState
      compact
      icon={Layers}
      title="Chưa có màn hình nào để hiển thị"
      description="Hãy chạy Tổng hợp TLNV + API để Kounter lập bản đồ từng màn hình và chỉ vào các vị trí trên ảnh Figma."
    />
  </div>
{:else}
  <div class="flex min-h-0 flex-1 flex-col gap-3">
    <!-- Dải thẻ tổng quan toàn tính năng (Storyboard) -->
    {#if storyboardSummaries.length > 0}
      <div class="flex shrink-0 items-stretch gap-2 overflow-x-auto pb-1">
        {#each storyboardSummaries as item, sIdx (item.screenId)}
          {@const isSelected = activeScreen?.id === item.screenId}
          {@const tUrl = thumbUrl(item.primaryFigmaScreen)}
          <button
            type="button"
            onclick={() => selectScreen(item.screenId)}
            class="flex w-[225px] shrink-0 items-center gap-2.5 rounded-[6px] border p-2 text-left transition-colors {isSelected
              ? 'border-fg-strong bg-surface shadow-sm'
              : 'border-line bg-surface/60 hover:border-line-strong hover:bg-surface'}"
          >
            <div class="flex h-12 w-16 shrink-0 items-center justify-center overflow-hidden rounded-[4px] border border-line bg-bg">
              {#if tUrl}
                <img src={tUrl} alt={item.name} class="h-full w-full object-cover object-top" />
              {:else}
                <Layers size={15} class="text-muted" aria-hidden="true" />
              {/if}
            </div>
            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-1">
                <span class="text-[10px] font-mono text-muted">#{sIdx + 1}</span>
                <span class="truncate text-[11.5px] font-semibold text-fg-strong">{item.name}</span>
              </div>
              <div class="mt-1 flex flex-wrap items-center gap-1 text-[10px]">
                {#if item.onLoadApiCount > 0}
                  <span class="rounded-[3px] bg-info-soft px-1 py-0 text-info">
                    {item.onLoadApiCount} mở màn
                  </span>
                {/if}
                <span class="rounded-[3px] bg-surface-2 px-1 py-0 text-muted">
                  {item.userActionCount} nút
                </span>
                {#if item.openGapCount > 0}
                  <span class="rounded-[3px] bg-warning-soft px-1 py-0 font-medium text-warning">
                    ⚠ {item.openGapCount} chưa rõ
                  </span>
                {/if}
              </div>
            </div>
          </button>
        {/each}
      </div>
    {/if}

    <!-- Giao diện 2 cột kiểu sách giáo khoa -->
    <div class="grid min-h-0 flex-1 grid-cols-1 gap-3 lg:grid-cols-[minmax(0,1.05fr)_minmax(0,1fr)]">
      <!-- Nửa trái: Ảnh Figma đánh số ① ② ③ -->
      <div class="flex min-h-0 flex-col rounded-[6px] border border-line bg-surface">
        <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line px-3 py-2">
          <div class="flex min-w-0 flex-wrap items-center gap-2">
            <span class="text-[11.5px] font-semibold text-fg-strong">Ảnh Figma chú thích</span>
            {#if figmaSelectOptions.length > 0}
              <Select
                inputSize="xs"
                class="w-[180px] max-w-[220px]"
                ariaLabel="Chọn frame Figma"
                options={figmaSelectOptions}
                bind:value={selectedFigmaId}
                placeholder="Chọn frame Figma…"
              />
            {/if}
            {#if loadingMap}
              <span class="text-[10.5px] text-muted">Đang dò tọa độ…</span>
            {/if}
          </div>

          {#if activeFigmaImgUrl}
            <div class="flex items-center gap-1.5">
              <div class="inline-flex items-center rounded-[5px] border border-line bg-bg px-1 py-0.5">
                <button
                  type="button"
                  onclick={() => (zoom = Math.max(0.5, Number((zoom - 0.15).toFixed(2))))}
                  aria-label="Thu nhỏ ảnh Figma"
                  class="flex size-5 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
                >
                  <ZoomOut size={11} />
                </button>
                <span class="min-w-[36px] text-center font-mono text-[10px] text-fg tabular-nums">
                  {Math.round(zoom * 100)}%
                </span>
                <button
                  type="button"
                  onclick={() => (zoom = Math.min(2, Number((zoom + 0.15).toFixed(2))))}
                  aria-label="Phóng to ảnh Figma"
                  class="flex size-5 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
                >
                  <ZoomIn size={11} />
                </button>
              </div>

              <Button
                size="xs"
                variant="primary"
                icon={copiedImage ? Check : ImageIcon}
                loading={copyingImage}
                onclick={() => void handleCopyAnnotatedPng()}
              >
                {copiedImage ? 'Đã copy PNG' : 'Copy ảnh PNG'}
              </Button>

              <Button
                size="xs"
                variant="outline"
                icon={Maximize2}
                onclick={() => {
                  modalZoom = 1;
                  expanded = true;
                }}
              >
                Phóng to
              </Button>
            </div>
          {/if}
        </div>

        {#if placingPinObj}
          <div class="flex shrink-0 items-center justify-between gap-2 border-b border-info/35 bg-info-soft/45 px-3 py-1.5 text-[11px] text-fg">
            <div class="flex items-center gap-1.5">
              <Crosshair size={13} class="shrink-0 text-info" aria-hidden="true" />
              <span>
                Đang ghim số <strong>#{placingPinObj.number} ({placingPinObj.label})</strong> — bấm trực tiếp vào đúng vị trí trên ảnh Figma bên dưới.
              </span>
            </div>
            <Button size="xs" variant="ghost" onclick={() => (placingPinKey = '')}>Hủy</Button>
          </div>
        {/if}

        <div class="min-h-0 flex-1 overflow-auto bg-bg/60 p-3">
          {#if !activeFigmaImgUrl}
            <div class="flex h-full flex-col items-center justify-center gap-2 py-10 text-center">
              <ImageOff size={22} class="text-muted opacity-60" aria-hidden="true" />
              <p class="text-[12px] font-medium text-fg-strong">Màn hình này chưa có ảnh Figma đính kèm</p>
              <p class="max-w-sm text-[11.5px] leading-relaxed text-muted">
                Hãy đồng bộ màn hình từ plugin Figma của Feature để tự động đánh số vị trí trường dữ liệu và nút bấm ngay trên ảnh. Bạn vẫn xem được đầy đủ 3 bước bên phải.
              </p>
            </div>
          {:else}
            <div class="inline-block min-w-full origin-top-left" style={`transform: scale(${zoom});`}>
              <div
                class="relative inline-block overflow-hidden rounded-[5px] border border-line bg-bg {placingPinKey ? 'cursor-crosshair' : ''}"
                role="presentation"
                onclick={(e) => void handleImageStageClick(e)}
              >
                <img
                  bind:this={stageImgEl}
                  src={activeFigmaImgUrl}
                  alt={activeFigmaFrame?.name || 'Ảnh Figma'}
                  class="block max-w-full select-none"
                />

                {#each placedPins as pin (pin.pinKey)}
                  {@const isActive = activePinKey === pin.pinKey}
                  {@const boxW = Math.max(pin.w * 100, 3.2)}
                  {@const boxH = Math.max(pin.h * 100, 2.8)}
                  <button
                    type="button"
                    onclick={(e) => {
                      e.stopPropagation();
                      highlightPin(pin, true);
                    }}
                    onmouseenter={() => (activePinKey = pin.pinKey)}
                    title={`${pin.number}. ${pin.label}${pin.apiField ? ` (${pin.apiField})` : ''}`}
                    style={`left:${pin.x * 100}%;top:${pin.y * 100}%;width:${boxW}%;height:${boxH}%;background:${pinFillColor(pin)};border-color:${pinBorderColor(pin)};`}
                    class="group absolute rounded-[3px] border-2 text-left transition-opacity {isActive ? 'z-20 ring-2 ring-white shadow-md' : 'z-10 opacity-90 hover:opacity-100'}"
                  >
                    <span
                      class="absolute -top-2.5 -left-2.5 inline-flex size-5 items-center justify-center rounded-full border border-white text-[10px] font-bold shadow-sm {pinBadgeBgClass(pin)}"
                    >
                      {pin.number}
                    </span>
                  </button>
                {/each}
              </div>
            </div>
          {/if}
        </div>

        <!-- Chú giải màu ngắn gọn dưới ảnh -->
        <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-line px-3 py-1.5 text-[10.5px] text-muted">
          <div class="flex flex-wrap items-center gap-3">
            <span class="inline-flex items-center gap-1">
              <span class="inline-block size-2.5 rounded-full bg-[#16a34a]"></span>
              Dữ liệu máy chủ trả về
            </span>
            <span class="inline-flex items-center gap-1">
              <span class="inline-block size-2.5 rounded-full bg-[#0284c7]"></span>
              Nút bấm / Ô nhập liệu
            </span>
            <span class="inline-flex items-center gap-1">
              <span class="inline-block size-2.5 rounded-full bg-[#d97706]"></span>
              Vùng có điểm chưa rõ
            </span>
          </div>
          {#if activePinKey}
            {@const chosenPin = screenPins.find((p) => p.pinKey === activePinKey)}
            {#if chosenPin && chosenPin.source === 'manual'}
              <button
                type="button"
                onclick={() => void resetManualPin(chosenPin)}
                class="inline-flex items-center gap-1 text-[10.5px] text-info hover:underline"
              >
                <RotateCcw size={10} />
                <span>Đặt lại số #{chosenPin.number}</span>
              </button>
            {/if}
          {/if}
        </div>
      </div>

      <!-- Nửa phải: Dòng chuyện 3 bước dễ hiểu -->
      <div class="flex min-h-0 flex-col rounded-[6px] border border-line bg-surface">
        <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line px-3 py-2">
          <div class="flex flex-wrap items-center gap-1">
            <button
              type="button"
              onclick={() => (actionFilter = 'all')}
              class="rounded-[4px] px-2 py-0.5 text-[11px] font-medium transition-colors {actionFilter === 'all' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong'}"
            >
              Tất cả ({storySteps.length})
            </button>
            {#if hasOnLoadSteps}
              <button
                type="button"
                onclick={() => (actionFilter = 'on_load')}
                class="rounded-[4px] px-2 py-0.5 text-[11px] font-medium transition-colors {actionFilter === 'on_load' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong'}"
              >
                Vừa mở màn hình
              </button>
            {/if}
            {#each storySteps as st (st.actionId)}
              {#if !st.isOnLoad}
                <button
                  type="button"
                  onclick={() => (actionFilter = st.actionId)}
                  class="max-w-[160px] truncate rounded-[4px] px-2 py-0.5 text-[11px] font-medium transition-colors {actionFilter === st.actionId ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong'}"
                >
                  {st.actionName}
                </button>
              {/if}
            {/each}
          </div>

          {#if activeScreen}
            <Button
              size="xs"
              variant="ghost"
              icon={ArrowRight}
              onclick={() => onJumpToAction(activeScreen.id, visibleSteps[0]?.actionId)}
            >
              Chi tiết kỹ thuật
            </Button>
          {/if}
        </div>

        <div class="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto p-3">
          <!-- Quy tắc hiển thị chung của màn hình -->
          {#if activeScreen && (activeScreen.uiDisplayRules ?? []).length > 0}
            <div class="rounded-[6px] border border-line bg-bg/70 p-2.5">
              <div class="text-[11px] font-semibold text-fg-strong">Quy tắc ẩn/hiện trên màn hình này</div>
              <ul class="mt-1 list-disc space-y-0.5 pl-4 text-[11.5px] text-fg">
                {#each activeScreen.uiDisplayRules ?? [] as rule, rIdx (`scr-rule-${rIdx}`)}
                  <li>{rule}</li>
                {/each}
              </ul>
            </div>
          {/if}

          {#if visibleSteps.length === 0}
            <div class="rounded-[6px] border border-line bg-bg p-4 text-center text-[11.5px] text-muted">
              Chưa có bước xử lý chi tiết nào cho màn hình này.
            </div>
          {:else}
            {#each visibleSteps as step (step.actionId)}
              <div
                use:registerStepEl={step.actionId}
                class="flex flex-col gap-2 rounded-[6px] border border-line bg-bg p-2.5"
              >
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-1.5">
                    {#if step.isOnLoad}
                      <Badge tone="accent">Mở màn</Badge>
                    {:else if step.isBackground}
                      <Badge tone="neutral">Chạy nền</Badge>
                    {:else}
                      <Badge tone="info">Thao tác</Badge>
                    {/if}
                    <span class="text-[12px] font-semibold text-fg-strong">{step.actionName}</span>
                  </div>
                  <button
                    type="button"
                    onclick={() => activeScreen && onJumpToAction(activeScreen.id, step.actionId)}
                    class="text-[10.5px] text-info hover:underline"
                  >
                    Xem bảng chi tiết →
                  </button>
                </div>

                <!-- 3 ô thẳng hàng: 1. Khi nào -> 2. Hỏi máy chủ -> 3. Màn hình phản ứng -->
                <div class="grid grid-cols-1 gap-2 xl:grid-cols-3">
                  <!-- Bước 1 -->
                  <div class="flex flex-col gap-1.5 rounded-[5px] border border-line bg-surface p-2">
                    <span class="text-[10px] font-semibold uppercase tracking-wide text-muted">
                      1. Khi nào?
                    </span>
                    <p class="text-[11.5px] font-medium text-fg-strong">{step.whenLabel}</p>

                    {#if step.inputPins.length > 0}
                      <div class="mt-0.5 flex flex-wrap gap-1">
                        {#each step.inputPins as pin (pin.pinKey)}
                          <div class="inline-flex max-w-full items-center gap-1 rounded-[4px] border px-1.5 py-0.5 text-[10.5px] {pinChipClass(pin)}">
                            <button
                              type="button"
                              onclick={() => highlightPin(pin)}
                              onmouseenter={() => (activePinKey = pin.pinKey)}
                              class="inline-flex min-w-0 items-center gap-1 text-left"
                            >
                              <span class="inline-flex size-4 shrink-0 items-center justify-center rounded-full text-[9.5px] font-bold {pinBadgeBgClass(pin)}">
                                {pin.number}
                              </span>
                              <span class="truncate text-fg-strong">{pin.label}</span>
                            </button>
                            {#if activeFigmaImgUrl}
                              <button
                                type="button"
                                title={pin.source === 'unplaced' ? 'Ghim lên ảnh Figma' : 'Dời vị trí trên ảnh Figma'}
                                onclick={() => startPlacingPin(pin)}
                                class="shrink-0 text-muted hover:text-info"
                              >
                                <Crosshair size={10} />
                              </button>
                            {/if}
                          </div>
                        {/each}
                      </div>
                    {/if}
                  </div>

                  <!-- Bước 2 -->
                  <div class="flex flex-col gap-1.5 rounded-[5px] border border-line bg-surface p-2">
                    <span class="text-[10px] font-semibold uppercase tracking-wide text-muted">
                      2. Hỏi máy chủ
                    </span>
                    <div class="flex items-start gap-1.5">
                      <Server size={13} class="mt-0.5 shrink-0 text-info" aria-hidden="true" />
                      <p class="text-[11.5px] font-medium leading-snug text-fg-strong">
                        {step.serverTitle}
                      </p>
                    </div>
                    {#if step.apiBadges.length > 0}
                      <div class="flex flex-col gap-1 pt-0.5">
                        {#each step.apiBadges as ab, aIdx (`ab-${aIdx}`)}
                          <span class="break-all rounded-[4px] border border-line bg-bg px-1.5 py-0.5 font-mono text-[10px] text-fg">
                            {ab.method} {ab.endpoint}
                          </span>
                        {/each}
                      </div>
                    {/if}
                  </div>

                  <!-- Bước 3 -->
                  <div class="flex flex-col gap-1.5 rounded-[5px] border border-line bg-surface p-2">
                    <span class="text-[10px] font-semibold uppercase tracking-wide text-muted">
                      3. Màn hình phản ứng
                    </span>

                    {#if step.successPins.length > 0 || step.successRules.length > 0}
                      <div class="space-y-1">
                        <div class="flex items-center gap-1 text-[10.5px] font-medium text-success">
                          <CheckCircle2 size={11} aria-hidden="true" />
                          <span>Thành công</span>
                        </div>
                        {#if step.successPins.length > 0}
                          <div class="flex flex-wrap gap-1">
                            {#each step.successPins as pin (pin.pinKey)}
                              <div class="inline-flex max-w-full items-center gap-1 rounded-[4px] border px-1.5 py-0.5 text-[10.5px] {pinChipClass(pin)}">
                                <button
                                  type="button"
                                  onclick={() => highlightPin(pin)}
                                  onmouseenter={() => (activePinKey = pin.pinKey)}
                                  class="inline-flex min-w-0 items-center gap-1 text-left"
                                >
                                  <span class="inline-flex size-4 shrink-0 items-center justify-center rounded-full text-[9.5px] font-bold {pinBadgeBgClass(pin)}">
                                    {pin.number}
                                  </span>
                                  <span class="truncate text-fg-strong">{pin.label}</span>
                                </button>
                                {#if activeFigmaImgUrl}
                                  <button
                                    type="button"
                                    title={pin.source === 'unplaced' ? 'Ghim lên ảnh Figma' : 'Dời vị trí trên ảnh Figma'}
                                    onclick={() => startPlacingPin(pin)}
                                    class="shrink-0 text-muted hover:text-info"
                                  >
                                    <Crosshair size={10} />
                                  </button>
                                {/if}
                              </div>
                            {/each}
                          </div>
                        {/if}
                        {#each step.successRules.slice(0, 3) as sRule, sIdx (`sr-${sIdx}`)}
                          <p class="text-[11px] leading-snug text-fg">• {sRule}</p>
                        {/each}
                      </div>
                    {/if}

                    {#if step.emptyCases.length > 0}
                      <div class="space-y-0.5 border-t border-line/60 pt-1">
                        <div class="text-[10.5px] font-medium text-muted">Không có dữ liệu</div>
                        {#each step.emptyCases as ec, eIdx (`em-${eIdx}`)}
                          <div class="flex items-start justify-between gap-1.5 text-[11px] text-fg">
                            <span>• {ec.uiHandling || ec.condition}</span>
                            <Badge tone={responseStatusTone(ec.status)}>{responseStatusLabel(ec.status)}</Badge>
                          </div>
                        {/each}
                      </div>
                    {/if}

                    {#if step.errorCases.length > 0}
                      <div class="space-y-0.5 border-t border-line/60 pt-1">
                        <div class="text-[10.5px] font-medium text-danger">Khi máy chủ báo lỗi</div>
                        {#each step.errorCases as er, erIdx (`er-${erIdx}`)}
                          <div class="flex items-start justify-between gap-1.5 text-[11px] text-fg">
                            <span>• <strong>{er.condition}:</strong> {er.uiHandling}</span>
                            <Badge tone={responseStatusTone(er.status)}>{responseStatusLabel(er.status)}</Badge>
                          </div>
                        {/each}
                      </div>
                    {/if}

                    {#if step.openGaps.length > 0}
                      <div class="space-y-1 rounded-[4px] border border-warning/40 bg-warning-soft/35 p-1.5">
                        <div class="flex items-center justify-between gap-1 text-[10.5px] font-medium text-warning">
                          <span class="inline-flex items-center gap-1">
                            <AlertTriangle size={11} aria-hidden="true" />
                            Chưa rõ ({step.openGaps.length})
                          </span>
                          {#if onJumpToGaps}
                            <button type="button" onclick={onJumpToGaps} class="underline">
                              Mở danh sách
                            </button>
                          {/if}
                        </div>
                        {#each step.openGaps.slice(0, 2) as og (og.id)}
                          <p class="text-[10.5px] leading-snug text-fg">• {og.title}</p>
                        {/each}
                      </div>
                    {/if}
                  </div>
                </div>
              </div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}

<!-- Modal phóng to ảnh Figma đã đánh số -->
{#if expanded && activeFigmaImgUrl}
  <div
    role="dialog"
    aria-modal="true"
    aria-label={activeFigmaFrame?.name || 'Ảnh Figma chú thích'}
    class="fixed inset-0 z-[70] flex flex-col bg-bg/95"
  >
    <div class="flex h-11 shrink-0 items-center justify-between border-b border-line px-4">
      <span class="text-[12.5px] font-semibold text-fg-strong">
        {activeScreen?.name} — {activeFigmaFrame?.name}
      </span>
      <div class="flex items-center gap-1.5">
        <button
          type="button"
          onclick={() => (modalZoom = Math.max(0.5, Number((modalZoom - 0.15).toFixed(2))))}
          aria-label="Thu nhỏ ảnh"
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
          aria-label="Phóng to ảnh"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted transition-colors hover:text-fg-strong"
        >
          <ZoomIn size={13} />
        </button>
        <Button
          size="xs"
          variant="primary"
          icon={copiedImage ? Check : ImageIcon}
          loading={copyingImage}
          onclick={() => void handleCopyAnnotatedPng()}
        >
          {copiedImage ? 'Đã copy PNG' : 'Copy PNG'}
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

    <div class="flex min-h-0 flex-1 overflow-auto p-6">
      <div class="m-auto origin-top-left" style={`transform: scale(${modalZoom});`}>
        <div class="relative inline-block overflow-hidden rounded-[6px] border border-line bg-bg">
          <img src={activeFigmaImgUrl} alt={activeFigmaFrame?.name || 'Figma'} class="block max-w-none" />
          {#each placedPins as pin (pin.pinKey)}
            {@const boxW = Math.max(pin.w * 100, 3.2)}
            {@const boxH = Math.max(pin.h * 100, 2.8)}
            <div
              style={`left:${pin.x * 100}%;top:${pin.y * 100}%;width:${boxW}%;height:${boxH}%;background:${pinFillColor(pin)};border-color:${pinBorderColor(pin)};`}
              class="absolute rounded-[3px] border-2"
            >
              <span
                class="absolute -top-3 -left-3 inline-flex size-6 items-center justify-center rounded-full border border-white text-[11px] font-bold shadow-sm {pinBadgeBgClass(pin)}"
              >
                {pin.number}
              </span>
            </div>
          {/each}
        </div>
      </div>
    </div>
  </div>
{/if}
