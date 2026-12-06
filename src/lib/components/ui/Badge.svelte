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
    neutral: 'bg-bg text-muted border-line',
    accent: 'bg-surface-2 text-fg-strong border-line-strong',
    orchid: 'bg-surface-2 text-fg-strong border-line-strong',
    indigo: 'bg-surface-2 text-fg-strong border-line-strong',
    fuchsia: 'bg-surface-2 text-fg-strong border-line-strong',
    success: 'bg-success-soft text-success border-success/40',
    warning: 'bg-warning-soft text-warning border-warning/40',
    danger: 'bg-danger-soft text-danger border-danger/40',
    info: 'bg-surface-2 text-fg border-line',
  };
</script>

<span
  {title}
  class={cx(
    'inline-flex h-5 max-w-full shrink-0 items-center gap-1.5 rounded-[4px] border px-2 text-[10.5px] font-medium whitespace-nowrap',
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
