<script lang="ts">
  import type { HTMLTextareaAttributes } from 'svelte/elements';
  import { cx } from '../../utils';

  interface Props extends HTMLTextareaAttributes {
    class?: string;
    mono?: boolean;
    el?: HTMLTextAreaElement | null;
  }

  let { class: klass = '', mono = false, value = $bindable(), el = $bindable(null), rows = 3, ...rest }: Props =
    $props();
</script>

<textarea
  bind:this={el}
  bind:value
  {rows}
  spellcheck="false"
  class={cx('ctl resize-y py-2 leading-relaxed', mono && 'font-mono text-[12px]', klass)}
  {...rest}
></textarea>
