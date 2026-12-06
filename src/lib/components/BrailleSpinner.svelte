<script lang="ts">
  import { cx } from '../utils';

  /**
   * LearnHarness Terminal Braille Spinner (exact 10-frame cli-spinner geometry: ⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏).
   * Pure SVG + CSS compositor-only opacity animation (800ms cycle, 80ms/frame).
   */
  interface Props {
    label?: string;
    class?: string;
  }

  let { label = 'Working', class: klass = '' }: Props = $props();

  const FRAMES: readonly (readonly (readonly [number, number])[])[] = [
    [[1, 1], [1, 3], [3, 1]],
    [[1, 1], [3, 1], [3, 3]],
    [[1, 1], [3, 1], [3, 3], [3, 5]],
    [[3, 1], [3, 3], [3, 5]],
    [[1, 5], [3, 1], [3, 3], [3, 5]],
    [[1, 5], [3, 3], [3, 5]],
    [[1, 3], [1, 5], [3, 5]],
    [[1, 1], [1, 3], [1, 5], [3, 5]],
    [[1, 1], [1, 3], [1, 5]],
    [[1, 1], [1, 3], [1, 5], [3, 1]],
  ];
</script>

<svg
  viewBox="0 0 4 8"
  role="status"
  aria-label={label}
  class={cx('h-3 w-auto shrink-0 text-fg-strong', klass)}
>
  {#each FRAMES as dots, k (k)}
    <g class="braille-frame" data-frame={k} style={`animation-delay: ${k * 80}ms;`}>
      {#each dots as pt, di (di)}
        <circle cx={pt[0]} cy={pt[1]} r="0.8" fill="currentColor" />
      {/each}
    </g>
  {/each}
</svg>
