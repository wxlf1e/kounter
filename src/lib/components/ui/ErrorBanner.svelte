<script lang="ts">
  import { AlertTriangle, Bot, ChevronRight, ClipboardCopy, RefreshCw } from '@lucide/svelte';
  import { copyErrorForAi, sendErrorToAi } from '../../errorAi';
  import { humanizeError } from '../../errorTranslate';
  import { cx } from '../../utils';

  interface Props {
    error: unknown;
    area?: string;
    extra?: string;
    compact?: boolean;
    onretry?: () => void;
    class?: string;
  }

  let { error, area, extra, compact = false, onretry, class: klass = '' }: Props = $props();

  const info = $derived(humanizeError(error));
  const showRawToggle = $derived(Boolean(info.raw && info.raw !== info.message && info.raw !== info.title));
  let sending = $state(false);

  async function handleSendAi(): Promise<void> {
    if (sending) return;
    sending = true;
    try {
      await sendErrorToAi(error, { area, extra });
    } finally {
      sending = false;
    }
  }
</script>

{#if info.raw || info.message}
  <div
    role="alert"
    class={cx(
      'flex flex-col gap-2 rounded-md border border-danger/40 bg-danger-soft/75 text-fg',
      compact ? 'px-3 py-2 text-[11px]' : 'px-3.5 py-3 text-[11.5px]',
      klass,
    )}
    data-selectable
  >
    <div class="flex items-start gap-2">
      <AlertTriangle size={compact ? 13 : 14} aria-hidden="true" class="mt-0.5 shrink-0 text-danger" />
      <div class="min-w-0 flex-1 space-y-0.5">
        <p class="font-medium text-danger">{info.title}</p>
        {#if info.message && info.message !== info.title}
          <p class="leading-relaxed text-fg">{info.message}</p>
        {/if}
        {#if !compact && info.hint}
          <p class="leading-relaxed text-muted">{info.hint}</p>
        {/if}
      </div>
    </div>

    <div class="flex flex-wrap items-center gap-1.5 pl-5">
      <button
        type="button"
        disabled={sending}
        onclick={() => void handleSendAi()}
        class="inline-flex h-6.5 items-center gap-1 rounded-[4px] border border-fg-strong bg-fg-strong px-2 text-[10.5px] font-medium text-bg transition-opacity hover:opacity-88 disabled:opacity-50"
      >
        <Bot size={11} aria-hidden="true" />
        {sending ? 'Đang gửi AI…' : 'Gửi AI sửa'}
      </button>

      <button
        type="button"
        onclick={() => void copyErrorForAi(error, { area, extra })}
        class="inline-flex h-6.5 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] font-medium text-fg transition-colors hover:border-line-strong hover:bg-surface-2"
      >
        <ClipboardCopy size={10.5} aria-hidden="true" />
        Copy cho AI
      </button>

      {#if onretry}
        <button
          type="button"
          onclick={onretry}
          class="inline-flex h-6.5 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] font-medium text-fg transition-colors hover:border-line-strong hover:bg-surface-2"
        >
          <RefreshCw size={10.5} aria-hidden="true" />
          Thử lại
        </button>
      {/if}
    </div>

    {#if showRawToggle}
      <details class="group pl-5">
        <summary class="inline-flex cursor-pointer list-none items-center gap-1 text-[10.5px] text-muted select-none hover:text-fg-strong">
          <ChevronRight size={11} class="transition-transform group-open:rotate-90" />
          Chi tiết kỹ thuật
        </summary>
        <pre class="mt-1.5 max-h-[140px] overflow-auto rounded-[4px] border border-line bg-bg px-2.5 py-2 font-mono text-[10.5px] leading-relaxed whitespace-pre-wrap break-words text-muted">{info.raw}</pre>
      </details>
    {/if}
  </div>
{/if}
