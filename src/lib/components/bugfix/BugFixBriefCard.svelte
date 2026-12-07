<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    AlertTriangle,
    Check,
    CheckCircle2,
    Copy,
    GitCommitHorizontal,
    ImagePlus,
    RotateCcw,
    Wrench,
    X,
    XCircle,
  } from '@lucide/svelte';
  import { buildFallbackFixBrief, parseTscErrorLocation } from '../../bugfixHelpers';
  import { copyText, readFileAsBase64 } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type { BugItem, BugTypeCheckResult } from '../../types';
  import { errMessage, modKey } from '../../utils';
  import Button from '../ui/Button.svelte';

  interface FailImageDraft {
    id: string;
    mimeType: string;
    base64: string;
    label: string;
    previewUrl: string;
  }

  interface Props {
    bug: BugItem;
    busy: boolean;
    typeCheck?: BugTypeCheckResult | null;
    isRunning?: boolean;
    onMarkDone: () => void;
    onSubmitFail: (
      note: string,
      images: { mimeType: string; base64: string; label: string }[],
    ) => Promise<void>;
    onRefix: () => void;
    onFixTypeErrors?: () => void;
    onOpenFile?: (relPath: string, line?: number) => void;
    onCommitBug?: () => void;
  }

  let {
    bug,
    busy,
    typeCheck,
    isRunning = false,
    onMarkDone,
    onSubmitFail,
    onRefix,
    onFixTypeErrors,
    onOpenFile,
    onCommitBug,
  }: Props = $props();

  let copiedReply = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  let failOpen = $state(false);
  let failNote = $state('');
  let failImages = $state<FailImageDraft[]>([]);
  let submittingFail = $state(false);
  let imageSeq = 0;
  let prevBugId = '';

  const brief = $derived(buildFallbackFixBrief(bug));
  const changedFiles = $derived(Array.isArray(bug.changedFiles) ? bug.changedFiles : []);
  const effectiveTypeCheck = $derived(typeCheck !== undefined ? typeCheck : (bug.typeCheck ?? null));
  const shouldRender = $derived(
    brief !== null ||
      effectiveTypeCheck !== null ||
      changedFiles.length > 0 ||
      bug.status === 'ready_to_test' ||
      bug.status === 'done' ||
      bug.status === 'failed' ||
      bug.status === 'committed',
  );
  const canMarkDone = $derived(bug.status !== 'done' && bug.status !== 'committed');
  const isThisBugLocked = $derived(
    bug.status === 'fixing' || bug.status === 'tracing' || bug.status === 'committed',
  );

  $effect(() => {
    const currentId = bug.id;
    if (currentId !== prevBugId) {
      prevBugId = currentId;
      failOpen = false;
      failNote = (bug.latestFailNote ?? '').trim();
      failImages = [];
      copiedReply = false;
    }
  });

  onDestroy(() => {
    if (copyTimer) clearTimeout(copyTimer);
  });

  function fallbackChangedLine(): string {
    if (changedFiles.length > 0) {
      const preview = changedFiles.slice(0, 3).join(', ');
      const suffix = changedFiles.length > 3 ? ` (+${changedFiles.length - 3} file)` : '';
      return `AI đã cập nhật ${changedFiles.length} file (${preview}${suffix}) nhưng chưa kèm tóm tắt chi tiết.`;
    }
    return 'Chưa có tóm tắt chi tiết thay đổi từ AI.';
  }

  async function copyTesterReply(): Promise<void> {
    const reply = (brief?.testerReply ?? '').trim();
    if (!reply) return;
    try {
      await copyText(reply);
      copiedReply = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedReply = false;
      }, 1800);
      toasts.success('Đã copy nội dung báo Tester.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Copy báo Tester' });
    }
  }

  async function appendImageFiles(files: File[]): Promise<void> {
    const next: FailImageDraft[] = [];
    for (const file of files) {
      if (!file.type.startsWith('image/')) continue;
      try {
        const base64 = await readFileAsBase64(file);
        if (!base64) continue;
        const mimeType = file.type || 'image/png';
        const seq = ++imageSeq;
        next.push({
          id: `fail-img-${Date.now()}-${seq}`,
          mimeType,
          base64,
          label: file.name || `Ảnh lỗi ${seq}`,
          previewUrl: `data:${mimeType};base64,${base64}`,
        });
      } catch (err) {
        toasts.error(errMessage(err), { title: 'Đọc ảnh dán vào' });
      }
    }
    if (next.length > 0) {
      failImages = [...failImages, ...next];
    }
  }

  function handlePaste(e: ClipboardEvent): void {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === 'file' && item.type.startsWith('image/')) {
        const file = item.getAsFile();
        if (file) files.push(file);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      e.stopPropagation();
      void appendImageFiles(files);
    }
  }

  function handleFileInput(e: Event & { currentTarget: HTMLInputElement }): void {
    const list = e.currentTarget.files;
    if (!list || list.length === 0) return;
    const files = Array.from(list);
    e.currentTarget.value = '';
    void appendImageFiles(files);
  }

  function removeFailImage(id: string): void {
    failImages = failImages.filter((img) => img.id !== id);
  }

  function toggleFailPanel(): void {
    failOpen = !failOpen;
    if (failOpen && !failNote.trim() && bug.latestFailNote) {
      failNote = bug.latestFailNote.trim();
    }
  }

  async function handleSaveAndRefix(): Promise<void> {
    if (submittingFail || busy) return;
    const note = failNote.trim();
    const images = failImages.map(({ mimeType, base64, label }) => ({ mimeType, base64, label }));
    if (!note && images.length === 0) {
      toasts.show('Hãy nhập mô tả điểm còn sai hoặc dán ảnh lỗi (Ctrl+V) trước khi sửa lại.', 'warning');
      return;
    }
    submittingFail = true;
    try {
      await onSubmitFail(note, images);
      failImages = [];
      failOpen = false;
      onRefix();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Lưu phản hồi lỗi' });
    } finally {
      submittingFail = false;
    }
  }
</script>

{#if shouldRender}
  {@const whatChanged = brief?.whatChanged ?? []}
  {@const localTestSteps = brief?.localTestSteps ?? []}
  {@const testerReply = (brief?.testerReply ?? '').trim()}

  <div class="flex flex-col gap-2.5 rounded-[6px] border border-line bg-bg p-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-[11.5px] font-semibold text-fg-strong">
          AI vừa sửa gì?
        </span>
        {#if effectiveTypeCheck}
          {@const tcSecs = (effectiveTypeCheck.durationMs / 1000).toFixed(1)}
          {#if effectiveTypeCheck.ok}
            {@const legacyTitle =
              effectiveTypeCheck.totalErrors > 0
                ? `${effectiveTypeCheck.tool}: file đã sửa sạch lỗi (còn ${effectiveTypeCheck.totalErrors} lỗi legacy ngoài phạm vi)`
                : `${effectiveTypeCheck.tool}: 0 lỗi TypeScript`}
            <span
              title={legacyTitle}
              class="inline-flex items-center gap-1 rounded-[4px] border border-success/40 bg-success-soft/50 px-1.5 py-0.5 font-mono text-[10px] font-medium text-success"
            >
              <Check size={10} aria-hidden="true" />
              <span>{effectiveTypeCheck.autoHealed ? 'Type-check PASS · đã tự vá' : 'Type-check PASS'} ({tcSecs}s)</span>
            </span>
          {:else}
            <span
              title={effectiveTypeCheck.tool}
              class="inline-flex items-center gap-1 rounded-[4px] border border-danger/45 bg-danger-soft/45 px-1.5 py-0.5 font-mono text-[10px] font-medium text-danger"
            >
              <AlertTriangle size={10} aria-hidden="true" />
              <span>{effectiveTypeCheck.relevantErrors.length} lỗi TypeScript ({tcSecs}s)</span>
            </span>
          {/if}
        {/if}
      </div>
      {#if changedFiles.length > 0}
        <span class="font-mono text-[10px] text-muted">
          {changedFiles.length} file thay đổi
        </span>
      {/if}
    </div>

    {#if effectiveTypeCheck && !effectiveTypeCheck.ok}
      {@const tsErrors = Array.isArray(effectiveTypeCheck.relevantErrors) ? effectiveTypeCheck.relevantErrors : []}
      <div class="flex flex-col gap-2 rounded-[5px] border border-danger/45 bg-danger-soft/25 p-2.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="font-mono text-[10.5px] font-medium text-danger">
            Lỗi TypeScript phát hiện sau khi sửa ({effectiveTypeCheck.tool})
          </span>
          {#if onFixTypeErrors}
            <Button
              size="xs"
              variant="danger"
              icon={Wrench}
              disabled={isRunning || busy || submittingFail}
              onclick={() => onFixTypeErrors?.()}
            >
              Vá lỗi TypeScript ngay
            </Button>
          {/if}
        </div>
        {#if tsErrors.length > 0}
          <ul class="space-y-1 font-mono text-[10.5px] leading-snug text-fg">
            {#each tsErrors as errLine, idx (`ts-err-${idx}`)}
              {@const loc = parseTscErrorLocation(errLine)}
              <li class="break-all">
                {#if loc && onOpenFile}
                  <button
                    type="button"
                    onclick={() => onOpenFile?.(loc.file, loc.line)}
                    title={`Mở ${loc.file}:${loc.line}`}
                    class="text-left text-danger underline-offset-2 hover:underline"
                  >
                    {errLine}
                  </button>
                {:else}
                  <span class="text-danger">{errLine}</span>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    {/if}

    <!-- Nguyên nhân & đã sửa -->
    <div class="flex flex-col gap-1 rounded-[5px] border border-line/80 bg-surface px-2.5 py-2">
      <span class="font-mono text-[10px] font-medium text-muted">Nguyên nhân &amp; đã sửa</span>
      {#if whatChanged.length > 0}
        <ul class="space-y-1 pl-4 text-[11.5px] leading-relaxed text-fg list-disc">
          {#each whatChanged as item, idx (`chg-${idx}`)}
            <li>{item}</li>
          {/each}
        </ul>
      {:else}
        <p class="text-[11.5px] leading-relaxed text-fg">
          {fallbackChangedLine()}
        </p>
      {/if}
    </div>

    <!-- Test nhanh trên local -->
    {#if localTestSteps.length > 0}
      <div class="flex flex-col gap-1 rounded-[5px] border border-line/80 bg-surface px-2.5 py-2">
        <span class="font-mono text-[10px] font-medium text-muted">Test nhanh trên local</span>
        <ol class="space-y-1 pl-4 text-[11.5px] leading-relaxed text-fg list-decimal">
          {#each localTestSteps as step, idx (`step-${idx}`)}
            <li>{step}</li>
          {/each}
        </ol>
      </div>
    {/if}

    <!-- Footer Actions -->
    <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line/70 pt-2">
      <div class="flex flex-wrap items-center gap-1.5">
        {#if testerReply}
          <Button
            size="xs"
            variant="outline"
            icon={copiedReply ? Check : Copy}
            onclick={() => void copyTesterReply()}
          >
            {copiedReply ? 'Đã copy' : 'Copy báo Tester'}
          </Button>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-1.5">
        {#if canMarkDone}
          <Button
            size="xs"
            variant="soft"
            icon={CheckCircle2}
            disabled={isThisBugLocked || submittingFail}
            onclick={onMarkDone}
          >
            Đã test OK
          </Button>
        {/if}

        {#if bug.status === 'done' && onCommitBug}
          <Button
            size="xs"
            variant="primary"
            icon={GitCommitHorizontal}
            onclick={onCommitBug}
          >
            Commit bug này
          </Button>
        {/if}

        <Button
          size="xs"
          variant={failOpen ? 'danger' : 'outline'}
          icon={XCircle}
          disabled={isThisBugLocked || submittingFail}
          onclick={toggleFailPanel}
        >
          Vẫn lỗi
        </Button>
      </div>
    </div>

    <!-- Inline Fail Note + Screenshot Paste Strip -->
    {#if failOpen}
      <div
        class="flex flex-col gap-2 rounded-[5px] border border-danger/45 bg-danger-soft/30 p-2.5"
        onpaste={handlePaste}
      >
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] font-medium text-danger">
            Mô tả điểm còn sai &amp; dán ảnh ({modKey}+V)
          </span>
          <button
            type="button"
            onclick={() => (failOpen = false)}
            aria-label="Đóng khung phản hồi lỗi"
            class="flex size-5 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
          >
            <X size={11} />
          </button>
        </div>

        <textarea
          rows={3}
          bind:value={failNote}
          aria-label={`Mô tả điểm còn sai cho ${bug.id}`}
          placeholder={`VD: Bấm Lưu vẫn không cập nhật lại danh sách; hoặc dán ảnh chụp màn hình lỗi (${modKey}+V) thẳng vào đây…`}
          class="w-full rounded-[5px] border border-danger/40 bg-bg p-2 text-[11.5px] leading-relaxed text-fg-strong placeholder:text-muted/70 focus:border-danger"
        ></textarea>

        {#if failImages.length > 0}
          <div class="flex flex-wrap gap-1.5">
            {#each failImages as img (img.id)}
              <div class="relative h-14 w-20 overflow-hidden rounded-[4px] border border-danger/45 bg-bg">
                <button
                  type="button"
                  onclick={() => ui.openLightbox(img.previewUrl)}
                  class="h-full w-full"
                  title="Xem ảnh phóng to"
                >
                  <img src={img.previewUrl} alt={img.label} class="h-full w-full object-cover" />
                </button>
                <button
                  type="button"
                  onclick={() => removeFailImage(img.id)}
                  aria-label="Xóa ảnh lỗi"
                  title="Xóa ảnh"
                  class="absolute top-0.5 right-0.5 flex size-4 items-center justify-center rounded-full bg-bg/90 text-fg-strong hover:bg-danger hover:text-bg"
                >
                  <X size={10} />
                </button>
              </div>
            {/each}
          </div>
        {/if}

        <div class="flex flex-wrap items-center justify-between gap-2">
          <label class="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-fg hover:bg-surface-2">
            <ImagePlus size={11} aria-hidden="true" />
            <span>+ Ảnh lỗi</span>
            <input
              type="file"
              accept="image/*"
              multiple
              class="hidden"
              onchange={handleFileInput}
            />
          </label>

          <Button
            size="xs"
            variant="danger"
            icon={RotateCcw}
            loading={submittingFail}
            disabled={busy || submittingFail}
            onclick={() => void handleSaveAndRefix()}
          >
            Lưu &amp; Sửa lại
          </Button>
        </div>
      </div>
    {/if}
  </div>
{/if}
