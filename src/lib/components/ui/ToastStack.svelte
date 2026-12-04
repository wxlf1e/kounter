<script lang="ts">
  import { CircleAlert, CircleCheck, Info, X } from '@lucide/svelte';
  import { toasts } from '../../stores/toasts.svelte';
  import { cx } from '../../utils';
</script>

<div class="pointer-events-none fixed right-4 bottom-9 z-[70] flex w-[370px] max-w-[calc(100vw-2rem)] flex-col gap-2" aria-live="polite">
  {#each toasts.items as t (t.id)}
    <div
      role="status"
      class="glass-popover pointer-events-auto flex animate-slide-in items-start gap-2.5 px-3.5 py-3"
    >
      <span
        class={cx(
          'mt-px flex size-6 shrink-0 items-center justify-center rounded-full border',
          t.tone === 'success' && 'border-success/35 bg-success-soft text-success',
          t.tone === 'danger' && 'border-danger/35 bg-danger-soft text-danger',
          t.tone !== 'success' && t.tone !== 'danger' && 'border-info/35 bg-info-soft text-info',
        )}
      >
        {#if t.tone === 'success'}
          <CircleCheck size={13} />
        {:else if t.tone === 'danger'}
          <CircleAlert size={13} />
        {:else}
          <Info size={13} />
        {/if}
      </span>
      <p class="min-w-0 flex-1 text-[12.5px] leading-snug break-words text-fg-strong" data-selectable>{t.message}</p>
      <button
        type="button"
        aria-label="Đóng thông báo"
        class="shrink-0 rounded-full p-1 text-subtle transition-colors hover:bg-surface-2 hover:text-fg-strong"
        onclick={() => toasts.dismiss(t.id)}
      >
        <X size={12} />
      </button>
    </div>
  {/each}
</div>
