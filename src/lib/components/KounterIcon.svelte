<script lang="ts">
  export type KounterIconName = 'figma' | 'live' | 'bugfix' | 'code' | 'vdi' | 'tlgp' | 'bizflow' | 'antigravity';

  interface Props {
    name: KounterIconName;
    size?: number;
    active?: boolean;
    class?: string;
  }

  let { name, size = 18, active = false, class: className = '' }: Props = $props();
  const uid = `ki-${Math.random().toString(36).slice(2, 7)}`;
</script>

{#if name === 'figma'}
  <!-- Custom SVG: Precision Figma-to-Code Prism Frame -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <defs>
      <linearGradient id={`${uid}-f`} x1="3" y1="3" x2="21" y2="21" gradientUnits="userSpaceOnUse">
        <stop offset="0%" style={active ? 'stop-color: #ffffff;' : 'stop-color: var(--lavender);'} />
        <stop offset="100%" style={active ? 'stop-color: var(--lavender);' : 'stop-color: var(--accent);'} />
      </linearGradient>
    </defs>
    <rect x="3.2" y="3.2" width="17.6" height="17.6" rx="5" fill={`url(#${uid}-f)`} fill-opacity={active ? '0.28' : '0.12'} stroke="currentColor" stroke-width="1.65" />
    <path d="M8.5 9.2L6.2 12L8.5 14.8" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M15.5 9.2L17.8 12L15.5 14.8" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M13.2 8.2L10.8 15.8" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" />
  </svg>
{:else if name === 'live'}
  <!-- Custom SVG: Live CSS Spec Radar & Eye-Check -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <path
      d="M2.6 12C4.7 7.6 8.1 5.4 12 5.4C15.9 5.4 19.3 7.6 21.4 12C19.3 16.4 15.9 18.6 12 18.6C8.1 18.6 4.7 16.4 2.6 12Z"
      fill="currentColor"
      fill-opacity={active ? '0.24' : '0.1'}
      stroke="currentColor"
      stroke-width="1.65"
      stroke-linejoin="round"
    />
    <circle cx="12" cy="12" r="3.2" stroke="currentColor" stroke-width="1.65" />
    <circle cx="12" cy="12" r="1.2" fill="currentColor" />
    <circle cx="18.8" cy="5.6" r="2.1" style={active ? 'fill: #ffffff;' : 'fill: var(--success, #10b981);'} />
  </svg>
{:else if name === 'bugfix'}
  <!-- Custom SVG: Precision Bugfix Target & Code Graph Reticle -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <rect
      x="7.2"
      y="7.8"
      width="9.6"
      height="11"
      rx="4.8"
      fill="currentColor"
      fill-opacity={active ? '0.24' : '0.1'}
      stroke="currentColor"
      stroke-width="1.65"
    />
    <path d="M9.4 7.8C9.4 6.1 10.6 5 12 5C13.4 5 14.6 6.1 14.6 7.8" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" />
    <path d="M12 10.2V18.6" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" />
    <path d="M4.2 10.6H7.2M16.8 10.6H19.8M3.8 14.4H7.2M16.8 14.4H20.2M5.2 18L7.8 16.8M18.8 18L16.2 16.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    <path d="M9.2 4.8L7.6 3.2M14.8 4.8L16.4 3.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
    <circle cx="18.6" cy="5.6" r="2" style={active ? 'fill: #ffffff;' : 'fill: var(--warning, #f59e0b);'} />
  </svg>
{:else if name === 'code'}
  <!-- Custom SVG: Quick Code Workbench Editor Brackets & Cursor -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <rect
      x="3"
      y="4"
      width="18"
      height="16"
      rx="3"
      fill="currentColor"
      fill-opacity={active ? '0.24' : '0.1'}
      stroke="currentColor"
      stroke-width="1.65"
    />
    <path d="M8.8 9.2L6.2 12L8.8 14.8" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M15.2 9.2L17.8 12L15.2 14.8" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M13 8.4L11 15.6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
  </svg>
{:else if name === 'vdi'}
  <!-- Custom SVG: Universal Non-Destructive Shield Cube -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <path
      d="M12 2.8L19.6 6.8V15.4C19.6 17.7 16.4 20.1 12 21.4C7.6 20.1 4.4 17.7 4.4 15.4V6.8L12 2.8Z"
      fill="currentColor"
      fill-opacity={active ? '0.26' : '0.1'}
      stroke="currentColor"
      stroke-width="1.65"
      stroke-linejoin="round"
    />
    <path d="M4.8 7.2L12 11.1L19.2 7.2" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M12 11.1V20.8" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" />
    <path d="M8.8 13.8L10.7 15.5L15.2 11.8" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" />
  </svg>
{:else if name === 'tlgp'}
  <!-- Custom SVG: TLGP Spec Document with Spark Annotation -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <path
      d="M6.5 3.2H14L18.8 8V18.6C18.8 19.8 17.8 20.8 16.6 20.8H6.5C5.3 20.8 4.3 19.8 4.3 18.6V5.4C4.3 4.2 5.3 3.2 6.5 3.2Z"
      fill="currentColor"
      fill-opacity={active ? '0.26' : '0.1'}
      stroke="currentColor"
      stroke-width="1.65"
      stroke-linejoin="round"
    />
    <path d="M13.6 3.4V8.2H18.4" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round" />
    <path d="M7.8 12.2H15.2M7.8 15.8H12.6" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" />
    <circle cx="17.8" cy="16.4" r="2.6" style={active ? 'fill: #ffffff;' : 'fill: var(--orchid);'} fill-opacity="0.94" />
  </svg>
{:else if name === 'bizflow'}
  <!-- Custom SVG: Business Flow swimlane nodes -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <rect x="3" y="3.6" width="7.2" height="5.6" rx="1.8" fill="currentColor" fill-opacity={active ? '0.26' : '0.1'} stroke="currentColor" stroke-width="1.6" />
    <rect x="13.8" y="9.2" width="7.2" height="5.6" rx="1.8" fill="currentColor" fill-opacity={active ? '0.26' : '0.1'} stroke="currentColor" stroke-width="1.6" />
    <rect x="3" y="14.8" width="7.2" height="5.6" rx="1.8" fill="currentColor" fill-opacity={active ? '0.26' : '0.1'} stroke="currentColor" stroke-width="1.6" />
    <path d="M10.2 6.4H12.2C13 6.4 13.6 7 13.6 7.8V12M10.2 17.6H12.2C13 17.6 13.6 17 13.6 16.2V12" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" />
    <circle cx="17.4" cy="12" r="1.5" style={active ? 'fill: #ffffff;' : 'fill: var(--orchid);'} />
  </svg>
{:else}
  <!-- Custom SVG: Antigravity Orbital Core -->
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class={className}
    aria-hidden="true"
  >
    <ellipse
      cx="12"
      cy="12"
      rx="9.2"
      ry="4.4"
      transform="rotate(-32 12 12)"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-opacity="0.86"
    />
    <ellipse
      cx="12"
      cy="12"
      rx="9.2"
      ry="4.4"
      transform="rotate(32 12 12)"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-opacity="0.56"
    />
    <circle cx="12" cy="12" r="3.4" fill="currentColor" />
    <circle cx="18.6" cy="7.2" r="1.5" style={active ? 'fill: #ffffff;' : 'fill: var(--lavender);'} />
  </svg>
{/if}
