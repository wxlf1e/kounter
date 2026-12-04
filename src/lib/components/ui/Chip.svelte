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
    'inline-flex h-6.5 max-w-full items-center gap-1.5 rounded-full border border-accent/25 bg-accent-soft pr-1.5 pl-3 text-2xs font-medium text-fg',
    !onremove && 'pr-3',
    mono && 'font-mono',
    klass,
  )}
  {title}
>
  {#if onclick}
    <button type="button" class="truncate hover:text-orchid" {onclick}>{@render children()}</button>
  {:else}
    <span class="truncate">{@render children()}</span>
  {/if}
  {#if onremove}
    <button
      type="button"
      aria-label={removeLabel}
      title={removeLabel}
      class="shrink-0 rounded-full p-0.5 text-muted hover:bg-surface-3 hover:text-danger"
      onclick={onremove}
    >
      <X size={11} />
    </button>
  {/if}
</span>
