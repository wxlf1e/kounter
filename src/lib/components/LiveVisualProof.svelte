<script lang="ts">
  import { AlertTriangle, Check, CheckCircle2, Copy, Wrench, X } from '@lucide/svelte';
  import {
    buildProofIndex,
    clampRectPct,
    detectSharedComponent,
    formatCssFixSnippet,
    matchKindLabel,
    summarizePropCounts,
    type ProofOverlayEntry,
  } from '../liveProof';
  import type { LiveAuditCheck } from '../types';
  import { cx } from '../utils';
  import { ui } from '../stores/ui.svelte';
  import LiveElementCrop from './LiveElementCrop.svelte';
  import Button from './ui/Button.svelte';

  type LayerMode = 'both' | 'errors' | 'ok';

  interface Props {
    refUrl: string;
    liveImgUrl: string;
    checks: LiveAuditCheck[];
    selectedCheckId: string;
    badgeById: Record<string, number>;
    onselect: (checkId: string) => void;
    oncopyfix: (check: LiveAuditCheck) => void;
    onfixsingle: (check: LiveAuditCheck) => void;
  }

  let {
    refUrl,
    liveImgUrl,
    checks,
    selectedCheckId,
    badgeById,
    onselect,
    oncopyfix,
    onfixsingle,
  }: Props = $props();

  let layerMode = $state<LayerMode>('both');

  const proofIndex = $derived(buildProofIndex(checks));
  const selectedCheck = $derived<LiveAuditCheck | null>(
    checks.find((c) => c.id === selectedCheckId) ?? null,
  );
  const selectedFixSnippet = $derived(selectedCheck ? formatCssFixSnippet(selectedCheck) : '');
  const selectedPropCounts = $derived(
    selectedCheck ? summarizePropCounts(selectedCheck) : { passed: 0, failed: 0 },
  );
  const selectedBadge = $derived<number | null>(
    selectedCheck ? (badgeById[selectedCheck.id] ?? null) : null,
  );
  const selectedSharedInfo = $derived(selectedCheck ? detectSharedComponent(selectedCheck) : null);

  const visibleOverlays = $derived.by<ProofOverlayEntry[]>(() => {
    if (layerMode === 'errors') return proofIndex.issueOverlays;
    if (layerMode === 'ok') return proofIndex.okOverlays;
    return [...proofIndex.okOverlays, ...proofIndex.issueOverlays];
  });

  function boxStyle(pct: { left: number; top: number; width: number; height: number }): string {
    return `left: ${pct.left}%; top: ${pct.top}%; width: ${pct.width}%; height: ${pct.height}%;`;
  }

  function overlayBoxClass(entry: ProofOverlayEntry, isSelected: boolean): string {
    const hasSelection = Boolean(selectedCheckId);
    const dim = hasSelection && !isSelected ? 'opacity-25 hover:opacity-85' : 'opacity-100';
    if (entry.kind === 'ok') {
      return cx(
        'border border-success/80 bg-success/10 hover:bg-success/20',
        isSelected && 'z-20 border-2 border-success bg-success/20 ring-2 ring-success/60 ring-offset-1 ring-offset-bg',
        dim,
      );
    }
    if (entry.kind === 'missing') {
      return cx(
        'border border-dashed border-warning bg-warning/10 hover:bg-warning/20',
        isSelected && 'z-20 border-2 bg-warning/20 ring-2 ring-warning/60 ring-offset-1 ring-offset-bg',
        dim,
      );
    }
    return cx(
      'border border-danger bg-danger/12 hover:bg-danger/22',
      isSelected && 'z-20 border-2 bg-danger/22 ring-2 ring-danger/70 ring-offset-1 ring-offset-bg',
      dim,
    );
  }

  function badgeClass(entry: ProofOverlayEntry): string {
    if (entry.kind === 'missing') return 'bg-warning text-bg';
    return 'bg-danger text-white';
  }

  function selectedHeaderPillClass(chk: LiveAuditCheck): string {
    if (chk.status === 'ok') return 'border-success/45 bg-success-soft text-success';
    if (chk.status === 'missing') return 'border-warning/45 bg-warning-soft text-warning';
    return 'border-danger/45 bg-danger-soft text-danger';
  }

  function selectedHeaderStatusText(chk: LiveAuditCheck): string {
    if (chk.status === 'ok') return 'Đúng 100% CSS';
    if (chk.status === 'missing') return 'Chưa thấy trên Live';
    return 'Lệch CSS';
  }

  function toneForCheck(chk: LiveAuditCheck): 'error' | 'missing' | 'ok' {
    if (chk.status === 'ok') return 'ok';
    if (chk.status === 'missing') return 'missing';
    return 'error';
  }
</script>

<div class="shrink-0 border-b border-line bg-surface/35 px-4 py-3">
  <!-- Toolbar: Green/Red Layer Filter + Legend -->
  <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
    <div class="flex flex-wrap items-center gap-2">
      <div class="inline-flex rounded-md border border-line bg-bg p-0.5 text-[10.5px]">
        <button
          type="button"
          onclick={() => (layerMode = 'both')}
          class={cx(
            'h-6 rounded-[4px] px-2 font-medium transition-colors',
            layerMode === 'both' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          Cả xanh + đỏ
        </button>
        <button
          type="button"
          onclick={() => (layerMode = 'errors')}
          class={cx(
            'h-6 rounded-[4px] px-2 font-medium transition-colors',
            layerMode === 'errors' ? 'bg-danger-soft text-danger' : 'text-muted hover:text-fg-strong',
          )}
        >
          Chỉ lỗi đỏ ({proofIndex.issueOverlays.length})
        </button>
        <button
          type="button"
          onclick={() => (layerMode = 'ok')}
          class={cx(
            'h-6 rounded-[4px] px-2 font-medium transition-colors',
            layerMode === 'ok' ? 'bg-success-soft text-success' : 'text-muted hover:text-fg-strong',
          )}
        >
          Chỉ đúng xanh ({proofIndex.okOverlays.length})
        </button>
      </div>
    </div>

    <div class="flex flex-wrap items-center gap-2.5 text-[10.5px] text-muted">
      <span class="inline-flex items-center gap-1">
        <span class="size-2.5 rounded-[2px] border border-success bg-success/25"></span>
        Đúng CSS
      </span>
      <span class="inline-flex items-center gap-1">
        <span class="size-2.5 rounded-[2px] border border-danger bg-danger/25"></span>
        Lệch CSS
      </span>
      <span class="inline-flex items-center gap-1">
        <span class="size-2.5 rounded-[2px] border border-dashed border-warning bg-warning/25"></span>
        Chưa thấy
      </span>
    </div>
  </div>

  <!-- Annotated Screenshots Canvas -->
  <div class="grid w-full grid-cols-1 gap-3 sm:grid-cols-2">
      <!-- Figma Annotated Image -->
      <div class="flex flex-col items-center gap-1">
        <span class="text-[10.5px] font-medium text-muted">Figma gốc (bấm khung để đối chiếu 1–1)</span>
        <div class="relative inline-block max-w-full overflow-hidden rounded-[4px] border border-line bg-bg">
          <img
            src={refUrl}
            alt="Figma gốc"
            class="block max-h-[38vh] w-auto max-w-full select-none"
            draggable="false"
          />
          {#each visibleOverlays as entry (entry.check.id)}
            {#if entry.figmaRect}
              {@const pct = clampRectPct(entry.figmaRect)}
              {@const isSel = selectedCheckId === entry.check.id}
              <button
                type="button"
                onclick={() => onselect(entry.check.id)}
                title={`${entry.check.label} — ${entry.check.detail}`}
                aria-label={`Figma: ${entry.check.label}`}
                class={cx(
                  'absolute cursor-pointer rounded-[2px] transition-opacity',
                  overlayBoxClass(entry, isSel),
                )}
                style={boxStyle(pct)}
              >
                {#if entry.badgeNumber !== null}
                  <span
                    class={cx(
                      'pointer-events-none absolute -top-2 -left-1.5 inline-flex h-3.5 min-w-[14px] items-center justify-center rounded-full px-1 font-mono text-[9px] font-bold leading-none shadow-sm',
                      badgeClass(entry),
                    )}
                  >
                    {entry.badgeNumber}
                  </span>
                {:else if isSel}
                  <span class="pointer-events-none absolute -top-2 -left-1.5 inline-flex size-3.5 items-center justify-center rounded-full bg-success text-[9px] font-bold leading-none text-white shadow-sm">
                    ✓
                  </span>
                {/if}
              </button>
              {#if isSel && entry.check.extraFigmaRects}
                {#each entry.check.extraFigmaRects as extraRect, ei (ei)}
                  {@const epct = clampRectPct(extraRect)}
                  <div
                    class="pointer-events-none absolute z-10 rounded-[2px] border border-dashed border-danger/85 bg-danger/10"
                    style={boxStyle(epct)}
                  ></div>
                {/each}
              {/if}
            {/if}
          {/each}
        </div>
      </div>

      <!-- Live App Annotated Image -->
      <div class="flex flex-col items-center gap-1">
        <span class="text-[10.5px] font-medium text-muted">Live App đang chạy</span>
        <div class="relative inline-block max-w-full overflow-hidden rounded-[4px] border border-line bg-bg">
          <img
            src={liveImgUrl}
            alt="Live App"
            class="block max-h-[38vh] w-auto max-w-full select-none"
            draggable="false"
          />
          {#each visibleOverlays as entry (entry.check.id)}
            {#if entry.liveRect}
              {@const pct = clampRectPct(entry.liveRect)}
              {@const isSel = selectedCheckId === entry.check.id}
              <button
                type="button"
                onclick={() => onselect(entry.check.id)}
                title={`${entry.check.label} — ${entry.check.detail}`}
                aria-label={`Live: ${entry.check.label}`}
                class={cx(
                  'absolute cursor-pointer rounded-[2px] transition-opacity',
                  overlayBoxClass(entry, isSel),
                )}
                style={boxStyle(pct)}
              >
                {#if entry.badgeNumber !== null}
                  <span
                    class={cx(
                      'pointer-events-none absolute -top-2 -left-1.5 inline-flex h-3.5 min-w-[14px] items-center justify-center rounded-full px-1 font-mono text-[9px] font-bold leading-none shadow-sm',
                      badgeClass(entry),
                    )}
                  >
                    {entry.badgeNumber}
                  </span>
                {:else if isSel}
                  <span class="pointer-events-none absolute -top-2 -left-1.5 inline-flex size-3.5 items-center justify-center rounded-full bg-success text-[9px] font-bold leading-none text-white shadow-sm">
                    ✓
                  </span>
                {/if}
              </button>
              {#if isSel && entry.check.extraLiveRects}
                {#each entry.check.extraLiveRects as extraRect, ei (ei)}
                  {@const epct = clampRectPct(extraRect)}
                  <div
                    class="pointer-events-none absolute z-10 rounded-[2px] border border-dashed border-danger/85 bg-danger/10"
                    style={boxStyle(epct)}
                  ></div>
                {/each}
              {/if}
            {/if}
          {/each}
        </div>
      </div>
    </div>

  <!-- 1-1 Visual Proof & Quick-Fix Card for the Selected Check -->
  {#if selectedCheck}
    <div class="mt-3 rounded-md border border-line-strong bg-bg px-3 py-2.5 text-[11.5px]">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex min-w-0 flex-wrap items-center gap-2">
          {#if selectedBadge !== null}
            <span class="inline-flex h-4.5 min-w-[18px] items-center justify-center rounded-full bg-danger px-1.5 font-mono text-[10px] font-bold text-white">
              {selectedBadge}
            </span>
          {:else}
            <CheckCircle2 size={14} class="shrink-0 text-success" aria-hidden="true" />
          {/if}

          <span class={cx('rounded-[4px] border px-1.5 py-px text-[10px] font-medium', selectedHeaderPillClass(selectedCheck))}>
            {selectedHeaderStatusText(selectedCheck)}
          </span>

          {#if selectedCheck.matchKind}
            <span class="rounded-[4px] border border-line bg-surface px-1.5 py-px text-[10px] text-muted">
              {matchKindLabel(selectedCheck.matchKind)}
            </span>
          {/if}

          {#if selectedCheck.figmaText || selectedCheck.liveText}
            <span class="truncate font-medium text-fg-strong" title={`${selectedCheck.figmaText || ''} ↔ ${selectedCheck.liveText || ''}`}>
              {#if selectedCheck.figmaText && selectedCheck.liveText && selectedCheck.figmaText !== selectedCheck.liveText}
                "{selectedCheck.figmaText}" ↔ "{selectedCheck.liveText}"
              {:else}
                "{selectedCheck.figmaText || selectedCheck.liveText}"
              {/if}
            </span>
          {:else}
            <span class="truncate font-medium text-fg-strong">{selectedCheck.label}</span>
          {/if}

          {#if selectedCheck.selector}
            <code class="rounded-[4px] bg-surface px-1.5 py-px font-mono text-[10.5px] text-fg">
              {selectedCheck.selector}
            </code>
          {/if}
          {#if selectedSharedInfo}
            <span
              class="inline-flex items-center gap-1 rounded-[4px] border border-warning/45 bg-warning-soft/40 px-1.5 py-px text-[10px] font-medium text-warning"
              title={selectedSharedInfo.reason}
            >
              <AlertTriangle size={10} aria-hidden="true" class="shrink-0" />
              <span>Component chung ({selectedSharedInfo.source}) · Sửa có thể ảnh hưởng chỗ khác</span>
            </span>
          {/if}
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          {#if selectedFixSnippet}
            <Button
              size="xs"
              variant="secondary"
              icon={Copy}
              onclick={() => oncopyfix(selectedCheck)}
              title="Copy đoạn CSS theo Figma để dán thẳng vào file SCSS"
            >
              Copy CSS sửa
            </Button>
          {/if}
          {#if selectedCheck.status !== 'ok'}
            <Button
              size="xs"
              variant="primary"
              icon={Wrench}
              onclick={() => onfixsingle(selectedCheck)}
              title={`Gửi riêng lỗi này cho ${ui.agentLabel} sửa ngay`}
            >
              Fix riêng lỗi này
            </Button>
          {/if}
        </div>
      </div>

      {#if selectedCheck.figmaRect && refUrl}
        {@const cropTone = toneForCheck(selectedCheck)}
        <div class="mt-2.5 flex flex-col gap-1.5 rounded-[4px] border border-line bg-surface/40 p-2">
          <div class="flex items-center justify-between text-[10px] text-muted">
            <span class="font-medium">Cận cảnh vị trí trên Figma</span>
            <span>Bấm vào ảnh để phóng to</span>
          </div>
          <LiveElementCrop
            src={refUrl}
            rect={selectedCheck.figmaRect}
            tone={cropTone}
            label="Figma gốc"
            maxW={460}
            maxH={120}
            zoomable
          />
        </div>
      {/if}

      {#if selectedCheck.props && selectedCheck.props.length > 0}
        <div class="mt-2 overflow-hidden rounded-[4px] border border-line">
          <div class="flex items-center justify-between border-b border-line bg-surface/60 px-2.5 py-1 text-[10px] font-medium text-muted">
            <span>Bảng đối chiếu thuộc tính CSS ({selectedPropCounts.failed} lệch · {selectedPropCounts.passed} đúng)</span>
            <span>Bấm nút xanh để khoanh lại trên ảnh</span>
          </div>
          <table class="w-full border-collapse text-[11px]">
            <thead>
              <tr class="border-b border-line bg-surface/35 text-left text-[10px] text-muted">
                <th class="px-2.5 py-1 font-medium">Thuộc tính</th>
                <th class="px-2.5 py-1 font-medium">Output</th>
                <th class="px-2.5 py-1 font-medium">Figma</th>
                <th class="px-2.5 py-1 text-right font-medium">Trạng thái</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-line">
              {#each selectedCheck.props as p, pi (`${p.prop}-${pi}`)}
                <tr class={p.ok ? 'bg-bg text-fg' : 'bg-danger-soft/25 text-fg-strong'}>
                  <td class="px-2.5 py-1 font-mono text-[10.5px] font-medium">{p.prop}</td>
                  <td class="px-2.5 py-1 font-mono text-[10.5px]">
                    <span class={cx('inline-flex items-center gap-1.5', p.ok ? 'text-fg' : 'font-medium text-danger')}>
                      {#if p.swatchLive}
                        <span class="size-2.5 shrink-0 rounded-[2px] border border-line-strong" style={`background:${p.swatchLive}`}></span>
                      {/if}
                      <span>{p.live}</span>
                    </span>
                  </td>
                  <td class="px-2.5 py-1 font-mono text-[10.5px]">
                    <span class="inline-flex items-center gap-1.5 font-medium text-success">
                      {#if p.swatchFigma}
                        <span class="size-2.5 shrink-0 rounded-[2px] border border-line-strong" style={`background:${p.swatchFigma}`}></span>
                      {/if}
                      <span>{p.figma}</span>
                    </span>
                  </td>
                  <td class="px-2.5 py-1 text-right">
                    {#if p.ok}
                      <span class="inline-flex items-center gap-1 font-medium text-success">
                        <Check size={11} aria-hidden="true" />
                        Đúng
                      </span>
                    {:else}
                      <span class="inline-flex items-center gap-1 font-medium text-danger">
                        <X size={11} aria-hidden="true" />
                        Lệch
                      </span>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="mt-1.5 font-mono text-[10.5px] text-muted">{selectedCheck.detail}</p>
      {/if}
    </div>
  {/if}
</div>
