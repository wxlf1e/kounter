<script lang="ts">
  import type { HTMLSelectAttributes } from 'svelte/elements';
  import { ChevronDown } from '@lucide/svelte';
  import { cx } from '../../utils';

  interface Option {
    value: string;
    label: string;
  }

  interface Props extends Omit<HTMLSelectAttributes, 'children'> {
    options: Option[];
    class?: string;
    inputSize?: 'sm' | 'md';
  }

  let { options, class: klass = '', inputSize = 'md', value = $bindable(), ...rest }: Props = $props();
</script>

<div class={cx('relative', klass)}>
  <select
    bind:value
    class={cx('ctl appearance-none pr-7', inputSize === 'sm' ? 'h-7 text-[12px]' : 'h-8')}
    {...rest}
  >
    {#each options as opt (opt.value)}
      <option value={opt.value}>{opt.label}</option>
    {/each}
  </select>
  <ChevronDown size={14} class="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-subtle" />
</div>
