<script lang="ts">
  import { cx } from '../utils';

  interface Props {
    text: string;
    class?: string;
  }

  let { text, class: klass = '' }: Props = $props();
</script>

<span class={cx('lh-shimmer', klass)}>{text}</span>
