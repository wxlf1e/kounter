<script lang="ts">
  import {
    ArrowLeft,
    ArrowRight,
    CheckCircle2,
    Download,
    Maximize2,
    Pencil,
    ScanSearch,
    Trash2,
    X,
  } from '@lucide/svelte';
  import { effectiveFrameRole, roleLabelVi } from '../../frameTree';
  import { tasks } from '../../stores/tasks.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type { RepoContextScanResponse, Screen, Task } from '../../types';
  import { cx } from '../../utils';
  import Button from '../ui/Button.svelte';
  import Input from '../ui/Input.svelte';

  export interface BlockerItem {
    id: string;
    title: string;
    actionLabel?: string;
    action?: () => void;
  }

  interface Props {
    task: Task;
    readinessPct: number;
    graphSelectedScreen: Screen | null;
    graphSelectedId: string | null;
    totalAssets: number;
    totalExportedAssets: number;
    scanningRepo: boolean;
    hasRepoPath: boolean;
    repoScan: RepoContextScanResponse | null;
    selectedShared: string[];
    blockers: BlockerItem[];
    thumbUrl: (s: Screen) => string;
    sharedCompLabel: (relPath: string) => string;
    onjumpscreen: (screenId: string) => void;
    onscanrepo: () => void | Promise<void>;
    onclearshared: () => void;
    ontoggleshared: (relPath: string) => void;
    ongotostep: (nextStep: 1 | 2 | 3 | 4) => void;
  }

  let {
    task,
    readinessPct,
    graphSelectedScreen,
    graphSelectedId = $bindable(),
    totalAssets,
    totalExportedAssets,
    scanningRepo,
    hasRepoPath,
    repoScan,
    selectedShared,
    blockers,
    thumbUrl,
    sharedCompLabel,
    onjumpscreen,
    onscanrepo,
    onclearshared,
    ontoggleshared,
    ongotostep,
  }: Props = $props();
</script>

<aside class="flex min-h-0 flex-col overflow-hidden bg-bg">
  <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-4">
    <span class="text-[11.5px] font-medium text-fg-strong">Chốt trước khi Code</span>
    <span class={cx('font-mono text-[11px] font-medium tabular-nums', readinessPct >= 85 ? 'text-success' : 'text-warning')}>
      {readinessPct}%
    </span>
  </div>

  <div class="min-h-0 flex-1 divide-y divide-line overflow-y-auto">
    {#if graphSelectedScreen}
      {@const selThumb = thumbUrl(graphSelectedScreen)}
      <div class="flex flex-col gap-2.5 bg-surface/40 p-3.5 text-[11.5px]">
        <div class="flex items-start justify-between gap-2">
          <div class="flex min-w-0 items-center gap-2">
            {#if selThumb}
              <button
                type="button"
                onclick={() => ui.openLightbox(selThumb)}
                title="Phóng to vừa màn hình"
                class="flex h-10 w-14 shrink-0 cursor-zoom-in items-center justify-center overflow-hidden rounded-[4px] border border-line bg-bg p-0.5 hover:border-line-strong"
              >
                <img src={selThumb} alt={graphSelectedScreen.name} class="max-h-full max-w-full object-contain" />
              </button>
            {/if}
            <div class="min-w-0">
              <div class="truncate font-medium text-fg-strong">
                {graphSelectedScreen.screenName || graphSelectedScreen.name}
              </div>
              <div class="truncate font-mono text-[10px] text-muted">
                {graphSelectedScreen.stateLabel?.trim() || roleLabelVi(effectiveFrameRole(graphSelectedScreen))}
              </div>
            </div>
          </div>
          <button
            type="button"
            aria-label="Bỏ chọn node"
            onclick={() => (graphSelectedId = null)}
            class="rounded-[4px] p-1 text-muted hover:bg-surface-2 hover:text-fg-strong"
          >
            <X size={12} />
          </button>
        </div>

        <Input
          mono
          inputSize="sm"
          value={graphSelectedScreen.routeHint ?? ''}
          placeholder="Route URL (VD: /oa/analytics)"
          aria-label="Route URL cho frame đang chọn"
          onchange={(e) => tasks.saveScreenPatch(graphSelectedScreen.id, { routeHint: e.currentTarget.value.trim() })}
        />

        <div class="flex items-center gap-1.5">
          <Button size="xs" variant="secondary" icon={Pencil} onclick={() => onjumpscreen(graphSelectedScreen.id)} class="flex-1">
            Sửa ở Bước 1
          </Button>
          {#if selThumb}
            <Button size="xs" variant="ghost" icon={Maximize2} onclick={() => ui.openLightbox(selThumb)}>
              Phóng to
            </Button>
          {/if}
          <Button
            size="xs"
            variant="ghost"
            icon={Trash2}
            title="Xoá frame này khỏi Feature"
            onclick={() => void tasks.deleteScreen(graphSelectedScreen)}
            class="text-muted hover:text-danger"
          />
        </div>
      </div>
    {/if}

    <!-- Check 1: SVG / Assets -->
    <div class="flex items-center justify-between gap-2 p-3.5 text-[11.5px]">
      <div class="min-w-0">
        <div class="font-medium text-fg-strong">SVG &amp; Assets (SHA-256)</div>
        <div class="text-[11px] text-muted">
          {#if totalAssets === 0}
            Không có asset cần xuất
          {:else if totalExportedAssets > 0}
            Đã xuất {totalExportedAssets} asset vào Repo
          {:else}
            {totalAssets} asset chưa kiểm duyệt
          {/if}
        </div>
      </div>
      {#if totalAssets > 0}
        <Button size="xs" variant={totalExportedAssets > 0 ? 'ghost' : 'soft'} icon={Download} onclick={() => ongotostep(3)}>
          {totalExportedAssets > 0 ? 'Quản lý SVG' : 'Kiểm tra SVG'}
        </Button>
      {/if}
    </div>

    <!-- Check 2: Repo & Target Dir -->
    <div class="flex flex-col gap-2 p-3.5 text-[11.5px]">
      <div class="flex items-center justify-between gap-2">
        <span class="font-medium text-fg-strong">Repo &amp; Kiến trúc</span>
        <Button size="xs" variant="ghost" icon={ScanSearch} loading={scanningRepo} onclick={() => void onscanrepo()}>
          Quét Repo
        </Button>
      </div>

      {#if !hasRepoPath}
        <button
          type="button"
          onclick={() => ui.openSettings('workspace')}
          class="flex items-center justify-between gap-2 rounded-[4px] border border-warning/40 bg-warning-soft px-2.5 py-1.5 text-[11px] text-warning"
        >
          <span>Chưa chọn Repo đích</span>
          <span class="font-medium underline">Mở Cài đặt</span>
        </button>
      {:else}
        <Input
          mono
          inputSize="sm"
          value={task.targetFeatureDir ?? ''}
          placeholder="Thư mục Feature (VD: src/app/features/...)"
          aria-label="Thư mục Feature mục tiêu"
          onchange={(e) => tasks.savePatch({ targetFeatureDir: e.currentTarget.value.trim() })}
        />
      {/if}

      {#if (repoScan?.ok && (repoScan.sharedComponents?.length ?? 0) > 0) || selectedShared.length > 0}
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center justify-between gap-2">
            <span class="text-[10.5px] text-muted">Shared Components tái sử dụng ({selectedShared.length}):</span>
            {#if selectedShared.length > 0}
              <button
                type="button"
                onclick={onclearshared}
                class="text-[10px] text-muted hover:text-danger hover:underline"
              >
                Xoá hết
              </button>
            {/if}
          </div>
          {#if repoScan?.ok && (repoScan.sharedComponents?.length ?? 0) > 0}
            <div class="flex max-h-[84px] flex-wrap gap-1 overflow-y-auto">
              {#each repoScan.sharedComponents ?? [] as sc (sc.relPath)}
                {@const picked = selectedShared.includes(sc.relPath)}
                <button
                  type="button"
                  title={picked ? `Bấm để gỡ ${sc.relPath}` : `Bấm để chọn ${sc.relPath}`}
                  onclick={() => ontoggleshared(sc.relPath)}
                  class={cx(
                    'inline-flex items-center gap-1 rounded-[4px] border px-1.5 py-0.5 font-mono text-[10px] transition-colors',
                    picked ? 'border-line-strong bg-fg-strong text-bg' : 'border-line bg-surface text-muted hover:text-fg-strong',
                  )}
                >
                  <span>{sc.name}</span>
                  {#if picked}
                    <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                  {/if}
                </button>
              {/each}
            </div>
          {:else}
            <div class="flex max-h-[84px] flex-wrap gap-1 overflow-y-auto">
              {#each selectedShared as relPath (relPath)}
                <button
                  type="button"
                  title={`Bấm để gỡ ${relPath}`}
                  onclick={() => ontoggleshared(relPath)}
                  class="inline-flex items-center gap-1 rounded-[4px] border border-line-strong bg-fg-strong px-1.5 py-0.5 font-mono text-[10px] text-bg transition-colors hover:opacity-85"
                >
                  <span>{sharedCompLabel(relPath)}</span>
                  <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>

    <!-- Check 3: Blockers / Ready Summary -->
    <div class="p-3.5 text-[11.5px]">
      {#if blockers.length === 0}
        <div class="flex items-center gap-2 rounded-md border border-success/40 bg-success-soft/50 px-3 py-2 text-success">
          <CheckCircle2 size={14} class="shrink-0" />
          <span>Đã đầy đủ thông tin, sẵn sàng sang bước AI Code.</span>
        </div>
      {:else}
        <div class="flex flex-col gap-1.5">
          <span class="text-[11px] font-medium text-warning">Mục nên bổ sung ({blockers.length}):</span>
          {#each blockers as b (b.id)}
            <div class="flex items-center justify-between gap-2 rounded-[4px] border border-line bg-surface/60 px-2.5 py-1.5 text-[11px]">
              <span class="min-w-0 flex-1 text-fg">{b.title}</span>
              {#if b.action && b.actionLabel}
                <button
                  type="button"
                  onclick={b.action}
                  class="shrink-0 font-medium text-fg-strong underline-offset-2 hover:underline"
                >
                  {b.actionLabel}
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>

  <div class="flex shrink-0 items-center gap-2 border-t border-line bg-bg px-3.5 py-2.5">
    <Button size="sm" variant="ghost" icon={ArrowLeft} onclick={() => ongotostep(1)}>
      Quay lại
    </Button>
    {#if totalAssets > 0}
      <Button size="sm" variant="primary" onclick={() => ongotostep(3)} class="flex-1">
        Quản lý SVG
        <ArrowRight size={13} aria-hidden="true" />
      </Button>
    {:else}
      <Button size="sm" variant="primary" onclick={() => ongotostep(4)} class="flex-1">
        Chốt &amp; AI Code
        <ArrowRight size={13} aria-hidden="true" />
      </Button>
    {/if}
  </div>
</aside>
