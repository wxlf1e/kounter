<script lang="ts">
  import { X } from '@lucide/svelte';
  import { focusTrap } from '../../actions/focusTrap';
  import { ui } from '../../stores/ui.svelte';

  function onKeydown(e: KeyboardEvent): void {
    if (ui.lightboxSrc === null) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      ui.closeLightbox();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#if ui.lightboxSrc}
  <div
    use:focusTrap={true}
    role="dialog"
    aria-modal="true"
    aria-label="Xem ảnh toàn màn hình"
    tabindex="-1"
    class="fixed inset-0 z-[150] flex h-screen w-screen animate-fade-in items-center justify-center bg-black/95 p-3"
  >
    <button
      type="button"
      aria-label="Đóng ảnh"
      title="Đóng (Esc)"
      onclick={() => ui.closeLightbox()}
      class="fixed top-3 right-3 z-20 inline-flex h-8 items-center gap-1.5 rounded-[6px] border border-white/15 bg-[#161616] px-2.5 text-[11.5px] font-medium text-[#e6e6e6] transition-colors hover:bg-white/15 hover:text-white"
    >
      <X size={14} aria-hidden="true" /> Đóng
    </button>

    <button
      type="button"
      aria-label="Đóng ảnh toàn màn hình"
      title="Bấm hoặc nhấn Esc để đóng"
      onclick={() => ui.closeLightbox()}
      class="flex h-full w-full cursor-zoom-out items-center justify-center"
    >
      <img
        src={ui.lightboxSrc}
        alt="Xem toàn màn hình"
        class="h-full w-full object-contain select-none"
      />
    </button>
  </div>
{/if}
