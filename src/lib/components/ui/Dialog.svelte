<script lang="ts">
  import type { Snippet } from 'svelte';
  import { focusTrap } from '../../actions/focusTrap';
  import { cx } from '../../utils';

  interface Props {
    open: boolean;
    onclose: () => void;
    label: string;
    class?: string;
    position?: 'center' | 'top';
    children: Snippet;
  }

  let { open, onclose, label, class: klass = '', position = 'center', children }: Props = $props();

  function onKeydown(e: KeyboardEvent): void {
    if (open && e.key === 'Escape') {
      e.stopPropagation();
      e.preventDefault();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#if open}
  <div
    class={cx(
      'fixed inset-0 z-[60] flex animate-fade-in justify-center bg-overlay backdrop-blur-[5px]',
      position === 'top' ? 'items-start pt-[12vh]' : 'items-center',
    )}
  >
    <button type="button" class="absolute inset-0 cursor-default" aria-label="Đóng" tabindex="-1" onclick={onclose}
    ></button>
    <div
      use:focusTrap={open}
      role="dialog"
      aria-modal="true"
      aria-label={label}
      tabindex="-1"
      class={cx('glass-popover relative animate-pop-in focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/60', klass)}
    >
      {@render children()}
    </div>
  </div>
{/if}
