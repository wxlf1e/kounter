<script lang="ts">
  import { cx } from '../../utils';

  interface Props {
    lines?: number;
    class?: string;
  }

  let { lines = 3, class: klass = '' }: Props = $props();
</script>

<div class={cx('flex flex-col gap-2', klass)} aria-hidden="true">
  {#each Array.from({ length: lines }, (_, i) => i) as i (i)}
    <div class="h-8 animate-pulse rounded-ctl bg-surface-2" style:width={`${100 - (i % 3) * 14}%`}></div>
  {/each}
</div>
