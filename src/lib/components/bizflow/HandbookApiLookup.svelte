<script lang="ts">
  import { ArrowRight, FileCode2, Network, Search } from '@lucide/svelte';
  import {
    parseCodeRefLocation,
    type HandbookApiLookupRow,
    type HandbookBehaviorStatus,
    type HandbookEdgeStatus,
    type HandbookFieldDirection,
  } from '../../bizflowHandbook';
  import { ui } from '../../stores/ui.svelte';
  import type { Tone } from '../../utils';
  import Badge from '../ui/Badge.svelte';

  interface Props {
    rows: HandbookApiLookupRow[];
    hasCodeMap: boolean;
    onJumpToAction: (screenId: string, actionId: string) => void;
  }

  let { rows, hasCodeMap, onJumpToAction }: Props = $props();

  function methodBadgeClass(method: string): string {
    const upper = (method ?? '').trim().toUpperCase();
    if (upper === 'GET') return 'border-success/40 bg-success-soft text-success';
    if (upper === 'POST') return 'border-line-strong bg-surface-2 text-info';
    if (upper === 'PUT' || upper === 'PATCH') return 'border-warning/40 bg-warning-soft text-warning';
    if (upper === 'DELETE') return 'border-danger/40 bg-danger-soft text-danger';
    return 'border-line bg-bg text-muted';
  }

  function directionTag(dir: HandbookFieldDirection | string): string {
    if (dir === 'request') return 'Gửi';
    if (dir === 'response') return 'Nhận';
    if (dir === 'both') return '2 chiều';
    return dir || '';
  }

  function edgeStatusLabel(status: HandbookEdgeStatus | string): string {
    if (status === 'tlnv_only') return 'Chỉ TLNV';
    if (status === 'ok') return 'Khớp';
    if (status === 'missing') return 'Chưa xử lý';
    if (status === 'mismatch') return 'Lệch';
    return status || '';
  }

  function edgeStatusTone(status: HandbookEdgeStatus | string): Tone {
    if (status === 'tlnv_only') return 'info';
    if (status === 'ok') return 'success';
    if (status === 'missing') return 'warning';
    if (status === 'mismatch') return 'danger';
    return 'neutral';
  }

  function behaviorStatusLabel(status: HandbookBehaviorStatus | string): string {
    if (status === 'spec_only') return 'Theo Spec';
    if (status === 'ok') return 'Khớp Code';
    if (status === 'missing') return 'Chưa xử lý';
    if (status === 'mismatch') return 'Lệch Code';
    return status || '';
  }

  function behaviorStatusTone(status: HandbookBehaviorStatus | string): Tone {
    if (status === 'spec_only') return 'info';
    if (status === 'ok') return 'success';
    if (status === 'missing') return 'warning';
    if (status === 'mismatch') return 'danger';
    return 'neutral';
  }

  function formatLocationLabel(codeRef: string): string {
    const loc = parseCodeRefLocation(codeRef);
    if (!loc) return codeRef.trim();
    if (loc.line) return `${loc.file}:${loc.line}`;
    return loc.file;
  }

  function openRef(codeRef: string): void {
    const loc = parseCodeRefLocation(codeRef);
    if (!loc) return;
    ui.openCodeFile(loc.file, loc.line);
  }
</script>

{#if rows.length === 0}
  <div class="flex flex-col items-center gap-2 rounded-[6px] border border-line bg-surface px-4 py-10 text-center">
    {#if !hasCodeMap}
      <Network size={20} class="text-muted" aria-hidden="true" />
      <p class="text-[12px] font-medium text-fg-strong">Chưa có danh mục API từ tài liệu hoặc code FE</p>
      <p class="max-w-md text-[11.5px] leading-relaxed text-muted">
        Gắn tài liệu API (.md/.pdf) rồi bấm <strong class="font-medium text-fg-strong">Tổng hợp TLNV + API</strong> hoặc <strong class="font-medium text-fg-strong">Ghép Code &amp; API</strong> để lập danh mục API &amp; vùng hiển thị.
      </p>
    {:else}
      <Search size={20} class="text-muted" aria-hidden="true" />
      <p class="text-[12px] font-medium text-fg-strong">Không có API nào khớp từ khóa tìm kiếm</p>
      <p class="text-[11.5px] text-muted">Thử xóa bớt từ khóa hoặc tìm theo tên trường, endpoint, màn hình.</p>
    {/if}
  </div>
{:else}
  <div class="flex flex-col gap-2.5">
    {#each rows as row, idx (`${row.method}-${row.endpoint}-${row.actionId}-${idx}`)}
      {@const fields = row.fields ?? []}
      {@const behaviors = row.responseBehaviors ?? []}
      {@const errorCases = row.errorCases ?? []}
      {@const codeLoc = parseCodeRefLocation(row.codeRef)}

      <div class="flex flex-col gap-2 rounded-[6px] border border-line bg-surface p-3">
        <!-- Dòng 1: Method + Phase + Endpoint + Màn hình / Thao tác + File:line -->
        <div class="flex flex-wrap items-start justify-between gap-2">
          <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
            <span
              class="inline-flex h-5 shrink-0 items-center rounded-[4px] border px-1.5 font-mono text-[10.5px] font-semibold {methodBadgeClass(row.method)}"
            >
              {(row.method || 'API').toUpperCase()}
            </span>
            {#if row.phase === 'on_load'}
              <Badge tone="accent">Vào màn</Badge>
            {:else if row.phase === 'background'}
              <Badge tone="neutral">Chạy nền</Badge>
            {/if}
            <span class="min-w-0 break-all font-mono text-[12px] font-semibold text-fg-strong">
              {row.endpoint || '—'}
            </span>
          </div>

          <div class="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onclick={() => onJumpToAction(row.screenId, row.actionId)}
              class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 text-[11px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
              title={`Xem chi tiết thao tác ${row.actionName}`}
            >
              <span class="truncate">{row.screenName} · {row.actionName}</span>
              <ArrowRight size={11} class="shrink-0" aria-hidden="true" />
            </button>

            {#if row.codeRef?.trim()}
              {#if codeLoc}
                <button
                  type="button"
                  onclick={() => openRef(row.codeRef)}
                  title={`Mở ${formatLocationLabel(row.codeRef)}`}
                  class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 font-mono text-[10px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
                >
                  <FileCode2 size={11} class="shrink-0" aria-hidden="true" />
                  <span class="truncate">{formatLocationLabel(row.codeRef)}</span>
                </button>
              {:else}
                <span class="font-mono text-[10px] text-muted">{row.codeRef.trim()}</span>
              {/if}
            {/if}
          </div>
        </div>

        <!-- Mục đích API -->
        {#if row.purpose?.trim()}
          <p class="text-[11.5px] leading-relaxed text-fg">{row.purpose.trim()}</p>
        {/if}

        <!-- Trường gửi / nhận & Xử lý lỗi -->
        <div class="grid grid-cols-1 gap-2 border-t border-line/70 pt-2 md:grid-cols-2">
          <div class="flex flex-col gap-1">
            <span class="text-[10.5px] font-medium text-muted">
              Trường gửi / nhận ({fields.length})
            </span>
            {#if fields.length === 0}
              <span class="text-[11px] text-subtle">Chưa ghi nhận chi tiết trường.</span>
            {:else}
              <div class="flex flex-wrap gap-1.5">
                {#each fields as field, fIdx (`${row.actionId}-f-${fIdx}`)}
                  {@const dir = directionTag(field.direction)}
                  <span
                    title={field.note?.trim() || `${field.uiLabel} → ${field.apiField}`}
                    class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 text-[10.5px]"
                  >
                    <span class="truncate text-fg-strong">{field.uiLabel || '—'}</span>
                    <span class="text-subtle" aria-hidden="true">→</span>
                    <span class="truncate font-mono text-fg">{field.apiField || '—'}</span>
                    {#if field.uiTarget?.trim()}
                      <span class="truncate text-[10px] text-info">@{field.uiTarget.trim()}</span>
                    {/if}
                    {#if dir}
                      <span class="shrink-0 text-[9.5px] text-muted">({dir})</span>
                    {/if}
                  </span>
                {/each}
              </div>
            {/if}
          </div>

          {#if behaviors.length > 0}
            <div class="flex flex-col gap-1">
              <span class="text-[10.5px] font-medium text-muted">
                Xử lý khi BE trả về ({behaviors.length})
              </span>
              <div class="flex flex-col gap-1">
                {#each behaviors.slice(0, 3) as rb, bIdx (`${row.actionId}-rb-${bIdx}`)}
                  <div class="flex items-start justify-between gap-2 rounded-[4px] border border-line bg-bg px-2 py-1 text-[10.5px]">
                    <span class="min-w-0 flex-1 text-fg">
                      <strong class="font-medium text-fg-strong">{rb.condition}</strong>
                      <span class="text-subtle"> → </span>
                      <span>{rb.uiHandling}</span>
                    </span>
                    <Badge tone={behaviorStatusTone(rb.status)}>{behaviorStatusLabel(rb.status)}</Badge>
                  </div>
                {/each}
                {#if behaviors.length > 3}
                  <span class="text-[10px] text-muted">
                    + {behaviors.length - 3} nhánh BE khác (bấm vào thao tác để xem đủ)
                  </span>
                {/if}
              </div>
            </div>
          {:else}
            <div class="flex flex-col gap-1">
              <span class="text-[10.5px] font-medium text-muted">
                Xử lý lỗi / Edge case ({errorCases.length})
              </span>
            {#if errorCases.length === 0}
              <span class="text-[11px] text-subtle">Chưa ghi nhận tình huống lỗi / rỗng.</span>
            {:else}
              <div class="flex flex-col gap-1">
                {#each errorCases.slice(0, 3) as ec, eIdx (`${row.actionId}-e-${eIdx}`)}
                  <div class="flex items-center justify-between gap-2 rounded-[4px] border border-line bg-bg px-2 py-1 text-[10.5px]">
                    <span class="min-w-0 truncate text-fg">{ec.scenario}</span>
                    <Badge tone={edgeStatusTone(ec.status)}>{edgeStatusLabel(ec.status)}</Badge>
                  </div>
                {/each}
                {#if errorCases.length > 3}
                  <span class="text-[10.5px] text-muted">
                    + {errorCases.length - 3} tình huống khác (bấm vào thao tác để xem đủ)
                  </span>
                {/if}
              </div>
              {/if}
            </div>
          {/if}
        </div>
      </div>
    {/each}
  </div>
{/if}
