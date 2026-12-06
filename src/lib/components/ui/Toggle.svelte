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
      'relative mt-0.5 inline-flex h-[18px] w-8 shrink-0 items-center rounded-full border transition-colors',
      checked
        ? 'border-primary-bg bg-primary-bg'
        : 'border-line bg-surface',
    )}
  >
    <span
      class={cx(
        'inline-block size-3 rounded-full transition-transform',
        checked ? 'translate-x-[15px] bg-primary-fg' : 'translate-x-[2px] bg-muted',
      )}
    ></span>
  </button>
  {#if label || description || children}
    <button type="button" class="min-w-0 cursor-pointer text-left" tabindex="-1" onclick={toggle} {disabled}>
      {#if label}<span class="block text-[12px] leading-[18px] font-medium text-fg-strong">{label}</span>{/if}
      {#if description}<span class="font-prose block text-[12.5px] text-muted">{description}</span>{/if}
      {@render children?.()}
    </button>
  {/if}
</div>
