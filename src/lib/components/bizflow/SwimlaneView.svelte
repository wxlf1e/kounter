<script lang="ts">
  import { STATUS_META, statusOf, truncate, type BizBranch, type BizFlow, type BizSelection, type BizStep } from '../../bizflow';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    flow: BizFlow;
    ucId: string;
    selected: BizSelection | null;
    onselect: (sel: BizSelection) => void;
    onucchange: (id: string) => void;
  }

  let { flow, ucId, selected, onselect, onucchange }: Props = $props();

  const uc = $derived(flow.useCases.find((u) => u.id === ucId) ?? flow.useCases[0]);

  const lanes = $derived.by(() => {
    if (!uc) return [];
    const used = new Set<string>();
    for (const s of uc.steps) {
      if (s.lane) used.add(s.lane);
      if (s.to) used.add(s.to);
      for (const v of s.via ?? []) used.add(v);
    }
    const known = flow.actors.filter((a) => used.has(a.id));
    const unknown = [...used].filter((id) => !flow.actors.some((a) => a.id === id)).map((id) => ({ id, name: id, kind: 'backend' }));
    const all = [...known, ...unknown];
    return all.length > 0 ? all : [{ id: 'fe', name: 'Web OA (FE)', kind: 'frontend' }];
  });
  const laneIndex = $derived(new Map(lanes.map((l, i) => [l.id, i])));

  const branchesByStep = $derived.by(() => {
    const map = new Map<string, BizBranch[]>();
    const loose: BizBranch[] = [];
    if (!uc) return { map, loose };
    const stepNos = new Set(uc.steps.map((s) => String(s.n ?? '')));
    for (const b of [...uc.exceptions, ...uc.alternates]) {
      const at = b.at ? String(b.at) : '';
      if (at && stepNos.has(at)) map.set(at, [...(map.get(at) ?? []), b]);
      else loose.push(b);
    }
    return { map, loose };
  });

  function laneOf(s: BizStep): number {
    return laneIndex.get(s.lane ?? '') ?? 0;
  }

  function arrow(s: BizStep): { start: number; span: number; toRight: boolean } | null {
    if (!s.to || s.to === s.lane) return null;
    const a = laneOf(s);
    const b = laneIndex.get(s.to);
    if (b === undefined) return null;
    return { start: Math.min(a, b), span: Math.abs(a - b) + 1, toRight: b > a };
  }

  const KIND_ICON: Record<string, string> = { human: '👤', frontend: '🖥', backend: '⚙', external: '🌐' };
</script>

<div class="grid h-full min-h-0 grid-cols-[220px_minmax(0,1fr)] gap-2.5">
  <!-- UC list -->
  <div class="clay-well flex min-h-0 flex-col gap-1 overflow-y-auto rounded-[14px] p-1.5">
    {#each flow.useCases as u (u.id)}
      {@const st = statusOf(u.status)}
      <button
        type="button"
        onclick={() => onucchange(u.id)}
        class="flex flex-col gap-0.5 rounded-[10px] border px-2.5 py-1.5 text-left transition-colors {u.id === uc?.id
          ? 'border-accent/55 bg-accent-soft'
          : 'border-transparent hover:border-line hover:bg-surface-2/60'}"
      >
        <span class="flex items-center gap-1.5">
          <span class="font-mono text-[10px] font-semibold text-lavender">{u.id}</span>
          <span class="size-1.5 rounded-full" style={`background:${STATUS_META[st].color}`} title={STATUS_META[st].label}></span>
          <span class="ml-auto text-[9.5px] text-subtle tabular-nums">{u.steps.length}b · {u.exceptions.length + u.alternates.length}n</span>
        </span>
        <span class="line-clamp-2 text-[11.5px] leading-snug text-fg-strong">{u.name}</span>
      </button>
    {/each}
  </div>

  <!-- Swimlane -->
  {#if uc}
    <div class="flex min-h-0 flex-col gap-2 overflow-hidden">
      <div class="flex flex-wrap items-center gap-2 px-0.5">
        <button type="button" class="text-left" onclick={() => onselect({ kind: 'uc', id: uc.id })}>
          <span class="font-mono text-[11px] font-semibold text-lavender">{uc.id}</span>
          <span class="ml-1 text-[13.5px] font-semibold text-fg-strong hover:underline">{uc.name}</span>
        </button>
        <StatusPill status={uc.status} />
        {#if uc.trigger}
          <span class="truncate text-[11px] text-muted" title={uc.trigger}>⚡ {truncate(uc.trigger, 110)}</span>
        {/if}
      </div>

      <div class="clay-well relative min-h-0 flex-1 overflow-auto rounded-[14px]">
        <div class="relative" style={`min-width: ${lanes.length * 170}px`}>
          <!-- lane guides -->
          <div class="pointer-events-none absolute inset-0 grid" style={`grid-template-columns: repeat(${lanes.length}, minmax(170px, 1fr))`}>
            {#each lanes as l, i (l.id)}
              <div class={i % 2 === 0 ? 'bg-surface-2/25' : ''} style="border-right: 1px dashed var(--line)"></div>
            {/each}
          </div>

          <!-- header -->
          <div
            class="sticky top-0 z-20 grid border-b border-line bg-surface/95 backdrop-blur"
            style={`grid-template-columns: repeat(${lanes.length}, minmax(170px, 1fr))`}
          >
            {#each lanes as l (l.id)}
              <div class="flex items-center justify-center gap-1.5 px-2 py-2 text-[11.5px] font-semibold text-fg-strong">
                <span aria-hidden="true">{KIND_ICON[l.kind ?? 'backend'] ?? '⚙'}</span>
                <span class="truncate" title={l.name}>{l.name}</span>
              </div>
            {/each}
          </div>

          <!-- rows -->
          <div class="relative z-10 flex flex-col gap-1 py-2">
            {#each uc.steps as s (s.id)}
              {@const a = arrow(s)}
              {@const st = statusOf(s.status)}
              {@const branches = branchesByStep.map.get(String(s.n ?? '')) ?? []}
              <div class="relative grid items-center" style={`grid-template-columns: repeat(${lanes.length}, minmax(170px, 1fr)); min-height: 62px`}>
                {#if a}
                  <div class="pointer-events-none relative h-full" style={`grid-row: 1; grid-column: ${a.start + 1} / span ${a.span}`}>
                    <div
                      class="absolute top-1/2 h-0 border-t-[1.5px]"
                      style={`left: calc(100% / ${a.span * 2}); right: calc(100% / ${a.span * 2}); border-color: ${STATUS_META[st].color === 'var(--fg-subtle)' ? 'var(--fg-muted)' : STATUS_META[st].color}`}
                    ></div>
                    <div
                      class="absolute top-1/2 size-0 -translate-y-1/2 border-y-[5px] border-y-transparent"
                      style={a.toRight
                        ? `right: calc(100% / ${a.span * 2}); border-left: 8px solid var(--fg-muted)`
                        : `left: calc(100% / ${a.span * 2}); border-right: 8px solid var(--fg-muted)`}
                    ></div>
                  </div>
                {/if}
                <div class="relative z-10 flex justify-center px-2" style={`grid-row: 1; grid-column: ${laneOf(s) + 1}`}>
                  <button
                    type="button"
                    onclick={() => onselect({ kind: 'step', id: s.id })}
                    class="w-full max-w-[230px] rounded-[11px] border bg-surface px-2.5 py-1.5 text-left shadow-xs transition-colors hover:border-accent/60 {selected?.id === s.id
                      ? 'border-accent ring-2 ring-accent/30'
                      : 'border-line'}"
                    style={`border-left: 4px solid ${STATUS_META[st].color}`}
                    title={s.detail || s.action}
                  >
                    <span class="flex items-center gap-1.5">
                      <span class="font-mono text-[10px] font-bold text-lavender">{s.n ?? ''}</span>
                      {#if (s.rules ?? []).length > 0}
                        <span class="rounded-full bg-orchid-soft px-1.5 text-[9px] font-semibold text-orchid">{(s.rules ?? []).join(' ')}</span>
                      {/if}
                      {#if s.code}
                        <span class="ml-auto text-[9px] text-success" title="Đã map code">{'</>'}</span>
                      {/if}
                    </span>
                    <span class="line-clamp-2 text-[11.5px] leading-snug text-fg-strong">{s.action}</span>
                  </button>
                </div>
              </div>
              {#if branches.length > 0}
                <div class="grid" style={`grid-template-columns: repeat(${lanes.length}, minmax(170px, 1fr))`}>
                  <div class="flex flex-wrap justify-center gap-1 px-2 pb-1" style={`grid-column: ${laneOf(s) + 1}`}>
                    {#each branches as b (b.id)}
                      {@const isExc = b.id.includes('.E')}
                      <button
                        type="button"
                        onclick={() => onselect({ kind: 'branch', id: b.id })}
                        class="max-w-[230px] rounded-[8px] border px-2 py-0.5 text-left text-[10.5px] transition-colors {isExc
                          ? 'border-danger/35 bg-danger-soft text-danger'
                          : 'border-warning/35 bg-warning-soft text-warning'} {selected?.id === b.id ? 'ring-2 ring-accent/40' : ''}"
                        title={b.detail || b.when}
                      >
                        <b>{b.label}</b> · {truncate(b.when, 60)}
                      </button>
                    {/each}
                  </div>
                </div>
              {/if}
            {/each}
          </div>
        </div>
      </div>

      {#if branchesByStep.loose.length > 0}
        <div class="flex max-h-[30%] flex-col gap-1 overflow-y-auto">
          <span class="text-[11px] font-semibold text-subtle">Nhánh chung (không gắn bước cụ thể)</span>
          <div class="flex flex-wrap gap-1">
            {#each branchesByStep.loose as b (b.id)}
              {@const isExc = b.id.includes('.E')}
              <button
                type="button"
                onclick={() => onselect({ kind: 'branch', id: b.id })}
                class="max-w-[360px] rounded-[8px] border px-2 py-0.5 text-left text-[10.5px] {isExc
                  ? 'border-danger/35 bg-danger-soft text-danger'
                  : 'border-warning/35 bg-warning-soft text-warning'}"
              >
                <b>{b.label}</b> · {truncate(b.when, 80)}
              </button>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  {:else}
    <div class="flex items-center justify-center text-[12px] text-muted">Chưa có use case.</div>
  {/if}
</div>
