<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { LucideIcon } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface Props {
    icon: LucideIcon;
    title: string;
    description?: string;
    compact?: boolean;
    class?: string;
    children?: Snippet;
  }

  let { icon: Icon, title, description, compact = false, class: klass = '', children }: Props = $props();
</script>

<div class={cx('flex flex-col items-center justify-center text-center', compact ? 'gap-2 px-4 py-6' : 'gap-3 px-6 py-12', klass)}>
  <div
    class={cx(
      'flex items-center justify-center rounded-card border border-line bg-surface-2 text-subtle',
      compact ? 'size-9' : 'size-12',
    )}
  >
    <Icon size={compact ? 16 : 22} strokeWidth={1.75} />
  </div>
  <div class="max-w-md">
    <p class={cx('font-medium text-fg', compact ? 'text-[12.5px]' : 'text-[14px]')}>{title}</p>
    {#if description}<p class="mt-1 text-[12px] leading-relaxed text-muted">{description}</p>{/if}
  </div>
  {#if children}<div class="mt-1 flex flex-wrap items-center justify-center gap-2">{@render children()}</div>{/if}
</div>
