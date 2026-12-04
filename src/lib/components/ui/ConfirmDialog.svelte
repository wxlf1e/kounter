<script lang="ts">
  import { TriangleAlert } from '@lucide/svelte';
  import { ui } from '../../stores/ui.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';

  const req = $derived(ui.confirmRequest);
</script>

<Dialog open={req !== null} onclose={() => ui.settleConfirm(false)} label={req?.title ?? 'Xác nhận'} class="w-[420px] p-5">
  {#if req}
    <div class="flex gap-3">
      {#if req.danger}
        <div class="flex size-9 shrink-0 items-center justify-center rounded-full bg-danger-soft text-danger">
          <TriangleAlert size={17} />
        </div>
      {/if}
      <div class="min-w-0 flex-1">
        <h2 class="text-[14px] font-semibold text-fg">{req.title}</h2>
        {#if req.message}<p class="mt-1.5 text-[12.5px] leading-relaxed text-muted">{req.message}</p>{/if}
      </div>
    </div>
    <div class="mt-5 flex justify-end gap-2">
      <Button variant="ghost" onclick={() => ui.settleConfirm(false)}>Hủy</Button>
      <Button variant={req.danger ? 'danger' : 'primary'} autofocus onclick={() => ui.settleConfirm(true)}>
        {req.confirmLabel ?? 'Đồng ý'}
      </Button>
    </div>
  {/if}
</Dialog>
