<script lang="ts">
  import { Code2, Copy, ExternalLink, X } from '@lucide/svelte';
  import {
    asList,
    indexFlow,
    STATUS_META,
    STATUS_ORDER,
    statusOf,
    type BizApi,
    type BizBranch,
    type BizFlow,
    type BizGap,
    type BizMessage,
    type BizRule,
    type BizSelection,
    type BizSelectionKind,
    type BizState,
    type BizStatus,
    type BizStep,
    type BizUseCase,
    type CodeRefs,
  } from '../../bizflow';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    flow: BizFlow;
    selected: BizSelection | null;
    onselect: (sel: BizSelection) => void;
    onclose: () => void;
    onopencode: (ref: string) => void;
    oncopy: (text: string) => void;
    onstatuschange: (sel: BizSelection, status: BizStatus) => void;
  }

  let { flow, selected, onselect, onclose, onopencode, oncopy, onstatuschange }: Props = $props();

  const index = $derived(indexFlow(flow));
  const entry = $derived(selected ? index.get(selected.id) : undefined);
  const actorName = $derived(new Map(flow.actors.map((a) => [a.id, a.name])));

  function go(id: string): void {
    const e = index.get(id);
    if (e) onselect({ kind: e.kind as BizSelectionKind, id });
  }

  function codeList(c: CodeRefs): string[] {
    return asList(c as string[] | string | null | undefined);
  }

  const currentStatus = $derived.by<string | undefined>(() => {
    if (!entry) return undefined;
    if (entry.kind === 'rule') return (entry.item as BizRule).impl?.status;
    if (entry.kind === 'uc' || entry.kind === 'step' || entry.kind === 'branch') return (entry.item as BizStep).status;
    return undefined;
  });
</script>

{#snippet codeRefs(c: CodeRefs)}
  {#if codeList(c).length > 0}
    <div class="flex flex-col gap-1">
      <span class="text-[10.5px] font-semibold text-subtle">Code</span>
      {#each codeList(c) as r (r)}
        <div class="flex items-center gap-1 rounded-[8px] border border-line bg-surface-2/60 px-2 py-1">
          <Code2 size={11} class="shrink-0 text-success" />
          <span class="min-w-0 flex-1 truncate font-mono text-[10.5px] text-fg" title={r}>{r}</span>
          <button type="button" class="text-muted hover:text-fg-strong" title="Mở trong editor" onclick={() => onopencode(r)}>
            <ExternalLink size={11} />
          </button>
          <button type="button" class="text-muted hover:text-fg-strong" title="Copy" onclick={() => oncopy(r)}>
            <Copy size={11} />
          </button>
        </div>
      {/each}
    </div>
  {/if}
{/snippet}

{#snippet chips(label: string, ids: string[])}
  {#if ids.length > 0}
    <div class="flex flex-wrap items-center gap-1">
      <span class="text-[10.5px] font-semibold text-subtle">{label}</span>
      {#each ids as id (id)}
        <button
          type="button"
          onclick={() => go(id)}
          class="rounded-full border border-accent/35 bg-accent-soft px-1.5 py-px font-mono text-[10px] text-lavender hover:border-accent/70 disabled:opacity-50"
          disabled={!index.has(id)}
        >
          {id}
        </button>
      {/each}
    </div>
  {/if}
{/snippet}

{#snippet field(label: string, value: string | null | undefined)}
  {#if value}
    <div class="flex flex-col gap-0.5">
      <span class="text-[10.5px] font-semibold text-subtle">{label}</span>
      <p class="text-[11.5px] leading-relaxed whitespace-pre-line text-fg" data-selectable>{value}</p>
    </div>
  {/if}
{/snippet}

{#snippet note(value: string | null | undefined)}
  {#if value}
    <div class="rounded-[9px] border border-warning/35 bg-warning-soft px-2 py-1.5 text-[11px] text-warning">↳ {value}</div>
  {/if}
{/snippet}

<aside class="clay-card flex h-full min-h-0 flex-col overflow-hidden">
  <div class="flex shrink-0 items-center gap-2 border-b border-line px-3 py-2">
    <span class="font-mono text-[11px] font-semibold text-lavender">{selected?.id ?? 'Chi tiết'}</span>
    {#if currentStatus !== undefined}<StatusPill status={currentStatus} />{/if}
    <button type="button" class="ml-auto text-muted hover:text-fg-strong" aria-label="Đóng" onclick={onclose}><X size={14} /></button>
  </div>

  <div class="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto px-3 py-2.5">
    {#if !entry || !selected}
      <p class="text-[12px] text-muted">
        Bấm vào một node, bước, nhánh, rule hoặc gap để xem đoạn TLNV gốc, code, API và trạng thái triển khai.
      </p>
    {:else if entry.kind === 'uc'}
      {@const uc = entry.item as BizUseCase}
      <h3 class="text-[14px] leading-snug font-semibold text-fg-strong">{uc.name}</h3>
      {@render field('Actor', uc.actor)}
      {@render field('Mục đích', uc.purpose)}
      {@render field('Trigger', uc.trigger)}
      {@render field('Tiền điều kiện', uc.pre)}
      {@render field('Hậu điều kiện', uc.post)}
      {@render note(uc.note)}
      {@render codeRefs(uc.code)}
      {@render chips('Rule', uc.rules ?? [])}
      <div class="flex flex-wrap gap-1 text-[10.5px] text-muted">
        <span>{uc.steps.length} bước</span>·<span>{uc.alternates.length} nhánh thay thế</span>·<span>{uc.exceptions.length} ngoại lệ</span>
      </div>
      {#each uc.figma ?? [] as f (f)}
        <a href={f} target="_blank" rel="noopener" class="truncate text-[11px] text-info hover:underline">🎨 Figma: {f}</a>
      {/each}
      {#each (uc.links ?? []).filter((l) => !l.includes('figma.com')).slice(0, 4) as l (l)}
        <a href={l} target="_blank" rel="noopener" class="truncate text-[11px] text-info hover:underline">🔗 {l}</a>
      {/each}
      {#each uc.tables ?? [] as t, ti (ti)}
        <div class="flex flex-col gap-1">
          {#if t.title}<span class="text-[10.5px] font-semibold text-subtle">{t.title}</span>{/if}
          <div class="overflow-x-auto rounded-[8px] border border-line">
            <table class="w-full text-[10.5px]">
              <thead class="bg-surface-2/70 text-left text-subtle">
                <tr>{#each t.header as h, hi (hi)}<th class="px-1.5 py-1">{h}</th>{/each}</tr>
              </thead>
              <tbody>
                {#each t.rows as row, ri (ri)}
                  <tr class="border-t border-line/60 align-top">{#each row as c, ci (ci)}<td class="px-1.5 py-1">{c}</td>{/each}</tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      {/each}
      {#if (uc.notes ?? []).length > 0}
        <div class="flex flex-col gap-0.5">
          <span class="text-[10.5px] font-semibold text-subtle">Ghi chú trong TLNV</span>
          {#each uc.notes ?? [] as n, i (i)}<p class="text-[11px] text-muted">{n}</p>{/each}
        </div>
      {/if}
      <details class="rounded-[9px] border border-line bg-surface-2/40 px-2 py-1.5">
        <summary class="cursor-pointer text-[11px] font-semibold text-fg-strong">Đoạn TLNV gốc{uc.tlnv?.line ? ` (dòng ${uc.tlnv.line})` : ''}</summary>
        <div class="mt-1.5 flex flex-col gap-2">
          {@render field('Luồng chính', uc.tlnv?.main)}
          {@render field('Luồng thay thế', uc.tlnv?.alternate)}
          {@render field('Luồng ngoại lệ', uc.tlnv?.exception)}
          {@render field('Quy tắc nghiệp vụ', uc.tlnv?.rules)}
        </div>
      </details>
    {:else if entry.kind === 'step'}
      {@const s = entry.item as BizStep}
      <div class="flex flex-wrap items-center gap-1.5 text-[11px]">
        <span class="rounded-full border border-line px-2 py-0.5 text-fg-strong">{actorName.get(s.lane ?? '') ?? s.lane ?? '—'}</span>
        {#if s.to}<span class="text-muted">→</span><span class="rounded-full border border-line px-2 py-0.5 text-fg-strong">{actorName.get(s.to) ?? s.to}</span>{/if}
        {#each s.via ?? [] as v (v)}<span class="text-muted">→</span><span class="rounded-full border border-line px-2 py-0.5 text-muted">{actorName.get(v) ?? v}</span>{/each}
      </div>
      <h3 class="text-[13px] leading-snug font-semibold text-fg-strong">Bước {s.n}: {s.action}</h3>
      {#if s.detail && s.detail !== s.action}{@render field('Mô tả đầy đủ', s.detail)}{/if}
      {@render note(s.note)}
      {@render field('Outcome', s.outcome)}
      {@render chips('Rule', s.rules ?? [])}
      {@render chips('API', asList(s.api))}
      {@render codeRefs(s.code)}
      {#if entry.uc}
        {@const branches = [...entry.uc.exceptions, ...entry.uc.alternates].filter((b) => String(b.at ?? '') === String(s.n ?? ''))}
        {@render chips('Nhánh rẽ', branches.map((b) => b.id))}
        {@render chips('Thuộc', [entry.uc.id])}
      {/if}
    {:else if entry.kind === 'branch'}
      {@const b = entry.item as BizBranch}
      <h3 class="text-[13px] leading-snug font-semibold {b.id.includes('.E') ? 'text-danger' : 'text-warning'}">
        {b.id.includes('.E') ? 'Ngoại lệ' : 'Luồng thay thế'} {b.label}{b.at ? ` (tại bước ${b.at})` : ''}
      </h3>
      {@render field('Khi', b.when)}
      {@render field('Thì', b.then)}
      {#if b.ui?.text}
        <div class="rounded-[9px] border border-line bg-surface-2/60 px-2 py-1.5 text-[11.5px]">
          <span class="mr-1 rounded-full border border-line px-1.5 text-[9.5px] text-muted">{b.ui?.type}</span>“{b.ui.text}”
        </div>
      {/if}
      {@render field('Phục hồi', b.recovery)}
      {@render field('Mã lỗi API', b.apiError)}
      {@render field('Outcome', b.outcome)}
      {@render note(b.note)}
      {@render chips('Thông điệp', b.ui?.msg ? [b.ui.msg] : [])}
      {@render chips('Rule', b.rules ?? [])}
      {@render chips('API', asList(b.api))}
      {@render codeRefs(b.code)}
      {#if entry.uc}{@render chips('Thuộc', [entry.uc.id])}{/if}
    {:else if entry.kind === 'rule'}
      {@const r = entry.item as BizRule}
      {#if r.title}<h3 class="text-[13px] font-semibold text-fg-strong">{r.title}</h3>{/if}
      <div class="flex flex-wrap gap-1.5 text-[10.5px]">
        <span class="rounded-full border border-line px-2 py-0.5 text-muted">{r.type ?? 'business'}</span>
        <span class="rounded-full border border-line px-2 py-0.5 text-fg-strong">Owner: {r.owner ?? '?'}</span>
        {#if r.origId}<span class="rounded-full border border-line px-2 py-0.5 text-muted">TLNV: {r.origId}</span>{/if}
      </div>
      {@render field('Nội dung', r.statement)}
      {@render note(r.impl?.note)}
      {@render codeRefs(r.impl?.code)}
      {@render chips('UC', r.uc ?? [])}
    {:else if entry.kind === 'api'}
      {@const a = entry.item as BizApi}
      <h3 class="font-mono text-[12px] font-semibold text-fg-strong">{(a.method ?? '').toUpperCase()} {a.path}</h3>
      {@render field('Request', asList(a.req).join(', '))}
      {@render field('Response', asList(a.res).join(', '))}
      {@render note(a.note)}
      {@render chips('Dùng ở', a.usedBy ?? [])}
      {#each a.errors ?? [] as e, i (i)}
        <div class="rounded-[8px] border border-line px-2 py-1 text-[11px]">
          <span class="font-mono font-semibold text-danger">{e.errorCode ?? e.code}</span> {e.meaning}
          {#if e.handledBy}<button type="button" class="ml-1 font-mono text-lavender hover:underline" onclick={() => go(e.handledBy ?? '')}>→ {e.handledBy}</button>{/if}
        </div>
      {/each}
      {@render codeRefs(a.code)}
    {:else if entry.kind === 'state'}
      {@const s = entry.item as BizState}
      <h3 class="text-[13px] font-semibold text-fg-strong">{s.name ?? s.id}</h3>
      {@render field('Màn hình', s.screen)}
      {@render field('Loại', s.kind)}
      {@render codeRefs(s.code)}
      {#each flow.transitions.filter((t) => t.from === s.id || t.to === s.id) as t, i (i)}
        <button
          type="button"
          class="rounded-[8px] border border-line px-2 py-1 text-left text-[11px] hover:border-accent/55"
          onclick={() => go(t.from === s.id ? t.to : t.from)}
        >
          <span class="font-mono text-lavender">{t.from} → {t.to}</span>
          <div class="text-fg">{t.trigger}{t.guard ? ` [${t.guard}]` : ''}</div>
          {#if t.code}<div class="truncate font-mono text-[10px] text-muted">{codeList(t.code).join(', ')}</div>{/if}
        </button>
      {/each}
    {:else if entry.kind === 'message'}
      {@const m = entry.item as BizMessage}
      {@render field('Text TLNV', m.tlnv)}
      {@render field('Text trong code', m.code)}
      {@render field('i18n key', m.i18nKey)}
      {@render chips('Dùng ở', m.usedBy ?? [])}
    {:else if entry.kind === 'gap'}
      {@const g = entry.item as BizGap}
      <h3 class="text-[13px] font-semibold text-fg-strong">{g.title}</h3>
      {@render field('Ghi chú', g.note)}
      {@render chips('Tham chiếu', g.ref ? [g.ref] : [])}
    {/if}

    {#if selected && currentStatus !== undefined}
      <div class="mt-1 flex flex-col gap-1 border-t border-line pt-2">
        <span class="text-[10.5px] font-semibold text-subtle">Đánh dấu trạng thái (lưu vào bizflow.json)</span>
        <div class="flex flex-wrap gap-1">
          {#each STATUS_ORDER as st (st)}
            <button
              type="button"
              onclick={() => onstatuschange(selected, st)}
              class="rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors {statusOf(currentStatus) === st
                ? 'border-accent bg-accent-soft text-fg-strong'
                : 'border-line text-muted hover:text-fg-strong'}"
            >
              {STATUS_META[st].label}
            </button>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</aside>
