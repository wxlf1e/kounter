<script lang="ts">
  interface Props {
    size?: number;
    class?: string;
    glow?: boolean;
  }

  let { size = 24, class: className = '', glow = false }: Props = $props();

  const uid = `kl-${Math.random().toString(36).slice(2, 8)}`;
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 128 128"
  fill="none"
  xmlns="http://www.w3.org/2000/svg"
  aria-label="Kounter"
  class={className}
  style={glow ? 'filter: drop-shadow(0 6px 16px var(--glass-glow));' : undefined}
>
  <defs>
    <linearGradient id={`${uid}-bg`} x1="10" y1="8" x2="118" y2="122" gradientUnits="userSpaceOnUse">
      <stop offset="0%" style="stop-color: #1c2947;" />
      <stop offset="48%" style="stop-color: #0e1629;" />
      <stop offset="100%" style="stop-color: #070b16;" />
    </linearGradient>
    <radialGradient
      id={`${uid}-aura`}
      cx="0"
      cy="0"
      r="1"
      gradientUnits="userSpaceOnUse"
      gradientTransform="translate(28 24) rotate(48) scale(104)"
    >
      <stop offset="0%" style="stop-color: var(--accent); stop-opacity: 0.72;" />
      <stop offset="46%" style="stop-color: var(--accent-2); stop-opacity: 0.24;" />
      <stop offset="100%" style="stop-color: var(--accent-deep); stop-opacity: 0;" />
    </radialGradient>
    <linearGradient id={`${uid}-rim`} x1="12" y1="10" x2="116" y2="118" gradientUnits="userSpaceOnUse">
      <stop offset="0%" style="stop-color: #ffffff; stop-opacity: 0.72;" />
      <stop offset="38%" style="stop-color: var(--accent); stop-opacity: 0.62;" />
      <stop offset="100%" style="stop-color: var(--accent-2); stop-opacity: 0.28;" />
    </linearGradient>
    <linearGradient id={`${uid}-k-stem`} x1="36" y1="28" x2="54" y2="100" gradientUnits="userSpaceOnUse">
      <stop offset="0%" style="stop-color: #ffffff;" />
      <stop offset="100%" style="stop-color: var(--lavender);" />
    </linearGradient>
    <linearGradient id={`${uid}-k-wing`} x1="56" y1="28" x2="96" y2="100" gradientUnits="userSpaceOnUse">
      <stop offset="0%" style="stop-color: #ffffff;" />
      <stop offset="36%" style="stop-color: var(--orchid);" />
      <stop offset="100%" style="stop-color: var(--accent-deep);" />
    </linearGradient>
    <linearGradient id={`${uid}-sheen`} x1="18" y1="10" x2="72" y2="66" gradientUnits="userSpaceOnUse">
      <stop offset="0%" style="stop-color: #ffffff; stop-opacity: 0.38;" />
      <stop offset="100%" style="stop-color: #ffffff; stop-opacity: 0;" />
    </linearGradient>
  </defs>

  <!-- 3D Claymorphism Sculpted Squircle -->
  <rect x="6" y="6" width="116" height="116" rx="32" fill={`url(#${uid}-bg)`} />
  <rect x="6" y="6" width="116" height="116" rx="32" fill={`url(#${uid}-aura)`} />
  <path
    d="M38 9H90C105 9 117 19 119 34C92 23 44 27 14 55C10 42 13 16 38 9Z"
    fill={`url(#${uid}-sheen)`}
  />
  <rect x="8" y="8" width="112" height="112" rx="30" stroke={`url(#${uid}-rim)`} stroke-width="3.5" />

  <!-- Dynamic Theme-Adaptive Prism K -->
  <rect x="34" y="30" width="15" height="68" rx="7.5" fill={`url(#${uid}-k-stem)`} />
  <path
    d="M55 64L83.5 32.5C86.2 29.5 90.8 29.5 93.4 32.4C95.8 35.1 95.7 39.2 93.2 41.8L72.5 64L93.8 86.2C96.3 88.9 96.3 93.1 93.7 95.7C91 98.4 86.6 98.3 84 95.5L55 64Z"
    fill={`url(#${uid}-k-wing)`}
  />
  <circle cx="92" cy="36" r="4.8" fill="#ffffff" fill-opacity="0.96" />
</svg>
