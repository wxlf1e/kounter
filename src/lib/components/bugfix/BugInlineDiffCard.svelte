<script lang="ts">
  import {
    AlertTriangle,
    ChevronDown,
    ChevronRight,
    ExternalLink,
    FileCode2,
    Loader2,
    RefreshCw,
    RotateCcw,
  } from '@lucide/svelte';
  import { api } from '../../api';
  import { toasts } from '../../stores/toasts.svelte';
  import type {
    BugDiffLine,
    BugDiffResponse,
    BugFileDiff,
    BugfixWorkspace,
    BugItem,
    BugRevertResponse,
  } from '../../types';
  import { cx, errMessage } from '../../utils';
  import Button from '../ui/Button.svelte';

  interface Props {
    taskId: string;
    bug: BugItem;
    dirtyFiles: string[];
    onOpenFile: (relPath: string, line?: number) => void;
    onReverted: (ws: BugfixWorkspace, dirtyFiles: string[]) => void;
  }

  let { taskId, bug, dirtyFiles, onOpenFile, onReverted }: Props = $props();

  let diffData = $state<BugDiffResponse | null>(null);
  let loading = $state(false);
  let loadError = $state('');
  let expanded = $state<Record<string, boolean>>({});
  let reverting = $state(false);
  let confirmPrompt = $state<BugRevertResponse | null>(null);

  let reqSeq = 0;

  async function fetchDiff(): Promise<void> {
    if (!taskId || bug.changedFiles.length === 0) {
      diffData = null;
      loading = false;
      loadError = '';
      return;
    }
    const seq = ++reqSeq;
    loading = true;
    loadError = '';
    try {
      const res = await api<BugDiffResponse>(
        `/api/tasks/${encodeURIComponent(taskId)}/bugfix/bugs/${encodeURIComponent(bug.id)}/diff`,
        { method: 'POST', body: {} },
      );
      if (seq !== reqSeq) return;
      diffData = res;
      const nextExp: Record<string, boolean> = {};
      const firstDirty = res.files.find((f) => f.status === 'modified' || f.status === 'added');
      if (firstDirty) nextExp[firstDirty.relPath] = true;
      else if (res.files.length > 0) nextExp[res.files[0].relPath] = true;
      expanded = nextExp;
    } catch (err) {
      if (seq !== reqSeq) return;
      loadError = errMessage(err);
    } finally {
      if (seq === reqSeq) loading = false;
    }
  }

  $effect(() => {
    void bug.id;
    void bug.updatedAt;
    void bug.changedFiles.length;
    confirmPrompt = null;
    void fetchDiff();
  });

  async function triggerRevert(mode: '' | 'unique_only' | 'all'): Promise<void> {
    if (reverting) return;
    reverting = true;
    try {
      const res = await api<BugRevertResponse>(
        `/api/tasks/${encodeURIComponent(taskId)}/bugfix/bugs/${encodeURIComponent(bug.id)}/revert`,
        { method: 'POST', body: mode ? { mode } : {} },
      );
      if (res.needsConfirm) {
        confirmPrompt = res;
        return;
      }
      confirmPrompt = null;
      if (res.workspace) {
        onReverted(res.workspace, res.dirtyFiles ?? dirtyFiles);
      }
      const n = res.revertedFiles.length;
      if (res.skippedSharedFiles.length > 0) {
        toasts.show(
          `Đã hoàn tác ${n} file riêng của ${bug.id}; giữ nguyên ${res.skippedSharedFiles.length} file dùng chung.`,
          'neutral',
          3200,
        );
      } else {
        toasts.success(`Đã hoàn tác ${n} file của ${bug.id} về trạng thái trước khi sửa.`);
      }
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Hoàn tác bug' });
    } finally {
      reverting = false;
    }
  }

  function statusBadgeLabel(st: BugFileDiff['status']): string {
    if (st === 'modified') return 'Đã sửa';
    if (st === 'added') return 'Mới thêm';
    if (st === 'deleted') return 'Đã xóa';
    if (st === 'clean') return 'Đã sạch';
    return 'Không thấy';
  }

  function statusBadgeCls(st: BugFileDiff['status']): string {
    if (st === 'modified') return 'border-warning/50 bg-warning-soft/50 text-warning';
    if (st === 'added') return 'border-success/50 bg-success-soft/50 text-success';
    if (st === 'deleted') return 'border-danger/50 bg-danger-soft/50 text-danger';
    return 'border-line bg-surface text-muted';
  }

  function lineRowCls(kind: BugDiffLine['kind']): string {
    if (kind === 'add') return 'bg-success-soft/40 text-fg-strong';
    if (kind === 'del') return 'bg-danger-soft/45 text-danger';
    if (kind === 'hunk') return 'bg-surface-2/70 text-info';
    return 'text-fg';
  }

  function linePrefix(kind: BugDiffLine['kind']): string {
    if (kind === 'add') return '+';
    if (kind === 'del') return '-';
    if (kind === 'hunk') return '@';
    return ' ';
  }

  function firstChangeLine(file: BugFileDiff): number | undefined {
    const line = file.lines.find((l) => l.kind === 'add' && l.newLine !== null);
    return line?.newLine ?? undefined;
  }
</script>

{#if bug.changedFiles.length > 0}
  <div class="flex flex-col gap-2 rounded-[6px] border border-line bg-bg p-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap items-center gap-2 text-[11.5px]">
        <span class="font-semibold text-fg-strong">
          Thay đổi code ({bug.changedFiles.length} file)
        </span>
        {#if diffData && (diffData.totalAdditions > 0 || diffData.totalDeletions > 0)}
          <span class="font-mono text-[10.5px]">
            <span class="text-success">+{diffData.totalAdditions}</span>
            <span class="mx-0.5 text-muted">/</span>
            <span class="text-danger">-{diffData.totalDeletions}</span>
          </span>
        {/if}
      </div>

      <div class="flex items-center gap-1.5">
        <button
          type="button"
          onclick={() => void fetchDiff()}
          disabled={loading}
          aria-label="Làm mới diff của bug"
          title="Tải lại diff từ Git"
          class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-surface text-muted hover:bg-surface-2 hover:text-fg-strong disabled:opacity-45"
        >
          <RefreshCw size={11} class={loading ? 'animate-spin' : ''} />
        </button>

        {#if bug.status !== 'committed'}
          <Button
            size="xs"
            variant="danger"
            icon={RotateCcw}
            loading={reverting}
            onclick={() => void triggerRevert('')}
            title="Hoàn tác toàn bộ các file AI vừa sửa cho bug này về trạng thái trước đó"
          >
            Hoàn tác bug này
          </Button>
        {/if}
      </div>
    </div>

    <!-- Safe Overlap Confirmation Box -->
    {#if confirmPrompt}
      <div class="flex flex-col gap-2 rounded-[5px] border border-warning/50 bg-warning-soft/45 p-2.5 text-[11px]">
        <div class="flex items-start gap-2">
          <AlertTriangle size={14} class="mt-0.5 shrink-0 text-warning" aria-hidden="true" />
          <div class="min-w-0 flex-1 space-y-1">
            <div class="font-medium text-fg-strong">
              Có file đang dùng chung với bug khác chưa commit:
            </div>
            {#each confirmPrompt.sharedFiles as sf (sf.file)}
              <div class="font-mono text-[10px] text-fg">
                • {sf.file} <span class="text-muted">(trùng với {sf.otherBugIds.join(', ')})</span>
              </div>
            {/each}
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          {#if confirmPrompt.uniqueFiles.length > 0}
            <Button size="xs" variant="primary" loading={reverting} onclick={() => void triggerRevert('unique_only')}>
              Chỉ hoàn tác {confirmPrompt.uniqueFiles.length} file riêng
            </Button>
          {/if}
          <Button size="xs" variant="danger" loading={reverting} onclick={() => void triggerRevert('all')}>
            Hoàn tác tất cả
          </Button>
          <Button size="xs" variant="ghost" onclick={() => (confirmPrompt = null)}>Hủy</Button>
        </div>
      </div>
    {/if}

    {#if loading && !diffData}
      <div class="flex items-center gap-2 py-2 text-[11px] text-muted">
        <Loader2 size={12} class="animate-spin" />
        <span>Đang đọc Git diff…</span>
      </div>
    {:else if loadError}
      <div class="rounded-[4px] border border-danger/40 bg-danger-soft/40 p-2 text-[11px] text-danger">
        {loadError}
      </div>
    {:else if diffData}
      <div class="flex flex-col gap-1.5">
        {#each diffData.files as f (f.relPath)}
          {@const isOpen = Boolean(expanded[f.relPath])}
          {@const isDirty = dirtyFiles.includes(f.relPath)}
          <div class="overflow-hidden rounded-[5px] border border-line bg-surface">
            <div class="flex items-center justify-between gap-2 px-2.5 py-1.5">
              <button
                type="button"
                onclick={() => (expanded = { ...expanded, [f.relPath]: !isOpen })}
                class="flex min-w-0 flex-1 items-center gap-1.5 text-left text-[11px]"
              >
                {#if isOpen}
                  <ChevronDown size={12} class="shrink-0 text-muted" />
                {:else}
                  <ChevronRight size={12} class="shrink-0 text-muted" />
                {/if}
                <FileCode2 size={11.5} class={cx('shrink-0', isDirty ? 'text-warning' : 'text-success')} />
                <span class="truncate font-mono font-medium text-fg-strong" title={f.relPath}>
                  {f.relPath}
                </span>
                <span class={cx('shrink-0 rounded border px-1 py-0 font-mono text-[9.5px]', statusBadgeCls(f.status))}>
                  {statusBadgeLabel(f.status)}
                </span>
                {#if f.additions > 0 || f.deletions > 0}
                  <span class="shrink-0 font-mono text-[10px]">
                    <span class="text-success">+{f.additions}</span>
                    <span class="text-muted">/</span>
                    <span class="text-danger">-{f.deletions}</span>
                  </span>
                {/if}
              </button>

              <button
                type="button"
                onclick={() => onOpenFile(f.relPath, firstChangeLine(f))}
                aria-label={`Mở ${f.relPath} trong tab Code`}
                title="Mở file này trong tab Code"
                class="inline-flex shrink-0 items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 text-[10px] text-muted hover:bg-surface-2 hover:text-fg-strong"
              >
                <ExternalLink size={10} />
                <span>Mở</span>
              </button>
            </div>

            {#if isOpen}
              {#if f.lines.length === 0}
                <div class="border-t border-line bg-bg px-3 py-2 text-[10.5px] text-muted">
                  File chưa có thay đổi mới so với Git HEAD.
                </div>
              {:else}
                <div class="max-h-[260px] overflow-auto border-t border-line bg-bg font-mono text-[10.5px] leading-[1.45]">
                  {#each f.lines as ln, idx (`${f.relPath}:${idx}`)}
                    <div class={cx('flex min-w-max px-2 py-0.5', lineRowCls(ln.kind))}>
                      <span class="w-8 shrink-0 select-none pr-1.5 text-right text-[9.5px] text-muted/70">
                        {ln.oldLine ?? ''}
                      </span>
                      <span class="w-8 shrink-0 select-none pr-2 text-right text-[9.5px] text-muted/70">
                        {ln.newLine ?? ''}
                      </span>
                      <span class="w-4 shrink-0 select-none text-center opacity-80">
                        {linePrefix(ln.kind)}
                      </span>
                      <span class="whitespace-pre">{ln.text}</span>
                    </div>
                  {/each}
                  {#if f.truncated}
                    <div class="border-t border-line bg-surface px-3 py-1 text-[10px] text-muted">
                      Diff quá dài — bấm “Mở” ở góc phải để xem toàn bộ file trong tab Code.
                    </div>
                  {/if}
                </div>
              {/if}
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>
{/if}
