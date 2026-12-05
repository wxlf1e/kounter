<script lang="ts">
  import { deriveJourney, layoutGraph, STATUS_META, truncate, type BizFlow, type BizSelection } from '../../bizflow';

  interface Props {
    flow: BizFlow;
    selected: BizSelection | null;
    onselect: (sel: BizSelection) => void;
  }

  let { flow, selected, onselect }: Props = $props();

  const W = 196;
  const H = 66;
  const journey = $derived(deriveJourney(flow));
  const layout = $derived(layoutGraph(journey.nodes, journey.edges, { w: W, h: H, gapX: 84, gapY: 34, pad: 24 }));

  const KIND_COLOR: Record<string, string> = {
    normal: 'var(--accent)',
    loading: 'var(--warning)',
    external: 'var(--info)',
    terminal: 'var(--success)',
    uc: 'var(--accent)',
  };

  function nodeColor(kind: string, status?: string): string {
    if (status && status !== 'UNKNOWN') return STATUS_META[status as keyof typeof STATUS_META]?.color ?? 'var(--accent)';
    return KIND_COLOR[kind] ?? 'var(--accent)';
  }

  interface EdgeGeom {
    d: string;
    lx: number;
    ly: number;
    label: string;
    back: boolean;
    inferred: boolean;
  }

  const edgeGeoms = $derived.by<EdgeGeom[]>(() => {
    const list: EdgeGeom[] = [];
    journey.edges.forEach((e, i) => {
      const a = layout.pos.get(e.from);
      const b = layout.pos.get(e.to);
      if (!a || !b) return;
      const label = truncate([e.label, e.guard ? `[${e.guard}]` : ''].filter(Boolean).join(' '), 34);
      if (e.from === e.to) {
        const x = a.x + W / 2;
        const y = a.y;
        list.push({ d: `M ${x - 18} ${y} C ${x - 40} ${y - 46}, ${x + 40} ${y - 46}, ${x + 18} ${y}`, lx: x, ly: y - 40, label, back: true, inferred: !!e.inferred });
        return;
      }
      if (layout.back.has(i) || b.x <= a.x) {
        const x1 = a.x + W / 2;
        const x2 = b.x + W / 2;
        const y1 = a.y + H;
        const y2 = b.y + H;
        const dip = Math.max(y1, y2) + 38 + (Math.abs(x1 - x2) > W ? 14 : 0);
        list.push({ d: `M ${x1} ${y1} C ${x1} ${dip}, ${x2} ${dip}, ${x2} ${y2}`, lx: (x1 + x2) / 2, ly: dip - 8, label, back: true, inferred: !!e.inferred });
        return;
      }
      const x1 = a.x + W;
      const y1 = a.y + H / 2;
      const x2 = b.x;
      const y2 = b.y + H / 2;
      const mx = (x1 + x2) / 2;
      list.push({ d: `M ${x1} ${y1} C ${mx} ${y1}, ${mx} ${y2}, ${x2} ${y2}`, lx: mx, ly: (y1 + y2) / 2 - 7, label, back: false, inferred: !!e.inferred });
    });
    return list;
  });
</script>

<div class="flex h-full min-h-0 flex-col gap-2">
  {#if journey.inferred}
    <div class="rounded-[10px] border border-warning/35 bg-warning-soft px-3 py-1.5 text-[11px] text-warning">
      Chưa có máy trạng thái màn hình thực tế — đang hiển thị chuỗi UC theo thứ tự TLNV. Bấm <b>AI map code</b> để Kounter dựng luồng màn hình từ code.
    </div>
  {/if}
  {#if journey.nodes.length === 0}
    <div class="flex flex-1 items-center justify-center text-[12px] text-muted">Chưa có dữ liệu luồng.</div>
  {:else}
    <div class="clay-well min-h-0 flex-1 overflow-auto rounded-[14px]">
      <svg width={layout.width} height={layout.height} class="block" role="img" aria-label="Sơ đồ luồng màn hình">
        <defs>
          <marker id="bf-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--fg-muted)" />
          </marker>
        </defs>
        {#each edgeGeoms as g, i (i)}
          <path
            d={g.d}
            fill="none"
            stroke={g.back ? 'var(--orchid)' : 'var(--fg-muted)'}
            stroke-width="1.4"
            stroke-dasharray={g.inferred ? '5 4' : undefined}
            marker-end="url(#bf-arrow)"
            opacity="0.85"
          />
          {#if g.label}
            <g transform={`translate(${g.lx}, ${g.ly})`}>
              <rect x={-g.label.length * 2.9 - 6} y="-9" width={g.label.length * 5.8 + 12} height="16" rx="8" fill="var(--surface)" stroke="var(--line)" />
              <text text-anchor="middle" y="3" font-size="9.5" fill="var(--fg-muted)">{g.label}</text>
            </g>
          {/if}
        {/each}
        {#each journey.nodes as n (n.id)}
          {@const p = layout.pos.get(n.id)}
          {#if p}
            {@const color = nodeColor(n.kind, n.status)}
            {@const isSel = selected?.id === n.id}
            <g
              transform={`translate(${p.x}, ${p.y})`}
              class="cursor-pointer"
              role="button"
              tabindex="0"
              onclick={() => onselect({ kind: n.selectKind, id: n.id })}
              onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && onselect({ kind: n.selectKind, id: n.id })}
            >
              <rect
                width={W}
                height={H}
                rx="14"
                fill="var(--surface)"
                stroke={isSel ? 'var(--accent)' : `color-mix(in srgb, ${color} 55%, var(--line))`}
                stroke-width={isSel ? 2.4 : 1.3}
              />
              <rect width="5" height={H - 20} x="9" y="10" rx="2.5" fill={color} />
              <text x="22" y="22" font-size="10" font-weight="600" fill={color}>{truncate(n.sub || n.kind, 28)}</text>
              <text x="22" y="40" font-size="11.5" font-weight="600" fill="var(--fg-strong)">{truncate(n.label, 26)}</text>
              {#if n.label.length > 26}
                <text x="22" y="55" font-size="11" fill="var(--fg-muted)">{truncate(n.label.slice(25), 27)}</text>
              {/if}
              <title>{n.id} — {n.label}</title>
            </g>
          {/if}
        {/each}
      </svg>
    </div>
  {/if}
</div>
