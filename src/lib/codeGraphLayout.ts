import type { CodeGraphSearchHit, FeatureGraphPayload, GraphCommunity, GraphEdge, GraphNode } from './types';

export type CodeGraphLayoutMode = 'layered' | 'cluster';

export interface PositionedGraphNode {
  node: GraphNode;
  x: number;
  y: number;
  w: number;
  h: number;
  col: number;
}

export interface ClusterHull {
  id: number;
  label: string;
  x: number;
  y: number;
  w: number;
  h: number;
  count: number;
  colorIdx: number;
}

export interface CodeGraphLayout {
  mode: CodeGraphLayoutMode;
  positioned: PositionedGraphNode[];
  byId: Map<string, PositionedGraphNode>;
  columns: GraphNode[][];
  hulls: ClusterHull[];
  width: number;
  height: number;
}

export interface TraceHop {
  fromNode: GraphNode;
  toNode: GraphNode;
  edge: GraphEdge;
  reversed: boolean;
}

export interface TracePathResult {
  fromId: string;
  toId: string;
  nodeIds: string[];
  edgeIds: string[];
  hops: TraceHop[];
  directed: boolean;
}

export interface DirectionalBlastResult {
  rootId: string;
  upstreamNodeIds: Set<string>;
  downstreamNodeIds: Set<string>;
  upstreamEdgeIds: Set<string>;
  downstreamEdgeIds: Set<string>;
  depthByNode: Map<string, number>;
}

const NODE_W = 220;
const NODE_H = 74;
const COL_GAP = 84;
const ROW_GAP = 16;
const HEADER_H = 38;

const KIND_COL: Record<string, number> = {
  route: 0,
  bug: 0,
  component: 1,
  store: 2,
  service: 3,
  model: 4,
  i18n: 4,
};

/**
 * Sugiyama-style Layered Layout with 3-pass Barycenter Crossing Minimization:
 * aligns connected nodes horizontally across columns to cut crossing wires dramatically.
 */
export function computeLayeredLayout(
  visibleNodes: GraphNode[],
  visibleEdges: GraphEdge[],
  priorityNodeIds: Set<string> = new Set(),
): CodeGraphLayout {
  const columns: GraphNode[][] = [[], [], [], [], []];
  for (const n of visibleNodes) {
    const colIdx = KIND_COL[n.kind] ?? 1;
    columns[colIdx].push(n);
  }

  // Initial deterministic sort: priority/god/gitTouched first, then community, then label
  for (const col of columns) {
    col.sort((a, b) => {
      const pa = priorityNodeIds.has(a.id) ? 1 : 0;
      const pb = priorityNodeIds.has(b.id) ? 1 : 0;
      if (pb !== pa) return pb - pa;
      if (Boolean(b.isGodNode) !== Boolean(a.isGodNode)) return b.isGodNode ? 1 : -1;
      if (a.gitTouched !== b.gitTouched) return a.gitTouched ? -1 : 1;
      const ca = a.communityId ?? 999;
      const cb = b.communityId ?? 999;
      if (ca !== cb) return ca - cb;
      return a.label.localeCompare(b.label);
    });
  }

  // Build adjacency for barycenter passes
  const adj = new Map<string, string[]>();
  for (const e of visibleEdges) {
    const a = adj.get(e.from) ?? [];
    a.push(e.to);
    adj.set(e.from, a);
    const b = adj.get(e.to) ?? [];
    b.push(e.from);
    adj.set(e.to, b);
  }

  const rowOf = new Map<string, number>();
  const syncRows = () => {
    rowOf.clear();
    for (const col of columns) {
      col.forEach((n, idx) => rowOf.set(n.id, idx));
    }
  };
  syncRows();

  // 3 forward + backward barycenter sweeps
  for (let pass = 0; pass < 3; pass++) {
    const order = pass % 2 === 0 ? [1, 2, 3, 4] : [3, 2, 1, 0];
    for (const colIdx of order) {
      const col = columns[colIdx];
      if (col.length <= 1) continue;
      const scores = new Map<string, number>();
      col.forEach((n, curIdx) => {
        const neighbors = adj.get(n.id) ?? [];
        let sum = 0;
        let cnt = 0;
        for (const nb of neighbors) {
          const r = rowOf.get(nb);
          if (r !== undefined) {
            sum += r;
            cnt += 1;
          }
        }
        const prioBoost = priorityNodeIds.has(n.id) ? -1000 : 0;
        scores.set(n.id, prioBoost + (cnt > 0 ? sum / cnt : curIdx + 0.5));
      });
      col.sort((a, b) => (scores.get(a.id) ?? 0) - (scores.get(b.id) ?? 0));
      syncRows();
    }
  }

  const positioned: PositionedGraphNode[] = [];
  const byId = new Map<string, PositionedGraphNode>();
  let maxH = 380;

  columns.forEach((colNodes, colIdx) => {
    const x = 28 + colIdx * (NODE_W + COL_GAP);
    colNodes.forEach((node, rowIdx) => {
      const y = 24 + HEADER_H + rowIdx * (NODE_H + ROW_GAP);
      const p: PositionedGraphNode = { node, x, y, w: NODE_W, h: NODE_H, col: colIdx };
      positioned.push(p);
      byId.set(node.id, p);
      if (y + NODE_H + 56 > maxH) maxH = y + NODE_H + 56;
    });
  });

  const width = 28 * 2 + 5 * NODE_W + 4 * COL_GAP;
  return { mode: 'layered', positioned, byId, columns, hulls: [], width, height: maxH };
}

/**
 * Graphify-inspired Community Constellation Layout:
 * groups nodes into cohesive rounded Community Hull islands with God Nodes prominently anchored at top-center,
 * making Cross-Cluster Bridges immediately visible between islands.
 */
export function computeClusterLayout(
  visibleNodes: GraphNode[],
  communities: GraphCommunity[] = [],
): CodeGraphLayout {
  const byId = new Map<string, PositionedGraphNode>();
  const positioned: PositionedGraphNode[] = [];
  const hulls: ClusterHull[] = [];

  if (visibleNodes.length === 0) {
    return { mode: 'cluster', positioned, byId, columns: [[], [], [], [], []], hulls, width: 640, height: 380 };
  }

  const commMeta = new Map<number, GraphCommunity>();
  for (const c of communities) commMeta.set(c.id, c);

  // Partition visible nodes by communityId (bugs / unclustered go to group -1)
  const groups = new Map<number, GraphNode[]>();
  for (const n of visibleNodes) {
    const cid = n.kind === 'bug' ? -1 : (n.communityId ?? 0);
    const list = groups.get(cid) ?? [];
    list.push(n);
    groups.set(cid, list);
  }

  const sortedGroupIds = Array.from(groups.keys()).sort((a, b) => {
    if (a === -1) return -1;
    if (b === -1) return 1;
    return (groups.get(b)?.length ?? 0) - (groups.get(a)?.length ?? 0);
  });

  const HULL_PAD_X = 20;
  const HULL_PAD_TOP = 42;
  const HULL_PAD_BOT = 18;
  const INNER_GAP_X = 16;
  const INNER_GAP_Y = 14;
  const HULL_GAP_X = 48;
  const HULL_GAP_Y = 44;
  const MAX_ROW_W = 1480;

  let cursorX = 32;
  let cursorY = 32;
  let rowMaxH = 0;
  let totalW = 640;
  let totalH = 420;

  for (const gid of sortedGroupIds) {
    const members = groups.get(gid) ?? [];
    if (members.length === 0) continue;

    // Sort inside island: God Nodes first, then higher degree, then kind
    members.sort((a, b) => {
      if (Boolean(b.isGodNode) !== Boolean(a.isGodNode)) return b.isGodNode ? 1 : -1;
      const da = a.degree ?? 0;
      const db = b.degree ?? 0;
      if (db !== da) return db - da;
      return a.label.localeCompare(b.label);
    });

    const colsInHull = members.length <= 2 ? members.length : members.length <= 6 ? 2 : 3;
    const rowsInHull = Math.ceil(members.length / colsInHull);
    const hullW = HULL_PAD_X * 2 + colsInHull * NODE_W + (colsInHull - 1) * INNER_GAP_X;
    const hullH = HULL_PAD_TOP + HULL_PAD_BOT + rowsInHull * NODE_H + (rowsInHull - 1) * INNER_GAP_Y;

    if (cursorX > 32 && cursorX + hullW > MAX_ROW_W) {
      cursorX = 32;
      cursorY += rowMaxH + HULL_GAP_Y;
      rowMaxH = 0;
    }

    const meta = commMeta.get(gid);
    const label =
      gid === -1
        ? 'Bug đang mở'
        : meta?.label || members[0]?.communityLabel || `Cụm #${gid + 1}`;

    hulls.push({
      id: gid,
      label,
      x: cursorX,
      y: cursorY,
      w: hullW,
      h: hullH,
      count: members.length,
      colorIdx: gid < 0 ? 5 : meta?.colorIdx ?? (gid % 5),
    });

    members.forEach((node, idx) => {
      const r = Math.floor(idx / colsInHull);
      const c = idx % colsInHull;
      const x = cursorX + HULL_PAD_X + c * (NODE_W + INNER_GAP_X);
      const y = cursorY + HULL_PAD_TOP + r * (NODE_H + INNER_GAP_Y);
      const p: PositionedGraphNode = { node, x, y, w: NODE_W, h: NODE_H, col: KIND_COL[node.kind] ?? 1 };
      positioned.push(p);
      byId.set(node.id, p);
    });

    totalW = Math.max(totalW, cursorX + hullW + 48);
    rowMaxH = Math.max(rowMaxH, hullH);
    totalH = Math.max(totalH, cursorY + rowMaxH + 64);
    cursorX += hullW + HULL_GAP_X;
  }

  return { mode: 'cluster', positioned, byId, columns: [[], [], [], [], []], hulls, width: totalW, height: totalH };
}

function edgeWeight(e: GraphEdge): number {
  if (e.confidence === 'INFERRED') return 2.5;
  if (e.confidence === 'AMBIGUOUS') return 4.0;
  return 1.0;
}

/**
 * Weighted Dijkstra shortest-path trace between two nodes (prioritizing `EXTRACTED` deterministic edges).
 * Tries directed causal flow first; if disconnected directionally, falls back to undirected structural path.
 */
export function findShortestTracePath(
  nodes: GraphNode[],
  edges: GraphEdge[],
  fromId: string,
  toId: string,
): TracePathResult | null {
  if (!fromId || !toId || fromId === toId) return null;
  const nodeMap = new Map(nodes.map((n) => [n.id, n]));
  if (!nodeMap.has(fromId) || !nodeMap.has(toId)) return null;

  const runSearch = (allowReverse: boolean): TracePathResult | null => {
    const adj = new Map<string, { next: string; edge: GraphEdge; reversed: boolean; cost: number }[]>();
    for (const e of edges) {
      const w = edgeWeight(e);
      const fwd = adj.get(e.from) ?? [];
      fwd.push({ next: e.to, edge: e, reversed: false, cost: w });
      adj.set(e.from, fwd);
      if (allowReverse) {
        const rev = adj.get(e.to) ?? [];
        rev.push({ next: e.from, edge: e, reversed: true, cost: w + 0.35 });
        adj.set(e.to, rev);
      }
    }

    const dist = new Map<string, number>([[fromId, 0]]);
    const prev = new Map<string, { from: string; edge: GraphEdge; reversed: boolean }>();
    const visited = new Set<string>();

    while (true) {
      let cur: string | null = null;
      let best = Infinity;
      for (const [id, d] of dist) {
        if (!visited.has(id) && d < best) {
          best = d;
          cur = id;
        }
      }
      if (!cur) break;
      if (cur === toId) break;
      visited.add(cur);

      for (const step of adj.get(cur) ?? []) {
        if (visited.has(step.next)) continue;
        const nd = best + step.cost;
        if (nd < (dist.get(step.next) ?? Infinity)) {
          dist.set(step.next, nd);
          prev.set(step.next, { from: cur, edge: step.edge, reversed: step.reversed });
        }
      }
    }

    if (!prev.has(toId)) return null;
    const revHops: TraceHop[] = [];
    const nodeIds: string[] = [toId];
    const edgeIds: string[] = [];
    let walk = toId;
    while (walk !== fromId) {
      const p = prev.get(walk);
      if (!p) return null;
      const fromNode = nodeMap.get(p.from);
      const toNode = nodeMap.get(walk);
      if (!fromNode || !toNode) return null;
      revHops.push({ fromNode, toNode, edge: p.edge, reversed: p.reversed });
      edgeIds.push(p.edge.id);
      nodeIds.push(p.from);
      walk = p.from;
    }
    revHops.reverse();
    nodeIds.reverse();
    edgeIds.reverse();
    return { fromId, toId, nodeIds, edgeIds, hops: revHops, directed: !allowReverse };
  };

  return runSearch(false) ?? runSearch(true);
}

/**
 * Directional multi-hop Blast Radius from `rootId`:
 * - Upstream: who calls / renders / routes to `rootId` (incoming edges)
 * - Downstream: what `rootId` calls / mutates / depends on (outgoing edges)
 */
export function computeDirectionalBlastRadius(
  nodes: GraphNode[],
  edges: GraphEdge[],
  rootId: string,
  maxDepth = 2,
): DirectionalBlastResult {
  const upstreamNodeIds = new Set<string>();
  const downstreamNodeIds = new Set<string>();
  const upstreamEdgeIds = new Set<string>();
  const downstreamEdgeIds = new Set<string>();
  const depthByNode = new Map<string, number>([[rootId, 0]]);

  const valid = new Set(nodes.map((n) => n.id));
  if (!valid.has(rootId) || maxDepth <= 0) {
    return { rootId, upstreamNodeIds, downstreamNodeIds, upstreamEdgeIds, downstreamEdgeIds, depthByNode };
  }

  const outMap = new Map<string, GraphEdge[]>();
  const inMap = new Map<string, GraphEdge[]>();
  for (const e of edges) {
    if (!valid.has(e.from) || !valid.has(e.to)) continue;
    const ol = outMap.get(e.from) ?? [];
    ol.push(e);
    outMap.set(e.from, ol);
    const il = inMap.get(e.to) ?? [];
    il.push(e);
    inMap.set(e.to, il);
  }

  // Downstream BFS
  const downVisited = new Set<string>([rootId]);
  let frontier: string[] = [rootId];
  for (let d = 1; d <= maxDepth && frontier.length > 0; d++) {
    const next: string[] = [];
    for (const cur of frontier) {
      for (const e of outMap.get(cur) ?? []) {
        downstreamEdgeIds.add(e.id);
        if (!downVisited.has(e.to)) {
          downVisited.add(e.to);
          downstreamNodeIds.add(e.to);
          if (!depthByNode.has(e.to)) depthByNode.set(e.to, d);
          next.push(e.to);
        }
      }
    }
    frontier = next;
  }

  // Upstream BFS
  const upVisited = new Set<string>([rootId]);
  frontier = [rootId];
  for (let d = 1; d <= maxDepth && frontier.length > 0; d++) {
    const next: string[] = [];
    for (const cur of frontier) {
      for (const e of inMap.get(cur) ?? []) {
        upstreamEdgeIds.add(e.id);
        if (!upVisited.has(e.from)) {
          upVisited.add(e.from);
          upstreamNodeIds.add(e.from);
          if (!depthByNode.has(e.from)) depthByNode.set(e.from, d);
          next.push(e.from);
        }
      }
    }
    frontier = next;
  }

  return { rootId, upstreamNodeIds, downstreamNodeIds, upstreamEdgeIds, downstreamEdgeIds, depthByNode };
}

/** Formats a compact Graphify-style topological trace chain for Antigravity Chat. */
export function formatTracePromptForChat(trace: TracePathResult, graph: FeatureGraphPayload | null): string {
  const lines: string[] = [
    `Mình đang trace sâu chuỗi gọi mã nguồn (${trace.hops.length} bước${trace.directed ? ', có hướng' : ', kết hợp ngược-xuôi'}) trong phạm vi \`${graph?.scopeDir || 'feature'}\`:`,
  ];
  trace.hops.forEach((hop, idx) => {
    const fromLoc = hop.fromNode.relPath
      ? `@${hop.fromNode.relPath}${hop.edge.line ? `:${hop.edge.line}` : ''}`
      : hop.fromNode.label;
    const toLoc = hop.toNode.relPath ? `@${hop.toNode.relPath}` : hop.toNode.label;
    const edgeDesc = hop.edge.symbol ? `${hop.edge.kind}: ${hop.edge.symbol}` : `${hop.edge.kind} (${hop.edge.label})`;
    const conf = hop.edge.confidence ? ` [${hop.edge.confidence}]` : '';
    const arrow = hop.reversed ? '◀──' : '──▶';
    lines.push(`${idx + 1}. **${hop.fromNode.label}** (${fromLoc}) ${arrow} \`${edgeDesc}\`${conf} ${arrow} **${hop.toNode.label}** (${toLoc})`);
  });
  lines.push(
    '',
    'Hãy đọc kỹ các điểm gọi theo đúng chuỗi trace trên, chỉ ra điểm nghẽn / nguyên nhân bug (nếu có) và đề xuất phương án sửa an toàn nhất.',
  );
  return lines.join('\n');
}

/** Formats a search hit (i18n UI text / hardcoded HTML / symbol) + blast context into a prompt for Antigravity Chat. */
export function formatSearchHitPromptForChat(
  hit: CodeGraphSearchHit,
  graph: FeatureGraphPayload | null,
): string {
  const loc = hit.line > 0 ? `@${hit.file}:${hit.line}` : `@${hit.file}`;
  const lines: string[] = [];

  if (hit.kind === 'i18n') {
    lines.push(`Hãy kiểm tra & sửa chữ hiển thị UI "${hit.title}" tại ${loc} (key \`${hit.subtitle}\`):`);
    if (hit.usedBy.length > 1) {
      const others = hit.usedBy
        .map((u) => {
          const refPath = u.usageFile || u.relPath;
          const lineSuffix = u.usageLine && u.usageLine > 0 ? `:${u.usageLine}` : '';
          return `${u.label} (@${refPath}${lineSuffix})`;
        })
        .join(', ');
      lines.push(
        `- LƯU Ý DÙNG CHUNG (${hit.usedBy.length} màn hình/component): ${others}. Nếu chỉ sửa riêng 1 chỗ thì hãy tách key mới thay vì sửa đè key dùng chung.`,
      );
    } else if (hit.usedBy.length === 1) {
      const u = hit.usedBy[0];
      const refPath = u.usageFile || u.relPath;
      const lineSuffix = u.usageLine && u.usageLine > 0 ? `:${u.usageLine}` : '';
      lines.push(`- Đang hiển thị ở Component: **${u.label}** (@${refPath}${lineSuffix}).`);
    }
  } else if (hit.kind === 'text') {
    lines.push(`Hãy kiểm tra & sửa đoạn code/văn bản tại ${loc}:`);
    lines.push(`- Nội dung khớp: \`${hit.snippet || hit.title}\``);
    if (hit.usedBy.length > 0) {
      lines.push(`- Thuộc module: **${hit.usedBy[0].label}** (\`${hit.usedBy[0].relPath}\`).`);
    }
  } else {
    lines.push(`Hãy kiểm tra & xử lý ${hit.kind === 'symbol' ? 'hàm/biểu tượng' : 'thành phần'} **${hit.title}** tại ${loc}:`);
    if (hit.snippet) {
      lines.push(`- Chi tiết: \`${hit.snippet}\``);
    }
  }

  if (graph && hit.primaryNodeId) {
    const nodeMap = new Map(graph.nodes.map((n) => [n.id, n]));
    const callers = graph.edges
      .filter((e) => e.to === hit.primaryNodeId)
      .map((e) => {
        const src = nodeMap.get(e.from);
        return src ? `${src.label} (\`${src.relPath}\`)` : '';
      })
      .filter(Boolean)
      .slice(0, 4);
    const callees = graph.edges
      .filter((e) => e.from === hit.primaryNodeId)
      .map((e) => {
        const dst = nodeMap.get(e.to);
        return dst ? `${dst.label} (${e.symbol || e.kind})` : '';
      })
      .filter(Boolean)
      .slice(0, 4);

    if (callers.length > 0) {
      lines.push(`- Upstream (được gọi bởi): ${callers.join(' · ')}`);
    }
    if (callees.length > 0) {
      lines.push(`- Downstream (gọi tới): ${callees.join(' · ')}`);
    }
  }

  lines.push('', 'Hãy đọc đúng vị trí trên trước khi sửa và mô tả rõ tác động (nếu có).');
  return lines.join('\n');
}
