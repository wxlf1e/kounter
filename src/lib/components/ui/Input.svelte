<script lang="ts">
  import type { HTMLInputAttributes } from 'svelte/elements';
  import { cx } from '../../utils';

  interface Props extends HTMLInputAttributes {
    class?: string;
    mono?: boolean;
    inputSize?: 'sm' | 'md';
    el?: HTMLInputElement | null;
  }

  let {
    class: klass = '',
    mono = false,
    inputSize = 'md',
    value = $bindable(),
    el = $bindable(null),
    type = 'text',
    ...rest
  }: Props = $props();
</script>

<input
  bind:this={el}
  bind:value
  {type}
  spellcheck="false"
  autocomplete="off"
  class={cx('ctl', inputSize === 'sm' ? 'h-7 text-[12px]' : 'h-8', mono && 'font-mono text-[12px]', klass)}
  {...rest}
/>
