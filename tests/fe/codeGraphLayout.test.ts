import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  computeClusterLayout,
  computeDirectionalBlastRadius,
  computeLayeredLayout,
  findShortestTracePath,
  formatSearchHitPromptForChat,
  formatTracePromptForChat,
} from '../../src/lib/codeGraphLayout.ts';
import type { CodeGraphSearchHit, FeatureGraphPayload, GraphEdge, GraphNode } from '../../src/lib/types.ts';

function node(id: string, kind = 'component', p: Partial<GraphNode> = {}): GraphNode {
  return {
    id,
    kind,
    label: id,
    relPath: `src/${id}.ts`,
    files: [],
    classNames: [],
    symbols: [],
    i18nKeys: [],
    gitTouched: false,
    summary: '',
    vaultNoteRel: '',
    ...p,
  };
}

function edge(from: string, to: string, p: Partial<GraphEdge> = {}): GraphEdge {
  return { id: `${from}->${to}`, from, to, kind: 'calls', label: 'calls', confidence: 'EXTRACTED', ...p };
}

// route -> page -> store -> api ; page -> widget
const nodes = [
  node('route', 'route'),
  node('page'),
  node('widget'),
  node('store', 'store'),
  node('api', 'service'),
  node('island', 'model'),
];
const edges = [
  edge('route', 'page', { kind: 'routes' }),
  edge('page', 'store', { line: 42, symbol: 'restoreSnapshot()' }),
  edge('store', 'api'),
  edge('page', 'widget', { kind: 'renders' }),
];

describe('computeLayeredLayout', () => {
  it('happy: assigns columns by kind and positions every node', () => {
    const l = computeLayeredLayout(nodes, edges);
    assert.equal(l.positioned.length, nodes.length);
    assert.equal(l.byId.get('route')?.col, 0);
    assert.equal(l.byId.get('store')?.col, 2);
    assert.equal(l.byId.get('api')?.col, 3);
    assert.ok(l.width > 0 && l.height > 0);
  });

  it('edge: no nodes yields an empty but valid layout', () => {
    const l = computeLayeredLayout([], []);
    assert.equal(l.positioned.length, 0);
    assert.equal(l.columns.length, 5);
  });

  it('edge: nodes in the same column never overlap', () => {
    const many = Array.from({ length: 12 }, (_, i) => node(`c${i}`));
    const l = computeLayeredLayout(many, []);
    const ys = l.positioned.map((p) => p.y).sort((a, b) => a - b);
    for (let i = 1; i < ys.length; i++) assert.ok(ys[i] - ys[i - 1] >= 74);
  });
});

describe('computeClusterLayout', () => {
  it('happy: one hull per community, bugs grouped first', () => {
    const clustered = [
      node('b1', 'bug'),
      node('a', 'component', { communityId: 0 }),
      node('b', 'component', { communityId: 0 }),
      node('c', 'store', { communityId: 1 }),
    ];
    const l = computeClusterLayout(clustered, [{ id: 0, label: 'Auth', nodeIds: [], size: 2, colorIdx: 2 }]);
    assert.equal(l.hulls.length, 3);
    assert.equal(l.hulls[0].id, -1);
    assert.equal(l.hulls.find((h) => h.id === 0)?.label, 'Auth');
    assert.equal(l.positioned.length, 4);
  });

  it('edge: empty input returns a default canvas', () => {
    const l = computeClusterLayout([]);
    assert.equal(l.hulls.length, 0);
    assert.ok(l.width > 0);
  });

  it('edge: every node lies inside its hull', () => {
    const many = Array.from({ length: 9 }, (_, i) => node(`n${i}`, 'component', { communityId: i % 2 }));
    const l = computeClusterLayout(many);
    for (const p of l.positioned) {
      const h = l.hulls.find((x) => x.id === p.node.communityId);
      assert.ok(h);
      if (!h) continue;
      assert.ok(p.x >= h.x && p.x + p.w <= h.x + h.w);
      assert.ok(p.y >= h.y && p.y + p.h <= h.y + h.h);
    }
  });
});

describe('findShortestTracePath', () => {
  it('happy: directed causal trace route -> api', () => {
    const t = findShortestTracePath(nodes, edges, 'route', 'api');
    assert.ok(t);
    assert.deepEqual(t?.nodeIds, ['route', 'page', 'store', 'api']);
    assert.equal(t?.directed, true);
    assert.equal(t?.hops.length, 3);
  });

  it('happy: falls back to undirected path when only reachable backwards', () => {
    const t = findShortestTracePath(nodes, edges, 'api', 'widget');
    assert.ok(t);
    assert.equal(t?.directed, false);
    assert.ok(t?.hops.some((h) => h.reversed));
  });

  it('happy: prefers EXTRACTED over cheaper-looking INFERRED shortcut', () => {
    const extra = [...edges, edge('route', 'api', { confidence: 'AMBIGUOUS' })];
    const t = findShortestTracePath(nodes, extra, 'route', 'api');
    // AMBIGUOUS weight 4 > 3 EXTRACTED hops weight 3
    assert.equal(t?.hops.length, 3);
  });

  it('edge: disconnected / same / unknown ids return null', () => {
    assert.equal(findShortestTracePath(nodes, edges, 'route', 'island'), null);
    assert.equal(findShortestTracePath(nodes, edges, 'route', 'route'), null);
    assert.equal(findShortestTracePath(nodes, edges, 'route', 'ghost'), null);
    assert.equal(findShortestTracePath([], [], 'a', 'b'), null);
  });

  it('edge: cycles terminate', () => {
    const cyc = [edge('page', 'store'), edge('store', 'page'), edge('store', 'api')];
    const t = findShortestTracePath(nodes, cyc, 'page', 'api');
    assert.deepEqual(t?.nodeIds, ['page', 'store', 'api']);
  });
});

describe('computeDirectionalBlastRadius', () => {
  it('happy: depth 1 separates upstream and downstream', () => {
    const r = computeDirectionalBlastRadius(nodes, edges, 'page', 1);
    assert.deepEqual([...r.upstreamNodeIds], ['route']);
    assert.deepEqual([...r.downstreamNodeIds].sort(), ['store', 'widget']);
  });

  it('happy: depth 2 reaches api with depth 2', () => {
    const r = computeDirectionalBlastRadius(nodes, edges, 'page', 2);
    assert.ok(r.downstreamNodeIds.has('api'));
    assert.equal(r.depthByNode.get('api'), 2);
  });

  it('edge: depth 0 / unknown root returns empty sets', () => {
    assert.equal(computeDirectionalBlastRadius(nodes, edges, 'page', 0).downstreamNodeIds.size, 0);
    assert.equal(computeDirectionalBlastRadius(nodes, edges, 'ghost', 3).upstreamNodeIds.size, 0);
  });

  it('edge: edges to unknown nodes are ignored', () => {
    const r = computeDirectionalBlastRadius(nodes, [...edges, edge('page', 'ghost')], 'page', 1);
    assert.equal(r.downstreamNodeIds.has('ghost'), false);
  });
});

describe('formatTracePromptForChat', () => {
  it('happy: includes file:line, symbol and confidence', () => {
    const t = findShortestTracePath(nodes, edges, 'route', 'api');
    assert.ok(t);
    if (!t) return;
    const text = formatTracePromptForChat(t, null);
    assert.match(text, /3 bước, có hướng/);
    assert.match(text, /@src\/page\.ts:42/);
    assert.match(text, /calls: restoreSnapshot\(\)/);
    assert.match(text, /\[EXTRACTED\]/);
  });
});

describe('formatSearchHitPromptForChat', () => {
  const sampleGraph: FeatureGraphPayload = {
    scopeDir: 'src/app/features/subscription-package',
    headSha: 'abc',
    builtAt: '',
    buildMs: 12,
    featureDirs: [],
    nodeCount: nodes.length,
    edgeCount: edges.length,
    i18nCount: 2,
    fileCount: 5,
    vaultDir: '',
    allScopedFiles: [],
    nodes,
    edges,
  };

  it('happy: single-use i18n hit includes exact file:line and owner', () => {
    const hit: CodeGraphSearchHit = {
      kind: 'i18n',
      id: 'i18n:vi.json:10',
      title: 'Thử lại thanh toán',
      subtitle: 'SUB.RETRY',
      file: 'src/assets/i18n/vi.json',
      line: 10,
      snippet: '"RETRY": "Thử lại thanh toán"',
      primaryNodeId: 'page',
      usedBy: [
        {
          nodeId: 'page',
          label: 'page',
          relPath: 'src/page.ts',
          kind: 'component',
          usageFile: 'src/page.html',
          usageLine: 18,
        },
      ],
      sharedCount: 1,
      score: 120,
    };
    const prompt = formatSearchHitPromptForChat(hit, sampleGraph);
    assert.match(prompt, /@src\/assets\/i18n\/vi\.json:10/);
    assert.match(prompt, /@src\/page\.html:18/);
    assert.match(prompt, /SUB\.RETRY/);
    assert.match(prompt, /Upstream.*route/);
    assert.match(prompt, /Downstream.*store/);
    assert.doesNotMatch(prompt, /DÙNG CHUNG/);
  });

  it('edge: multi-screen shared i18n warns loudly about tách key mới', () => {
    const hit: CodeGraphSearchHit = {
      kind: 'i18n',
      id: 'i18n:vi.json:22',
      title: 'Xác nhận',
      subtitle: 'COMMON.CONFIRM',
      file: 'src/assets/i18n/vi.json',
      line: 22,
      snippet: '',
      primaryNodeId: 'page',
      usedBy: [
        { nodeId: 'page', label: 'CheckoutPage', relPath: 'src/checkout.ts', kind: 'component' },
        { nodeId: 'widget', label: 'CancelModal', relPath: 'src/cancel.ts', kind: 'component' },
      ],
      sharedCount: 2,
      score: 120,
    };
    const prompt = formatSearchHitPromptForChat(hit, null);
    assert.match(prompt, /DÙNG CHUNG \(2 màn hình\/component\)/);
    assert.match(prompt, /tách key mới/);
    assert.match(prompt, /CancelModal/);
  });

  it('happy: hardcoded HTML text hit works without graph', () => {
    const hit: CodeGraphSearchHit = {
      kind: 'text',
      id: 'text:a.html:14',
      title: 'Gói ưu đãi',
      subtitle: 'src/a.html',
      file: 'src/a.html',
      line: 14,
      snippet: '<span>Gói ưu đãi</span>',
      primaryNodeId: null,
      usedBy: [],
      sharedCount: 0,
      score: 94,
    };
    const prompt = formatSearchHitPromptForChat(hit, null);
    assert.match(prompt, /@src\/a\.html:14/);
    assert.match(prompt, /Gói ưu đãi/);
  });
});
