<script lang="ts">
  import { List, Search, Workflow } from '@lucide/svelte';
  import {
    asList,
    buildGuidedStories,
    compileWorkflowScene,
    STATUS_META,
    statusOf,
    truncate,
    type BizFlow,
    type BizGraphScene,
    type BizPreset,
    type BizReachResult,
    type BizRouteResult,
    type BizSelection,
  } from '../../bizflow';
  import ArchifyCanvas from './ArchifyCanvas.svelte';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    flow: BizFlow;
    ucId: string;
    preset: BizPreset;
    liveMotion: boolean;
    selected: BizSelection | null;
    reach: BizReachResult | null;
    hoveredEdgeId: string | null;
    routeMode: 'idle' | 'source' | 'target' | 'result';
    routeFrom: string | null;
    routeResult: BizRouteResult | null;
    onselect: (sel: BizSelection) => void;
    onclear: () => void;
    onucchange: (id: string) => void;
    onpreset: (p: BizPreset) => void;
    onlivemotion: (v: boolean) => void;
    onroutemode: (m: 'idle' | 'source' | 'target' | 'result') => void;
    onroutefrom: (id: string | null) => void;
    onrouteresult: (r: BizRouteResult | null) => void;
    onopenfinder: () => void;
    onscenechange?: (scene: BizGraphScene | null) => void;
  }

  let {
    flow,
    ucId,
    preset,
    liveMotion,
    selected,
    reach,
    hoveredEdgeId,
    routeMode,
    routeFrom,
    routeResult,
    onselect,
    onclear,
    onucchange,
    onpreset,
    onlivemotion,
    onroutemode,
    onroutefrom,
    onrouteresult,
    onopenfinder,
    onscenechange,
  }: Props = $props();

  let ucFilter = $state('');
  let displayMode = $state<'canvas' | 'list'>('canvas');

  const filteredUcs = $derived.by(() => {
    const q = ucFilter.trim().toLowerCase();
    if (!q) return flow.useCases;
    return flow.useCases.filter((u) => `${u.id} ${u.name} ${u.trigger ?? ''}`.toLowerCase().includes(q));
  });

  const uc = $derived(flow.useCases.find((u) => u.id === ucId) ?? flow.useCases[0] ?? null);
  const scene = $derived<BizGraphScene | null>(uc ? compileWorkflowScene(flow, uc) : null);
  const stories = $derived(scene && uc ? buildGuidedStories(flow, scene, uc) : []);

  $effect(() => {
    onscenechange?.(scene);
  });

  const actorName = $derived(new Map(flow.actors.map((a) => [a.id, a.name])));
</script>

<div class="grid h-full min-h-0 grid-cols-[224px_minmax(0,1fr)] gap-2.5">
  <!-- Searchable UC list -->
  <div class="clay-well flex min-h-0 flex-col gap-1.5 rounded-[14px] p-1.5">
    <label class="flex h-7 shrink-0 items-center gap-1.5 rounded-[8px] border border-line bg-surface/75 px-2">
      <Search size={11} class="text-subtle" />
      <input bind:value={ucFilter} placeholder="Lọc UC…" class="w-full bg-transparent text-[11px] text-fg outline-none" />
    </label>
    <div class="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto">
      {#each filteredUcs as u (u.id)}
        {@const st = statusOf(u.status)}
        {@const gapN = flow.gaps.filter((g) => g.ref === u.id || (g.ref && g.ref.startsWith(`${u.id}.`))).length}
        <button
          type="button"
          onclick={() => onucchange(u.id)}
          class="flex flex-col gap-0.5 rounded-[10px] border px-2.5 py-1.5 text-left transition-colors {u.id === uc?.id
            ? 'border-accent/55 bg-accent-soft'
            : 'border-transparent hover:border-line hover:bg-surface-2/60'}"
        >
          <span class="flex items-center gap-1.5">
            <span class="font-mono text-[10px] font-bold text-lavender">{u.id}</span>
            <span class="size-1.5 rounded-full" style={`background:${STATUS_META[st].color}`} title={STATUS_META[st].label}></span>
            {#if gapN > 0}
              <span class="rounded-full bg-danger-soft px-1 font-mono text-[9px] font-bold text-danger">!{gapN}</span>
            {/if}
            <span class="ml-auto text-[9.5px] text-subtle tabular-nums">{u.steps.length}b · {u.exceptions.length + u.alternates.length}n</span>
          </span>
          <span class="line-clamp-2 text-[11.5px] leading-snug text-fg-strong">{u.name}</span>
        </button>
      {:else}
        <div class="px-2 py-4 text-center text-[11px] text-muted">Không có UC phù hợp.</div>
      {/each}
    </div>
  </div>

  <!-- Right area: UC Header + Archify Horizontal Swimlane Canvas (or Compact Step Table) -->
  {#if uc && scene}
    <div class="flex min-h-0 flex-col gap-2 overflow-hidden">
      <div class="flex shrink-0 flex-wrap items-center gap-2 px-0.5">
        <button type="button" class="min-w-0 text-left" onclick={() => onselect({ kind: 'uc', id: uc.id })}>
          <span class="font-mono text-[11px] font-bold text-lavender">{uc.id}</span>
          <span class="ml-1 text-[13.5px] font-semibold text-fg-strong hover:underline">{uc.name}</span>
        </button>
        <StatusPill status={uc.status} />
        {#if uc.trigger}
          <span class="hidden truncate text-[11px] text-muted min-[1360px]:inline" title={uc.trigger}>⚡ {truncate(uc.trigger, 84)}</span>
        {/if}
        <div class="ml-auto inline-flex rounded-[8px] border border-line bg-surface-2/80 p-0.5 text-[10.5px]">
          <button
            type="button"
            onclick={() => (displayMode = 'canvas')}
            class="inline-flex items-center gap-1 rounded-[6px] px-2 py-0.5 font-medium transition-colors {displayMode === 'canvas'
              ? 'bg-accent text-white'
              : 'text-muted hover:text-fg-strong'}"
          >
            <Workflow size={11} /> Sơ đồ Swimlane
          </button>
          <button
            type="button"
            onclick={() => (displayMode = 'list')}
            class="inline-flex items-center gap-1 rounded-[6px] px-2 py-0.5 font-medium transition-colors {displayMode === 'list'
              ? 'bg-accent text-white'
              : 'text-muted hover:text-fg-strong'}"
          >
            <List size={11} /> Bảng bước
          </button>
        </div>
      </div>

      {#if displayMode === 'canvas'}
        <div class="min-h-0 flex-1">
          <ArchifyCanvas
            {scene}
            {stories}
            {preset}
            {liveMotion}
            {selected}
            {reach}
            {hoveredEdgeId}
            {routeMode}
            {routeFrom}
            {routeResult}
            {onselect}
            {onclear}
            {onpreset}
            {onlivemotion}
            {onroutemode}
            {onroutefrom}
            {onrouteresult}
            {onopenfinder}
          />
        </div>
      {:else}
        <div class="clay-well min-h-0 flex-1 overflow-auto rounded-[14px]">
          <table class="w-full border-collapse text-[11.5px]">
            <thead class="sticky top-0 z-10 bg-surface/95 text-left text-[10.5px] text-subtle backdrop-blur">
              <tr>
                <th class="px-2.5 py-2">#</th>
                <th class="px-2 py-2">Tác nhân</th>
                <th class="px-2 py-2">Hành động &amp; nhánh rẽ</th>
                <th class="px-2 py-2">API / Rule</th>
                <th class="px-2 py-2">Trạng thái</th>
              </tr>
            </thead>
            <tbody>
              {#each uc.steps as s (s.id)}
                {@const branches = [...uc.exceptions, ...uc.alternates].filter((b) => String(b.at ?? '') === String(s.n ?? ''))}
                <tr
                  class="cursor-pointer border-t border-line/70 align-top hover:bg-surface-2/50 {selected?.id === s.id ? 'bg-accent-soft' : ''}"
                  onclick={() => onselect({ kind: 'step', id: s.id })}
                >
                  <td class="px-2.5 py-1.5 font-mono text-[10.5px] font-bold text-lavender">B{s.n}</td>
                  <td class="px-2 py-1.5 whitespace-nowrap text-muted">
                    {actorName.get(s.lane ?? '') ?? s.lane ?? '—'}
                    {#if s.to}<div class="text-[10px] text-subtle">→ {actorName.get(s.to) ?? s.to}</div>{/if}
                  </td>
                  <td class="px-2 py-1.5">
                    <div class="text-fg-strong">{s.action}</div>
                    {#if s.note}<div class="mt-0.5 text-[10.5px] text-warning">↳ {s.note}</div>{/if}
                    {#if branches.length > 0}
                      <div class="mt-1 flex flex-wrap gap-1">
                        {#each branches as b (b.id)}
                          <button
                            type="button"
                            onclick={(ev) => {
                              ev.stopPropagation();
                              onselect({ kind: 'branch', id: b.id });
                            }}
                            class="rounded-[6px] border px-1.5 py-0.5 text-left text-[10px] {b.id.includes('.E')
                              ? 'border-danger/35 bg-danger-soft text-danger'
                              : 'border-warning/35 bg-warning-soft text-warning'}"
                          >
                            <b>{b.label}</b>: {truncate(b.when, 50)}
                          </button>
                        {/each}
                      </div>
                    {/if}
                  </td>
                  <td class="px-2 py-1.5 font-mono text-[10px] text-muted">
                    {[...asList(s.api), ...(s.rules ?? [])].join(', ') || '—'}
                  </td>
                  <td class="px-2 py-1.5"><StatusPill status={s.status} /></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </div>
  {:else}
    <div class="flex items-center justify-center text-[12px] text-muted">Chưa có use case.</div>
  {/if}
</div>
