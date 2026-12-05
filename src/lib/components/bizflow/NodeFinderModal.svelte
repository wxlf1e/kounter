<script lang="ts">
  import { Search, X } from '@lucide/svelte';
  import { searchBizflow, type BizFlow, type BizSearchHit } from '../../bizflow';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    flow: BizFlow;
    open: boolean;
    onclose: () => void;
    onpick: (hit: BizSearchHit) => void;
  }

  let { flow, open, onclose, onpick }: Props = $props();

  let q = $state('');
  let activeIdx = $state(0);
  let inputEl: HTMLInputElement | undefined = $state();

  const hits = $derived(searchBizflow(flow, q));

  $effect(() => {
    if (open) {
      q = '';
      activeIdx = 0;
      requestAnimationFrame(() => inputEl?.focus());
    }
  });

  $effect(() => {
    void hits.length;
    if (activeIdx >= hits.length) activeIdx = 0;
  });

  const KIND_TAG: Record<string, string> = {
    state: 'MÀN HÌNH',
    uc: 'UC',
    step: 'BƯỚC',
    branch: 'NHÁNH',
    rule: 'RULE',
    api: 'API',
    gap: 'GAP',
    message: 'MSG',
  };

  function onKey(e: KeyboardEvent): void {
    if (e.key === 'Escape') {
      e.preventDefault();
      onclose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      activeIdx = Math.min(Math.max(0, hits.length - 1), activeIdx + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      activeIdx = Math.max(0, activeIdx - 1);
    } else if (e.key === 'Enter' && hits[activeIdx]) {
      e.preventDefault();
      onpick(hits[activeIdx]);
      onclose();
    }
  }
</script>

{#if open}
  <div
    class="fixed inset-0 z-50 flex items-start justify-center bg-black/55 pt-[12vh] backdrop-blur-xs"
    role="presentation"
    onclick={(e) => e.target === e.currentTarget && onclose()}
  >
    <div
      class="clay-card flex w-[min(580px,92vw)] max-h-[68vh] flex-col overflow-hidden shadow-2xl"
      role="dialog"
      aria-label="Tìm nhanh trong Sơ đồ nghiệp vụ"
    >
      <div class="flex items-center gap-2 border-b border-line px-3.5 py-2.5">
        <Search size={15} class="shrink-0 text-lavender" />
        <input
          bind:this={inputEl}
          bind:value={q}
          onkeydown={onKey}
          placeholder="Tìm node, UC, mã lỗi (ORD4006, AVT7276), API hoặc tên file code…"
          class="min-w-0 flex-1 bg-transparent text-[13px] text-fg-strong outline-none placeholder:text-subtle"
        />
        <button type="button" onclick={onclose} class="text-muted hover:text-fg-strong" aria-label="Đóng">
          <X size={15} />
        </button>
      </div>
      <div class="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-1.5">
        {#each hits as hit, idx (`${hit.kind}:${hit.id}`)}
          <button
            type="button"
            onclick={() => {
              onpick(hit);
              onclose();
            }}
            onmouseenter={() => (activeIdx = idx)}
            class="flex items-start gap-2 rounded-[10px] px-2.5 py-2 text-left transition-colors {idx === activeIdx
              ? 'bg-accent-soft text-fg-strong'
              : 'hover:bg-surface-2/60'}"
          >
            <span class="mt-0.5 shrink-0 rounded-[5px] border border-line px-1.5 py-px font-mono text-[9.5px] font-semibold text-lavender">
              {KIND_TAG[hit.kind] ?? hit.kind}
            </span>
            <div class="min-w-0 flex-1">
              <div class="truncate text-[12px] font-semibold text-fg-strong">{hit.title}</div>
              {#if hit.subtitle}
                <div class="truncate font-mono text-[10.5px] text-muted">{hit.subtitle}</div>
              {/if}
            </div>
            {#if hit.status}
              <StatusPill status={hit.status} compact />
            {/if}
          </button>
        {:else}
          <div class="px-4 py-8 text-center text-[12px] text-muted">Không tìm thấy mục nào khớp “{q}”.</div>
        {/each}
      </div>
      <div class="flex items-center justify-between border-t border-line px-3.5 py-1.5 text-[10.5px] text-subtle">
        <span>↑↓ chọn · Enter nhảy tới node · Esc đóng</span>
        <span class="font-mono tabular-nums">{hits.length} kết quả</span>
      </div>
    </div>
  </div>
{/if}
