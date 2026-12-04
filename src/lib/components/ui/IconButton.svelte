<script lang="ts">
  import type { HTMLButtonAttributes } from 'svelte/elements';
  import type { LucideIcon } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface Props extends Omit<HTMLButtonAttributes, 'children'> {
    icon: LucideIcon;
    label: string;
    size?: 'sm' | 'md';
    tooltipSide?: 'top' | 'bottom' | 'right' | 'left';
    active?: boolean;
    tone?: 'default' | 'danger';
    class?: string;
  }

  let {
    icon: Icon,
    label,
    size = 'md',
    tooltipSide = 'bottom',
    active = false,
    tone = 'default',
    class: klass = '',
    type = 'button',
    ...rest
  }: Props = $props();

  const sideClass = {
    top: 'bottom-full left-1/2 -translate-x-1/2 mb-1.5',
    bottom: 'top-full left-1/2 -translate-x-1/2 mt-1.5',
    right: 'left-full top-1/2 -translate-y-1/2 ml-2',
    left: 'right-full top-1/2 -translate-y-1/2 mr-2',
  };
</script>

<span class="group/tt relative inline-flex">
  <button
    {type}
    aria-label={label}
    class={cx(
      'inline-flex items-center justify-center rounded-ctl transition-colors disabled:opacity-40 disabled:pointer-events-none',
      size === 'sm' ? 'size-6' : 'size-7',
      active ? 'bg-surface-3 text-fg' : 'text-muted hover:bg-surface-2 hover:text-fg',
      tone === 'danger' && 'hover:!text-danger',
      klass,
    )}
    {...rest}
  >
    <Icon size={size === 'sm' ? 13 : 15} strokeWidth={2} />
  </button>
  <span
    role="tooltip"
    class={cx(
      'pointer-events-none absolute z-50 rounded-md border border-line bg-surface px-2 py-1 text-2xs whitespace-nowrap text-fg opacity-0 shadow-pop transition-opacity delay-0 group-hover/tt:opacity-100 group-hover/tt:delay-300',
      sideClass[tooltipSide],
    )}
  >
    {label}
  </span>
</span>
