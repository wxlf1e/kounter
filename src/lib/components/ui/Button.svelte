<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { HTMLButtonAttributes } from 'svelte/elements';
  import type { LucideIcon } from '@lucide/svelte';
  import { LoaderCircle } from '@lucide/svelte';
  import { cx } from '../../utils';

  type Variant = 'primary' | 'secondary' | 'soft' | 'ghost' | 'danger' | 'outline';
  type Size = 'xs' | 'sm' | 'md';

  interface Props extends Omit<HTMLButtonAttributes, 'children'> {
    variant?: Variant;
    size?: Size;
    icon?: LucideIcon;
    loading?: boolean;
    kbd?: string;
    class?: string;
    children?: Snippet;
  }

  let {
    variant = 'secondary',
    size = 'md',
    icon: Icon,
    loading = false,
    kbd,
    class: klass = '',
    type = 'button',
    disabled,
    children,
    ...rest
  }: Props = $props();

  /* LearnHarness button variants (components/ui/button.tsx): flat monochrome, 1px hairline borders, crisp hover */
  const variants: Record<Variant, string> = {
    primary: 'lunor-btn-primary',
    secondary: 'lunor-btn-secondary',
    soft: 'bg-surface-2 text-fg-strong border border-line hover:border-line-strong hover:bg-surface-3',
    outline: 'bg-bg text-fg border border-line hover:bg-surface-2 hover:border-line-strong hover:text-fg-strong',
    ghost: 'bg-transparent text-muted border border-transparent hover:bg-surface-2 hover:text-fg-strong',
    danger: 'bg-danger-soft text-danger border border-danger/45 hover:bg-danger/20 hover:border-danger',
  };
  const sizes: Record<Size, string> = {
    xs: 'h-6 px-2 text-[11px] gap-1 rounded-[5px]',
    sm: 'h-7.5 px-2.5 text-[11.5px] gap-1.5 rounded-[6px]',
    md: 'h-8.5 px-3.5 text-[12px] gap-1.5 rounded-[6px]',
  };
  const iconSize: Record<Size, number> = { xs: 12, sm: 13, md: 14 };
</script>

<button
  {type}
  disabled={disabled || loading}
  class={cx(
    'inline-flex shrink-0 items-center justify-center font-medium whitespace-nowrap transition-colors duration-100 select-none disabled:opacity-45 disabled:pointer-events-none',
    variants[variant],
    sizes[size],
    klass,
  )}
  {...rest}
>
  {#if loading}
    <LoaderCircle size={iconSize[size]} class="animate-spin" aria-hidden="true" />
  {:else if Icon}
    <Icon size={iconSize[size]} strokeWidth={1.85} aria-hidden="true" />
  {/if}
  {@render children?.()}
  {#if kbd}
    <kbd class="ml-1 rounded-[3px] border border-current/25 px-1 text-[10px] leading-4 opacity-70">{kbd}</kbd>
  {/if}
</button>
