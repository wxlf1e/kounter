<script module lang="ts">
  const imageCache = new Map<string, Promise<HTMLImageElement>>();

  function loadCachedImage(src: string): Promise<HTMLImageElement> {
    const existing = imageCache.get(src);
    if (existing) return existing;

    const p = new Promise<HTMLImageElement>((resolve, reject) => {
      const img = new Image();
      img.crossOrigin = 'anonymous';
      img.onload = () => resolve(img);
      img.onerror = () => {
        imageCache.delete(src);
        reject(new Error('Không tải được ảnh đối chiếu.'));
      };
      img.src = src;
    });

    if (imageCache.size >= 16) {
      const oldestKey = imageCache.keys().next().value;
      if (oldestKey) imageCache.delete(oldestKey);
    }
    imageCache.set(src, p);
    return p;
  }
</script>

<script lang="ts">
  import { ZoomIn } from '@lucide/svelte';
  import { computeCropRegion } from '../liveProof';
  import { ui } from '../stores/ui.svelte';
  import type { LiveNormRect } from '../types';
  import { cx } from '../utils';

  interface Props {
    src: string;
    rect?: LiveNormRect | null;
    tone?: 'error' | 'missing' | 'ok';
    label?: string;
    maxW?: number;
    maxH?: number;
    compact?: boolean;
    zoomable?: boolean;
  }

  let {
    src,
    rect = null,
    tone = 'error',
    label = '',
    maxW = 148,
    maxH = 48,
    compact = false,
    zoomable = false,
  }: Props = $props();

  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let loadedImg = $state<HTMLImageElement | null>(null);
  let loadFailed = $state(false);
  let dispW = $state(0);
  let dispH = $state(0);

  function strokeColorForTone(t: 'error' | 'missing' | 'ok'): string {
    if (t === 'ok') return '#22c55e';
    if (t === 'missing') return '#f59e0b';
    return '#ef4444';
  }

  function labelColorClass(t: 'error' | 'missing' | 'ok'): string {
    if (t === 'ok') return 'text-success';
    if (t === 'missing') return 'text-warning';
    return 'text-muted';
  }

  function drawAnnotatedCrop(
    canvas: HTMLCanvasElement,
    img: HTMLImageElement,
    region: NonNullable<ReturnType<typeof computeCropRegion>>,
    targetW: number,
    targetH: number,
    dpr: number,
    curTone: 'error' | 'missing' | 'ok',
    isCompact: boolean,
  ): void {
    canvas.width = Math.max(1, Math.round(targetW * dpr));
    canvas.height = Math.max(1, Math.round(targetH * dpr));
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.clearRect(0, 0, targetW, targetH);
    ctx.drawImage(img, region.sx, region.sy, region.sw, region.sh, 0, 0, targetW, targetH);

    const sx = targetW / region.sw;
    const sy = targetH / region.sh;
    const bx = Math.max(1, Math.round(region.boxX * sx));
    const by = Math.max(1, Math.round(region.boxY * sy));
    const bw = Math.max(4, Math.min(targetW - bx - 1, Math.round(region.boxW * sx)));
    const bh = Math.max(4, Math.min(targetH - by - 1, Math.round(region.boxH * sy)));

    ctx.save();
    ctx.strokeStyle = strokeColorForTone(curTone);
    ctx.lineWidth = isCompact ? 1.5 : 2;
    if (curTone === 'missing') {
      ctx.setLineDash([4, 3]);
    }
    ctx.strokeRect(bx, by, bw, bh);
    ctx.restore();
  }

  $effect(() => {
    const imgSrc = (src ?? '').trim();
    const targetRect = rect;
    const curTone = tone;
    const isCompact = compact;
    const curMaxW = maxW;
    const curMaxH = maxH;
    loadFailed = false;
    loadedImg = null;
    if (!imgSrc || !targetRect || !canvasEl) {
      dispW = 0;
      dispH = 0;
      return;
    }

    let cancelled = false;
    const targetCanvas = canvasEl;
    loadCachedImage(imgSrc)
      .then((img) => {
        if (cancelled) return;
        const padPx = isCompact ? 22 : 34;
        const minCropW = isCompact ? 150 : 220;
        const minCropH = isCompact ? 52 : 84;
        const region = computeCropRegion(img.naturalWidth, img.naturalHeight, targetRect, {
          padPx,
          minW: minCropW,
          minH: minCropH,
        });
        if (!region) {
          loadFailed = true;
          return;
        }
        const fitScale = Math.min(curMaxW / region.sw, curMaxH / region.sh);
        const w = Math.max(36, Math.round(region.sw * fitScale));
        const h = Math.max(22, Math.round(region.sh * fitScale));
        const dpr = typeof window !== 'undefined' ? Math.min(window.devicePixelRatio || 1, 2) : 1;
        dispW = w;
        dispH = h;
        loadedImg = img;
        drawAnnotatedCrop(targetCanvas, img, region, w, h, dpr, curTone, isCompact);
      })
      .catch(() => {
        if (!cancelled) {
          loadFailed = true;
          dispW = 0;
          dispH = 0;
        }
      });

    return () => {
      cancelled = true;
    };
  });

  function openZoomLightbox(): void {
    if (!zoomable || !loadedImg || !rect) return;
    const region = computeCropRegion(loadedImg.naturalWidth, loadedImg.naturalHeight, rect, {
      padPx: 64,
      minW: 420,
      minH: 180,
    });
    if (!region) return;
    const outCanvas = document.createElement('canvas');
    const zoomScale = Math.min(960 / region.sw, 540 / region.sh, 2);
    const outW = Math.max(200, Math.round(region.sw * zoomScale));
    const outH = Math.max(100, Math.round(region.sh * zoomScale));
    drawAnnotatedCrop(outCanvas, loadedImg, region, outW, outH, 1.5, tone, false);
    try {
      ui.lightboxSrc = outCanvas.toDataURL('image/png');
    } catch {
      // ignore canvas taint errors
    }
  }
</script>

{#if !src || !rect || loadFailed}
  <div
    class={cx(
      'flex items-center justify-center rounded-[4px] border border-dashed border-line bg-surface/40 px-2 font-mono text-[10px] text-muted',
      compact ? 'h-[42px] min-w-[84px]' : 'h-[68px] w-full',
    )}
  >
    {tone === 'missing' ? 'Chưa thấy trên Live' : 'Không có ảnh vùng này'}
  </div>
{:else if zoomable}
  <div class="flex flex-col gap-1">
    {#if label}
      <span class={cx('text-[10px] font-medium', labelColorClass(tone))}>{label}</span>
    {/if}
    <button
      type="button"
      onclick={openZoomLightbox}
      title="Bấm để phóng to vùng này"
      class="group relative inline-flex w-fit max-w-full cursor-zoom-in items-center justify-center overflow-hidden rounded-[4px] border border-line bg-bg p-0.5 transition-colors hover:border-line-strong"
    >
      <canvas
        bind:this={canvasEl}
        style={dispW > 0 ? `width: ${dispW}px; height: ${dispH}px;` : `max-width: ${maxW}px; max-height: ${maxH}px;`}
        class="block rounded-[2px]"
      ></canvas>
      <span class="pointer-events-none absolute right-1 bottom-1 inline-flex items-center justify-center rounded bg-bg/85 p-0.5 text-muted opacity-0 transition-opacity group-hover:opacity-100">
        <ZoomIn size={11} aria-hidden="true" />
      </span>
    </button>
  </div>
{:else}
  <div class="inline-flex flex-col gap-0.5">
    {#if label}
      <span class={cx('font-mono text-[9.5px]', labelColorClass(tone))}>{label}</span>
    {/if}
    <div class="inline-flex overflow-hidden rounded-[4px] border border-line bg-bg p-0.5">
      <canvas
        bind:this={canvasEl}
        style={dispW > 0 ? `width: ${dispW}px; height: ${dispH}px;` : `max-width: ${maxW}px; max-height: ${maxH}px;`}
        class="block rounded-[2px]"
      ></canvas>
    </div>
  </div>
{/if}
