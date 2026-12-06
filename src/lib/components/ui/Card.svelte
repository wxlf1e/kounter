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
    <header class="flex min-h-11 items-center justify-between gap-3 border-b border-line px-4 py-2">
      <div class="flex min-w-0 items-center gap-2">
        {#if Icon}
          <Icon size={14} strokeWidth={1.85} class="shrink-0 text-muted" />
        {/if}
        <div class="min-w-0">
          {#if title}<h3 class="font-title truncate text-[14px] text-fg-strong">{title}</h3>{/if}
          {#if subtitle}<p class="truncate text-[11px] text-muted">{subtitle}</p>{/if}
        </div>
      </div>
      {#if actions}<div class="flex shrink-0 items-center gap-1.5">{@render actions()}</div>{/if}
    </header>
  {/if}
  <div class={cx('flex min-h-0 flex-1 flex-col gap-3 p-4', bodyClass)}>
    {@render children()}
  </div>
</section>
