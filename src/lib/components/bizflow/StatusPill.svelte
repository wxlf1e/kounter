<script lang="ts">
  import { STATUS_META, statusOf } from '../../bizflow';

  interface Props {
    status?: string | null;
    compact?: boolean;
    class?: string;
  }

  let { status, compact = false, class: klass = '' }: Props = $props();
  const meta = $derived(STATUS_META[statusOf(status)]);
</script>

<span
  class="inline-flex shrink-0 items-center gap-1 rounded-full border px-1.5 py-px text-[10px] font-semibold whitespace-nowrap {klass}"
  style={`color: ${meta.color}; border-color: color-mix(in srgb, ${meta.color} 38%, transparent); background: color-mix(in srgb, ${meta.color} 13%, transparent);`}
  title={meta.label}
>
  <span class="size-1.5 rounded-full" style={`background: ${meta.color}`}></span>
  {#if !compact}{meta.label}{/if}
</span>
