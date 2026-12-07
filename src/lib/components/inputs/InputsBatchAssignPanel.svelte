<script lang="ts">
  import { ArrowLeft, Box, Check } from '@lucide/svelte';
  import { rawFigmaFrameName } from '../../frameTree';
  import type { Screen } from '../../types';
  import { cx } from '../../utils';
  import Button from '../ui/Button.svelte';
  import Input from '../ui/Input.svelte';

  interface Props {
    screens: Screen[];
    curIdx: number;
    batchSelectedIds: string[];
    batchSelected: Record<string, boolean>;
    batchHoveredScreenId: string | null;
    sameRawNameIds: string[];
    unassignedFramesCount: number;
    draftScreenName: string;
    draftRoute: string;
    batchApplyComp: boolean;
    batchExtraOpen: boolean;
    batchCompName: string;
    batchDispCond: string;
    batchStateLabel: string;
    batchNotes: string;
    batchNotesMode: 'append' | 'replace';
    batchApplying: boolean;
    thumbUrl: (s: Screen) => string;
    onclose: () => void;
    onselectsamerawname: () => void;
    onselectunassigned: () => void;
    onselectfromcurrenttoend: () => void;
    ontoggleframe: (idx: number, shiftKey: boolean) => void;
    onscreennameinput: (val: string) => void;
    oncomponentnameinput: (val: string) => void;
    onapply: () => void;
  }

  let {
    screens,
    curIdx,
    batchSelectedIds,
    batchSelected = $bindable(),
    batchHoveredScreenId = $bindable(),
    sameRawNameIds,
    unassignedFramesCount,
    draftScreenName,
    draftRoute = $bindable(),
    batchApplyComp = $bindable(),
    batchExtraOpen = $bindable(),
    batchCompName,
    batchDispCond = $bindable(),
    batchStateLabel = $bindable(),
    batchNotes = $bindable(),
    batchNotesMode = $bindable(),
    batchApplying,
    thumbUrl,
    onclose,
    onselectsamerawname,
    onselectunassigned,
    onselectfromcurrenttoend,
    ontoggleframe,
    onscreennameinput,
    oncomponentnameinput,
    onapply,
  }: Props = $props();
</script>

<div class="flex shrink-0 items-center justify-between gap-2 border-b border-line bg-bg px-3.5 py-2">
  <div class="flex min-w-0 items-center gap-2">
    <button
      type="button"
      onclick={onclose}
      class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-surface px-2 py-0.5 text-[11px] font-medium text-fg transition-colors hover:border-line-strong hover:text-fg-strong"
    >
      <ArrowLeft size={11.5} aria-hidden="true" />
      Quay lại
    </button>
    <span class="truncate text-[11.5px] font-medium text-fg-strong">Gán nhiều frame</span>
  </div>
  <span class="shrink-0 font-mono text-[11px] text-muted tabular-nums">
    {batchSelectedIds.length}/{screens.length} đã chọn
  </span>
</div>

<div class="flex shrink-0 flex-wrap items-center gap-1 border-b border-line bg-surface/35 px-3.5 py-2 text-[10.5px]">
  {#if sameRawNameIds.length > 1}
    <button
      type="button"
      onclick={onselectsamerawname}
      class="rounded-[4px] border border-line-strong bg-bg px-2 py-0.5 font-medium text-fg-strong hover:bg-surface-2"
    >
      Cùng tên ({sameRawNameIds.length})
    </button>
  {/if}
  <button
    type="button"
    onclick={onselectunassigned}
    class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-fg hover:border-line-strong"
  >
    Chưa gán ({unassignedFramesCount})
  </button>
  <button
    type="button"
    onclick={onselectfromcurrenttoend}
    class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-fg hover:border-line-strong"
  >
    #{curIdx + 1}→#{screens.length}
  </button>
  <button
    type="button"
    onclick={() => (batchSelected = Object.fromEntries(screens.map((s) => [s.id, true])))}
    class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-muted hover:text-fg-strong"
  >
    Tất cả
  </button>
  <button
    type="button"
    onclick={() => (batchSelected = {})}
    class="rounded-[4px] border border-line bg-bg px-2 py-0.5 text-muted hover:text-fg-strong"
  >
    Bỏ chọn
  </button>
</div>

<div
  role="presentation"
  onmouseleave={() => (batchHoveredScreenId = null)}
  class="min-h-0 flex-1 divide-y divide-line overflow-y-auto bg-bg"
>
  {#each screens as s, idx (s.id)}
    {@const picked = !!batchSelected[s.id]}
    {@const isHovered = batchHoveredScreenId === s.id}
    {@const tUrl = thumbUrl(s)}
    <button
      type="button"
      onmouseenter={() => (batchHoveredScreenId = s.id)}
      onfocus={() => (batchHoveredScreenId = s.id)}
      onclick={(e) => ontoggleframe(idx, e.shiftKey)}
      class={cx(
        'flex w-full items-center gap-2 px-3 py-1.5 text-left transition-colors',
        picked ? 'bg-surface-2/80' : 'hover:bg-surface/60',
        isHovered && 'ring-1 ring-inset ring-fg-strong/35',
      )}
    >
      <span
        class={cx(
          'flex size-3.5 shrink-0 items-center justify-center rounded-[3px] border transition-colors',
          picked
            ? 'border-fg-strong bg-fg-strong text-bg'
            : 'border-line-strong bg-bg text-transparent',
        )}
        aria-hidden="true"
      >
        <Check size={9.5} />
      </span>
      <span class="w-5 shrink-0 font-mono text-[10px] text-muted">#{idx + 1}</span>
      {#if tUrl}
        <img src={tUrl} alt={s.name} loading="lazy" class="h-6 w-8 shrink-0 rounded-[2px] border border-line bg-surface object-contain" />
      {/if}
      <span class="min-w-0 flex-1 truncate text-[11px] text-fg-strong">
        {rawFigmaFrameName(s) || s.name}
      </span>
      {#if s.componentName?.trim()}
        <span class="max-w-[78px] shrink-0 truncate rounded-[3px] border border-line bg-surface px-1 font-mono text-[9px] text-info">
          {s.componentName}
        </span>
      {/if}
      {#if s.screenName?.trim()}
        <span class="max-w-[84px] shrink-0 truncate rounded-[3px] border border-line bg-surface px-1 font-mono text-[9.5px] text-muted">
          {s.screenName}
        </span>
      {/if}
    </button>
  {/each}
</div>

<div class="shrink-0 space-y-2 border-t border-line bg-surface/35 p-3 text-[11px]">
  <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
    <input
      type="text"
      list="kounter-defined-screen-names"
      value={draftScreenName}
      oninput={(e) => onscreennameinput(e.currentTarget.value)}
      placeholder="Tên màn hình…"
      aria-label="Tên màn hình hàng loạt"
      class="ctl h-7 px-2 text-[12px]"
    />
    <Input
      inputSize="sm"
      mono
      bind:value={draftRoute}
      placeholder="/oa/staff"
      aria-label="Route URL hàng loạt"
    />
  </div>

  <div class="flex items-center justify-between gap-2">
    <div class="inline-flex h-7 rounded-[4px] border border-line bg-bg p-0.5 text-[10.5px]" role="group" aria-label="Loại gán hàng loạt">
      <button
        type="button"
        onclick={() => (batchApplyComp = false)}
        class={cx(
          'rounded-[3px] px-2 font-medium transition-colors',
          !batchApplyComp ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
        )}
      >
        Màn / State
      </button>
      <button
        type="button"
        onclick={() => (batchApplyComp = true)}
        class={cx(
          'inline-flex items-center gap-1 rounded-[3px] px-2 font-medium transition-colors',
          batchApplyComp ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
        )}
      >
        <Box size={10} aria-hidden="true" /> Comp
      </button>
    </div>

    <button
      type="button"
      onclick={() => (batchExtraOpen = !batchExtraOpen)}
      class="inline-flex items-center gap-1 text-[10.5px] font-medium text-muted hover:text-fg-strong"
    >
      <span>+ Trạng thái / Ghi chú</span>
      {#if batchStateLabel.trim() || batchNotes.trim()}
        <span class="size-1.5 rounded-full bg-info"></span>
      {/if}
    </button>
  </div>

  {#if batchApplyComp}
    <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
      <input
        type="text"
        list="kounter-comp-names"
        value={batchCompName}
        oninput={(e) => oncomponentnameinput(e.currentTarget.value)}
        placeholder="Tên Component (VD: Modal Import)"
        aria-label="Tên Component hàng loạt"
        class="ctl h-7 px-2 text-[12px]"
      />
      <Input
        inputSize="sm"
        list="kounter-disp-conds"
        bind:value={batchDispCond}
        placeholder="Hiển thị khi nào?"
        aria-label="Điều kiện hiển thị hàng loạt"
      />
    </div>
  {/if}

  {#if batchExtraOpen}
    <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
      <Input
        inputSize="sm"
        list="kounter-state-presets"
        bind:value={batchStateLabel}
        placeholder="Trạng thái chung (trống = tự giữ)"
        aria-label="Trạng thái chung hàng loạt"
      />
      <div class="flex items-center gap-1">
        <Input
          inputSize="sm"
          class="min-w-0 flex-1"
          bind:value={batchNotes}
          placeholder="Ghi chú lô này…"
          aria-label="Ghi chú hàng loạt"
        />
        <button
          type="button"
          onclick={() => (batchNotesMode = batchNotesMode === 'append' ? 'replace' : 'append')}
          title="Nối thêm vào ghi chú cũ hoặc ghi đè"
          class="h-7 shrink-0 rounded-[4px] border border-line bg-bg px-1.5 text-[10px] text-fg hover:border-line-strong"
        >
          {batchNotesMode === 'append' ? 'Nối' : 'Đè'}
        </button>
      </div>
    </div>
  {/if}

  <div class="flex items-center justify-between gap-2 pt-0.5">
    <span class="text-[10px] text-muted">Shift+Click chọn dải · Hover xem ảnh</span>
    <Button
      size="xs"
      variant="primary"
      icon={Check}
      loading={batchApplying}
      disabled={!draftScreenName.trim() || batchSelectedIds.length === 0}
      onclick={onapply}
    >
      Áp dụng ({batchSelectedIds.length})
    </Button>
  </div>
</div>
