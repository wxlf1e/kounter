<script lang="ts">
  import type { Snippet } from 'svelte';
  import { X } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface Props {
    title?: string;
    onremove?: () => void;
    removeLabel?: string;
    onclick?: () => void;
    mono?: boolean;
    class?: string;
    children: Snippet;
  }

  let { title, onremove, removeLabel = 'Gỡ', onclick, mono = false, class: klass = '', children }: Props = $props();
</script>

<span
  class={cx(
    'inline-flex h-6 max-w-full items-center gap-1.5 rounded-[4px] border border-line bg-bg pr-1.5 pl-2.5 text-[11px] font-medium text-fg',
    !onremove && 'pr-2.5',
    mono && 'font-mono',
    klass,
  )}
  {title}
>
  {#if onclick}
    <button type="button" class="truncate hover:text-fg-strong hover:underline" {onclick}>{@render children()}</button>
  {:else}
    <span class="truncate">{@render children()}</span>
  {/if}
  {#if onremove}
    <button
      type="button"
      aria-label={removeLabel}
      title={removeLabel}
      class="shrink-0 rounded-[3px] p-0.5 text-muted hover:bg-surface-2 hover:text-danger"
      onclick={onremove}
    >
      <X size={11} />
    </button>
  {/if}
</span>
