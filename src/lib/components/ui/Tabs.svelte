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
    variant === 'underline' ? 'gap-1' : 'gap-0.5 rounded-md border border-line bg-bg p-0.5',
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
        'relative inline-flex shrink-0 items-center gap-1.5 font-medium whitespace-nowrap transition-colors duration-100',
        variant === 'underline'
          ? cx('h-8 rounded-md px-2.5 text-[12px]', active ? 'text-fg-strong' : 'text-muted hover:text-fg-strong')
          : cx(
              'h-6 rounded-[4px] px-2.5 text-[11px]',
              active
                ? 'bg-surface-2 text-fg-strong'
                : 'text-muted hover:text-fg-strong',
            ),
      )}
    >
      {#if item.icon}
        {@const Icon = item.icon}
        <Icon size={variant === 'underline' ? 13 : 11} class="opacity-85" />
      {/if}
      {item.label}
      {#if item.badge !== undefined && item.badge !== ''}
        <span class="rounded-[3px] border border-line bg-bg px-1 text-[10px] leading-4 text-muted tabular-nums">{item.badge}</span>
      {/if}
      {#if active && variant === 'underline'}
        <span class="absolute inset-x-2 -bottom-px h-px bg-fg-strong"></span>
      {/if}
    </button>
  {/each}
</div>
