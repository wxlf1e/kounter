<script lang="ts">
  import { AlertTriangle, Bot, FileCode2, Info } from '@lucide/svelte';
  import {
    parseCodeRefLocation,
    type HandbookAction,
    type HandbookBehaviorStatus,
    type HandbookEdgeStatus,
    type HandbookFieldDirection,
    type HandbookGapSeverity,
    type HandbookScreen,
  } from '../../bizflowHandbook';
  import { ui } from '../../stores/ui.svelte';
  import type { Tone } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';

  interface Props {
    screen: HandbookScreen;
    action: HandbookAction;
    hasCodeMap: boolean;
    onAskAi: (prompt: string, label: string) => void;
  }

  let { screen, action, hasCodeMap, onAskAi }: Props = $props();

  const rules = $derived(action.rules ?? []);
  const apis = $derived(action.apis ?? []);
  const edgeCases = $derived(action.edgeCases ?? []);
  const codeDeviations = $derived(action.codeDeviations ?? []);
  const figmaScreenNames = $derived(screen.figmaScreenNames ?? []);
  const uiDisplayRules = $derived(screen.uiDisplayRules ?? []);
  const actionLocation = $derived(parseCodeRefLocation(action.codeRef));

  function methodBadgeClass(method: string): string {
    const upper = (method ?? '').trim().toUpperCase();
    if (upper === 'GET') return 'border-success/40 bg-success-soft text-success';
    if (upper === 'POST') return 'border-line-strong bg-surface-2 text-info';
    if (upper === 'PUT' || upper === 'PATCH') return 'border-warning/40 bg-warning-soft text-warning';
    if (upper === 'DELETE') return 'border-danger/40 bg-danger-soft text-danger';
    return 'border-line bg-bg text-muted';
  }

  function directionLabel(dir: HandbookFieldDirection | string): string {
    if (dir === 'request') return 'Gửi';
    if (dir === 'response') return 'Nhận';
    if (dir === 'both') return 'Hai chiều';
    return dir || '—';
  }

  function directionTone(dir: HandbookFieldDirection | string): Tone {
    if (dir === 'request') return 'info';
    if (dir === 'response') return 'success';
    if (dir === 'both') return 'accent';
    return 'neutral';
  }

  function edgeStatusLabel(status: HandbookEdgeStatus | string): string {
    if (status === 'tlnv_only') return 'Chỉ mới có ở TLNV';
    if (status === 'ok') return 'Đã xử lý khớp';
    if (status === 'missing') return 'Chưa thấy xử lý';
    if (status === 'mismatch') return 'Lệch xử lý';
    return status || 'Khác';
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
    if (status === 'missing') return 'Chưa thấy xử lý';
    if (status === 'mismatch') return 'Lệch Code';
    return status || 'Khác';
  }

  function behaviorStatusTone(status: HandbookBehaviorStatus | string): Tone {
    if (status === 'spec_only') return 'info';
    if (status === 'ok') return 'success';
    if (status === 'missing') return 'warning';
    if (status === 'mismatch') return 'danger';
    return 'neutral';
  }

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

  function openRef(codeRef?: string | null): void {
    const loc = parseCodeRefLocation(codeRef);
    if (!loc) return;
    ui.openCodeFile(loc.file, loc.line);
  }

  function formatLocationLabel(codeRef?: string | null): string {
    const loc = parseCodeRefLocation(codeRef);
    if (!loc) return (codeRef ?? '').trim();
    if (loc.line) return `${loc.file}:${loc.line}`;
    return loc.file;
  }

  function handleAskAi(): void {
    const apiLines = apis
      .map((api) => `${(api.method ?? '').toUpperCase()} ${api.endpoint}`.trim())
      .filter(Boolean);
    const parts = [
      `Giải thích rõ nghiệp vụ và luồng xử lý của thao tác "${action.name}" thuộc màn hình "${screen.name}".`,
    ];
    if (action.trigger?.trim()) {
      parts.push(`Cách kích hoạt: ${action.trigger.trim()}.`);
    }
    if (action.codeRef?.trim()) {
      parts.push(`Vị trí code FE: ${action.codeRef.trim()}.`);
    }
    if (apiLines.length > 0) {
      parts.push(`API liên quan: ${apiLines.join(', ')}.`);
    }
    if (codeDeviations.length > 0) {
      parts.push(`Lưu ý có ${codeDeviations.length} điểm lệch giữa Code FE và TLNV cần đối chiếu.`);
    }
    onAskAi(parts.join('\n'), `Hỏi AI: ${action.name}`);
  }
</script>

<div class="flex flex-col gap-3">
  <!-- Header thao tác -->
  <div class="flex flex-col gap-2 rounded-[6px] border border-line bg-surface p-3">
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div class="min-w-0 flex-1">
        <div class="flex flex-wrap items-center gap-1.5 text-[11px] text-muted">
          <span class="font-medium text-fg">{screen.name}</span>
          <span aria-hidden="true">·</span>
          <span class="font-semibold text-fg-strong">{action.name}</span>
          {#if action.phase === 'on_load'}
            <Badge tone="accent">Vào màn</Badge>
          {:else if action.phase === 'background'}
            <Badge tone="neutral">Chạy nền</Badge>
          {/if}
        </div>

        {#if action.trigger?.trim()}
          <p class="mt-1 text-[12px] leading-relaxed text-fg">
            <span class="font-medium text-muted">Khi nào chạy:</span>
            {action.trigger.trim()}
          </p>
        {/if}
      </div>

      <Button size="xs" variant="soft" icon={Bot} onclick={handleAskAi}>
        Hỏi AI về thao tác này
      </Button>
    </div>

    {#if action.codeRef?.trim()}
      <div class="flex flex-wrap items-center gap-1.5 pt-0.5">
        <span class="text-[10.5px] text-muted">Code FE:</span>
        {#if actionLocation}
          <button
            type="button"
            onclick={() => openRef(action.codeRef)}
            title={`Mở ${formatLocationLabel(action.codeRef)}`}
            class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10.5px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
          >
            <FileCode2 size={11} class="shrink-0" aria-hidden="true" />
            <span class="truncate">{formatLocationLabel(action.codeRef)}</span>
          </button>
        {:else}
          <span class="rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10.5px] text-fg">
            {action.codeRef.trim()}
          </span>
        {/if}
      </div>
    {/if}
  </div>

  <!-- Figma & Logic hiển thị UI của màn hình (nếu có) -->
  {#if figmaScreenNames.length > 0 || uiDisplayRules.length > 0}
    <section class="flex flex-col gap-2 rounded-[6px] border border-line bg-surface p-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-[12px] font-semibold text-fg-strong">Figma &amp; Logic hiển thị UI</h3>
        {#if figmaScreenNames.length > 0}
          <div class="flex flex-wrap items-center gap-1">
            {#each figmaScreenNames as frameName, fIdx (`figma-${fIdx}-${frameName}`)}
              <Badge tone="info">{frameName}</Badge>
            {/each}
          </div>
        {/if}
      </div>
      {#if uiDisplayRules.length > 0}
        <ul class="list-disc space-y-1 pl-4 text-[11.5px] leading-relaxed text-fg">
          {#each uiDisplayRules as uiRule, uIdx (`uirule-${uIdx}`)}
            <li>{uiRule}</li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}

  <!-- 1. Nghiệp vụ & Điều kiện -->
  <section class="flex flex-col gap-2 rounded-[6px] border border-line bg-surface p-3">
    <h3 class="text-[12px] font-semibold text-fg-strong">1. Nghiệp vụ &amp; Điều kiện</h3>
    {#if rules.length === 0}
      <p class="text-[11.5px] text-muted">
        Chưa có quy tắc hay điều kiện nghiệp vụ riêng nào được ghi nhận cho thao tác này.
      </p>
    {:else}
      <ul class="list-disc space-y-1.5 pl-4 text-[12px] leading-relaxed text-fg">
        {#each rules as rule, idx (`rule-${idx}`)}
          <li>{rule}</li>
        {/each}
      </ul>
    {/if}
  </section>

  <!-- 2. API & Bảng ghép trường UI ↔ API -->
  <section class="flex flex-col gap-2.5 rounded-[6px] border border-line bg-surface p-3">
    <h3 class="text-[12px] font-semibold text-fg-strong">2. API &amp; Bảng ghép trường UI ↔ API</h3>
    {#if apis.length === 0}
      <div class="flex items-start gap-2 rounded-[5px] border border-line bg-bg px-2.5 py-2 text-[11.5px] text-muted">
        <Info size={13} class="mt-0.5 shrink-0 text-muted" aria-hidden="true" />
        <span>
          {#if !hasCodeMap}
            Gắn thêm tài liệu API (`.md`/`.pdf`) rồi bấm <strong class="font-medium text-fg-strong">Tổng hợp TLNV + API</strong>, hoặc chạy <strong class="font-medium text-fg-strong">Ghép Code &amp; API</strong> để đối chiếu trường thật từ code FE.
          {:else}
            Thao tác này không gọi API (xử lý trực tiếp trên giao diện hoặc điều hướng tại chỗ).
          {/if}
        </span>
      </div>
    {:else}
      <div class="flex flex-col gap-2.5">
        {#each apis as api, apiIdx (`api-${apiIdx}-${api.method}-${api.endpoint}`)}
          {@const apiLoc = parseCodeRefLocation(api.codeRef)}
          {@const fields = api.fields ?? []}
          {@const behaviors = api.responseBehaviors ?? []}
          {@const hasUiTarget = fields.some((f) => Boolean(f.uiTarget?.trim()))}
          <div class="flex flex-col gap-2 rounded-[5px] border border-line bg-bg p-2.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex min-w-0 flex-wrap items-center gap-2">
                <span
                  class="inline-flex h-5 shrink-0 items-center rounded-[4px] border px-1.5 font-mono text-[10.5px] font-semibold {methodBadgeClass(api.method)}"
                >
                  {(api.method || 'API').toUpperCase()}
                </span>
                <span class="min-w-0 break-all font-mono text-[11.5px] font-medium text-fg-strong">
                  {api.endpoint || '—'}
                </span>
              </div>

              {#if api.codeRef?.trim()}
                {#if apiLoc}
                  <button
                    type="button"
                    onclick={() => openRef(api.codeRef)}
                    title={`Mở ${formatLocationLabel(api.codeRef)}`}
                    class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-surface px-1.5 py-0.5 font-mono text-[10px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
                  >
                    <FileCode2 size={11} class="shrink-0" aria-hidden="true" />
                    <span class="truncate">{formatLocationLabel(api.codeRef)}</span>
                  </button>
                {:else}
                  <span class="font-mono text-[10px] text-muted">{api.codeRef.trim()}</span>
                {/if}
              {/if}
            </div>

            {#if api.purpose?.trim()}
              <p class="text-[11.5px] leading-relaxed text-fg">{api.purpose.trim()}</p>
            {/if}

            {#if fields.length === 0}
              <p class="text-[11px] text-muted">Chưa có bảng ghép trường chi tiết cho API này.</p>
            {:else}
              <div class="overflow-x-auto rounded-[5px] border border-line">
                <table class="w-full border-collapse text-left text-[11px]">
                  <thead class="bg-surface text-[10.5px] font-medium text-muted">
                    <tr>
                      <th class="border-b border-line px-2.5 py-1.5">Trên UI</th>
                      <th class="border-b border-line px-2.5 py-1.5">Trường API</th>
                      <th class="border-b border-line px-2.5 py-1.5 whitespace-nowrap">Chiều</th>
                      {#if hasUiTarget}
                        <th class="border-b border-line px-2.5 py-1.5">Vùng UI / Hiển thị</th>
                      {/if}
                      <th class="border-b border-line px-2.5 py-1.5">Ghi chú</th>
                    </tr>
                  </thead>
                  <tbody>
                    {#each fields as field, fIdx (`field-${fIdx}-${field.apiField}`)}
                      <tr class="border-t border-line/70 align-top first:border-t-0">
                        <td class="px-2.5 py-1.5 text-fg-strong">{field.uiLabel || '—'}</td>
                        <td class="px-2.5 py-1.5 font-mono text-[10.5px] text-fg">{field.apiField || '—'}</td>
                        <td class="px-2.5 py-1.5 whitespace-nowrap">
                          <Badge tone={directionTone(field.direction)}>
                            {directionLabel(field.direction)}
                          </Badge>
                        </td>
                        {#if hasUiTarget}
                          <td class="px-2.5 py-1.5 text-fg">{field.uiTarget?.trim() || '—'}</td>
                        {/if}
                        <td class="px-2.5 py-1.5 text-muted">{field.note?.trim() || '—'}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {/if}

            {#if behaviors.length > 0}
              <div class="overflow-x-auto rounded-[5px] border border-line">
                <div class="border-b border-line bg-surface px-2.5 py-1 text-[10.5px] font-medium text-fg-strong">
                  Xử lý theo phản hồi BE ({behaviors.length})
                </div>
                <table class="w-full border-collapse text-left text-[11px]">
                  <thead class="bg-surface/60 text-[10px] font-medium text-muted">
                    <tr>
                      <th class="border-b border-line px-2.5 py-1">BE trả về</th>
                      <th class="border-b border-line px-2.5 py-1">UI xử lý</th>
                      <th class="border-b border-line px-2.5 py-1 whitespace-nowrap">Đối chiếu</th>
                    </tr>
                  </thead>
                  <tbody>
                    {#each behaviors as rb, bIdx (`rb-${bIdx}`)}
                      <tr class="border-t border-line/70 align-top first:border-t-0">
                        <td class="px-2.5 py-1.5 font-medium text-fg-strong">{rb.condition || '—'}</td>
                        <td class="px-2.5 py-1.5 text-fg">
                          <span>{rb.uiHandling || '—'}</span>
                          {#if rb.actualInCode?.trim()}
                            <p class="mt-0.5 text-[10.5px] text-muted">Code: {rb.actualInCode.trim()}</p>
                          {/if}
                        </td>
                        <td class="px-2.5 py-1.5 whitespace-nowrap">
                          <Badge tone={behaviorStatusTone(rb.status)}>{behaviorStatusLabel(rb.status)}</Badge>
                        </td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <!-- 3. Nếu API trả lỗi / rỗng / Edge case -->
  <section class="flex flex-col gap-2 rounded-[6px] border border-line bg-surface p-3">
    <h3 class="text-[12px] font-semibold text-fg-strong">3. Nếu API trả lỗi / rỗng / Edge case</h3>
    {#if edgeCases.length === 0}
      <p class="text-[11.5px] text-muted">
        Chưa ghi nhận tình huống lỗi, dữ liệu rỗng hoặc ngoại lệ nào cho thao tác này.
      </p>
    {:else}
      <div class="flex flex-col gap-2">
        {#each edgeCases as ec, ecIdx (`edge-${ecIdx}`)}
          <div class="flex flex-col gap-1.5 rounded-[5px] border border-line bg-bg px-2.5 py-2">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11.5px] font-medium text-fg-strong">{ec.scenario}</span>
              <Badge tone={edgeStatusTone(ec.status)}>{edgeStatusLabel(ec.status)}</Badge>
            </div>
            <p class="text-[11px] leading-relaxed text-fg">
              <span class="text-muted">TLNV mong đợi:</span>
              {ec.expectedByTlnv || '—'}
            </p>
            {#if ec.actualInCode?.trim()}
              <p class="text-[11px] leading-relaxed text-fg">
                <span class="text-muted">Code đang làm:</span>
                {ec.actualInCode.trim()}
              </p>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <!-- 4. Lệch giữa Code & TLNV (chỉ hiển thị khi có sai lệch) -->
  {#if codeDeviations.length > 0}
    <section class="flex flex-col gap-2 rounded-[6px] border border-warning/45 bg-surface p-3">
      <div class="flex items-center gap-1.5">
        <AlertTriangle size={13} class="shrink-0 text-warning" aria-hidden="true" />
        <h3 class="text-[12px] font-semibold text-fg-strong">
          4. Lệch giữa Code &amp; TLNV ({codeDeviations.length})
        </h3>
      </div>

      <div class="flex flex-col gap-2">
        {#each codeDeviations as dev, devIdx (`dev-${devIdx}`)}
          {@const devLoc = parseCodeRefLocation(dev.codeRef)}
          <div class="flex flex-col gap-1.5 rounded-[5px] border border-line bg-bg px-2.5 py-2">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex min-w-0 flex-wrap items-center gap-2">
                <Badge tone={severityTone(dev.severity)} dot>
                  {severityLabel(dev.severity)}
                </Badge>
                <span class="text-[11.5px] font-medium text-fg-strong">{dev.description}</span>
              </div>

              {#if dev.codeRef?.trim()}
                {#if devLoc}
                  <button
                    type="button"
                    onclick={() => openRef(dev.codeRef)}
                    title={`Mở ${formatLocationLabel(dev.codeRef)}`}
                    class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-surface px-1.5 py-0.5 font-mono text-[10px] text-info transition-colors hover:border-line-strong hover:bg-surface-2"
                  >
                    <FileCode2 size={11} class="shrink-0" aria-hidden="true" />
                    <span class="truncate">{formatLocationLabel(dev.codeRef)}</span>
                  </button>
                {:else}
                  <span class="font-mono text-[10px] text-muted">{dev.codeRef.trim()}</span>
                {/if}
              {/if}
            </div>

            <div class="grid grid-cols-1 gap-1 text-[11px] leading-relaxed">
              <p class="text-fg">
                <span class="font-medium text-muted">TLNV:</span>
                {dev.tlnvSays || '—'}
              </p>
              <p class="text-fg">
                <span class="font-medium text-muted">Code FE:</span>
                {dev.codeDoes || '—'}
              </p>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}
</div>
