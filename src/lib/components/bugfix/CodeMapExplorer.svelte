<script lang="ts">
  import {
    AlertTriangle,
    ArrowLeft,
    ArrowRight,
    CheckCircle2,
    Crown,
    ExternalLink,
    FileCode2,
    FolderSearch,
    Layers,
    MessageSquare,
    Network,
    RefreshCw,
    Sparkles,
  } from '@lucide/svelte';
  import { formatSearchHitPromptForChat } from '../../codeGraphLayout';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type {
    CodeGraphSearchHit,
    FeatureGraphPayload,
    GraphEdge,
    GraphNode,
  } from '../../types';
  import { cx } from '../../utils';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';
  import ComponentInspectorCard from './ComponentInspectorCard.svelte';

  interface Props {
    taskId: string;
    graph: FeatureGraphPayload | null;
    searchQuery: string;
    searchHits: CodeGraphSearchHit[];
    searchTotal: number;
    searching: boolean;
    selectedHit: CodeGraphSearchHit | null;
    selectedNodeId: string | null;
    rebuilding?: boolean;
    onSelectHit: (hit: CodeGraphSearchHit) => void;
    onSelectNode: (nodeId: string) => void;
    onFocusNode: (nodeId: string) => void;
    onQuickSearch: (query: string) => void;
    onSwitchToCanvas: (focusNodeId?: string | null) => void;
    onRebuild: () => void;
  }

  let {
    taskId,
    graph,
    searchQuery,
    searchHits,
    searchTotal,
    searching,
    selectedHit,
    selectedNodeId,
    rebuilding = false,
    onSelectHit,
    onSelectNode,
    onFocusNode,
    onQuickSearch,
    onSwitchToCanvas,
    onRebuild,
  }: Props = $props();

  const GROUP_ORDER: { kind: string; title: string }[] = [
    { kind: 'component', title: 'Màn hình & Component' },
    { kind: 'store', title: 'Store dữ liệu' },
    { kind: 'service', title: 'Service & API' },
    { kind: 'route', title: 'Route' },
    { kind: 'model', title: 'Model / Type' },
    { kind: 'bug', title: 'Bug đang mở' },
  ];

  function hitKindBadge(kind: CodeGraphSearchHit['kind']): { label: string; cls: string } {
    if (kind === 'i18n') {
      return { label: 'Chữ UI · i18n', cls: 'border-success/50 bg-success-soft text-success' };
    }
    if (kind === 'text') {
      return { label: 'HTML / Code', cls: 'border-info/50 bg-info-soft text-info' };
    }
    if (kind === 'symbol') {
      return { label: 'Hàm / API', cls: 'border-warning/50 bg-warning-soft text-warning' };
    }
    return { label: 'Thành phần', cls: 'border-line-strong bg-surface-2 text-fg-strong' };
  }

  function nodeKindLabel(kind: string): string {
    if (kind === 'component') return 'Component';
    if (kind === 'store') return 'Store';
    if (kind === 'service') return 'Service / API';
    if (kind === 'route') return 'Route';
    if (kind === 'model') return 'Model';
    if (kind === 'i18n') return 'i18n';
    if (kind === 'bug') return 'Bug';
    return kind;
  }

  function edgeShortLabel(e: GraphEdge): string {
    if (e.symbol) return e.symbol;
    if (e.label && e.label !== 'import' && e.label !== 'inject') return e.label;
    return e.kind;
  }

  const hasQuery = $derived(searchQuery.trim().length > 0);

  const groupedNodes = $derived.by(() => {
    const all = graph?.nodes ?? [];
    const byKind = new Map<string, GraphNode[]>();
    for (const n of all) {
      if (n.kind === 'i18n') continue;
      const bucket = byKind.get(n.kind) ?? [];
      bucket.push(n);
      byKind.set(n.kind, bucket);
    }
    const result: { kind: string; title: string; items: GraphNode[] }[] = [];
    for (const grp of GROUP_ORDER) {
      const items = byKind.get(grp.kind) ?? [];
      if (items.length === 0) continue;
      items.sort((a, b) => {
        if (a.gitTouched !== b.gitTouched) return a.gitTouched ? -1 : 1;
        if (Boolean(b.isGodNode) !== Boolean(a.isGodNode)) return b.isGodNode ? 1 : -1;
        return a.label.localeCompare(b.label);
      });
      result.push({ kind: grp.kind, title: grp.title, items });
    }
    return result;
  });

  const quickHintChips = $derived.by(() => {
    const all = graph?.nodes ?? [];
    const picks: string[] = [];
    for (const n of all) {
      if (n.kind !== 'component' && n.kind !== 'store') continue;
      const clean = n.label.replace(/(Component|Store|Service|Modal|Dialog)$/, '').trim();
      if (clean.length >= 3 && !picks.includes(clean)) {
        picks.push(clean);
      }
      if (picks.length >= 4) break;
    }
    return picks;
  });

  const selectedNode = $derived.by(() => {
    if (!selectedNodeId || !graph) return null;
    return graph.nodes.find((n) => n.id === selectedNodeId) ?? null;
  });

  const neighbors = $derived.by(() => {
    const incoming: { edge: GraphEdge; node: GraphNode }[] = [];
    const outgoing: { edge: GraphEdge; node: GraphNode }[] = [];
    if (!selectedNode || !graph) return { incoming, outgoing };
    const nodeMap = new Map(graph.nodes.map((n) => [n.id, n]));
    for (const e of graph.edges) {
      if (e.to === selectedNode.id) {
        const src = nodeMap.get(e.from);
        if (src) incoming.push({ edge: e, node: src });
      } else if (e.from === selectedNode.id) {
        const dst = nodeMap.get(e.to);
        if (dst) outgoing.push({ edge: e, node: dst });
      }
    }
    return { incoming, outgoing };
  });

  const primaryFile = $derived.by(() => {
    if (selectedHit?.file) return selectedHit.file;
    return selectedNode?.relPath ?? '';
  });

  const primaryLine = $derived.by(() => {
    if (selectedHit && selectedHit.line > 0) return selectedHit.line;
    return undefined;
  });

  function askAiToFix(): void {
    if (selectedHit) {
      const shortLabel = selectedHit.title.length > 28 ? `${selectedHit.title.slice(0, 28)}…` : selectedHit.title;
      ui.sendToAgentChat({
        contextLabel: `Sửa · ${shortLabel}`,
        sourceTab: 'bugfix',
        mode: 'agent',
        directChat: true,
        prompt: formatSearchHitPromptForChat(selectedHit, graph),
      });
      toasts.success(`Đã gửi vị trí & ngữ cảnh ảnh hưởng sang ${ui.agentLabel} Chat.`);
      return;
    }
    if (!selectedNode) return;
    const lines: string[] = [
      `Mình đang xem thành phần **${selectedNode.label}** (${nodeKindLabel(selectedNode.kind)}) trong feature:`,
    ];
    if (selectedNode.relPath) lines.push(`- File chính: @${selectedNode.relPath}`);
    if (selectedNode.selector) lines.push(`- Selector: <${selectedNode.selector}>`);
    if (selectedNode.aiNote) lines.push(`- Tóm tắt AI: ${selectedNode.aiNote}`);
    else if (selectedNode.summary) lines.push(`- Mô tả: ${selectedNode.summary}`);
    if (neighbors.incoming.length > 0) {
      lines.push(
        `- Upstream (được gọi bởi): ${neighbors.incoming
          .slice(0, 6)
          .map((x) => `${x.node.label} (${x.edge.kind})`)
          .join(', ')}`,
      );
    }
    if (neighbors.outgoing.length > 0) {
      lines.push(
        `- Downstream (gọi tới): ${neighbors.outgoing
          .slice(0, 6)
          .map((x) => `${x.node.label} (${edgeShortLabel(x.edge)})`)
          .join(', ')}`,
      );
    }
    lines.push('', 'Hãy đọc file liên quan trên và chờ chỉ dẫn sửa đổi / phân tích lỗi.');
    ui.sendToAgentChat({
      contextLabel: `Code · ${selectedNode.label}`,
      sourceTab: 'bugfix',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
    toasts.success(`Đã gửi thành phần & luồng liên kết sang ${ui.agentLabel} Chat.`);
  }

  function sharedBadgeText(hit: CodeGraphSearchHit): string {
    if (hit.kind !== 'i18n') return '';
    if (hit.sharedCount > 1) return `Dùng chung ${hit.sharedCount} màn`;
    if (hit.sharedCount === 1) return 'Dùng ở 1 màn';
    return 'Chưa thấy trong feature';
  }

  function sharedBadgeCls(count: number): string {
    if (count > 1) return 'border-warning/55 bg-warning-soft text-warning';
    if (count === 1) return 'border-line bg-bg text-muted';
    return 'border-line/60 bg-bg text-muted/70';
  }

  function formatUsageLocation(file?: string, line?: number): string {
    if (!file) return '';
    const base = file.split('/').pop() || file;
    return line && line > 0 ? `${base}:L${line}` : base;
  }
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden @min-[820px]:flex-row">
  <!-- LEFT PANE: Instant Search Hits OR Grouped Feature Directory -->
  <section class="flex max-h-[46%] w-full shrink-0 flex-col border-b border-line bg-bg @min-[820px]:max-h-none @min-[820px]:w-[340px] @min-[1100px]:w-[385px] @min-[820px]:border-r @min-[820px]:border-b-0">
    <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line/70 px-3 py-2 text-[11px] text-muted">
      {#if hasQuery}
        <span>
          {#if searching}
            Đang tìm trong mã nguồn…
          {:else}
            Tìm thấy <strong class="text-fg-strong">{searchTotal}</strong> kết quả khớp
          {/if}
        </span>
      {:else}
        <span>
          Danh mục thành phần ({graph?.nodeCount ?? 0} · {graph?.i18nCount ?? 0} chữ i18n)
        </span>
      {/if}
      {#if graph?.buildMs}
        <span class="font-mono text-[10px] opacity-70">{graph.buildMs}ms</span>
      {/if}
    </div>

    <div class="min-h-0 flex-1 overflow-y-auto p-2">
      {#if !graph || (graph.nodes.length === 0 && graph.i18nCount === 0)}
        <div class="flex flex-col items-center justify-center gap-3 p-6 text-center">
          <Network size={24} class="text-muted/60" />
          <p class="text-[12px] text-muted">Chưa có dữ liệu bản đồ cho Feature này.</p>
          <Button size="xs" variant="primary" icon={RefreshCw} loading={rebuilding} onclick={onRebuild}>
            Quét mã nguồn ngay
          </Button>
        </div>
      {:else if hasQuery}
        {#if !searching && searchHits.length === 0}
          <div class="flex flex-col items-center gap-2 rounded-[6px] border border-dashed border-line p-5 text-center">
            <FolderSearch size={20} class="text-muted/70" />
            <p class="text-[12px] font-medium text-fg-strong">Không thấy “{searchQuery.trim()}”</p>
            <p class="text-[11px] leading-relaxed text-muted">
              Thử gõ từ khóa ngắn hơn (ví dụ <span class="font-mono text-fg">thanh toan</span>, <span class="font-mono text-fg">gia han</span>) hoặc bấm “Quét lại” nếu vừa sửa file mới.
            </p>
          </div>
        {:else}
          <div class="flex flex-col gap-1.5">
            {#each searchHits as hit (hit.id)}
              {@const badge = hitKindBadge(hit.kind)}
              {@const isSel = selectedHit?.id === hit.id}
              {@const shareTxt = sharedBadgeText(hit)}
              <div
                class={cx(
                  'cv-auto group flex flex-col gap-1 rounded-[6px] border p-2.5 transition-colors',
                  isSel
                    ? 'border-fg-strong bg-surface-2'
                    : 'border-line bg-surface hover:border-line-strong hover:bg-surface-2/70',
                )}
              >
                <div class="flex items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-1.5">
                    <span class={cx('shrink-0 rounded-[3px] border px-1.5 py-0 font-mono text-[9.5px] leading-4', badge.cls)}>
                      {badge.label}
                    </span>
                    {#if shareTxt}
                      <span
                        class={cx(
                          'truncate rounded-[3px] border px-1.5 py-0 font-mono text-[9.5px] leading-4',
                          sharedBadgeCls(hit.sharedCount),
                        )}
                      >
                        {shareTxt}
                      </span>
                    {/if}
                  </div>
                  {#if hit.file}
                    <button
                      type="button"
                      onclick={(e) => {
                        e.stopPropagation();
                        ui.openCodeFile(hit.file, hit.line > 0 ? hit.line : undefined);
                      }}
                      title={`Mở ${hit.file}${hit.line > 0 ? `:${hit.line}` : ''}`}
                      class="inline-flex shrink-0 items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 font-mono text-[10px] text-fg-strong hover:border-line-strong hover:bg-surface"
                    >
                      <FileCode2 size={10} />
                      <span>Mở</span>
                    </button>
                  {/if}
                </div>

                <button
                  type="button"
                  onclick={() => onSelectHit(hit)}
                  class="flex min-w-0 flex-col items-start gap-1 text-left"
                >
                  <span class="line-clamp-2 text-[12px] font-medium text-fg-strong">{hit.title}</span>
                  {#if hit.usedBy.length > 0}
                    {@const primaryOwner = hit.usedBy[0]}
                    {@const ownerLoc = formatUsageLocation(primaryOwner.usageFile || primaryOwner.relPath, primaryOwner.usageLine)}
                    <div class="flex w-full min-w-0 items-center gap-1.5 text-[10.5px]">
                      <Layers size={11} class="shrink-0 text-info" aria-hidden="true" />
                      <span class="truncate font-medium text-info">{primaryOwner.label}</span>
                      {#if hit.usedBy.length > 1}
                        <span class="shrink-0 rounded bg-surface-2 px-1 font-mono text-[9.5px] text-warning">+{hit.usedBy.length - 1}</span>
                      {/if}
                      {#if ownerLoc}
                        <span class="truncate font-mono text-[9.5px] text-muted">({ownerLoc})</span>
                      {/if}
                    </div>
                  {/if}
                  <span class="w-full truncate font-mono text-[10px] text-muted" title={hit.subtitle}>
                    {hit.file}{hit.line > 0 ? `:L${hit.line}` : ''} · {hit.subtitle}
                  </span>
                </button>
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        {#if quickHintChips.length > 0}
          <div class="mb-2.5 flex flex-wrap items-center gap-1 px-1">
            <span class="text-[10.5px] text-muted">Gợi ý:</span>
            {#each quickHintChips as hint (hint)}
              <button
                type="button"
                onclick={() => onQuickSearch(hint)}
                class="rounded-[4px] border border-line bg-surface px-1.5 py-0.5 font-mono text-[10px] text-fg hover:border-line-strong hover:bg-surface-2"
              >
                {hint}
              </button>
            {/each}
          </div>
        {/if}

        <div class="flex flex-col gap-3">
          {#each groupedNodes as grp (grp.kind)}
            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between px-1.5 font-mono text-[10px] tracking-wide text-muted uppercase">
                <span>{grp.title}</span>
                <span>{grp.items.length}</span>
              </div>
              {#each grp.items as node (node.id)}
                {@const isSel = !selectedHit && selectedNodeId === node.id}
                <button
                  type="button"
                  onclick={() => onSelectNode(node.id)}
                  class={cx(
                    'cv-auto flex w-full items-center justify-between gap-2 rounded-[5px] border px-2.5 py-1.5 text-left transition-colors',
                    isSel
                      ? 'border-fg-strong bg-surface-2'
                      : 'border-transparent bg-surface/60 hover:border-line hover:bg-surface',
                  )}
                >
                  <div class="min-w-0 flex-1">
                    <div class="flex items-center gap-1.5">
                      <span class="truncate text-[12px] font-medium text-fg-strong">{node.label}</span>
                      {#if node.isGodNode}
                        <Crown size={10.5} class="shrink-0 text-warning" aria-hidden="true" />
                      {/if}
                      {#if node.gitTouched}
                        <span class="shrink-0 rounded bg-warning-soft px-1 font-mono text-[9px] text-warning">Git</span>
                      {/if}
                    </div>
                    <p class="truncate font-mono text-[10px] text-muted">{node.relPath.split('/').pop() || node.id}</p>
                  </div>
                  <span class="shrink-0 font-mono text-[10px] text-muted">{node.degree ?? 0}</span>
                </button>
              {/each}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </section>

  <!-- RIGHT PANE: Focused Action Card + Auto-Trace Flow (Upstream <- Current -> Downstream) -->
  <section class="min-h-0 min-w-0 flex-1 overflow-y-auto bg-bg p-4">
    {#if !selectedHit && !selectedNode}
      <div class="mx-auto flex h-full max-w-lg flex-col items-center justify-center gap-4 text-center">
        <div class="flex size-10 items-center justify-center rounded-lg border border-line bg-surface text-fg-strong">
          <Sparkles size={18} />
        </div>
        <div class="space-y-1.5">
          <h3 class="text-[14px] font-semibold text-fg-strong">Kính lúp tìm nhanh chữ UI, hàm &amp; luồng chạy</h3>
          <p class="text-[12px] leading-relaxed text-muted">
            Bạn không cần nhớ tên file hay đọc sơ đồ phức tạp. Chỉ cần gõ bất kỳ thứ gì nhìn thấy trên giao diện ở ô tìm kiếm phía trên.
          </p>
        </div>
        <div class="grid w-full grid-cols-1 gap-2 text-left text-[11.5px] sm:grid-cols-3">
          <div class="rounded-[6px] border border-line bg-surface p-3">
            <div class="font-mono text-[10px] font-semibold text-fg-strong">1. Gõ chữ trên màn hình</div>
            <p class="mt-1 text-muted">Hỗ trợ tiếng Việt không dấu, tìm cả <code class="font-mono text-fg">vi.json</code> lẫn HTML/TS.</p>
          </div>
          <div class="rounded-[6px] border border-line bg-surface p-3">
            <div class="font-mono text-[10px] font-semibold text-fg-strong">2. Check màn dùng chung</div>
            <p class="mt-1 text-muted">Biết ngay text hoặc Store đó ảnh hưởng 1 màn hay nhiều màn.</p>
          </div>
          <div class="rounded-[6px] border border-line bg-surface p-3">
            <div class="font-mono text-[10px] font-semibold text-fg-strong">3. Sửa hoặc hỏi AI</div>
            <p class="mt-1 text-muted">Mở thẳng đúng dòng code hoặc đẩy ngữ cảnh sạch sang Chat.</p>
          </div>
        </div>
      </div>
    {:else}
      <div class="mx-auto flex max-w-3xl flex-col gap-4">
        <!-- 1-Click Action Header Card -->
        <div class="flex flex-col gap-3 rounded-[8px] border border-line bg-surface p-4">
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div class="min-w-0 flex-1 space-y-1">
              {#if selectedHit}
                {@const badge = hitKindBadge(selectedHit.kind)}
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class={cx('rounded-[3px] border px-1.5 py-0 font-mono text-[10px] leading-4', badge.cls)}>
                    {badge.label}
                  </span>
                  {#if selectedHit.kind === 'i18n'}
                    <Badge tone={selectedHit.sharedCount > 1 ? 'warning' : 'neutral'}>
                      {sharedBadgeText(selectedHit)}
                    </Badge>
                  {/if}
                </div>
                <h3 class="text-[15px] font-semibold break-words text-fg-strong">{selectedHit.title}</h3>
                <p class="font-mono text-[11px] break-all text-muted">
                  {selectedHit.file}{selectedHit.line > 0 ? `:${selectedHit.line}` : ''} · {selectedHit.subtitle}
                </p>
              {:else if selectedNode}
                <div class="flex flex-wrap items-center gap-1.5">
                  <Badge tone="neutral">{nodeKindLabel(selectedNode.kind)}</Badge>
                  {#if selectedNode.isGodNode}
                    <Badge tone="warning">Hub quan trọng · {selectedNode.degree ?? 0} liên kết</Badge>
                  {/if}
                  {#if selectedNode.gitTouched}
                    <Badge tone="warning">Đang sửa Git</Badge>
                  {/if}
                </div>
                <h3 class="text-[15px] font-semibold text-fg-strong">{selectedNode.label}</h3>
                {#if selectedNode.relPath}
                  <p class="font-mono text-[11px] break-all text-muted">{selectedNode.relPath}</p>
                {/if}
              {/if}
            </div>
          </div>

          {#if selectedHit?.snippet}
            <pre class="overflow-x-auto rounded-[5px] border border-line bg-bg px-3 py-2 font-mono text-[11px] text-fg">{selectedHit.snippet}</pre>
          {/if}

          <!-- Containing Component(s) Card (for all search hits: i18n, HTML/TS, symbol) -->
          {#if selectedHit && selectedHit.usedBy.length > 0}
            {@const isSharedI18n = selectedHit.kind === 'i18n' && selectedHit.usedBy.length > 1}
            <div
              class={cx(
                'flex flex-col gap-2 rounded-[6px] border p-3 text-[11.5px]',
                isSharedI18n
                  ? 'border-warning/50 bg-warning-soft/55'
                  : 'border-line bg-bg',
              )}
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <span class={cx('flex items-center gap-1.5 font-medium', isSharedI18n ? 'text-warning' : 'text-fg-strong')}>
                  {#if isSharedI18n}
                    <AlertTriangle size={14} class="shrink-0" />
                    <span>Component chứa text này ({selectedHit.usedBy.length} — cẩn thận dùng chung)</span>
                  {:else}
                    <CheckCircle2 size={14} class="shrink-0 text-success" />
                    <span>Component chứa text này</span>
                  {/if}
                </span>
              </div>
              {#if isSharedI18n}
                <p class="text-[11px] text-fg/90">
                  Nếu chỉ muốn đổi chữ ở 1 nơi, hãy tạo key mới thay vì sửa đè trực tiếp trong <code class="font-mono">vi.json</code>.
                </p>
              {/if}
              <div class="flex flex-col gap-1.5">
                {#each selectedHit.usedBy as usr (usr.nodeId)}
                  {@const targetFile = usr.usageFile || usr.relPath}
                  {@const targetLine = usr.usageLine && usr.usageLine > 0 ? usr.usageLine : undefined}
                  <div class="flex flex-wrap items-center justify-between gap-2 rounded-[5px] border border-line/80 bg-surface px-2.5 py-1.5">
                    <div class="flex min-w-0 flex-1 items-center gap-2">
                      <Layers size={12} class="shrink-0 text-info" aria-hidden="true" />
                      <span class="truncate font-medium text-fg-strong">{usr.label}</span>
                      <span class="shrink-0 rounded border border-line bg-bg px-1 font-mono text-[9.5px] text-muted">
                        {nodeKindLabel(usr.kind)}
                      </span>
                      {#if targetFile}
                        <span class="truncate font-mono text-[10px] text-muted" title={targetFile}>
                          {formatUsageLocation(targetFile, targetLine)}
                        </span>
                      {/if}
                    </div>
                    <div class="flex shrink-0 items-center gap-1">
                      {#if targetFile}
                        <button
                          type="button"
                          onclick={() => ui.openCodeFile(targetFile, targetLine)}
                          class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10px] text-fg-strong hover:border-line-strong hover:bg-surface-2"
                        >
                          <FileCode2 size={10} />
                          <span>Mở file</span>
                        </button>
                      {/if}
                      <button
                        type="button"
                        onclick={() => onFocusNode(usr.nodeId)}
                        class={cx(
                          'inline-flex items-center gap-1 rounded-[4px] border px-2 py-0.5 font-mono text-[10px] transition-colors',
                          selectedNodeId === usr.nodeId
                            ? 'border-fg-strong bg-surface-2 text-fg-strong'
                            : 'border-line bg-bg text-muted hover:border-line-strong hover:text-fg-strong',
                        )}
                      >
                        <ExternalLink size={10} />
                        <span>Soi luồng</span>
                      </button>
                    </div>
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <!-- 3 Primary 1-Click Actions -->
          <div class="flex flex-wrap items-center gap-2 pt-0.5">
            {#if primaryFile}
              <Button
                size="sm"
                variant="primary"
                icon={FileCode2}
                onclick={() => ui.openCodeFile(primaryFile, primaryLine)}
              >
                {#if selectedHit?.kind === 'i18n'}
                  {primaryLine ? `Mở vi.json (L${primaryLine})` : 'Mở vi.json'}
                {:else}
                  {primaryLine ? `Mở dòng L${primaryLine}` : 'Mở trong tab Code'}
                {/if}
              </Button>
            {/if}
            {#if selectedHit?.kind === 'i18n' && selectedHit.usedBy.length > 0}
              {@const firstComp = selectedHit.usedBy[0]}
              {@const compFile = firstComp.usageFile || firstComp.relPath}
              {@const compLine = firstComp.usageLine && firstComp.usageLine > 0 ? firstComp.usageLine : undefined}
              {#if compFile}
                <Button
                  size="sm"
                  variant="outline"
                  icon={FileCode2}
                  onclick={() => ui.openCodeFile(compFile, compLine)}
                >
                  Mở {firstComp.label}{compLine ? ` (L${compLine})` : ''}
                </Button>
              {/if}
            {/if}
            <Button size="sm" variant="secondary" icon={MessageSquare} onclick={askAiToFix}>
              Nhờ AI sửa chỗ này
            </Button>
            {#if selectedNode}
              <Button size="sm" variant="outline" icon={Layers} onclick={() => onSwitchToCanvas(selectedNode.id)}>
                Xem trên Bản đồ
              </Button>
            {/if}
          </div>
        </div>

        {#if selectedNode?.kind === 'component'}
          <ComponentInspectorCard {taskId} node={selectedNode} />
        {/if}

        <!-- Auto-Trace Flow: Upstream <- Current -> Downstream -->
        {#if selectedNode}
          {#if selectedNode.aiNote || selectedNode.summary}
            <div class="rounded-[8px] border border-line bg-surface px-4 py-3 text-[12px]">
              <div class="font-mono text-[10.5px] font-semibold tracking-wide text-muted uppercase">Tóm tắt thành phần</div>
              <p class="mt-1 leading-relaxed text-fg">{selectedNode.aiNote || selectedNode.summary}</p>
            </div>
          {/if}

          <div class="grid grid-cols-1 gap-3 @min-[700px]:grid-cols-2">
            <!-- Upstream -->
            <div class="flex flex-col gap-2 rounded-[8px] border border-line bg-surface p-3.5">
              <div class="flex items-center justify-between gap-2">
                <span class="flex items-center gap-1.5 text-[12px] font-semibold text-info">
                  <ArrowLeft size={13} />
                  Ai đang gọi / chứa ({neighbors.incoming.length})
                </span>
              </div>
              {#if neighbors.incoming.length === 0}
                <p class="text-[11.5px] text-muted">Chưa thấy thành phần cấp trên trực tiếp (có thể là điểm vào hoặc Route).</p>
              {:else}
                <div class="flex flex-col gap-1">
                  {#each neighbors.incoming as { edge, node } (edge.id)}
                    <div class="flex items-center justify-between gap-1.5 rounded-[5px] border border-line/70 bg-bg px-2.5 py-1.5 text-[11px]">
                      <button
                        type="button"
                        onclick={() => onSelectNode(node.id)}
                        class="min-w-0 flex-1 truncate text-left font-medium text-fg-strong hover:underline"
                      >
                        {node.label}
                      </button>
                      {#if node.relPath}
                        <button
                          type="button"
                          onclick={() => ui.openCodeFile(node.relPath, edge.line)}
                          title={edge.line ? `Mở caller tại dòng ${edge.line}` : 'Mở file caller'}
                          class="shrink-0 font-mono text-[10px] text-muted hover:text-fg-strong"
                        >
                          {edgeShortLabel(edge)}{edge.line ? `:L${edge.line}` : ''}
                        </button>
                      {/if}
                    </div>
                  {/each}
                </div>
              {/if}
            </div>

            <!-- Downstream -->
            <div class="flex flex-col gap-2 rounded-[8px] border border-line bg-surface p-3.5">
              <div class="flex items-center justify-between gap-2">
                <span class="flex items-center gap-1.5 text-[12px] font-semibold text-warning">
                  <ArrowRight size={13} />
                  Đang gọi Store / API ({neighbors.outgoing.length})
                </span>
              </div>
              {#if neighbors.outgoing.length === 0}
                <p class="text-[11.5px] text-muted">Chưa thấy gọi xuống Store hay Service nào khác.</p>
              {:else}
                <div class="flex flex-col gap-1">
                  {#each neighbors.outgoing as { edge, node } (edge.id)}
                    <div class="flex items-center justify-between gap-1.5 rounded-[5px] border border-line/70 bg-bg px-2.5 py-1.5 text-[11px]">
                      <button
                        type="button"
                        onclick={() => onSelectNode(node.id)}
                        class="flex min-w-0 flex-1 items-center gap-1.5 truncate text-left font-medium text-fg-strong hover:underline"
                      >
                        <span class="truncate">{node.label}</span>
                        {#if edge.isBridge}
                          <span class="shrink-0 rounded bg-danger-soft px-1 font-mono text-[9px] text-danger">chung cụm</span>
                        {/if}
                      </button>
                      {#if selectedNode.relPath}
                        <button
                          type="button"
                          onclick={() => ui.openCodeFile(selectedNode.relPath, edge.line)}
                          title={edge.line ? `Nhảy tới dòng ${edge.line}` : edge.kind}
                          class="shrink-0 font-mono text-[10px] text-muted hover:text-fg-strong"
                        >
                          {edgeShortLabel(edge)}{edge.line ? `:L${edge.line}` : ''}
                        </button>
                      {/if}
                    </div>
                  {/each}
                </div>
              {/if}
            </div>
          </div>

          <!-- Sibling Files (.html / .ts / .scss) & Quick Symbol Jumps -->
          {#if selectedNode.files.length > 0 || selectedNode.symbols.length > 0}
            <div class="flex flex-col gap-3 rounded-[8px] border border-line bg-surface p-3.5">
              {#if selectedNode.files.length > 0}
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="mr-1 font-mono text-[10.5px] text-muted">Tệp liên quan:</span>
                  {#each selectedNode.files as rel (rel)}
                    <button
                      type="button"
                      onclick={() => ui.openCodeFile(rel)}
                      title={rel}
                      class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10.5px] text-fg-strong hover:border-line-strong hover:bg-surface-2"
                    >
                      <FileCode2 size={10.5} class="text-muted" />
                      <span>{rel.split('/').pop()}</span>
                    </button>
                  {/each}
                </div>
              {/if}

              {#if selectedNode.symbols.length > 0}
                <div class="flex flex-col gap-1">
                  <span class="font-mono text-[10.5px] text-muted">Hàm · Sự kiện · API chính ({selectedNode.symbols.length})</span>
                  <div class="grid max-h-44 grid-cols-1 gap-1 overflow-y-auto @min-[620px]:grid-cols-2">
                    {#each selectedNode.symbols.slice(0, 24) as sym (`${sym.kind}:${sym.name}:${sym.line}`)}
                      <button
                        type="button"
                        onclick={() => ui.openCodeFile(sym.file, sym.line)}
                        title={`Mở ${sym.file}:${sym.line}`}
                        class="flex items-center justify-between gap-2 rounded-[4px] border border-line/70 bg-bg px-2 py-1 text-left font-mono text-[10.5px] hover:border-line-strong hover:bg-surface-2"
                      >
                        <span class="truncate text-fg-strong">
                          <span class="text-muted">{sym.kind}</span> {sym.name}
                        </span>
                        <span class="shrink-0 text-[9.5px] text-muted">L{sym.line}</span>
                      </button>
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          {/if}
        {/if}
      </div>
    {/if}
  </section>
</div>
