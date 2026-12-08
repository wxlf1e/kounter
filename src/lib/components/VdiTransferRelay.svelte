<script lang="ts">
  import {
    AlertTriangle,
    Check,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Copy,
    Eye,
    FlaskConical,
    FolderSearch,
    Image as ImageIcon,
    PackageOpen,
    RefreshCw,
    Terminal,
    Trash2,
  } from '@lucide/svelte';
  import type { VdiDryRunResult, VdiPackResult } from '../types';
  import { formatKb } from '../utils';
  import type { VdiRelayStep } from '../vdiHelpers';
  import VdiResult from './VdiResult.svelte';
  import Button from './ui/Button.svelte';
  import CodeViewer from './ui/CodeViewer.svelte';
  import EmptyState from './ui/EmptyState.svelte';
  import ErrorBanner from './ui/ErrorBanner.svelte';
  import IconButton from './ui/IconButton.svelte';
  import Skeleton from './ui/Skeleton.svelte';

  interface Props {
    steps: VdiRelayStep[];
    copiedSet: Set<string>;
    cmdText: string;
    cmdCopied: boolean;
    result: VdiPackResult | null;
    elapsedMs: number;
    packError: string | null;
    filesLoading: boolean;
    filesError: string | null;
    preview: { fileName: string; content: string; sizeBytes: number };
    previewMeta: string;
    showScriptCode: boolean;
    dryRunTargetRef?: string;
    baseBranchRef?: string;
    dryRunRunning?: boolean;
    dryRunResult?: VdiDryRunResult | null;
    dryRunError?: string | null;
    onDryRunTargetChange?: (nextRef: string) => void;
    onRunDryRun?: () => void | Promise<void>;
    onCopyStep: (fileName: string) => void | Promise<void>;
    onCopyCmd: () => void | Promise<void>;
    onCopyPreview: () => Promise<void>;
    onSelectPreview: (fileName: string) => void | Promise<void>;
    onToggleScriptCode: () => void;
    onOpenFinder: (absPath: string) => void;
    onDeleteFile: (fileName: string) => void | Promise<void>;
    onRefreshFiles: () => void | Promise<void>;
    onRetryPack: () => void | Promise<void>;
  }

  let {
    steps,
    copiedSet,
    cmdText,
    cmdCopied,
    result,
    elapsedMs,
    packError,
    filesLoading,
    filesError,
    preview,
    previewMeta,
    showScriptCode,
    dryRunTargetRef = '',
    baseBranchRef = '',
    dryRunRunning = false,
    dryRunResult = null,
    dryRunError = null,
    onDryRunTargetChange,
    onRunDryRun,
    onCopyStep,
    onCopyCmd,
    onCopyPreview,
    onSelectPreview,
    onToggleScriptCode,
    onOpenFinder,
    onDeleteFile,
    onRefreshFiles,
    onRetryPack,
  }: Props = $props();

  const nextUncopiedIdx = $derived(steps.findIndex((s) => !copiedSet.has(s.fileName)));
  const allFilesCopied = $derived(steps.length > 0 && nextUncopiedIdx === -1);
  const copiedCount = $derived(steps.filter((s) => copiedSet.has(s.fileName)).length);

  function stepCardClass(idx: number, isCopied: boolean): string {
    if (idx === nextUncopiedIdx) return 'border-fg-strong/75 bg-surface';
    if (isCopied) return 'border-success/35 bg-success-soft/20';
    return 'border-line bg-bg hover:border-line-strong';
  }

  function stepBadgeClass(idx: number, isCopied: boolean): string {
    if (isCopied) return 'border-success bg-success text-bg';
    if (idx === nextUncopiedIdx) return 'border-fg-strong bg-fg-strong text-bg';
    return 'border-line-strong bg-surface text-muted';
  }

  function cmdCardClass(): string {
    if (cmdCopied) return 'border-success/45 bg-success-soft/25';
    if (allFilesCopied) return 'border-fg-strong/75 bg-surface';
    return 'border-line bg-surface/55';
  }

  function stepActionLabel(step: VdiRelayStep, isActive: boolean, isCopied: boolean): string {
    if (isCopied) return 'Copy lại';
    if (isActive && step.total > 1) return `Copy mảnh ${step.index}`;
    return 'Copy';
  }

  // Quick target presets derived from this repo's real base branch (no project-specific branch names).
  const dryRunPresets = $derived.by<{ label: string; val: string }[]>(() => {
    const out: { label: string; val: string }[] = [{ label: 'Tự động (mốc trước gói)', val: '' }];
    const base = baseBranchRef.trim();
    if (base) {
      out.push({ label: base, val: base });
      const remote = base.startsWith('origin/') ? '' : `origin/${base}`;
      if (remote) out.push({ label: remote, val: remote });
    }
    return out;
  });
</script>

<div class="flex min-h-0 flex-1 flex-col bg-bg">
  <!-- Top Status Header -->
  {#if packError || result}
    <div class="shrink-0 border-b border-line px-3.5 py-2.5">
      <div class="flex items-start gap-2">
        <div class="min-w-0 flex-1">
          <VdiResult {result} {elapsedMs} error={packError} onretry={() => void onRetryPack()} />
        </div>
        <IconButton
          size="sm"
          icon={RefreshCw}
          label="Làm mới danh sách file .ps1"
          onclick={() => void onRefreshFiles()}
        />
      </div>
    </div>
  {:else if steps.length > 0}
    <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/50 px-3.5 py-2">
      <div class="flex min-w-0 items-center gap-2">
        <span class="truncate text-[11.5px] font-medium text-fg-strong">
          Gói VDI hiện có trong repo ({steps.length} mảnh)
        </span>
        <span class="font-mono text-[10.5px] text-muted tabular-nums">
          {copiedCount}/{steps.length} đã copy
        </span>
      </div>
      <IconButton
        size="sm"
        icon={RefreshCw}
        label="Làm mới danh sách file .ps1"
        onclick={() => void onRefreshFiles()}
      />
    </div>
  {/if}

  <!-- Main Relay Steps Area -->
  <div class="min-h-0 flex-1 overflow-y-auto px-3.5 py-3">
    {#if filesLoading && steps.length === 0}
      <Skeleton lines={4} />
    {:else if filesError && steps.length === 0}
      <ErrorBanner compact error={filesError} area="Danh sách file VDI" onretry={() => void onRefreshFiles()} />
    {:else if steps.length === 0}
      <div class="flex h-full min-h-[220px] items-center justify-center">
        <EmptyState
          icon={PackageOpen}
          title="Chưa có gói VDI nào trong repo"
          description="Chọn commit bên trái rồi bấm “Đóng gói & Copy ngay” — Kounter sẽ tự kiểm thử sandbox, giữ ảnh nguyên gốc 100% SHA-256 và copy sẵn mảnh đầu tiên vào clipboard."
        />
      </div>
    {:else}
      <div class="flex flex-col gap-2">
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] font-medium text-muted">
            Dán lần lượt từng mảnh sang VDI ({copiedCount}/{steps.length})
          </span>
          {#if steps.length > 1}
            <span class="text-[10.5px] text-subtle">Mỗi mảnh ≤ 145 KB để tránh đơ clipboard VDI</span>
          {/if}
        </div>

        {#each steps as step, idx (step.fileName)}
          {@const isCopied = copiedSet.has(step.fileName)}
          {@const isActive = idx === nextUncopiedIdx}
          {@const isPreviewing = preview.fileName === step.fileName && showScriptCode}

          <div
            class="flex items-start justify-between gap-2.5 rounded-[8px] border p-2.5 transition-colors {stepCardClass(
              idx,
              isCopied,
            )}"
          >
            <div class="flex min-w-0 flex-1 items-start gap-2.5">
              <span
                class="mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full border font-mono text-[10.5px] font-semibold {stepBadgeClass(
                  idx,
                  isCopied,
                )}"
              >
                {#if isCopied}
                  <Check size={11} strokeWidth={3} />
                {:else}
                  {step.index}
                {/if}
              </span>

              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <code class="font-mono text-[12px] font-semibold text-fg-strong">{step.fileName}</code>
                  <span
                    class="rounded-full border px-1.5 py-0.2 font-mono text-[10px] tabular-nums {step.withinLimit
                      ? 'border-line bg-bg text-muted'
                      : 'border-warning/50 bg-warning-soft text-warning'}"
                    title={step.withinLimit ? 'Trong ngưỡng an toàn clipboard VDI (≤ 145 KB)' : 'Vượt ngưỡng 145 KB'}
                  >
                    {formatKb(step.sizeBytes)}
                  </span>
                  {#if isCopied}
                    <span class="rounded-full border border-success/40 bg-success-soft px-1.5 py-0.2 text-[10px] font-medium text-success">
                      ✓ Đã copy
                    </span>
                  {/if}
                </div>

                <div class="mt-0.5 flex items-center gap-1.5 text-[11px] text-muted">
                  {#if step.kind === 'asset'}
                    <ImageIcon size={11} class="shrink-0 text-success" />
                  {/if}
                  <span class="truncate font-medium text-fg/90">{step.title}</span>
                  <span aria-hidden="true">·</span>
                  <span class="truncate text-subtle">{step.subtitle}</span>
                </div>
              </div>
            </div>

            <div class="flex shrink-0 items-center gap-1">
              <Button
                size="xs"
                variant={isActive ? 'primary' : 'outline'}
                icon={Copy}
                onclick={() => void onCopyStep(step.fileName)}
              >
                {stepActionLabel(step, isActive, isCopied)}
              </Button>
              <IconButton
                size="sm"
                icon={Eye}
                label={isPreviewing ? 'Đang xem mã' : 'Xem mã PowerShell'}
                onclick={() => void onSelectPreview(step.fileName)}
              />
              {#if step.absPath}
                <IconButton
                  size="sm"
                  icon={FolderSearch}
                  label="Hiện trong Finder"
                  onclick={() => onOpenFinder(step.absPath)}
                />
              {/if}
              <IconButton
                size="sm"
                icon={Trash2}
                label={`Xóa ${step.fileName}`}
                tone="danger"
                onclick={() => void onDeleteFile(step.fileName)}
              />
            </div>
          </div>
        {/each}

        <!-- Final Step: Run Chained PowerShell Command on VDI -->
        <div class="mt-1 flex flex-col gap-2 rounded-[8px] border p-2.5 transition-colors {cmdCardClass()}">
          <div class="flex items-center justify-between gap-2">
            <div class="flex min-w-0 items-center gap-2">
              <span
                class="flex size-5 shrink-0 items-center justify-center rounded-full border font-mono text-[10.5px] font-semibold {cmdCopied
                  ? 'border-success bg-success text-bg'
                  : allFilesCopied
                    ? 'border-fg-strong bg-fg-strong text-bg'
                    : 'border-line-strong bg-bg text-muted'}"
              >
                {#if cmdCopied}
                  <Check size={11} strokeWidth={3} />
                {:else}
                  {steps.length + 1}
                {/if}
              </span>
              <span class="flex items-center gap-1.5 text-[11.5px] font-semibold text-fg-strong">
                <Terminal size={12} class="text-muted" />
                Bước cuối: Chạy lệnh trên VDI
              </span>
            </div>

            <Button
              size="xs"
              variant={allFilesCopied && !cmdCopied ? 'primary' : 'soft'}
              icon={cmdCopied ? Check : Copy}
              onclick={() => void onCopyCmd()}
            >
              {cmdCopied ? 'Đã copy lệnh' : 'Copy lệnh'}
            </Button>
          </div>

          <code
            class="block overflow-x-auto rounded-[6px] border border-line bg-bg px-2.5 py-1.5 font-mono text-[10.5px] text-fg select-all"
            data-selectable
          >
            {cmdText}
          </code>
          <p class="text-[10.5px] text-subtle">
            Chạy tại thư mục gốc repo trên VDI — tự áp dụng đủ {steps.length} mảnh theo thứ tự, kiểm tra SHA-256 và tự xóa file .ps1 khi xong.
          </p>
        </div>

        <!-- Pre-flight Target-Branch Dry-Run Card -->
        {#if onRunDryRun}
          <div class="mt-1 flex flex-col gap-2 rounded-[8px] border border-line bg-surface/45 p-2.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-1.5 text-[11px] font-medium text-fg-strong">
                <FlaskConical size={12} class="shrink-0 text-muted" aria-hidden="true" />
                <span title="Áp thử gói lên một bản sao tạm của nhánh đích (2 lượt) để chắc chắn không xung đột và chạy lại cũng không hỏng — code thật không bị đụng tới">Chạy thử trên nhánh đích trước khi gửi</span>
              </div>
              <div class="flex items-center gap-1.5">
                <input
                  type="text"
                  value={dryRunTargetRef}
                  oninput={(e) => onDryRunTargetChange?.((e.currentTarget as HTMLInputElement).value)}
                  placeholder="Tự động (mốc trước gói)"
                  aria-label="Nhánh đích chạy thử VDI"
                  class="h-6 w-44 rounded-[4px] border border-line bg-bg px-2 font-mono text-[10.5px] text-fg placeholder:text-subtle focus:border-line-strong focus:outline-none"
                />
                <Button
                  size="xs"
                  variant="secondary"
                  icon={FlaskConical}
                  loading={dryRunRunning}
                  onclick={() => void onRunDryRun()}
                >
                  {dryRunRunning ? 'Đang test…' : 'Chạy thử'}
                </Button>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-1 text-[10px] text-muted">
              <span title="Phiên bản code sẽ dùng để áp thử. Để Tự động là đúng cho hầu hết trường hợp.">Áp thử lên:</span>
              {#each dryRunPresets as preset (preset.label)}
                <button
                  type="button"
                  aria-pressed={dryRunTargetRef.trim() === preset.val}
                  onclick={() => onDryRunTargetChange?.(preset.val)}
                  class="rounded-[4px] border px-1.5 py-0.5 font-mono transition-colors {dryRunTargetRef.trim() === preset.val
                    ? 'border-line-strong bg-surface-2 font-medium text-fg-strong'
                    : 'border-line bg-bg text-muted hover:text-fg-strong'}"
                >
                  {preset.label}
                </button>
              {/each}
            </div>

            {#if dryRunError}
              <div class="flex items-start gap-1.5 rounded-[6px] border border-danger/40 bg-danger-soft/50 px-2.5 py-1.5 text-[11px] text-danger">
                <AlertTriangle size={12} class="mt-0.5 shrink-0" />
                <span class="min-w-0 break-words">{dryRunError}</span>
              </div>
            {:else if dryRunResult}
              {#if dryRunResult.pass1Ok && dryRunResult.pass2Idempotent}
                <div class="flex flex-col gap-1 rounded-[6px] border border-success/35 bg-success-soft/45 px-2.5 py-1.5 text-[11px] text-success">
                  <div class="flex flex-wrap items-center justify-between gap-1.5">
                    <span class="inline-flex items-center gap-1.5 font-medium">
                      <CheckCircle2 size={12} class="shrink-0" />
                      Đạt 100% trên <code class="font-mono">{dryRunResult.targetRef}@{dryRunResult.targetSha}</code> (áp 2 lần vẫn đúng)
                    </span>
                    <span class="font-mono text-[10px] opacity-80 tabular-nums">
                      {dryRunResult.changedCount} file · {dryRunResult.durationMs}ms
                    </span>
                  </div>
                </div>
              {:else}
                <div class="flex flex-col gap-1 rounded-[6px] border border-danger/40 bg-danger-soft/50 px-2.5 py-1.5 text-[11px] text-danger">
                  <div class="flex items-center justify-between gap-1.5 font-medium">
                    <span class="inline-flex items-center gap-1.5">
                      <AlertTriangle size={12} class="shrink-0" />
                      {dryRunResult.pass1Ok
                        ? `Áp lần 2 làm sai code trên ${dryRunResult.targetRef} — nếu chạy lại script trên VDI có thể hỏng code`
                        : `Không áp được lên ${dryRunResult.targetRef}@${dryRunResult.targetSha} — code đích khác với lúc đóng gói`}
                    </span>
                    <span class="font-mono text-[10px] opacity-80 tabular-nums">{dryRunResult.durationMs}ms</span>
                  </div>
                  {#if dryRunResult.error}
                    <pre class="max-h-24 overflow-auto rounded bg-bg/70 px-2 py-1 font-mono text-[10px] whitespace-pre-wrap text-fg">{dryRunResult.error}</pre>
                    {#if dryRunResult.error.includes('Shared target file missing on VDI')}
                      <p class="text-[10.5px] leading-snug text-fg">
                        Gợi ý: Gói này chỉ chứa các commit mới nên file cần sửa chưa có trên nhánh <code class="font-mono">{dryRunResult.targetRef}</code>. Hãy chọn <strong>Tự động (mốc trước gói)</strong>, hoặc đóng gói cả nhánh nếu muốn thử trên <code class="font-mono">{dryRunResult.targetRef}</code>.
                      </p>
                    {/if}
                  {/if}
                </div>
              {/if}
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- Collapsible Bottom Script Inspector (zero empty space when collapsed!) -->
  {#if steps.length > 0 || showScriptCode}
    <div class="flex shrink-0 flex-col border-t border-line bg-surface/35">
      <button
        type="button"
        onclick={onToggleScriptCode}
        class="flex items-center justify-between gap-2 px-3.5 py-2 text-left transition-colors hover:bg-surface-2/50"
      >
        <span class="inline-flex items-center gap-1.5 text-[11px] font-medium text-muted">
          {#if showScriptCode}
            <ChevronDown size={12} />
          {:else}
            <ChevronRight size={12} />
          {/if}
          Mã nguồn PowerShell ({preview.fileName || steps[0]?.fileName || 'vdi-apply.ps1'})
        </span>
        <span class="rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10px] text-fg">
          {showScriptCode ? 'Ẩn mã' : 'Xem mã'}
        </span>
      </button>

      {#if showScriptCode}
        <CodeViewer
          flush
          class="h-[260px] border-t border-line"
          title={preview.fileName || 'vdi-apply.ps1'}
          meta={previewMeta}
          content={preview.content}
          copyLabel="Copy text"
          oncopy={onCopyPreview}
          placeholder="Chọn một file .ps1 bên trên để xem nội dung."
        />
      {/if}
    </div>
  {/if}
</div>
