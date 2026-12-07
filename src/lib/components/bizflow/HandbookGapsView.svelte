<script lang="ts">
  import { onDestroy } from 'svelte';
  import { ArrowRight, Check, CheckCircle2, Copy, MessageSquareQuote, RotateCcw } from '@lucide/svelte';
  import type {
    HandbookGap,
    HandbookGapCategory,
    HandbookGapSeverity,
    HandbookGapSource,
    HandbookScreen,
  } from '../../bizflowHandbook';
  import { copyText } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { errMessage, isImeComposing, type Tone } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';

  type GapFilter = 'open' | 'resolved' | 'all';
  type SourceFilter = 'all' | HandbookGapSource;

  interface Props {
    gaps: HandbookGap[];
    screens: HandbookScreen[];
    savingGapId: string | null;
    onSaveGap: (gapId: string, resolved: boolean, resolutionNote: string) => Promise<void>;
    onJumpToAction: (screenId: string, actionId?: string) => void;
  }

  let { gaps, screens, savingGapId, onSaveGap, onJumpToAction }: Props = $props();

  let activeFilter = $state<GapFilter>('open');
  let activeSourceFilter = $state<SourceFilter>('all');
  let draftNotes = $state<Record<string, string>>({});
  let dirtyGaps = $state<Record<string, boolean>>({});
  let copiedGapId = $state<string | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  onDestroy(() => {
    if (copyTimer) clearTimeout(copyTimer);
  });

  const openCount = $derived(gaps.filter((g) => !g.resolved).length);
  const resolvedCount = $derived(gaps.filter((g) => g.resolved).length);

  const presentSources = $derived.by<HandbookGapSource[]>(() => {
    const order: HandbookGapSource[] = [
      'tlnv',
      'api_vs_tlnv',
      'figma_vs_tlnv',
      'api_vs_figma',
      'code_diff',
    ];
    const seen = new Set<string>(gaps.map((g) => g.source));
    return order.filter((s) => seen.has(s));
  });

  const filteredGaps = $derived.by(() => {
    return gaps.filter((g) => {
      if (activeFilter === 'open' && g.resolved) return false;
      if (activeFilter === 'resolved' && !g.resolved) return false;
      if (activeSourceFilter !== 'all' && g.source !== activeSourceFilter) return false;
      return true;
    });
  });

  const screenById = $derived(new Map((screens ?? []).map((s) => [s.id, s])));

  function severityLabel(severity: HandbookGapSeverity | string): string {
    if (severity === 'high') return 'Cao';
    if (severity === 'medium') return 'Trung bình';
    return severity || 'Khác';
  }

  function severityTone(severity: HandbookGapSeverity | string): Tone {
    if (severity === 'high') return 'danger';
    if (severity === 'medium') return 'warning';
    return 'neutral';
  }

  function sourceLabel(source: HandbookGapSource | string): string {
    if (source === 'tlnv') return 'Mơ hồ TLNV';
    if (source === 'api_vs_tlnv') return 'Lệch TLNV ↔ API';
    if (source === 'figma_vs_tlnv') return 'Lệch TLNV ↔ Figma';
    if (source === 'api_vs_figma') return 'Lệch API ↔ Figma';
    if (source === 'code_diff') return 'Lệch Code FE';
    return source || 'Khác';
  }

  function sourceTone(source: HandbookGapSource | string): Tone {
    if (source === 'tlnv') return 'info';
    if (source === 'api_vs_tlnv') return 'warning';
    if (source === 'figma_vs_tlnv') return 'accent';
    if (source === 'api_vs_figma') return 'danger';
    if (source === 'code_diff') return 'warning';
    return 'neutral';
  }

  function categoryLabel(category: HandbookGapCategory | string): string {
    if (category === 'missing_case') return 'Thiếu case';
    if (category === 'missing_rule') return 'Thiếu quy tắc';
    if (category === 'ambiguous') return 'Chưa rõ';
    if (category === 'conflict') return 'Mâu thuẫn';
    if (category === 'api_mismatch') return 'Lệch API';
    if (category === 'code_deviation' || category === 'code_mismatch') return 'Lệch Code';
    return category || 'Khác';
  }

  function resolveTargetLabel(screenId?: string | null, actionId?: string | null): string {
    const sid = (screenId ?? '').trim();
    if (!sid) return '';
    const screen = screenById.get(sid);
    const screenTitle = screen?.name?.trim() || sid;
    const aid = (actionId ?? '').trim();
    if (!aid) return screenTitle;
    const action = (screen?.actions ?? []).find((a) => a.id === aid);
    const actionTitle = action?.name?.trim() || aid;
    return `${screenTitle} · ${actionTitle}`;
  }

  function getDraftNote(gap: HandbookGap): string {
    if (dirtyGaps[gap.id]) {
      return draftNotes[gap.id] ?? '';
    }
    return gap.resolutionNote ?? '';
  }

  function handleNoteInput(gapId: string, value: string): void {
    draftNotes = { ...draftNotes, [gapId]: value };
    dirtyGaps = { ...dirtyGaps, [gapId]: true };
  }

  async function handleCopyQuestion(gap: HandbookGap): Promise<void> {
    const text = (gap.questionForTeam ?? '').trim();
    if (!text) return;
    try {
      await copyText(text);
      copiedGapId = gap.id;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedGapId = null;
      }, 1800);
      toasts.success('Đã copy câu hỏi gửi BA / BE.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Copy câu hỏi' });
    }
  }

  async function handleToggleResolved(gap: HandbookGap): Promise<void> {
    const note = getDraftNote(gap).trim();
    const nextResolved = !gap.resolved;
    try {
      await onSaveGap(gap.id, nextResolved, note);
      const nextDirty = { ...dirtyGaps };
      delete nextDirty[gap.id];
      dirtyGaps = nextDirty;
      draftNotes = { ...draftNotes, [gap.id]: note };
    } catch {
      // Error toast is handled by parent; keep draft dirty so user does not lose edits.
    }
  }

  async function handleSaveNoteOnly(gap: HandbookGap): Promise<void> {
    const note = getDraftNote(gap).trim();
    try {
      await onSaveGap(gap.id, gap.resolved, note);
      const nextDirty = { ...dirtyGaps };
      delete nextDirty[gap.id];
      dirtyGaps = nextDirty;
      draftNotes = { ...draftNotes, [gap.id]: note };
    } catch {
      // Error toast is handled by parent; keep draft dirty so user does not lose edits.
    }
  }

  function handleNoteKeydown(e: KeyboardEvent, gap: HandbookGap): void {
    if (isImeComposing(e)) return;
    if (e.key === 'Enter' && savingGapId !== gap.id) {
      e.preventDefault();
      if (dirtyGaps[gap.id]) {
        void handleSaveNoteOnly(gap);
      } else {
        void handleToggleResolved(gap);
      }
    }
  }

  function filterButtonClass(tab: GapFilter): string {
    if (activeFilter === tab) {
      return 'bg-fg-strong text-bg';
    }
    return 'text-muted hover:text-fg-strong';
  }
  function sourceFilterButtonClass(tab: SourceFilter): string {
    if (activeSourceFilter === tab) {
      return 'bg-fg-strong text-bg';
    }
    return 'text-muted hover:text-fg-strong';
  }
</script>

<div class="flex flex-col gap-3">
  <!-- Thanh lọc trạng thái & nguồn -->
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="inline-flex w-fit items-center gap-0.5 rounded-[6px] border border-line bg-surface p-0.5 text-[11px]">
      <button
        type="button"
        onclick={() => (activeFilter = 'open')}
        class="rounded-[4px] px-2.5 py-1 font-medium transition-colors {filterButtonClass('open')}"
      >
        Chưa chốt ({openCount})
      </button>
      <button
        type="button"
        onclick={() => (activeFilter = 'resolved')}
        class="rounded-[4px] px-2.5 py-1 font-medium transition-colors {filterButtonClass('resolved')}"
      >
        Đã chốt ({resolvedCount})
      </button>
      <button
        type="button"
        onclick={() => (activeFilter = 'all')}
        class="rounded-[4px] px-2.5 py-1 font-medium transition-colors {filterButtonClass('all')}"
      >
        Tất cả ({gaps.length})
      </button>
    </div>

    {#if presentSources.length > 1}
      <div class="inline-flex flex-wrap items-center gap-0.5 rounded-[6px] border border-line bg-surface p-0.5 text-[10.5px]">
        <button
          type="button"
          onclick={() => (activeSourceFilter = 'all')}
          class="rounded-[4px] px-2 py-0.5 font-medium transition-colors {sourceFilterButtonClass('all')}"
        >
          Tất cả nguồn
        </button>
        {#each presentSources as src (src)}
          <button
            type="button"
            onclick={() => (activeSourceFilter = src)}
            class="rounded-[4px] px-2 py-0.5 font-medium transition-colors {sourceFilterButtonClass(src)}"
          >
            {sourceLabel(src)}
          </button>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Trạng thái rỗng -->
  {#if gaps.length === 0}
    <div class="flex flex-col items-center gap-2 rounded-[6px] border border-line bg-surface px-4 py-8 text-center">
      <CheckCircle2 size={20} class="text-success" aria-hidden="true" />
      <p class="text-[12px] font-medium text-fg-strong">Chưa ghi nhận lỗ hổng tài liệu nào</p>
      <p class="max-w-md text-[11.5px] leading-relaxed text-muted">
        Khi Kounter đọc TLNV hoặc đối chiếu Code FE, các điểm thiếu case, chưa rõ hoặc mâu thuẫn sẽ hiển thị tại đây để bạn hỏi team và chốt lại.
      </p>
    </div>
  {:else if filteredGaps.length === 0}
    <div class="flex flex-col items-center gap-1.5 rounded-[6px] border border-line bg-surface px-4 py-8 text-center">
      <p class="text-[12px] font-medium text-fg-strong">
        {#if activeFilter === 'open'}
          Tất cả điểm cần làm rõ đều đã chốt
        {:else if activeFilter === 'resolved'}
          Chưa có mục nào được đánh dấu Đã chốt
        {:else}
          Không có mục nào phù hợp
        {/if}
      </p>
      <p class="text-[11.5px] text-muted">
        {#if activeFilter === 'open'}
          Chuyển sang tab "Đã chốt" hoặc "Tất cả" để xem lại các quyết định đã lưu.
        {:else}
          Nhập ghi chú hướng chốt và bấm "Đã chốt" trên từng mục để lưu lại cho cả team.
        {/if}
      </p>
    </div>
  {:else}
    <!-- Danh sách card lỗ hổng -->
    <div class="flex flex-col gap-2.5">
      {#each filteredGaps as gap (gap.id)}
        {@const targetScreenId = (gap.screenId ?? '').trim()}
        {@const targetActionId = (gap.actionId ?? '').trim()}
        {@const targetLabel = resolveTargetLabel(targetScreenId, targetActionId)}
        {@const question = (gap.questionForTeam ?? '').trim()}
        {@const isSaving = savingGapId === gap.id}
        {@const isDirty = Boolean(dirtyGaps[gap.id])}
        {@const isCopied = copiedGapId === gap.id}

        <article class="flex flex-col gap-2.5 rounded-[6px] border border-line bg-surface p-3">
          <!-- Dòng tag & nút nhảy tới màn hình/thao tác -->
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap items-center gap-1.5">
              <Badge tone={severityTone(gap.severity)} dot>
                {severityLabel(gap.severity)}
              </Badge>
              <Badge tone={sourceTone(gap.source)}>
                {sourceLabel(gap.source)}
              </Badge>
              <Badge tone="neutral">
                {categoryLabel(gap.category)}
              </Badge>
              <Badge tone={gap.resolved ? 'success' : 'neutral'}>
                {gap.resolved ? 'Đã chốt' : 'Chờ làm rõ'}
              </Badge>
            </div>

            {#if targetScreenId && screenById.has(targetScreenId)}
              <button
                type="button"
                onclick={() => onJumpToAction(targetScreenId, targetActionId || undefined)}
                class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 text-[11px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
                title={`Đi tới ${targetLabel}`}
              >
                <span class="truncate">{targetLabel}</span>
                <ArrowRight size={11} class="shrink-0" aria-hidden="true" />
              </button>
            {:else if targetLabel}
              <Badge tone="neutral">{targetLabel}</Badge>
            {/if}
          </div>

          <!-- Tiêu đề & chi tiết -->
          <div class="flex flex-col gap-1">
            <h4 class="text-[12.5px] font-semibold leading-snug text-fg-strong">{gap.title}</h4>
            {#if gap.detail?.trim()}
              <p class="text-[11.5px] leading-relaxed text-fg">{gap.detail.trim()}</p>
            {/if}
          </div>

          <!-- Câu hỏi gợi ý gửi BA / BE -->
          {#if question}
            <div class="flex flex-wrap items-start justify-between gap-2 rounded-[5px] border border-line-strong bg-bg px-2.5 py-2">
              <div class="flex min-w-0 flex-1 items-start gap-2">
                <MessageSquareQuote size={13} class="mt-0.5 shrink-0 text-info" aria-hidden="true" />
                <p class="min-w-0 text-[11.5px] leading-relaxed text-fg-strong">{question}</p>
              </div>
              <Button
                size="xs"
                variant="outline"
                icon={isCopied ? Check : Copy}
                onclick={() => void handleCopyQuestion(gap)}
              >
                {isCopied ? 'Đã copy' : 'Copy câu hỏi gửi BA / BE'}
              </Button>
            </div>
          {/if}

          <!-- Ghi chú hướng chốt & nút Đã chốt / Mở lại -->
          <div class="flex flex-wrap items-center gap-2 border-t border-line/70 pt-2">
            <input
              type="text"
              value={getDraftNote(gap)}
              disabled={isSaving}
              oninput={(e) => handleNoteInput(gap.id, e.currentTarget.value)}
              onkeydown={(e) => handleNoteKeydown(e, gap)}
              placeholder="Ghi chú hướng đã chốt với BA / BE (ví dụ: BE bổ sung mã lỗi 409)…"
              class="h-7 min-w-[200px] flex-1 rounded-[5px] border border-line bg-bg px-2.5 text-[11.5px] text-fg-strong placeholder:text-subtle focus:border-line-strong focus:outline-none disabled:opacity-50"
            />

            {#if isDirty}
              <Button
                size="xs"
                variant="soft"
                loading={isSaving}
                disabled={isSaving}
                onclick={() => void handleSaveNoteOnly(gap)}
              >
                Lưu ghi chú
              </Button>
            {/if}

            {#if gap.resolved}
              <Button
                size="xs"
                variant="outline"
                icon={RotateCcw}
                loading={isSaving}
                disabled={isSaving}
                onclick={() => void handleToggleResolved(gap)}
              >
                Mở lại
              </Button>
            {:else}
              <Button
                size="xs"
                variant="primary"
                icon={Check}
                loading={isSaving}
                disabled={isSaving}
                onclick={() => void handleToggleResolved(gap)}
              >
                Đã chốt
              </Button>
            {/if}
          </div>
        </article>
      {/each}
    </div>
  {/if}
</div>
