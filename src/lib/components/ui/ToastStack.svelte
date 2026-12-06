<script lang="ts">
  import { Bot, CircleAlert, CircleCheck, ClipboardCopy, Info, X } from '@lucide/svelte';
  import { copyErrorForAi, sendErrorToAi } from '../../errorAi';
  import { toasts } from '../../stores/toasts.svelte';
  import { cx } from '../../utils';
</script>

<!-- Top-Center Elevated LearnHarness Toast Stack -->
<div
  class="pointer-events-none fixed top-3.5 left-1/2 z-[160] flex w-[min(540px,calc(100vw-2rem))] -translate-x-1/2 flex-col items-center gap-2"
  aria-live="polite"
>
  {#each toasts.items as t (t.id)}
    <div
      role="status"
      class={cx(
        'pointer-events-auto flex w-full animate-toast-in flex-col gap-2 rounded-[8px] border bg-surface px-4 py-3 shadow-[var(--shadow-pop)]',
        t.tone === 'success' && 'border-success/55',
        t.tone === 'danger' && 'border-danger/65',
        t.tone !== 'success' && t.tone !== 'danger' && 'border-line-strong',
      )}
    >
      <div class="flex items-start gap-3">
        <span
          class={cx(
            'mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-[5px]',
            t.tone === 'success' && 'bg-success-soft text-success',
            t.tone === 'danger' && 'bg-danger-soft text-danger',
            t.tone !== 'success' && t.tone !== 'danger' && 'bg-surface-2 text-fg-strong',
          )}
        >
          {#if t.tone === 'success'}
            <CircleCheck size={15} />
          {:else if t.tone === 'danger'}
            <CircleAlert size={15} />
          {:else}
            <Info size={15} />
          {/if}
        </span>

        <div class="min-w-0 flex-1 space-y-0.5">
          <p class="font-prose text-[14px] leading-snug font-medium break-words text-fg-strong" data-selectable>
            {t.message}
          </p>
          {#if t.tone === 'danger' && t.hint}
            <p class="text-[12px] leading-relaxed text-muted">{t.hint}</p>
          {/if}
        </div>

        <button
          type="button"
          aria-label="Đóng thông báo"
          class="flex size-6 shrink-0 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
          onclick={() => toasts.dismiss(t.id)}
        >
          <X size={14} />
        </button>
      </div>

      {#if t.tone === 'danger' && t.rawError}
        <div class="flex items-center gap-2 pl-9">
          <button
            type="button"
            onclick={() => {
              const raw = t.rawError ?? t.message;
              const area = t.area;
              toasts.dismiss(t.id);
              void sendErrorToAi(raw, { area });
            }}
            class="inline-flex h-7 items-center gap-1.5 rounded-[5px] border border-fg-strong bg-fg-strong px-2.5 text-[11.5px] font-medium text-bg transition-opacity hover:opacity-88"
          >
            <Bot size={12} aria-hidden="true" /> Gửi AI sửa
          </button>
          <button
            type="button"
            onclick={() => void copyErrorForAi(t.rawError ?? t.message, { area: t.area })}
            class="inline-flex h-7 items-center gap-1.5 rounded-[5px] border border-line bg-bg px-2.5 text-[11.5px] text-fg transition-colors hover:border-line-strong hover:bg-surface-2"
          >
            <ClipboardCopy size={11.5} aria-hidden="true" /> Copy lỗi
          </button>
        </div>
      {/if}
    </div>
  {/each}
</div>
