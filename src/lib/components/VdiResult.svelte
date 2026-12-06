<script lang="ts">
  import { CircleCheck } from '@lucide/svelte';
  import type { VdiPackResult } from '../types';
  import ErrorBanner from './ui/ErrorBanner.svelte';

  let {
    result,
    elapsedMs,
    error,
    onretry,
  }: { result: VdiPackResult | null; elapsedMs: number; error: string | null; onretry?: () => void } = $props();

  const c = $derived(result?.counts ?? {});
  const groups = $derived([
    { label: 'Tầng 2 (Patch)', files: result?.files?.tier2 ?? [], tone: 'text-orchid' },
    { label: 'Tầng 3 (JSON)', files: result?.files?.tier3 ?? [], tone: 'text-fuchsia' },
    { label: 'Tầng 1B (Module)', files: result?.files?.tier1B ?? [], tone: 'text-indigo' },
    { label: 'Tầng 1A (Binary)', files: result?.files?.tier1A ?? [], tone: 'text-lavender' },
    { label: 'Xóa', files: result?.files?.deletes ?? [], tone: 'text-danger' },
  ]);
  const stats = $derived([
    { label: 'Tổng', value: c.total ?? 0, tone: 'text-fg-strong' },
    { label: 'Patch', value: c.tier2 ?? 0, tone: 'text-orchid' },
    { label: 'JSON', value: c.tier3 ?? 0, tone: 'text-fuchsia' },
    { label: 'Module', value: c.tier1B ?? 0, tone: 'text-indigo' },
    { label: 'Binary', value: c.tier1A ?? 0, tone: 'text-lavender' },
  ]);
</script>

{#if error}
  <ErrorBanner {error} area="Đóng gói VDI" {onretry} />
{:else if result}
  <div class="flex flex-col gap-2 rounded-md border border-line bg-surface p-3">
    <div class="flex items-center justify-between gap-2">
      <span class="inline-flex items-center gap-1.5 text-[12px] font-medium text-fg-strong">
        <CircleCheck size={13} class="shrink-0 text-success" />
        Đã đóng gói ({elapsedMs} ms)
      </span>
      {#if result.selfTestPassed}
        <span class="font-mono text-[10.5px] text-success">Self-test PASS</span>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted tabular-nums">
      {#each stats.filter((s) => s.label === 'Tổng' || s.value > 0) as s (s.label)}
        <span>{s.label}: <strong class="font-medium text-fg-strong">{s.value}</strong></span>
      {/each}
      {#if result.scope?.label}
        <code class="truncate font-mono text-[10.5px] text-fg">{result.scope.label}</code>
      {/if}
    </div>

    {#if groups.some((g) => g.files.length > 0)}
      <details class="group border-t border-line/70 pt-1.5">
        <summary class="cursor-pointer list-none text-[11px] text-muted select-none hover:text-fg-strong">
          Xem danh sách {c.total ?? 0} file đã đóng gói
        </summary>
        <div class="mt-1.5 max-h-[150px] overflow-auto rounded-[4px] border border-line bg-bg p-2" data-selectable>
          {#each groups as g (g.label)}
            {#each g.files as f (f)}
              <div class="flex gap-2 font-mono text-[10.5px] leading-5">
                <span class="w-[96px] shrink-0 text-muted">{g.label}</span>
                <span class="min-w-0 truncate text-fg" title={f}>{f}</span>
              </div>
            {/each}
          {/each}
        </div>
      </details>
    {/if}
  </div>
{/if}
