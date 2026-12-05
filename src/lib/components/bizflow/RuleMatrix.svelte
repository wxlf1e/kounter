<script lang="ts">
  import { Search } from '@lucide/svelte';
  import { asList, STATUS_META, STATUS_ORDER, statusOf, type BizFlow, type BizSelection } from '../../bizflow';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    flow: BizFlow;
    selected: BizSelection | null;
    onselect: (sel: BizSelection) => void;
  }

  let { flow, selected, onselect }: Props = $props();

  let q = $state('');
  let owner = $state<'all' | 'FE' | 'BE' | 'BOTH' | 'none'>('all');
  let status = $state<'all' | 'todo' | (typeof STATUS_ORDER)[number]>('all');
  let type = $state('all');

  const types = $derived([...new Set(flow.rules.map((r) => r.type || 'business'))].sort());

  const rows = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    return flow.rules.filter((r) => {
      const st = statusOf(r.impl?.status);
      if (owner === 'none' && r.owner) return false;
      if (owner !== 'all' && owner !== 'none' && r.owner !== owner) return false;
      if (status === 'todo' && !['MISSING', 'PARTIAL', 'DEVIATION', 'UNKNOWN'].includes(st)) return false;
      if (status !== 'all' && status !== 'todo' && st !== status) return false;
      if (type !== 'all' && (r.type || 'business') !== type) return false;
      if (needle && !`${r.id} ${r.title ?? ''} ${r.statement} ${r.impl?.note ?? ''}`.toLowerCase().includes(needle)) return false;
      return true;
    });
  });

  const selectCls = 'h-7 rounded-[8px] border border-line bg-surface-2/80 px-2 text-[11px] text-fg outline-none focus:border-accent/60';
</script>

<div class="flex h-full min-h-0 flex-col gap-2">
  <div class="flex flex-wrap items-center gap-1.5">
    <label class="flex h-7 min-w-[200px] flex-1 items-center gap-1.5 rounded-[8px] border border-line bg-surface-2/80 px-2">
      <Search size={12} class="text-subtle" />
      <input bind:value={q} placeholder="Tìm rule, công thức, ghi chú…" class="w-full bg-transparent text-[11.5px] text-fg outline-none" />
    </label>
    <select bind:value={owner} class={selectCls} aria-label="Lọc owner">
      <option value="all">Owner: tất cả</option>
      <option value="FE">FE</option>
      <option value="BE">BE</option>
      <option value="BOTH">FE + BE</option>
      <option value="none">Chưa xác định</option>
    </select>
    <select bind:value={status} class={selectCls} aria-label="Lọc trạng thái">
      <option value="all">Trạng thái: tất cả</option>
      <option value="todo">Cần xử lý (chưa xong)</option>
      {#each STATUS_ORDER as s (s)}
        <option value={s}>{STATUS_META[s].label}</option>
      {/each}
    </select>
    <select bind:value={type} class={selectCls} aria-label="Lọc loại rule">
      <option value="all">Loại: tất cả</option>
      {#each types as t (t)}
        <option value={t}>{t}</option>
      {/each}
    </select>
    <span class="text-[11px] text-subtle tabular-nums">{rows.length}/{flow.rules.length} rule</span>
  </div>

  <div class="clay-well min-h-0 flex-1 overflow-auto rounded-[14px]">
    <table class="w-full border-collapse text-[11.5px]">
      <thead class="sticky top-0 z-10 bg-surface/95 text-left text-[10.5px] text-subtle backdrop-blur">
        <tr>
          <th class="px-2.5 py-2 font-semibold">ID</th>
          <th class="px-2 py-2 font-semibold">Loại</th>
          <th class="px-2 py-2 font-semibold">Nội dung</th>
          <th class="px-2 py-2 font-semibold">Owner</th>
          <th class="px-2 py-2 font-semibold">Trạng thái</th>
          <th class="px-2 py-2 font-semibold">Code</th>
        </tr>
      </thead>
      <tbody>
        {#each rows as r (r.id)}
          <tr
            class="cursor-pointer border-t border-line/70 align-top transition-colors hover:bg-surface-2/50 {selected?.id === r.id ? 'bg-accent-soft' : ''}"
            onclick={() => onselect({ kind: 'rule', id: r.id })}
          >
            <td class="px-2.5 py-1.5 font-mono text-[10.5px] font-semibold whitespace-nowrap text-lavender">
              {r.id}
              <div class="font-sans text-[9.5px] font-normal text-subtle">{(r.uc ?? []).join(', ')}</div>
            </td>
            <td class="px-2 py-1.5 whitespace-nowrap text-muted">{r.type || 'business'}</td>
            <td class="px-2 py-1.5">
              {#if r.title}<div class="text-[11px] font-semibold text-fg-strong">{r.title}</div>{/if}
              <div class="line-clamp-3 text-fg">{r.statement}</div>
              {#if r.impl?.note}<div class="mt-0.5 line-clamp-2 text-[10.5px] text-warning">↳ {r.impl.note}</div>{/if}
            </td>
            <td class="px-2 py-1.5 whitespace-nowrap">
              {#if r.owner}
                <span class="rounded-full border border-line px-1.5 py-px text-[10px] font-semibold text-fg-strong">{r.owner}</span>
              {:else}
                <span class="text-subtle">—</span>
              {/if}
            </td>
            <td class="px-2 py-1.5"><StatusPill status={r.impl?.status} /></td>
            <td class="max-w-[220px] px-2 py-1.5 font-mono text-[10px] text-muted">
              {#each asList(r.impl?.code as string[] | string | null | undefined).slice(0, 2) as c (c)}
                <div class="truncate" title={c}>{c}</div>
              {/each}
            </td>
          </tr>
        {:else}
          <tr><td colspan="6" class="px-3 py-6 text-center text-muted">Không có rule phù hợp bộ lọc.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>
