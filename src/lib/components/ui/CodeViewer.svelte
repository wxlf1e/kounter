<script lang="ts">
  import type { Snippet } from 'svelte';
  import { Check, Copy, FileCode2 } from '@lucide/svelte';
  import { copyText } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { cx, errMessage } from '../../utils';

  interface Props {
    content: string;
    title?: string;
    meta?: string;
    lineNumbers?: boolean;
    wrap?: boolean;
    placeholder?: string;
    maxChars?: number;
    flush?: boolean;
    class?: string;
    /** Custom copy handler (e.g. backend pbcopy). Falls back to clipboard plugin. */
    oncopy?: () => Promise<void>;
    copyLabel?: string;
    actions?: Snippet;
  }

  let {
    content,
    title,
    meta,
    lineNumbers = true,
    wrap = false,
    placeholder = 'Chưa có nội dung.',
    maxChars = 400_000,
    flush = false,
    class: klass = '',
    oncopy,
    copyLabel = 'Sao chép',
    actions,
  }: Props = $props();

  let copied = $state(false);

  const shown = $derived(content.length > maxChars ? content.slice(0, maxChars) : content);
  const truncated = $derived(content.length > maxChars);
  const lines = $derived(shown ? shown.split(/\r?\n/) : []);
  const gutter = $derived(lines.length > 0 ? Array.from({ length: lines.length }, (_, i) => i + 1).join('\n') : '');

  async function copy(): Promise<void> {
    if (!content) {
      toasts.show('Chưa có nội dung để copy.');
      return;
    }
    try {
      if (oncopy) await oncopy();
      else {
        await copyText(content);
        toasts.success('Đã copy vào clipboard');
      }
      copied = true;
      setTimeout(() => (copied = false), 1400);
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }
</script>

<div class={cx(flush ? 'flex min-h-0 flex-col overflow-hidden bg-bg' : 'clay-card flex min-h-0 flex-col overflow-hidden', klass)}>
  {#if title || meta || actions || content}
    <div class="flex h-9 shrink-0 items-center justify-between gap-2 border-b border-line px-3.5">
      <div class="flex min-w-0 items-center gap-2">
        <FileCode2 size={12} aria-hidden="true" class="shrink-0 text-muted" />
        {#if title}<span class="truncate font-mono text-[11.5px] font-medium text-fg-strong">{title}</span>{/if}
        {#if meta}<span class="truncate text-[10.5px] text-muted">{meta}</span>{/if}
      </div>
      <div class="flex shrink-0 items-center gap-1.5">
        {@render actions?.()}
        <button
          type="button"
          onclick={copy}
          disabled={!content}
          class="inline-flex h-6.5 items-center gap-1 rounded-[4px] border border-line bg-surface px-2 text-[11px] font-medium text-fg transition-colors hover:border-line-strong hover:bg-surface-2 disabled:opacity-40"
        >
          {#if copied}<Check size={11} class="text-success" />{:else}<Copy size={11} class="text-muted" />{/if}
          {copied ? 'Đã copy' : copyLabel}
        </button>
      </div>
    </div>
  {/if}
  {#if !content}
    <div class="flex flex-1 items-center justify-center p-6 text-center text-[12px] text-subtle">{placeholder}</div>
  {:else}
    <div class="flex min-h-0 flex-1 overflow-auto" data-selectable>
      {#if lineNumbers}
        <pre
          aria-hidden="true"
          class="mono sticky left-0 shrink-0 border-r border-line bg-bg/95 px-3 py-3 text-right text-subtle/75 select-none">{gutter}</pre>
      {/if}
      <pre
        class={cx('mono min-w-0 flex-1 px-3.5 py-3 text-fg', wrap ? 'break-words whitespace-pre-wrap' : 'whitespace-pre')}>{shown}{#if truncated}

/* … đã cắt bớt, nội dung quá dài … */{/if}</pre>
    </div>
  {/if}
</div>
