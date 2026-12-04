<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { LucideIcon } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface Props {
    title?: string;
    subtitle?: string;
    icon?: LucideIcon;
    class?: string;
    bodyClass?: string;
    actions?: Snippet;
    children: Snippet;
  }

  let { title, subtitle, icon: Icon, class: klass = '', bodyClass = '', actions, children }: Props = $props();
</script>

<section class={cx('lunor-card flex min-w-0 flex-col', klass)}>
  {#if title || actions}
    <header class="flex min-h-13 items-center justify-between gap-3 border-b border-line px-4.5 py-2.5">
      <div class="flex min-w-0 items-center gap-2.5">
        {#if Icon}
          <span class="flex size-7 shrink-0 items-center justify-center rounded-full border border-accent/25 bg-accent-soft text-orchid">
            <Icon size={14} strokeWidth={1.9} />
          </span>
        {/if}
        <div class="min-w-0">
          {#if title}<h3 class="truncate text-[13.5px] font-semibold tracking-tight text-fg-strong">{title}</h3>{/if}
          {#if subtitle}<p class="truncate text-2xs text-muted">{subtitle}</p>{/if}
        </div>
      </div>
      {#if actions}<div class="flex shrink-0 items-center gap-1.5">{@render actions()}</div>{/if}
    </header>
  {/if}
  <div class={cx('flex min-h-0 flex-1 flex-col gap-3.5 p-4.5', bodyClass)}>
    {@render children()}
  </div>
</section>
