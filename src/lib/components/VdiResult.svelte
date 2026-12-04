<script lang="ts">
  import { CircleAlert, CircleCheck } from '@lucide/svelte';
  import type { VdiPackResult } from '../types';

  let { result, elapsedMs, error }: { result: VdiPackResult | null; elapsedMs: number; error: string | null } =
    $props();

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
  <div class="flex animate-pop-in gap-2.5 rounded-subcard border border-danger/35 bg-danger-soft p-3.5 text-[12px] text-danger" data-selectable>
    <CircleAlert size={15} class="mt-px shrink-0" />
    <div><b>Lỗi đóng gói:</b> {error}</div>
  </div>
{:else if result}
  <div class="glass-subcard flex animate-pop-in flex-col gap-3 p-3.5">
    <div class="flex items-start gap-2.5">
      <span class="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full border border-success/35 bg-success-soft text-success">
        <CircleCheck size={13} />
      </span>
      <div class="min-w-0">
        <p class="text-[12.5px] font-semibold text-fg-strong">Đóng gói xong ({elapsedMs} ms)</p>
        <p class="mt-0.5 text-2xs text-muted">
          Self-Test: <span class="font-medium text-success">{result.selfTestPassed ? 'PASS (Atomic · 7-bit ASCII · Idempotent)' : 'N/A'}</span>
        </p>
        {#if result.scope?.label}
          <p class="mt-1 truncate text-2xs text-muted">
            Phạm vi: <code class="rounded-full border border-line bg-surface px-2 py-0.5 font-mono text-lavender">{result.scope.label}</code>
          </p>
        {/if}
      </div>
    </div>
    <div class="grid grid-cols-5 gap-1.5">
      {#each stats as s (s.label)}
        <div class="rounded-[11px] border border-line bg-surface/75 px-2 py-2 text-center">
          <div class={`text-[16px] font-semibold tabular-nums ${s.tone}`}>{s.value}</div>
          <div class="truncate text-[10px] text-subtle">{s.label}</div>
        </div>
      {/each}
    </div>
    {#if groups.some((g) => g.files.length > 0)}
      <div class="max-h-[180px] overflow-auto rounded-[11px] border border-line bg-bg/75 p-2.5" data-selectable>
        {#each groups as g (g.label)}
          {#each g.files as f (f)}
            <div class="flex gap-2 font-mono text-[11px] leading-5">
              <span class="w-[112px] shrink-0 {g.tone}">{g.label}</span>
              <span class="min-w-0 truncate text-fg/90" title={f}>{f}</span>
            </div>
          {/each}
        {/each}
      </div>
    {/if}
  </div>
{/if}
