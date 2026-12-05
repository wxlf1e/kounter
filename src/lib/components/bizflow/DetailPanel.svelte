<script lang="ts">
  import { ArrowDownRight, ArrowUpLeft, Code2, Copy, Eye, EyeOff, ExternalLink, Route as RouteIcon, X } from '@lucide/svelte';
  import { api } from '../../api';
  import {
    asList,
    countReach,
    indexFlow,
    STATUS_META,
    STATUS_ORDER,
    statusOf,
    truncate,
    type BizApi,
    type BizBranch,
    type BizFlow,
    type BizGap,
    type BizGraphScene,
    type BizMessage,
    type BizReachResult,
    type BizRule,
    type BizSelection,
    type BizSelectionKind,
    type BizSnippetResponse,
    type BizState,
    type BizStatus,
    type BizStep,
    type BizUseCase,
    type CodeRefs,
  } from '../../bizflow';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    taskId: string;
    flow: BizFlow;
    activeScene: BizGraphScene | null;
    selected: BizSelection | null;
    reach: BizReachResult | null;
    onselect: (sel: BizSelection) => void;
    onclose: () => void;
    onopencode: (ref: string) => void;
    oncopy: (text: string) => void;
    onstatuschange: (sel: BizSelection, status: BizStatus) => void;
    onreach: (originId: string, dir: 'upstream' | 'downstream') => void;
    onroutefrom: (originId: string) => void;
    onhoveredge: (edgeId: string | null) => void;
  }

  let {
    taskId,
    flow,
    activeScene,
    selected,
    reach,
    onselect,
    onclose,
    onopencode,
    oncopy,
    onstatuschange,
    onreach,
    onroutefrom,
    onhoveredge,
  }: Props = $props();

  const index = $derived(indexFlow(flow));
  const entry = $derived(selected ? index.get(selected.id) : undefined);
  const actorName = $derived(new Map(flow.actors.map((a) => [a.id, a.name])));
  const commitPin = $derived(
    flow.feature.repo?.branch ? `${flow.feature.repo.branch}${flow.feature.repo.commit ? '@' + flow.feature.repo.commit : ''}` : '',
  );

  // Graph context for Archify Semantic Passport (Reachability + Outgoing/Incoming relationships)
  const inScene = $derived(!!selected && !!activeScene && activeScene.nodes.some((n) => n.id === selected.id));
  const reachCounts = $derived(inScene && activeScene && selected ? countReach(activeScene, selected.id) : null);
  const outgoingEdges = $derived(inScene && activeScene && selected ? activeScene.edges.filter((e) => e.from === selected.id) : []);
  const incomingEdges = $derived(inScene && activeScene && selected ? activeScene.edges.filter((e) => e.to === selected.id) : []);
  const sceneNodeTitle = $derived(new Map((activeScene?.nodes ?? []).map((n) => [n.id, n.label])));

  // Inline verified code snippet viewer state (Archify Source Evidence card)
  let openSnippetRef = $state<string | null>(null);
  let snippetLoading = $state(false);
  let snippetError = $state('');
  let snippetData = $state<BizSnippetResponse | null>(null);

  $effect(() => {
    void selected?.id;
    openSnippetRef = null;
    snippetData = null;
    snippetError = '';
  });

  async function toggleSnippet(ref: string): Promise<void> {
    if (openSnippetRef === ref) {
      openSnippetRef = null;
      snippetData = null;
      snippetError = '';
      return;
    }
    openSnippetRef = ref;
    snippetLoading = true;
    snippetError = '';
    snippetData = null;
    try {
      snippetData = await api<BizSnippetResponse>(`/api/tasks/${taskId}/bizflow-snippet`, {
        method: 'POST',
        body: { ref, featureRoot: flow.feature.repo?.root ?? '' },
      });
    } catch (err) {
      snippetError = err instanceof Error ? err.message : String(err);
    } finally {
      snippetLoading = false;
    }
  }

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

  const currentCodeRefs = $derived.by<string[]>(() => {
    if (!entry) return [];
    if (entry.kind === 'rule') return codeList((entry.item as BizRule).impl?.code);
    return codeList((entry.item as { code?: CodeRefs }).code);
  });
</script>

{#snippet codeRefs(c: CodeRefs)}
  {@const list = codeList(c)}
  {#if list.length > 0}
    <div class="flex flex-col gap-1.5">
      <div class="flex items-center justify-between gap-1">
        <span class="text-[10.5px] font-semibold text-subtle">Bằng chứng Code (SRC {list.length})</span>
        {#if commitPin}
          <span class="truncate font-mono text-[9.5px] text-success" title={`Ghim theo ${commitPin}`}>{commitPin}</span>
        {/if}
      </div>
      {#each list as r (r)}
        <div class="overflow-hidden rounded-[9px] border border-line bg-surface-2/60">
          <div class="flex items-center gap-1 px-2 py-1">
            <Code2 size={11} class="shrink-0 text-success" />
            <span class="min-w-0 flex-1 truncate font-mono text-[10.5px] text-fg" title={r}>{r}</span>
            <button
              type="button"
              class="rounded p-0.5 text-muted hover:bg-surface hover:text-fg-strong"
              title={openSnippetRef === r ? 'Ẩn xem nhanh code' : 'Xem nhanh đoạn code tại đây'}
              onclick={() => void toggleSnippet(r)}
            >
              {#if openSnippetRef === r}<EyeOff size={11} />{:else}<Eye size={11} />{/if}
            </button>
            <button
              type="button"
              class="rounded p-0.5 text-muted hover:bg-surface hover:text-fg-strong"
              title="Mở dòng này trong editor"
              onclick={() => onopencode(r)}
            >
              <ExternalLink size={11} />
            </button>
            <button
              type="button"
              class="rounded p-0.5 text-muted hover:bg-surface hover:text-fg-strong"
              title="Copy đường dẫn"
              onclick={() => oncopy(r)}
            >
              <Copy size={11} />
            </button>
          </div>
          {#if openSnippetRef === r}
            <div class="border-t border-line bg-canvas/85 p-1.5 font-mono text-[10px]">
              {#if snippetLoading}
                <div class="px-1 py-2 text-subtle">Đang đọc đoạn mã nguồn…</div>
              {:else if snippetError}
                <div class="px-1 py-1 text-danger">{snippetError}</div>
              {:else if snippetData}
                <div class="max-h-[210px] overflow-auto">
                  {#each snippetData.lines as ln (ln.no)}
                    {@const hl = ln.no >= snippetData.highlightStart && ln.no <= snippetData.highlightEnd}
                    <div class="flex gap-2 whitespace-pre px-1 leading-[1.45] {hl ? 'bg-success-soft/60 text-fg-strong' : 'text-muted'}">
                      <span class="w-7 shrink-0 text-right select-none {hl ? 'font-bold text-success' : 'text-subtle'}">{ln.no}</span>
                      <span data-selectable>{ln.text}</span>
                    </div>
                  {/each}
                  {#if snippetData.truncated}
                    <div class="px-1 pt-1 text-[9.5px] text-subtle">… rút gọn (bấm biểu tượng mở editor để xem đủ)</div>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}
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
  <!-- Semantic Passport Header -->
  <div class="flex shrink-0 items-center gap-1.5 border-b border-line px-3 py-2">
    <span class="font-mono text-[11px] font-bold text-lavender">{selected?.id ?? 'Semantic Passport'}</span>
    {#if currentCodeRefs.length > 0}
      <span class="rounded-full border border-success/40 bg-success-soft px-1.5 py-px font-mono text-[9.5px] font-bold text-success">
        SRC {currentCodeRefs.length}
      </span>
    {/if}
    {#if currentStatus !== undefined}<StatusPill status={currentStatus} />{/if}
    {#if selected}
      <button type="button" class="ml-auto text-muted hover:text-fg-strong" aria-label="Đóng" onclick={onclose}><X size={14} /></button>
    {/if}
  </div>

  <div class="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto px-3 py-2.5">
    {#if !entry || !selected}
      <div class="flex flex-col gap-2 text-[11.5px] text-muted">
        <p class="leading-relaxed">
          Bấm vào bất kỳ node, bước, nhánh rẽ, rule hoặc gap nào để mở <b>Semantic Passport</b>:
        </p>
        <ul class="flex flex-col gap-1 text-[11px] text-subtle">
          <li>• Truy vết <b>← Upstream</b> / <b>Downstream →</b> trên sơ đồ</li>
          <li>• Xem trực tiếp <b>đoạn mã nguồn (`SRC n`)</b> &amp; mở nhanh trong editor</li>
          <li>• Đối chiếu đoạn TLNV gốc, API &amp; mã lỗi</li>
          <li>• Nhấn <kbd class="rounded border border-line px-1 font-mono text-[10px]">/</kbd> tìm nhanh, <kbd class="rounded border border-line px-1 font-mono text-[10px]">R</kbd> dò đường A → B, <kbd class="rounded border border-line px-1 font-mono text-[10px]">F</kbd> vừa khung</li>
        </ul>
      </div>
    {:else}
      <!-- Archify Authored Reachability & Route Probe Actions -->
      {#if inScene && reachCounts}
        {@const upActive = reach?.originId === selected.id && reach.direction === 'upstream'}
        {@const dnActive = reach?.originId === selected.id && reach.direction === 'downstream'}
        <div class="flex flex-wrap gap-1.5">
          <button
            type="button"
            disabled={reachCounts.upstream === 0}
            onclick={() => onreach(selected.id, 'upstream')}
            class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-semibold transition-colors disabled:opacity-35 {upActive
              ? 'border-[#a78bfa] bg-[#a78bfa]/20 text-[#c4b5fd]'
              : 'border-line bg-surface-2/60 text-fg hover:border-[#a78bfa]/60'}"
            title="Tô sáng toàn bộ luồng đi vào node này"
          >
            <ArrowUpLeft size={11} /> Upstream ({reachCounts.upstream})
          </button>
          <button
            type="button"
            disabled={reachCounts.downstream === 0}
            onclick={() => onreach(selected.id, 'downstream')}
            class="inline-flex items-center gap-1 rounded-[8px] border px-2 py-1 text-[10.5px] font-semibold transition-colors disabled:opacity-35 {dnActive
              ? 'border-[#34d399] bg-[#34d399]/20 text-[#6ee7b7]'
              : 'border-line bg-surface-2/60 text-fg hover:border-[#34d399]/60'}"
            title="Tô sáng toàn bộ luồng đi ra từ node này"
          >
            Downstream ({reachCounts.downstream}) <ArrowDownRight size={11} />
          </button>
          <button
            type="button"
            disabled={reachCounts.downstream === 0}
            onclick={() => onroutefrom(selected.id)}
            class="inline-flex items-center gap-1 rounded-[8px] border border-line bg-surface-2/60 px-2 py-1 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/60 hover:text-fg-strong disabled:opacity-35"
            title="Dò đường đi ngắn nhất từ node này đến node khác"
          >
            <RouteIcon size={11} /> Dò từ đây
          </button>
        </div>
      {/if}

      {#if entry.kind === 'uc'}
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
        <div class="flex flex-wrap gap-1.5 text-[10.5px]">
          {#if s.screen}<span class="rounded-full border border-line px-2 py-0.5 text-fg-strong">Màn {s.screen}</span>{/if}
          {#if s.kind}<span class="rounded-full border border-line px-2 py-0.5 font-mono text-muted">{s.kind}</span>{/if}
        </div>
        {@render codeRefs(s.code)}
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

      <!-- Grouped Outgoing / Incoming Relationships (Archify Passport: hover previews edge!) -->
      {#if outgoingEdges.length > 0 || incomingEdges.length > 0}
        <div class="flex flex-col gap-1.5 border-t border-line pt-2">
          {#if outgoingEdges.length > 0}
            <span class="text-[10.5px] font-semibold text-subtle">Đi ra ({outgoingEdges.length})</span>
            {#each outgoingEdges as e (e.id)}
              <button
                type="button"
                onclick={() => go(e.to)}
                onmouseenter={() => onhoveredge(e.id)}
                onmouseleave={() => onhoveredge(null)}
                class="rounded-[8px] border border-line bg-surface-2/40 px-2 py-1 text-left text-[11px] transition-colors hover:border-accent/60"
              >
                <div class="flex items-center gap-1">
                  <span class="font-mono text-[10px] font-semibold text-success">→ {e.to}</span>
                  <span class="truncate text-fg-strong">{truncate(sceneNodeTitle.get(e.to) ?? '', 34)}</span>
                </div>
                {#if e.label}<div class="truncate text-[10px] text-muted">{e.label}</div>{/if}
                {#if e.guard}<div class="truncate font-mono text-[9.5px] text-subtle">[{e.guard}]</div>{/if}
              </button>
            {/each}
          {/if}
          {#if incomingEdges.length > 0}
            <span class="text-[10.5px] font-semibold text-subtle">Đi vào ({incomingEdges.length})</span>
            {#each incomingEdges as e (e.id)}
              <button
                type="button"
                onclick={() => go(e.from)}
                onmouseenter={() => onhoveredge(e.id)}
                onmouseleave={() => onhoveredge(null)}
                class="rounded-[8px] border border-line bg-surface-2/40 px-2 py-1 text-left text-[11px] transition-colors hover:border-[#a78bfa]/70"
              >
                <div class="flex items-center gap-1">
                  <span class="font-mono text-[10px] font-semibold text-[#c4b5fd]">← {e.from}</span>
                  <span class="truncate text-fg-strong">{truncate(sceneNodeTitle.get(e.from) ?? '', 34)}</span>
                </div>
                {#if e.label}<div class="truncate text-[10px] text-muted">{e.label}</div>{/if}
              </button>
            {/each}
          {/if}
        </div>
      {/if}

      {#if currentStatus !== undefined}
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
    {/if}
  </div>
</aside>
