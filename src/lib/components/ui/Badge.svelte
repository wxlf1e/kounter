<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { LucideIcon } from '@lucide/svelte';
  import { cx, type Tone } from '../../utils';

  interface Props {
    tone?: Tone;
    dot?: boolean;
    pulse?: boolean;
    icon?: LucideIcon;
    mono?: boolean;
    title?: string;
    class?: string;
    children: Snippet;
  }

  let { tone = 'neutral', dot = false, pulse = false, icon: Icon, mono = false, title, class: klass = '', children }: Props =
    $props();

  const tones: Record<Tone, string> = {
    neutral: 'bg-surface-2 text-muted border-line',
    accent: 'bg-accent-soft text-lavender border-accent/30',
    orchid: 'bg-orchid-soft text-orchid border-orchid/30',
    indigo: 'bg-indigo-soft text-indigo border-indigo/30',
    fuchsia: 'bg-fuchsia-soft text-fuchsia border-fuchsia/30',
    success: 'bg-success-soft text-success border-success/25',
    warning: 'bg-warning-soft text-warning border-warning/25',
    danger: 'bg-danger-soft text-danger border-danger/25',
    info: 'bg-info-soft text-info border-info/30',
  };
</script>

<span
  {title}
  class={cx(
    'inline-flex h-5.5 max-w-full shrink-0 items-center gap-1.5 rounded-full border px-2.5 text-2xs font-medium whitespace-nowrap',
    tones[tone],
    mono && 'font-mono',
    klass,
  )}
>
  {#if dot}
    <span class={cx('size-1.5 rounded-full bg-current', pulse && 'animate-pulse')}></span>
  {/if}
  {#if Icon}<Icon size={11} />{/if}
  <span class="truncate">{@render children()}</span>
</span>
