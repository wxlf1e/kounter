<script lang="ts">
  import {
    AlertTriangle,
    CheckCircle2,
    ClipboardCopy,
    FileCode2,
    GitCommitHorizontal,
    PackageOpen,
    X,
  } from '@lucide/svelte';
  import { untrack } from 'svelte';
  import { api } from '../../api';
  import { copyText } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type { BugItem, CommitExecuteResponse, CommitPreviewResponse } from '../../types';
  import { cx, errMessage } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';
  import Dialog from '../ui/Dialog.svelte';

  interface Props {
    open: boolean;
    taskId: string;
    doneBugs: BugItem[];
    initialSelectedIds?: string[];
    onClose: () => void;
    onCommitted: (res: CommitExecuteResponse) => void;
  }

  let {
    open,
    taskId,
    doneBugs,
    initialSelectedIds = [],
    onClose,
    onCommitted,
  }: Props = $props();

  let selectedBugIds = $state<string[]>([]);
  let preview = $state<CommitPreviewResponse | null>(null);
  let loadingPreview = $state(false);
  let previewError = $state('');

  let selectedFiles = $state<string[]>([]);
  let commitMessage = $state('');
  let showOtherDirty = $state(false);
  let committing = $state(false);
  let commitResult = $state<CommitExecuteResponse | null>(null);
  let committedBugsSnapshot = $state<BugItem[]>([]);
  let prevOpen = false;

  $effect(() => {
    const isOpening = open && !prevOpen;
    prevOpen = open;
    if (isOpening) {
      untrack(() => {
        commitResult = null;
        committedBugsSnapshot = [];
        previewError = '';
        showOtherDirty = false;
        const validInitial = initialSelectedIds.filter((id) => doneBugs.some((b) => b.id === id));
        selectedBugIds = validInitial.length > 0 ? validInitial : doneBugs.map((b) => b.id);
      });
    }
  });

  $effect(() => {
    if (!open || commitResult) return;
    const ids = [...selectedBugIds];
    if (ids.length === 0) {
      preview = null;
      selectedFiles = [];
      commitMessage = '';
      return;
    }
    let cancelled = false;
    loadingPreview = true;
    previewError = '';
    void api<CommitPreviewResponse>(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/commit-preview`, {
      method: 'POST',
      body: { bugIds: ids },
    })
      .then((res) => {
        if (cancelled) return;
        preview = res;
        // Auto-select ONLY clean files; overlapping files stay unchecked unless user explicitly opts in
        selectedFiles = [...(res.cleanFiles ?? [])];
        commitMessage = res.suggestedMessage || '';
      })
      .catch((err) => {
        if (cancelled) return;
        previewError = errMessage(err);
        preview = null;
      })
      .finally(() => {
        if (!cancelled) loadingPreview = false;
      });
    return () => {
      cancelled = true;
    };
  });

  function toggleBug(id: string): void {
    if (selectedBugIds.includes(id)) {
      selectedBugIds = selectedBugIds.filter((x) => x !== id);
    } else {
      selectedBugIds = [...selectedBugIds, id];
    }
  }

  function toggleFile(file: string): void {
    if (selectedFiles.includes(file)) {
      selectedFiles = selectedFiles.filter((f) => f !== file);
    } else {
      selectedFiles = [...selectedFiles, file];
    }
  }

  async function executeCommit(): Promise<void> {
    if (committing || selectedBugIds.length === 0 || selectedFiles.length === 0 || !commitMessage.trim()) return;
    committing = true;
    try {
      const res = await api<CommitExecuteResponse>(`/api/tasks/${encodeURIComponent(taskId)}/bugfix/commit`, {
        method: 'POST',
        body: {
          bugIds: selectedBugIds,
          files: selectedFiles,
          message: commitMessage.trim(),
        },
      });
      const committedSet = new Set(selectedBugIds);
      committedBugsSnapshot = doneBugs.filter((b) => committedSet.has(b.id));
      commitResult = res;
      onCommitted(res);
      toasts.success(`Đã commit ${selectedBugIds.length} bug (${res.commitHash})`, { title: 'Selective Git Commit' });
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Commit thất bại' });
    } finally {
      committing = false;
    }
  }

  async function copyTesterReport(): Promise<void> {
    if (!commitResult) return;
    const committedSet = new Set(selectedBugIds);
    const items = committedBugsSnapshot.length > 0 ? committedBugsSnapshot : doneBugs.filter((b) => committedSet.has(b.id));
    const lines = [
      `Đã fix và commit ${items.length} bug (commit ${commitResult.commitHash}):`,
      '',
      ...items.map((b, i) => `${i + 1}. [${b.id}] ${b.title} — Đã fix xong (chờ Tester verify)`),
    ];
    try {
      await copyText(lines.join('\n'));
      toasts.success('Đã copy báo cáo gửi Tester');
    } catch (err) {
      toasts.error(errMessage(err));
    }
  }

  function handoffToVdi(): void {
    onClose();
    ui.setTab('vdi');
  }
</script>

<Dialog
  {open}
  onclose={onClose}
  label="Commit các Bug đã Done"
  class="flex max-h-[86vh] w-[720px] max-w-[94vw] flex-col overflow-hidden"
>
  <!-- Dialog Header -->
  <div class="flex items-center justify-between gap-3 border-b border-line bg-bg px-4 py-3">
    <div class="flex items-center gap-2">
      <GitCommitHorizontal size={16} class="text-success" />
      <h2 class="text-[14px] font-semibold text-fg-strong">
        {commitResult ? 'Commit thành công' : 'Selective Commit các Bug đã Done'}
      </h2>
    </div>
    <button
      type="button"
      onclick={onClose}
      aria-label="Đóng hộp thoại commit"
      class="flex size-7 items-center justify-center rounded-[5px] text-muted hover:bg-surface-2 hover:text-fg-strong"
    >
      <X size={15} />
    </button>
  </div>

  {#if commitResult}
    <!-- Post-Commit Success & VDI Handoff -->
    <div class="flex flex-col gap-4 overflow-y-auto p-5">
      <div class="flex items-start gap-3 rounded-[6px] border border-success/45 bg-success-soft p-3.5">
        <CheckCircle2 size={18} class="mt-0.5 shrink-0 text-success" />
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2">
            <span class="text-[13px] font-semibold text-fg-strong">Đã tạo commit an toàn</span>
            <Badge tone="success" mono>{commitResult.commitHash}</Badge>
          </div>
          <p class="mt-1 text-[12px] text-muted">
            Chỉ stage và commit đúng {commitResult.committedFiles.length} file của các bug Done đã chọn — code của các bug Fail hoặc đang sửa vẫn giữ nguyên trong working tree.
          </p>
        </div>
      </div>

      <div class="flex flex-col gap-1.5">
        <span class="text-[11px] font-medium text-muted">Commit message</span>
        <pre class="rounded-[5px] border border-line bg-bg p-2.5 font-mono text-[11px] whitespace-pre-wrap text-fg-strong">{commitResult.commitMessage}</pre>
      </div>

      <div class="flex flex-col gap-1.5">
        <span class="text-[11px] font-medium text-muted">Files đã commit ({commitResult.committedFiles.length})</span>
        <div class="flex max-h-[160px] flex-col divide-y divide-line/60 overflow-y-auto rounded-[5px] border border-line bg-bg">
          {#each commitResult.committedFiles as f (f)}
            <div class="flex items-center gap-2 px-2.5 py-1.5 font-mono text-[11px] text-fg">
              <FileCode2 size={12} class="shrink-0 text-success" />
              <span class="truncate">{f}</span>
            </div>
          {/each}
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-end gap-2 border-t border-line pt-3">
        <Button size="sm" variant="outline" icon={ClipboardCopy} onclick={copyTesterReport}>
          Copy báo cáo Tester
        </Button>
        <Button size="sm" variant="primary" icon={PackageOpen} onclick={handoffToVdi}>
          Mở sang Đóng gói VDI
        </Button>
        <Button size="sm" variant="ghost" onclick={onClose}>
          Đóng
        </Button>
      </div>
    </div>
  {:else}
    <!-- Selection & Preview Body -->
    <div class="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
      <!-- Step 1: Pick Done Bugs -->
      <div class="flex flex-col gap-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[11.5px] font-medium text-fg-strong">
            1. Chọn bug Done muốn gom vào commit ({selectedBugIds.length}/{doneBugs.length})
          </span>
          {#if doneBugs.length > 1}
            <button
              type="button"
              onclick={() =>
                (selectedBugIds = selectedBugIds.length === doneBugs.length ? [] : doneBugs.map((b) => b.id))}
              class="text-[11px] text-muted underline-offset-2 hover:text-fg-strong hover:underline"
            >
              {selectedBugIds.length === doneBugs.length ? 'Bỏ chọn tất cả' : 'Chọn tất cả'}
            </button>
          {/if}
        </div>

        {#if doneBugs.length === 0}
          <div class="rounded-[5px] border border-line bg-bg p-3 text-[12px] text-muted">
            Chưa có bug nào ở trạng thái Done. Hãy self-test và bấm ✓ Done trên các bug đã sửa đúng trước khi commit.
          </div>
        {:else}
          <div class="flex max-h-[150px] flex-col divide-y divide-line/60 overflow-y-auto rounded-[5px] border border-line bg-bg">
            {#each doneBugs as b (b.id)}
              {@const checked = selectedBugIds.includes(b.id)}
              <label class="flex cursor-pointer items-center gap-2.5 px-3 py-2 text-[12px] hover:bg-surface-2">
                <input
                  type="checkbox"
                  {checked}
                  onchange={() => toggleBug(b.id)}
                  class="size-3.5 accent-fg-strong"
                />
                <span class="shrink-0 font-mono text-[11px] font-semibold text-success">{b.id}</span>
                <span class="min-w-0 flex-1 truncate text-fg-strong">{b.title}</span>
                <span class="shrink-0 font-mono text-[10.5px] text-muted">{b.changedFiles.length} file</span>
              </label>
            {/each}
          </div>
        {/if}
      </div>

      {#if previewError}
        <div role="alert" class="rounded-[5px] border border-danger/45 bg-danger-soft px-3 py-2 text-[12px] text-danger">
          {previewError}
        </div>
      {/if}

      {#if loadingPreview}
        <div class="rounded-[5px] border border-line bg-bg px-3 py-4 text-center text-[12px] text-muted">
          Đang kiểm tra git diff & phát hiện file chồng lấn…
        </div>
      {:else if preview}
        <!-- Overlap Warnings -->
        {#if preview.overlappingFiles.length > 0}
          <div role="alert" class="flex flex-col gap-2 rounded-[6px] border border-danger/50 bg-danger-soft/75 p-3">
            <div class="flex items-start gap-2">
              <AlertTriangle size={15} class="mt-0.5 shrink-0 text-danger" />
              <div class="text-[11.5px] leading-relaxed">
                <span class="font-semibold text-danger">
                  Cảnh báo chồng lấn {preview.overlappingFiles.length} file với bug chưa Done!
                </span>
                <p class="text-fg">
                  Các file dưới đây cũng đang được sửa bởi bug Fail / Chờ Test nên được bỏ chọn mặc định để tránh đẩy code lỗi lên Git. Chỉ tick nếu bạn chắc chắn muốn commit kèm.
                </p>
              </div>
            </div>
            <div class="flex flex-col gap-1">
              {#each preview.overlappingFiles as ov (ov.file)}
                {@const checked = selectedFiles.includes(ov.file)}
                <label class="flex cursor-pointer items-center justify-between gap-2 rounded-[4px] border border-danger/35 bg-bg px-2.5 py-1.5 text-[11px]">
                  <span class="flex min-w-0 items-center gap-2">
                    <input
                      type="checkbox"
                      {checked}
                      onchange={() => toggleFile(ov.file)}
                      class="size-3.5 accent-danger"
                    />
                    <span class="truncate font-mono text-fg-strong">{ov.file}</span>
                  </span>
                  <span class="shrink-0 text-[10.5px] text-danger">
                    Chung với: {ov.blockingBugs.join(', ')}
                  </span>
                </label>
              {/each}
            </div>
          </div>
        {/if}

        <!-- Step 2: Clean Files -->
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center justify-between">
            <span class="text-[11.5px] font-medium text-fg-strong">
              2. Files sạch sẽ được stage bằng <code class="font-mono">git commit --only</code> ({selectedFiles.length} đã chọn)
            </span>
          </div>

          {#if preview.cleanFiles.length === 0 && preview.overlappingFiles.length === 0}
            <div class="rounded-[5px] border border-warning/45 bg-warning-soft px-3 py-2 text-[11.5px] text-warning">
              Không thấy file dirty nào khớp với các bug đã chọn trong <code class="font-mono">git status</code>. Bạn có thể mở danh sách file dirty khác bên dưới nếu cần chọn thủ công.
            </div>
          {:else if preview.cleanFiles.length > 0}
            <div class="flex max-h-[160px] flex-col divide-y divide-line/60 overflow-y-auto rounded-[5px] border border-line bg-bg">
              {#each preview.cleanFiles as file (file)}
                {@const checked = selectedFiles.includes(file)}
                <label class="flex cursor-pointer items-center gap-2 px-3 py-1.5 font-mono text-[11px] hover:bg-surface-2">
                  <input
                    type="checkbox"
                    {checked}
                    onchange={() => toggleFile(file)}
                    class="size-3.5 accent-fg-strong"
                  />
                  <span class="truncate text-fg-strong">{file}</span>
                </label>
              {/each}
            </div>
          {/if}

          {#if preview.otherDirtyFiles.length > 0}
            <div class="mt-1">
              <button
                type="button"
                onclick={() => (showOtherDirty = !showOtherDirty)}
                class="text-[11px] text-muted underline-offset-2 hover:text-fg-strong hover:underline"
              >
                {showOtherDirty ? 'Ẩn' : 'Hiện'} {preview.otherDirtyFiles.length} file dirty khác trong repo (chưa gắn bug)
              </button>
              {#if showOtherDirty}
                <div class="mt-1.5 flex max-h-[130px] flex-col divide-y divide-line/60 overflow-y-auto rounded-[5px] border border-line bg-bg">
                  {#each preview.otherDirtyFiles as file (file)}
                    {@const checked = selectedFiles.includes(file)}
                    <label class="flex cursor-pointer items-center gap-2 px-3 py-1.5 font-mono text-[11px] hover:bg-surface-2">
                      <input
                        type="checkbox"
                        {checked}
                        onchange={() => toggleFile(file)}
                        class="size-3.5 accent-fg-strong"
                      />
                      <span class="truncate text-muted">{file}</span>
                    </label>
                  {/each}
                </div>
              {/if}
            </div>
          {/if}
        </div>

        <!-- Step 3: Commit Message -->
        <div class="flex flex-col gap-1.5">
          <label for="bug-commit-msg" class="text-[11.5px] font-medium text-fg-strong">
            3. Commit message (Conventional Commit)
          </label>
          <textarea
            id="bug-commit-msg"
            rows={4}
            bind:value={commitMessage}
            class="w-full rounded-[5px] border border-line bg-bg p-2.5 font-mono text-[11.5px] text-fg-strong placeholder:text-muted/70 focus:border-line-strong"
          ></textarea>
        </div>
      {/if}
    </div>

    <!-- Footer Actions -->
    <div class="flex items-center justify-between gap-2 border-t border-line bg-bg px-4 py-2.5">
      <span class="text-[11px] text-muted">
        Chỉ stage đúng các file đã tick · Không ảnh hưởng file của bug Fail
      </span>
      <div class="flex items-center gap-2">
        <Button size="sm" variant="ghost" onclick={onClose}>Hủy</Button>
        <Button
          size="sm"
          variant="primary"
          icon={GitCommitHorizontal}
          loading={committing}
          disabled={selectedBugIds.length === 0 || selectedFiles.length === 0 || !commitMessage.trim()}
          onclick={executeCommit}
        >
          Commit {selectedBugIds.length} bug ({selectedFiles.length} file)
        </Button>
      </div>
    </div>
  {/if}
</Dialog>
