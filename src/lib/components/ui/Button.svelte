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

  const variants: Record<Variant, string> = {
    primary: 'lunor-btn-primary',
    secondary: 'lunor-btn-secondary',
    soft: 'bg-accent-soft text-lavender border border-accent/35 hover:bg-accent/25 hover:border-accent/60 hover:text-fg-strong hover:-translate-y-px active:translate-y-0',
    outline: 'bg-transparent text-fg border border-line-strong hover:bg-surface-2 hover:border-accent/45 hover:text-fg-strong hover:-translate-y-px',
    ghost: 'bg-transparent text-muted hover:bg-surface-2/80 hover:text-fg-strong',
    danger: 'bg-danger-soft text-danger border border-danger/35 hover:bg-danger/25 hover:border-danger/60 hover:-translate-y-px',
  };
  const sizes: Record<Size, string> = {
    xs: 'h-6.5 px-2.5 text-2xs gap-1 rounded-[8px]',
    sm: 'h-8 px-3 text-[12px] gap-1.5 rounded-ctl',
    md: 'h-9 px-3.5 text-[13px] gap-2 rounded-ctl',
  };
  const iconSize: Record<Size, number> = { xs: 12, sm: 14, md: 15 };
</script>

<button
  {type}
  disabled={disabled || loading}
  class={cx(
    'inline-flex shrink-0 items-center justify-center font-medium whitespace-nowrap transition-[transform,background-color,border-color,color,box-shadow] duration-150 select-none active:scale-[0.98] disabled:opacity-50 disabled:pointer-events-none',
    variants[variant],
    sizes[size],
    klass,
  )}
  {...rest}
>
  {#if loading}
    <LoaderCircle size={iconSize[size]} class="animate-spin" aria-hidden="true" />
  {:else if Icon}
    <Icon size={iconSize[size]} strokeWidth={1.9} aria-hidden="true" />
  {/if}
  {@render children?.()}
  {#if kbd}
    <kbd class="ml-1 rounded-md border border-current/20 bg-black/10 px-1.5 font-sans text-[10px] leading-4 opacity-75">{kbd}</kbd>
  {/if}
</button>
