<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { LucideIcon } from '@lucide/svelte';
  import { FileText } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface Props {
    name: string;
    meta?: string;
    title?: string;
    icon?: LucideIcon;
    active?: boolean;
    onselect?: () => void;
    actions?: Snippet;
  }

  let { name, meta, title, icon: Icon = FileText, active = false, onselect, actions }: Props = $props();
</script>

<div
  class={cx(
    'group flex items-center gap-3 rounded-[14px] border px-3 py-2.5 transition-colors',
    active
      ? 'lunor-nav-active'
      : 'clay-subcard hover:border-accent/40',
  )}
>
  {#if onselect}
    <button type="button" class="flex min-w-0 flex-1 items-center gap-2.5 text-left" {title} onclick={onselect}>
      <span
        class={cx(
          'flex size-7 shrink-0 items-center justify-center rounded-[8px] border',
          active ? 'border-orchid/35 bg-orchid-soft text-orchid' : 'border-line bg-surface text-muted',
        )}
      >
        <Icon size={14} />
      </span>
      <span class="min-w-0">
        <span class="block truncate font-mono text-[12px] font-medium text-fg">{name}</span>
        {#if meta}<span class="block truncate text-2xs text-subtle">{meta}</span>{/if}
      </span>
    </button>
  {:else}
    <div class="flex min-w-0 flex-1 items-center gap-2.5" {title}>
      <span class="flex size-7 shrink-0 items-center justify-center rounded-[8px] border border-accent/20 bg-accent-soft text-orchid">
        <Icon size={14} />
      </span>
      <span class="min-w-0">
        <span class="block truncate font-mono text-[12px] font-medium text-fg">{name}</span>
        {#if meta}<span class="block truncate text-2xs text-subtle">{meta}</span>{/if}
      </span>
    </div>
  {/if}
  {#if actions}<div class="flex shrink-0 items-center gap-0.5">{@render actions()}</div>{/if}
</div>
