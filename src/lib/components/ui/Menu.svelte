<script lang="ts" module>
  import type { LucideIcon } from '@lucide/svelte';

  export interface MenuItem {
    label: string;
    icon?: LucideIcon;
    danger?: boolean;
    disabled?: boolean;
    hint?: string;
    onselect: () => void;
  }
</script>

<script lang="ts">
  import { cx } from '../../utils';

  interface Props {
    items: MenuItem[];
    icon: LucideIcon;
    label: string;
    align?: 'left' | 'right';
  }

  let { items, icon: Icon, label, align = 'right' }: Props = $props();

  let open = $state(false);
  let root = $state<HTMLDivElement | null>(null);

  function onWindowClick(e: MouseEvent): void {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }

  function onKey(e: KeyboardEvent): void {
    if (!open) return;
    if (e.key === 'Escape') {
      open = false;
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const buttons = Array.from(root?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)') ?? []);
    if (buttons.length === 0) return;
    const idx = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const dir = e.key === 'ArrowDown' ? 1 : -1;
    buttons[(idx + dir + buttons.length) % buttons.length].focus();
  }

  function choose(item: MenuItem): void {
    open = false;
    item.onselect();
  }
</script>

<svelte:window onclick={onWindowClick} onkeydown={onKey} />

<div class="relative" bind:this={root}>
  <button
    type="button"
    aria-label={label}
    title={label}
    aria-haspopup="menu"
    aria-expanded={open}
    onclick={() => (open = !open)}
    class={cx(
      'inline-flex size-7 items-center justify-center rounded-md border transition-colors',
      open
        ? 'border-line-strong bg-surface-2 text-fg-strong'
        : 'border-transparent text-muted hover:bg-surface-2 hover:text-fg-strong',
    )}
  >
    <Icon size={14} />
  </button>
  {#if open}
    <div
      role="menu"
      class={cx(
        'glass-popover absolute top-full z-50 mt-1.5 min-w-[216px] animate-pop-in p-1',
        align === 'right' ? 'right-0' : 'left-0',
      )}
    >
      {#each items as item (item.label)}
        {@const ItemIcon = item.icon}
        <button
          type="button"
          role="menuitem"
          disabled={item.disabled}
          onclick={() => choose(item)}
          class={cx(
            'flex h-7.5 w-full items-center gap-2 rounded-[4px] px-2.5 text-left text-[11.5px] transition-colors disabled:opacity-40',
            item.danger ? 'text-danger hover:bg-danger-soft' : 'text-fg hover:bg-surface-2 hover:text-fg-strong',
          )}
        >
          {#if ItemIcon}<ItemIcon size={12.5} class={item.danger ? '' : 'text-muted'} />{/if}
          <span class="flex-1 truncate">{item.label}</span>
          {#if item.hint}<span class="font-mono text-[10px] text-muted">{item.hint}</span>{/if}
        </button>
      {/each}
    </div>
  {/if}
</div>
