<script lang="ts" generics="T extends string">
  import type { LucideIcon } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface TabItem {
    id: T;
    label: string;
    icon?: LucideIcon;
    hint?: string;
    badge?: string | number;
  }

  interface Props {
    items: TabItem[];
    value: T;
    onchange: (id: T) => void;
    variant?: 'underline' | 'pill';
    class?: string;
    ariaLabel?: string;
  }

  let { items, value, onchange, variant = 'underline', class: klass = '', ariaLabel = 'Tabs' }: Props = $props();

  function onKey(e: KeyboardEvent, idx: number): void {
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
    e.preventDefault();
    const dir = e.key === 'ArrowRight' ? 1 : -1;
    const next = items[(idx + dir + items.length) % items.length];
    onchange(next.id);
    const parent = (e.currentTarget as HTMLElement).parentElement;
    const btn = parent?.querySelector<HTMLButtonElement>(`[data-tab="${next.id}"]`);
    btn?.focus();
  }
</script>

<div
  role="tablist"
  aria-label={ariaLabel}
  class={cx(
    'flex items-center',
    variant === 'underline' ? 'gap-1' : 'gap-1 rounded-full border border-line bg-surface-2/80 p-1',
    klass,
  )}
>
  {#each items as item, idx (item.id)}
    {@const active = item.id === value}
    <button
      type="button"
      role="tab"
      data-tab={item.id}
      aria-selected={active}
      tabindex={active ? 0 : -1}
      title={item.hint}
      onclick={() => onchange(item.id)}
      onkeydown={(e) => onKey(e, idx)}
      class={cx(
        'relative inline-flex shrink-0 items-center gap-1.5 font-medium whitespace-nowrap transition-colors duration-150',
        variant === 'underline'
          ? cx('h-9 rounded-full px-3 text-[12.5px]', active ? 'text-fg-strong' : 'text-muted hover:text-fg')
          : cx(
              'h-6.5 rounded-full px-3 text-2xs',
              active
                ? 'border border-accent/45 bg-accent-soft text-fg-strong shadow-[0_0_12px_-4px_var(--glass-glow)]'
                : 'border border-transparent text-muted hover:text-fg',
            ),
      )}
    >
      {#if item.icon}
        {@const Icon = item.icon}
        <Icon size={variant === 'underline' ? 14 : 12} class={active ? 'text-orchid' : ''} />
      {/if}
      {item.label}
      {#if item.badge !== undefined && item.badge !== ''}
        <span class="rounded-full bg-accent-soft px-1.5 text-[10px] leading-4 text-lavender tabular-nums">{item.badge}</span>
      {/if}
      {#if active && variant === 'underline'}
        <span class="absolute inset-x-3 -bottom-px h-0.5 rounded-full bg-gradient-to-r from-orchid to-accent"></span>
      {/if}
    </button>
  {/each}
</div>
