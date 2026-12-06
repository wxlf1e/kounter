<script lang="ts">
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();
</script>

<kbd
  class="inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[4px] border border-line bg-bg px-1 font-mono text-[10px] font-medium text-muted"
>
  {@render children()}
</kbd>
