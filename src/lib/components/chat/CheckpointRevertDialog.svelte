<script lang="ts">
  import { AlertTriangle, FileCode2, FileMinus2, FilePlus2, RotateCcw, Undo2, X } from '@lucide/svelte';
  import { api } from '../../api';
  import { gitStore } from '../../stores/git.svelte';
  import { tasks } from '../../stores/tasks.svelte';
  import { toasts } from '../../stores/toasts.svelte';
  import type { CheckpointPreviewResponse, Run } from '../../types';
  import { cx, errMessage } from '../../utils';
  import Button from '../ui/Button.svelte';
  import Dialog from '../ui/Dialog.svelte';

  interface Props {
    open: boolean;
    taskId: string;
    run: Run | null;
    promptPreview: string;
    onClose: () => void;
    onReverted: (opts: { rewindChat: boolean; promptText: string; canUndo: boolean }) => void;
  }

  let { open, taskId, run, promptPreview, onClose, onReverted }: Props = $props();

  let loading = $state(false);
  let applying = $state(false);
  let loadError = $state('');
  let preview = $state<CheckpointPreviewResponse | null>(null);
  let mode = $state<'code-and-chat' | 'code-only'>('code-and-chat');

  async function fetchPreview(): Promise<void> {
    if (!open || !run?.checkpoint?.preTree) return;
    loading = true;
    loadError = '';
    preview = null;
    try {
      preview = await api<CheckpointPreviewResponse>(
        `/api/tasks/${encodeURIComponent(taskId)}/checkpoints/preview`,
        {
          method: 'POST',
          body: {
            runId: run.runId,
            targetTree: run.checkpoint.preTree,
            checkpointBranch: run.checkpoint.branch ?? '',
          },
        },
      );
    } catch (err) {
      loadError = errMessage(err);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (open && run?.runId) {
      mode = 'code-and-chat';
      void fetchPreview();
    }
  });

  async function confirmRevert(): Promise<void> {
    if (!run?.checkpoint?.preTree || applying) return;
    applying = true;
    try {
      const rewindChat = mode === 'code-and-chat';
      const res = await api<{
        ok: boolean;
        totalApplied: number;
        restoredCount: number;
        recreatedCount: number;
        deletedCount: number;
        canUndo: boolean;
      }>(`/api/tasks/${encodeURIComponent(taskId)}/checkpoints/revert`, {
        method: 'POST',
        body: {
          runId: run.runId,
          targetTree: run.checkpoint.preTree,
          rewindChat,
        },
      });
      await gitStore.refresh(undefined, taskId, true);
      await tasks.load();
      toasts.success(
        res.totalApplied > 0
          ? `Đã revert ${res.totalApplied} file (${res.restoredCount} sửa, ${res.deletedCount} xóa, ${res.recreatedCount} khôi phục). Bạn có thể bấm Hoàn tác Revert nếu cần.`
          : 'Working tree đã khớp sẵn thời điểm trước prompt này.',
        { title: 'Checkpoint Revert' },
      );
      onReverted({ rewindChat, promptText: promptPreview, canUndo: Boolean(res.canUndo) });
      onClose();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Revert thất bại' });
    } finally {
      applying = false;
    }
  }

  function actionBadge(action: string): { label: string; cls: string } {
    if (action === 'delete') return { label: 'Xóa file mới', cls: 'border-danger/45 bg-danger-soft text-danger' };
    if (action === 'recreate') return { label: 'Khôi phục lại', cls: 'border-success/45 bg-success-soft text-success' };
    return { label: 'Hoàn nguyên', cls: 'border-warning/45 bg-warning-soft text-warning' };
  }
</script>

<Dialog
  {open}
  label="Revert Code về trước Prompt này"
  class="flex max-h-[82vh] w-[540px] max-w-[calc(100vw-2rem)] flex-col overflow-hidden"
  onclose={onClose}
>
  <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line px-4 py-3">
    <div class="flex items-center gap-2">
      <RotateCcw size={14} class="text-fg-strong" aria-hidden="true" />
      <h3 class="text-[13.5px] font-semibold text-fg-strong">Revert Code về trước Prompt này</h3>
    </div>
    <button
      type="button"
      onclick={onClose}
      aria-label="Đóng hộp thoại Revert"
      class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
    >
      <X size={13} />
    </button>
  </div>

  <div class="flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto px-4 py-3.5 text-[12px]">
    <!-- Prompt Quote -->
    <div class="rounded-md border border-line bg-bg px-3 py-2">
      <div class="mb-1 flex items-center justify-between gap-2 font-mono text-[10.5px] text-muted">
        <span>Mốc trước khi gửi prompt</span>
        {#if run?.checkpoint?.branch}
          <span>⎇ {run.checkpoint.branch}{run.checkpoint.headSha ? ` @${run.checkpoint.headSha}` : ''}</span>
        {/if}
      </div>
      <p class="line-clamp-2 text-[12px] text-fg-strong">{promptPreview}</p>
    </div>

    {#if loading}
      <div class="py-6 text-center font-mono text-[11.5px] text-muted">Đang đối chiếu diff với Working Tree hiện tại…</div>
    {:else if loadError}
      <div role="alert" class="rounded-md border border-danger/45 bg-danger-soft px-3 py-2 text-danger">
        {loadError}
      </div>
    {:else if preview}
      {#if preview.branchMismatch}
        <div role="alert" class="flex items-start gap-2 rounded-md border border-warning/50 bg-warning-soft px-3 py-2 text-[11.5px] text-warning">
          <AlertTriangle size={14} class="mt-0.5 shrink-0" />
          <span>
            Cảnh báo lệch nhánh: Checkpoint chụp ở nhánh <strong class="font-mono">{preview.checkpointBranch}</strong>, nhưng repo hiện đang ở <strong class="font-mono">{preview.currentBranch}</strong>.
          </span>
        </div>
      {/if}

      <!-- Affected files preview -->
      <div class="flex flex-col gap-1.5">
        <div class="flex items-center justify-between font-mono text-[11px] text-muted">
          <span>Thay đổi sẽ được áp dụng ({preview.totalChanges} file)</span>
          <span>
            {preview.restoreCount} hoàn nguyên · {preview.deleteCount} xóa · {preview.recreateCount} phục hồi
          </span>
        </div>

        {#if preview.files.length === 0}
          <div class="rounded-md border border-line bg-bg px-3 py-3 text-center font-mono text-[11px] text-muted">
            Mã nguồn hiện tại đã giống hệt thời điểm trước prompt này (0 file thay đổi).
          </div>
        {:else}
          <div class="max-h-52 divide-y divide-line/60 overflow-y-auto rounded-md border border-line bg-bg">
            {#each preview.files as f (f.path)}
              {@const b = actionBadge(f.action)}
              <div class="flex items-center justify-between gap-2 px-2.5 py-1.5 font-mono text-[11px]">
                <span class="flex min-w-0 items-center gap-1.5 text-fg-strong">
                  {#if f.action === 'delete'}
                    <FileMinus2 size={12} class="shrink-0 text-danger" />
                  {:else if f.action === 'recreate'}
                    <FilePlus2 size={12} class="shrink-0 text-success" />
                  {:else}
                    <FileCode2 size={12} class="shrink-0 text-warning" />
                  {/if}
                  <span class="truncate" title={f.path}>{f.path}</span>
                </span>
                <span class={cx('shrink-0 rounded-[3px] border px-1.5 py-0 text-[9.5px]', b.cls)}>
                  {b.label}
                </span>
              </div>
            {/each}
          </div>
        {/if}
      </div>

      <!-- Mode Selector (exact Antigravity semantics) -->
      <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
        <button
          type="button"
          onclick={() => (mode = 'code-and-chat')}
          class={cx(
            'flex flex-col items-start gap-0.5 rounded-md border p-2.5 text-left transition-colors',
            mode === 'code-and-chat'
              ? 'border-fg-strong bg-surface-2 text-fg-strong'
              : 'border-line bg-bg text-muted hover:border-line-strong hover:text-fg',
          )}
        >
          <span class="text-[11.5px] font-semibold text-fg-strong">Revert Code + Tua Chat</span>
          <span class="text-[10.5px] leading-snug text-muted">
            Khôi phục code, tua lịch sử về trước prompt & điền lại câu lệnh để sửa chạy lại.
          </span>
        </button>

        <button
          type="button"
          onclick={() => (mode = 'code-only')}
          class={cx(
            'flex flex-col items-start gap-0.5 rounded-md border p-2.5 text-left transition-colors',
            mode === 'code-only'
              ? 'border-fg-strong bg-surface-2 text-fg-strong'
              : 'border-line bg-bg text-muted hover:border-line-strong hover:text-fg',
          )}
        >
          <span class="text-[11.5px] font-semibold text-fg-strong">Chỉ Revert Code</span>
          <span class="text-[10.5px] leading-snug text-muted">
            Khôi phục file về trước prompt nhưng giữ nguyên đoạn hội thoại hiện tại.
          </span>
        </button>
      </div>

      <p class="flex items-center gap-1.5 font-mono text-[10.5px] text-muted">
        <Undo2 size={11.5} class="shrink-0" />
        <span>An toàn tuyệt đối: Kounter tự chụp bản dự phòng trước khi revert để bạn bấm Hoàn tác Revert bất cứ lúc nào.</span>
      </p>
    {/if}
  </div>

  <div class="flex shrink-0 items-center justify-end gap-2 border-t border-line px-4 py-3">
    <Button size="sm" variant="ghost" onclick={onClose}>Hủy</Button>
    <Button
      size="sm"
      variant="primary"
      icon={RotateCcw}
      loading={applying}
      disabled={loading || Boolean(loadError)}
      onclick={() => void confirmRevert()}
    >
      {mode === 'code-and-chat' ? 'Revert Code & Tua Chat' : 'Chỉ Revert Code'}
    </Button>
  </div>
</Dialog>
