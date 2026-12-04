<script lang="ts">
  import type { Snippet } from 'svelte';
  import { cx } from '../../utils';

  interface Props {
    label?: string;
    hint?: string;
    class?: string;
    actions?: Snippet;
    children: Snippet;
  }

  let { label, hint, class: klass = '', actions, children }: Props = $props();
</script>

<div class={cx('flex min-w-0 flex-col gap-1.5', klass)}>
  {#if label || actions}
    <div class="flex min-h-5 items-center justify-between gap-2">
      {#if label}<span class="label truncate">{label}</span>{/if}
      {#if actions}<div class="flex shrink-0 items-center gap-1">{@render actions()}</div>{/if}
    </div>
  {/if}
  {@render children()}
  {#if hint}<span class="text-2xs text-subtle">{hint}</span>{/if}
</div>
