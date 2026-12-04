<script lang="ts">
  import type { Snippet } from 'svelte';
  import { cx } from '../../utils';

  interface Props {
    checked?: boolean;
    label?: string;
    description?: string;
    disabled?: boolean;
    title?: string;
    class?: string;
    onchange?: (checked: boolean) => void;
    children?: Snippet;
  }

  let {
    checked = $bindable(false),
    label,
    description,
    disabled = false,
    title,
    class: klass = '',
    onchange,
    children,
  }: Props = $props();

  function toggle(): void {
    if (disabled) return;
    checked = !checked;
    onchange?.(checked);
  }
</script>

<div class={cx('inline-flex items-start gap-2.5', disabled && 'opacity-50', klass)} {title}>
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label={label}
    {disabled}
    onclick={toggle}
    class={cx(
      'relative mt-px inline-flex h-[19px] w-8.5 shrink-0 items-center rounded-full border transition-colors',
      checked
        ? 'border-orchid/60 bg-gradient-to-r from-orchid to-accent shadow-[0_0_12px_-2px_var(--accent)]'
        : 'border-line-strong bg-surface-3',
    )}
  >
    <span
      class={cx(
        'inline-block size-3.5 rounded-full bg-white shadow transition-transform',
        checked ? 'translate-x-[16px]' : 'translate-x-[2px]',
      )}
    ></span>
  </button>
  {#if label || description || children}
    <button type="button" class="min-w-0 cursor-pointer text-left" tabindex="-1" onclick={toggle} {disabled}>
      {#if label}<span class="block text-[12.5px] leading-[19px] font-medium text-fg">{label}</span>{/if}
      {#if description}<span class="block text-2xs text-muted">{description}</span>{/if}
      {@render children?.()}
    </button>
  {/if}
</div>
