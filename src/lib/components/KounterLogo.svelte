<script lang="ts">
  interface Props {
    size?: number;
    class?: string;
    glow?: boolean;
  }

  let { size = 24, class: className = '' }: Props = $props();
</script>

<!-- Minimal monochrome LearnHarness-style vector mark -->
<svg
  width={size}
  height={size}
  viewBox="0 0 32 32"
  fill="none"
  xmlns="http://www.w3.org/2000/svg"
  aria-label="Kounter"
  class={className}
>
  <rect x="2" y="2" width="28" height="28" rx="6" stroke="currentColor" stroke-width="1.75" />
  <path
    d="M10.5 8.5V23.5M10.5 16L20.5 8.5M14 13.4L21.5 23.5"
    stroke="currentColor"
    stroke-width="2.2"
    stroke-linecap="round"
    stroke-linejoin="round"
  />
</svg>
