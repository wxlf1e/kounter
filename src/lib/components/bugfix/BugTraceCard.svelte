<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    AlertTriangle,
    Check,
    Copy,
    FileCode2,
    Loader2,
    Network,
    RotateCcw,
    ShieldAlert,
    Wrench,
  } from '@lucide/svelte';
  import { copyText } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type { BugItem, BugTraceResult } from '../../types';
  import { errMessage, type Tone } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';

  interface Props {
    bug: BugItem;
    busy: boolean;
    onMarkBe: () => void;
    onReopen: () => void;
    onFixFromTrace: () => void;
    onFocusNetwork: () => void;
  }

  let { bug, busy, onMarkBe, onReopen, onFixFromTrace, onFocusNetwork }: Props = $props();

  let copiedHandoff = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  onDestroy(() => {
    if (copyTimer) clearTimeout(copyTimer);
  });

  function isMixedVerdict(verdict: string): boolean {
    return verdict === 'mixed' || verdict === 'both';
  }

  function verdictLabel(verdict: string): string {
    if (verdict === 'fe') return 'Lỗi FE';
    if (verdict === 'be') return 'Lỗi BE';
    if (verdict === 'need_network') return 'Cần JSON Network';
    if (isMixedVerdict(verdict)) return 'Cả FE & BE';
    return 'Kết quả soi luồng';
  }

  function verdictTone(verdict: string): Tone {
    if (verdict === 'fe') return 'accent';
    if (verdict === 'be') return 'danger';
    if (verdict === 'need_network') return 'warning';
    if (isMixedVerdict(verdict)) return 'warning';
    return 'neutral';
  }

  function formatApiSummary(trace: BugTraceResult): string {
    const endpoint = (trace.apiEndpoint ?? '').trim();
    const fields = (trace.apiFields ?? '').trim();
    if (endpoint && fields) return `${endpoint} · Trường: ${fields}`;
    if (endpoint) return endpoint;
    if (fields) return `Trường: ${fields}`;
    return 'Chưa ghi nhận API liên quan';
  }

  function explanationBullets(trace: BugTraceResult): string[] {
    const list = Array.isArray(trace.explanation) ? trace.explanation : [];
    return list
      .map((line) => line.trim())
      .filter((line) => line.length > 0)
      .slice(0, 3);
  }

  async function copyHandoff(message: string): Promise<void> {
    const text = message.trim();
    if (!text) return;
    try {
      await copyText(text);
      copiedHandoff = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedHandoff = false;
      }, 1800);
      toasts.success('Đã copy nội dung báo BE / Tester.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Copy nội dung' });
    }
  }

  function openCodeLocation(trace: BugTraceResult): void {
    const file = (trace.codeFile ?? '').trim();
    if (!file) return;
    const line = typeof trace.codeLine === 'number' && trace.codeLine > 0 ? trace.codeLine : undefined;
    ui.openCodeFile(file, line);
  }
</script>

{#if bug.status === 'tracing'}
  <div class="flex items-center gap-2 rounded-[6px] border border-line bg-bg px-3 py-2.5 text-[11.5px] text-fg">
    <Loader2 size={13} class="shrink-0 animate-spin text-info" aria-hidden="true" />
    <span>Đang soi luồng UI → Code → API (chỉ đọc, không sửa file)…</span>
  </div>
{:else if bug.trace}
  {@const trace = bug.trace}
  {@const bullets = explanationBullets(trace)}
  {@const handoffText = (trace.handoffMessage ?? '').trim()}
  {@const codeFile = (trace.codeFile ?? '').trim()}
  {@const codeLine = typeof trace.codeLine === 'number' && trace.codeLine > 0 ? trace.codeLine : null}
  {@const codeDisplay = (trace.codePath ?? '').trim() || codeFile || 'Chưa xác định file code FE'}
  {@const showBeActions = trace.verdict === 'be' || isMixedVerdict(trace.verdict)}
  {@const showFeAction = (trace.verdict === 'fe' || isMixedVerdict(trace.verdict)) && bug.status !== 'be_issue'}

  <div class="flex flex-col gap-2.5 rounded-[6px] border border-line bg-bg p-3">
    <!-- Header Verdict -->
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex min-w-0 flex-wrap items-center gap-2">
        <Badge tone={verdictTone(trace.verdict)} dot>
          {verdictLabel(trace.verdict)}
        </Badge>
        <span class="text-[12px] font-semibold text-fg-strong">
          {trace.verdictHeadline?.trim() || 'Kết quả phân tích luồng'}
        </span>
      </div>
    </div>

    <!-- 3-Row Lineage Grid: UI / Code FE / API & Trường -->
    <div class="grid grid-cols-[78px_minmax(0,1fr)] gap-x-2.5 gap-y-1.5 rounded-[5px] border border-line/80 bg-surface px-2.5 py-2 text-[11px]">
      <span class="font-mono text-[10px] text-muted">UI</span>
      <span class="min-w-0 break-words text-fg-strong">
        {trace.uiLocation?.trim() || 'Chưa xác định vị trí trên màn hình'}
      </span>

      <span class="font-mono text-[10px] text-muted">Code FE</span>
      <div class="min-w-0">
        {#if codeFile}
          <button
            type="button"
            onclick={() => openCodeLocation(trace)}
            title={codeLine ? `Mở ${codeFile}:${codeLine}` : `Mở ${codeFile}`}
            class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 font-mono text-[10.5px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
          >
            <FileCode2 size={11} class="shrink-0" aria-hidden="true" />
            <span class="truncate">{codeDisplay}</span>
            {#if codeLine && !codeDisplay.includes(`:${codeLine}`)}
              <span class="shrink-0 text-muted">:L{codeLine}</span>
            {/if}
          </button>
        {:else}
          <span class="break-words font-mono text-[10.5px] text-fg">{codeDisplay}</span>
        {/if}
      </div>

      <span class="font-mono text-[10px] text-muted">API &amp; Trường</span>
      <span class="min-w-0 break-words font-mono text-[10.5px] text-fg">
        {formatApiSummary(trace)}
      </span>
    </div>

    <!-- Explanation Bullets -->
    {#if bullets.length > 0}
      <ul class="space-y-1 pl-4 text-[11.5px] leading-relaxed text-fg list-disc">
        {#each bullets as item, idx (`exp-${idx}`)}
          <li>{item}</li>
        {/each}
      </ul>
    {/if}

    <!-- Missing Network Hint -->
    {#if trace.verdict === 'need_network'}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-[5px] border border-warning/45 bg-warning-soft/45 px-2.5 py-2 text-[11px]">
        <div class="flex min-w-0 flex-1 items-start gap-2">
          <AlertTriangle size={13} class="mt-0.5 shrink-0 text-warning" aria-hidden="true" />
          <span class="leading-relaxed text-fg-strong">
            {trace.networkNeededHint?.trim() || 'Cần JSON từ tab Network (DevTools) để phân biệt lỗi dữ liệu BE hay hiển thị FE.'}
          </span>
        </div>
        <Button size="xs" variant="soft" icon={Network} onclick={onFocusNetwork}>
          Dán JSON Network ngay
        </Button>
      </div>
    {/if}

    <!-- Contextual Action Footer -->
    {#if showBeActions || showFeAction}
      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line/70 pt-2">
        <div class="flex flex-wrap items-center gap-1.5">
          {#if showBeActions}
            {#if handoffText}
              <Button
                size="xs"
                variant="outline"
                icon={copiedHandoff ? Check : Copy}
                onclick={() => void copyHandoff(handoffText)}
              >
                {copiedHandoff ? 'Đã copy' : 'Copy báo BE / Tester'}
              </Button>
            {/if}

            {#if bug.status === 'be_issue'}
              <Button
                size="xs"
                variant="soft"
                icon={RotateCcw}
                disabled={busy}
                onclick={onReopen}
              >
                Mở lại để sửa FE
              </Button>
            {:else}
              <Button
                size="xs"
                variant="danger"
                icon={ShieldAlert}
                disabled={busy}
                onclick={onMarkBe}
              >
                Đánh dấu Lỗi BE
              </Button>
            {/if}
          {/if}
        </div>

        {#if showFeAction}
          <Button
            size="xs"
            variant="primary"
            icon={Wrench}
            disabled={busy}
            onclick={onFixFromTrace}
          >
            Sửa luôn theo phân tích này
          </Button>
        {/if}
      </div>
    {/if}
  </div>
{/if}
