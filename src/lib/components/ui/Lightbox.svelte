<script lang="ts">
  import { X } from '@lucide/svelte';
  import { ui } from '../../stores/ui.svelte';
  import Dialog from './Dialog.svelte';
</script>

<Dialog
  open={ui.lightboxSrc !== null}
  onclose={() => ui.closeLightbox()}
  label="Ảnh reference Figma"
  class="max-h-[92vh] max-w-[94vw] overflow-hidden bg-bg p-0"
>
  <button
    type="button"
    aria-label="Đóng ảnh"
    class="absolute top-2 right-2 z-10 rounded-full border border-line bg-surface/90 p-1.5 text-muted backdrop-blur hover:text-fg"
    onclick={() => ui.closeLightbox()}
  >
    <X size={16} />
  </button>
  {#if ui.lightboxSrc}
    <div class="max-h-[92vh] max-w-[94vw] overflow-auto">
      <img src={ui.lightboxSrc} alt="Figma reference (kích thước đầy đủ)" class="block max-w-none" />
    </div>
  {/if}
</Dialog>
