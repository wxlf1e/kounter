// Archify-inspired Canonical Clean SVG serializer & Standalone Offline Interactive HTML Exporter.
// Produces a single self-contained `.html` file (zero CDN/runtime deps) that teammates can open
// in any browser to explore Lifecycle + UC Swimlanes + Rules + APIs + Gaps with dark/blueprint/light
// themes, pan/zoom, Semantic Passport, Upstream/Downstream Reach, Route Probe & Story Walkthrough.

import {
  asList,
  compileLifecycleScene,
  compileWorkflowScene,
  SEMANTIC_META,
  STATUS_META,
  statusOf,
  truncate,
  type BizFlow,
  type BizGraphScene,
  type BizPreset,
  type SemanticKind,
} from './bizflow';

export interface PresetPalette {
  bg: string;
  grid: string;
  dot: string;
  panel: string;
  panelBorder: string;
  laneFill: string;
  laneStroke: string;
  excLaneFill: string;
  excLaneStroke: string;
  mask: string;
  text: string;
  muted: string;
  dim: string;
  arrow: string;
  arrowEmphasis: string;
  arrowSecurity: string;
  arrowDashed: string;
  radius: number;
  glow: boolean;
  kinds: Record<SemanticKind, { fill: string; stroke: string }>;
}

export const PRESET_PALETTES: Record<BizPreset, PresetPalette> = {
  'signal-flow': {
    bg: '#030711',
    grid: '#15233a',
    dot: 'rgba(148, 163, 184, 0.22)',
    panel: 'rgba(6, 14, 28, 0.88)',
    panelBorder: '#1d3350',
    laneFill: 'rgba(9, 22, 40, 0.52)',
    laneStroke: '#29415f',
    excLaneFill: 'rgba(136, 19, 55, 0.14)',
    excLaneStroke: 'rgba(251, 113, 133, 0.45)',
    mask: '#07101e',
    text: '#f5fbff',
    muted: '#9eb0c7',
    dim: '#647996',
    arrow: '#7890ad',
    arrowEmphasis: '#2dd4bf',
    arrowSecurity: '#fda4af',
    arrowDashed: '#c4b5fd',
    radius: 12,
    glow: true,
    kinds: {
      frontend: { fill: 'rgba(6, 182, 212, 0.14)', stroke: '#67e8f9' },
      backend: { fill: 'rgba(16, 185, 129, 0.14)', stroke: '#5eead4' },
      database: { fill: 'rgba(139, 92, 246, 0.16)', stroke: '#c4b5fd' },
      cloud: { fill: 'rgba(245, 158, 11, 0.14)', stroke: '#fcd34d' },
      security: { fill: 'rgba(244, 63, 94, 0.15)', stroke: '#fda4af' },
      messagebus: { fill: 'rgba(249, 115, 22, 0.14)', stroke: '#fdba74' },
      external: { fill: 'rgba(71, 85, 105, 0.28)', stroke: '#a5b4c7' },
    },
  },
  blueprint: {
    bg: '#06131f',
    grid: '#17425a',
    dot: 'rgba(102, 217, 239, 0.2)',
    panel: 'rgba(7, 27, 43, 0.94)',
    panelBorder: '#27627f',
    laneFill: 'rgba(10, 43, 66, 0.4)',
    laneStroke: '#34799a',
    excLaneFill: 'rgba(199, 76, 104, 0.14)',
    excLaneStroke: '#ff8da1',
    mask: '#0a2031',
    text: '#e3f6ff',
    muted: '#91b8ca',
    dim: '#608aa0',
    arrow: '#78a3b7',
    arrowEmphasis: '#64dfc1',
    arrowSecurity: '#ff8da1',
    arrowDashed: '#b4a8ff',
    radius: 4,
    glow: false,
    kinds: {
      frontend: { fill: 'rgba(26, 157, 193, 0.15)', stroke: '#66d9ef' },
      backend: { fill: 'rgba(31, 155, 124, 0.14)', stroke: '#69dfbd' },
      database: { fill: 'rgba(120, 105, 196, 0.15)', stroke: '#b4a8ff' },
      cloud: { fill: 'rgba(197, 145, 43, 0.14)', stroke: '#ffd166' },
      security: { fill: 'rgba(199, 76, 104, 0.15)', stroke: '#ff8da1' },
      messagebus: { fill: 'rgba(207, 112, 49, 0.14)', stroke: '#ffad66' },
      external: { fill: 'rgba(84, 119, 139, 0.2)', stroke: '#a7cad9' },
    },
  },
  light: {
    bg: '#f4f5f7',
    grid: '#e2e8f0',
    dot: '#cbd5e1',
    panel: '#ffffff',
    panelBorder: '#d1d9e4',
    laneFill: 'rgba(255, 255, 255, 0.72)',
    laneStroke: '#cbd5e1',
    excLaneFill: 'rgba(254, 226, 226, 0.55)',
    excLaneStroke: '#f43f5e',
    mask: '#ffffff',
    text: '#0f172a',
    muted: '#475569',
    dim: '#64748b',
    arrow: '#64748b',
    arrowEmphasis: '#059669',
    arrowSecurity: '#e11d48',
    arrowDashed: '#7c3aed',
    radius: 10,
    glow: false,
    kinds: {
      frontend: { fill: 'rgba(8, 145, 178, 0.1)', stroke: '#0891b2' },
      backend: { fill: 'rgba(5, 150, 105, 0.1)', stroke: '#059669' },
      database: { fill: 'rgba(124, 58, 237, 0.1)', stroke: '#7c3aed' },
      cloud: { fill: 'rgba(217, 119, 6, 0.1)', stroke: '#d97706' },
      security: { fill: 'rgba(225, 29, 72, 0.1)', stroke: '#e11d48' },
      messagebus: { fill: 'rgba(234, 88, 12, 0.1)', stroke: '#ea580c' },
      external: { fill: 'rgba(100, 116, 139, 0.12)', stroke: '#64748b' },
    },
  },
};

function esc(s: string | null | undefined): string {
  return (s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function wrapLines(text: string, maxChars: number, maxLines = 2): string[] {
  const words = text.trim().split(/\s+/);
  const lines: string[] = [];
  let cur = '';
  for (const w of words) {
    if (!cur) {
      cur = w;
    } else if ((cur + ' ' + w).length <= maxChars) {
      cur += ' ' + w;
    } else {
      lines.push(cur);
      cur = w;
      if (lines.length === maxLines - 1) break;
    }
  }
  if (cur && lines.length < maxLines) lines.push(cur);
  if (lines.length === maxLines) {
    const joined = lines.join(' ');
    if (joined.length < text.trim().length) {
      lines[maxLines - 1] = truncate(lines[maxLines - 1], Math.max(8, maxChars - 1));
    }
  }
  return lines;
}

/**
 * Generates a canonical clean SVG string (Archify "Canonical Clean Rule": no transient focus/camera/comet state).
 * Ready for `.svg` download or embedding into PRs / Docs.
 */
export function buildCanonicalSvg(scene: BizGraphScene, preset: BizPreset): string {
  const pal = PRESET_PALETTES[preset];
  const r = pal.radius;
  const headerH = 54;
  const totalH = scene.height + headerH;
  const edgeColor = (v: string): string =>
    v === 'emphasis' ? pal.arrowEmphasis : v === 'security' ? pal.arrowSecurity : v === 'dashed' ? pal.arrowDashed : pal.arrow;

  const out: string[] = [];
  out.push(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${scene.width} ${totalH}" width="${scene.width}" height="${totalH}" data-preset="${preset}">`,
  );
  out.push(`<defs>`);
  out.push(
    `<pattern id="bf-grid" width="24" height="24" patternUnits="userSpaceOnUse">${
      preset === 'blueprint'
        ? `<path d="M 24 0 L 0 0 0 24" fill="none" stroke="${pal.grid}" stroke-width="0.7" opacity="0.55"/>`
        : `<circle cx="12" cy="12" r="1.1" fill="${pal.dot}"/>`
    }</pattern>`,
  );
  for (const [k, col] of [
    ['default', pal.arrow],
    ['emphasis', pal.arrowEmphasis],
    ['security', pal.arrowSecurity],
    ['dashed', pal.arrowDashed],
  ]) {
    out.push(
      `<marker id="mk-${k}" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse"><path d="M 0 1.2 L 9 5 L 0 8.8 z" fill="${col}"/></marker>`,
    );
  }
  out.push(`</defs>`);
  out.push(`<rect width="${scene.width}" height="${totalH}" fill="${pal.bg}"/>`);
  out.push(`<rect width="${scene.width}" height="${totalH}" fill="url(#bf-grid)"/>`);

  // Header
  out.push(
    `<text x="24" y="28" font-family="ui-sans-serif,system-ui,-apple-system,sans-serif" font-size="16" font-weight="700" fill="${pal.text}">${esc(scene.title)}</text>`,
  );
  if (scene.subtitle) {
    out.push(
      `<text x="24" y="45" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" fill="${pal.muted}">${esc(truncate(scene.subtitle, 110))}</text>`,
    );
  }

  out.push(`<g transform="translate(0, ${headerH})">`);

  // Swimlanes
  for (const lane of scene.lanes) {
    const isExc = lane.variant === 'exception';
    const lFill = isExc ? pal.excLaneFill : pal.laneFill;
    const lStroke = isExc ? pal.excLaneStroke : pal.laneStroke;
    const accent = pal.kinds[lane.kind]?.stroke ?? pal.arrow;
    out.push(
      `<rect x="${lane.x}" y="${lane.y}" width="${lane.w}" height="${lane.h}" rx="${r}" fill="${lFill}" stroke="${lStroke}" stroke-width="1"${isExc ? ' stroke-dasharray="6 4"' : ''}/>`,
    );
    out.push(`<rect x="${lane.x + 8}" y="${lane.y + 10}" width="3.5" height="${lane.h - 20}" rx="2" fill="${accent}"/>`);
    const laneLines = wrapLines(lane.label, 18, 2);
    laneLines.forEach((ln, li) => {
      out.push(
        `<text x="${lane.x + 20}" y="${lane.y + lane.h / 2 - (laneLines.length - 1) * 7 + li * 15 + 4}" font-family="ui-sans-serif,system-ui,sans-serif" font-size="11.5" font-weight="700" fill="${isExc ? pal.arrowSecurity : pal.text}">${esc(ln)}</text>`,
      );
    });
  }

  // Edges
  for (const e of scene.edges) {
    const col = edgeColor(e.variant);
    const dash = e.variant === 'dashed' || e.isReturn ? ' stroke-dasharray="5 4"' : '';
    const sw = e.isMainPath ? 2 : 1.4;
    out.push(`<path d="${e.d}" fill="none" stroke="${pal.bg}" stroke-width="${sw + 3}" stroke-linecap="round" opacity="0.85"/>`);
    out.push(
      `<path d="${e.d}" fill="none" stroke="${col}" stroke-width="${sw}"${dash} stroke-linecap="round" marker-end="url(#mk-${e.variant})"/>`,
    );
    if (e.label) {
      const txt = truncate(e.label, 30);
      const pw = txt.length * 5.9 + 14;
      out.push(`<g transform="translate(${e.lx.toFixed(1)}, ${e.ly.toFixed(1)})">`);
      out.push(`<rect x="${(-pw / 2).toFixed(1)}" y="-9.5" width="${pw.toFixed(1)}" height="18" rx="9" fill="${pal.mask}" stroke="${col}" stroke-opacity="0.45" stroke-width="0.9"/>`);
      out.push(
        `<text text-anchor="middle" y="3" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="9.5" fill="${pal.muted}">${esc(txt)}</text>`,
      );
      out.push(`</g>`);
    }
  }

  // Nodes
  for (const n of scene.nodes) {
    const k = pal.kinds[n.semantic] ?? pal.kinds.frontend;
    const lines = wrapLines(n.label, Math.floor((n.w - 30) / 6.7), 2);
    out.push(`<g transform="translate(${n.x}, ${n.y})">`);
    out.push(`<rect width="${n.w}" height="${n.h}" rx="${r}" fill="${pal.mask}"/>`);
    out.push(`<rect width="${n.w}" height="${n.h}" rx="${r}" fill="${k.fill}" stroke="${k.stroke}" stroke-width="${n.isMainPath ? 1.8 : 1.25}"/>`);
    out.push(`<rect x="8" y="10" width="4" height="${n.h - 20}" rx="2" fill="${k.stroke}"/>`);
    out.push(
      `<text x="19" y="19" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="9.5" font-weight="700" fill="${k.stroke}">${esc(truncate(n.badge || n.id, 18))}</text>`,
    );
    lines.forEach((ln, i) => {
      out.push(
        `<text x="19" y="${35 + i * 14}" font-family="ui-sans-serif,system-ui,sans-serif" font-size="11.5" font-weight="600" fill="${pal.text}">${esc(ln)}</text>`,
      );
    });
    if (n.sublabel) {
      out.push(
        `<text x="19" y="${n.h - 8}" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="9.2" fill="${pal.muted}">${esc(truncate(n.sublabel, 30))}</text>`,
      );
    }
    out.push(`</g>`);
  }

  out.push(`</g></svg>`);
  return out.join('\n');
}

/**
 * Generates an Archify-style standalone offline interactive HTML artifact (`bizflow.html`).
 * Embeds the compiled Lifecycle scene, all UC Workflow scenes, Rules, APIs, Gaps, and a zero-dependency
 * interactive viewer (theme switch, Live/Still comets, pan/zoom, Passport, Upstream/Downstream Reach,
 * Route A→B tracer, `/` search, and clean SVG export).
 */
export function buildStandaloneHtml(flow: BizFlow, initialPreset: BizPreset = 'signal-flow'): string {
  const lifecycle = compileLifecycleScene(flow);
  const ucScenes = flow.useCases.map((uc) => ({
    id: uc.id,
    name: uc.name,
    status: statusOf(uc.status),
    scene: compileWorkflowScene(flow, uc),
  }));

  const payload = {
    feature: flow.feature,
    stats: flow.meta?.stats ?? {},
    lifecycle,
    ucScenes,
    useCases: flow.useCases,
    rules: flow.rules,
    apis: flow.apis,
    messages: flow.messages,
    glossary: flow.glossary,
    persistence: flow.persistence,
    gaps: flow.gaps,
    states: flow.states,
    transitions: flow.transitions,
    semanticMeta: SEMANTIC_META,
    statusMeta: STATUS_META,
    palettes: PRESET_PALETTES,
  };

  // Safe JSON script embedding (prevent `</script>` breakouts)
  const jsonSafe = JSON.stringify(payload).replace(/</g, '\\u003c').replace(/>/g, '\\u003e');
  const title = esc(flow.feature.name || flow.feature.id || 'Sơ đồ nghiệp vụ');
  const branch = flow.feature.repo?.branch ? `${flow.feature.repo.branch}${flow.feature.repo.commit ? '@' + flow.feature.repo.commit : ''}` : '';
  const highGaps = flow.gaps.filter((g) => g.severity === 'high');

  return `<!DOCTYPE html>
<html lang="vi" data-preset="${initialPreset}">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>${title} — Kounter × Archify Business Flow</title>
<style>
  :root{--bg:#030711;--panel:#081224;--border:#1d3350;--text:#f5fbff;--muted:#9eb0c7;--accent:#67e8f9;--ok:#5eead4;--warn:#fcd34d;--err:#fda4af;--violet:#c4b5fd}
  [data-preset="blueprint"]{--bg:#06131f;--panel:#071b2b;--border:#27627f;--text:#e3f6ff;--muted:#91b8ca;--accent:#66d9ef;--ok:#69dfbd;--warn:#ffd166;--err:#ff8da1;--violet:#b4a8ff}
  [data-preset="light"]{--bg:#f4f5f7;--panel:#ffffff;--border:#d1d9e4;--text:#0f172a;--muted:#475569;--accent:#0891b2;--ok:#059669;--warn:#d97706;--err:#e11d48;--violet:#7c3aed}
  *{box-sizing:border-box}
  body{margin:0;background:var(--bg);color:var(--text);font-family:ui-sans-serif,system-ui,-apple-system,Segoe UI,Roboto,sans-serif;height:100vh;display:flex;flex-direction:column;overflow:hidden}
  .mono{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}
  header{display:flex;flex-wrap:wrap;align-items:center;gap:10px;padding:10px 16px;background:var(--panel);border-bottom:1px solid var(--border)}
  h1{margin:0;font-size:15px;font-weight:700}
  .meta{font-size:11.5px;color:var(--muted)}
  .pill{display:inline-flex;align-items:center;gap:5px;padding:2px 8px;border-radius:999px;border:1px solid var(--border);font-size:11px;font-weight:600}
  .btn{background:transparent;color:var(--text);border:1px solid var(--border);border-radius:8px;padding:5px 10px;font-size:11.5px;cursor:pointer;font-weight:500}
  .btn:hover{border-color:var(--accent)}
  .btn.active{background:color-mix(in srgb,var(--accent) 18%,transparent);border-color:var(--accent);color:var(--accent)}
  .bar{display:flex;flex-wrap:wrap;align-items:center;gap:6px;padding:8px 16px;border-bottom:1px solid var(--border);background:color-mix(in srgb,var(--panel) 85%,transparent)}
  .main{flex:1;min-height:0;display:grid;grid-template-columns:1fr 340px}
  @media(max-width:960px){.main{grid-template-columns:1fr}}
  .stage{position:relative;overflow:hidden;background:var(--bg);cursor:grab}
  .stage:active{cursor:grabbing}
  .stage svg{width:100%;height:100%;display:block}
  .passport{border-left:1px solid var(--border);background:var(--panel);overflow-y:auto;padding:14px;display:flex;flex-direction:column;gap:10px}
  .passport h2{margin:0;font-size:14px}
  .sec{font-size:10.5px;font-weight:700;color:var(--muted);text-transform:uppercase;letter-spacing:.06em;margin-top:4px}
  .card{border:1px solid var(--border);border-radius:10px;padding:8px 10px;font-size:12px;line-height:1.5;background:color-mix(in srgb,var(--bg) 45%,transparent)}
  .hud{position:absolute;left:12px;bottom:12px;display:flex;flex-wrap:wrap;gap:6px;z-index:5}
  .zoom{position:absolute;right:12px;bottom:12px;display:flex;gap:4px;z-index:5}
  .table-wrap{flex:1;min-height:0;overflow:auto;padding:12px 16px}
  table{width:100%;border-collapse:collapse;font-size:12px}
  th,td{text-align:left;padding:7px 9px;border-bottom:1px solid var(--border);vertical-align:top}
  th{color:var(--muted);font-size:11px;position:sticky;top:0;background:var(--panel)}
  .banner{padding:6px 16px;font-size:11.5px;background:color-mix(in srgb,var(--err) 12%,transparent);border-bottom:1px solid color-mix(in srgb,var(--err) 35%,transparent);color:var(--err)}
  .hidden{display:none!important}
  input.search{background:var(--bg);color:var(--text);border:1px solid var(--border);border-radius:8px;padding:4px 9px;font-size:12px;min-width:190px}
</style>
</head>
<body>
<header>
  <div>
    <h1>${title}</h1>
    <div class="meta mono">${esc(flow.feature.doc?.title ?? '')}${branch ? ' · ' + esc(branch) : ''} · ${flow.useCases.length} UC · ${flow.rules.length} BR · ${flow.apis.length} API · ${flow.gaps.length} Gap</div>
  </div>
  <div style="margin-left:auto;display:flex;flex-wrap:wrap;gap:6px;align-items:center">
    <input id="q" class="search" placeholder="Tìm nhanh (/)…" aria-label="Tìm nhanh"/>
    <button class="btn" data-set-preset="signal-flow">Signal Flow</button>
    <button class="btn" data-set-preset="blueprint">Blueprint</button>
    <button class="btn" data-set-preset="light">Light</button>
    <button id="btn-live" class="btn active">● Live</button>
    <button id="btn-svg" class="btn">Tải SVG</button>
  </div>
</header>
${highGaps.length > 0 ? `<div class="banner"><strong>${highGaps.length} Gap ưu tiên cao:</strong> ${highGaps.slice(0, 3).map((g) => esc(g.title)).join(' · ')}</div>` : ''}
<div class="bar">
  <button class="btn active" data-tab="lifecycle">Luồng màn hình</button>
  <button class="btn" data-tab="workflow">Swimlane UC</button>
  <button class="btn" data-tab="rules">Quy tắc (${flow.rules.length})</button>
  <button class="btn" data-tab="apis">API &amp; lỗi (${flow.apis.length})</button>
  <button class="btn" data-tab="gaps">Gap (${flow.gaps.length})</button>
  <select id="uc-sel" class="btn hidden" aria-label="Chọn UC">${ucScenes.map((u) => `<option value="${esc(u.id)}">${esc(u.id)} — ${esc(truncate(u.name, 46))}</option>`).join('')}</select>
  <button id="btn-route" class="btn" style="margin-left:auto">Dò luồng A → B</button>
  <button id="btn-clear" class="btn hidden">Xoá lọc</button>
</div>
<div id="graph-shell" class="main">
  <div id="stage" class="stage">
    <svg id="svg"></svg>
    <div id="hud" class="hud"></div>
    <div class="zoom">
      <button id="z-out" class="btn">−</button>
      <button id="z-fit" class="btn">Fit</button>
      <button id="z-in" class="btn">+</button>
    </div>
  </div>
  <aside id="passport" class="passport">
    <div class="meta">Bấm vào bất kỳ node nào trên sơ đồ để mở Semantic Passport, xem Upstream / Downstream và mã nguồn.</div>
  </aside>
</div>
<div id="table-shell" class="table-wrap hidden"></div>
<script id="bizflow-data" type="application/json">${jsonSafe}</script>
<script>
(function(){
  const DATA = JSON.parse(document.getElementById('bizflow-data').textContent);
  let preset = document.documentElement.getAttribute('data-preset') || 'signal-flow';
  let tab = 'lifecycle', ucId = DATA.ucScenes[0]?.id || '', live = true;
  let selectedId = null, reach = null, routeMode = null, routeFrom = null, routeRes = null;
  let cam = { x: 0, y: 0, k: 1 }, dragging = null;

  const svg = document.getElementById('svg');
  const stage = document.getElementById('stage');
  const passport = document.getElementById('passport');
  const hud = document.getElementById('hud');
  const ucSel = document.getElementById('uc-sel');
  const graphShell = document.getElementById('graph-shell');
  const tableShell = document.getElementById('table-shell');
  const btnClear = document.getElementById('btn-clear');

  function esc(s){return String(s??'').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');}
  function scene(){ return tab === 'workflow' ? (DATA.ucScenes.find(u=>u.id===ucId)||DATA.ucScenes[0])?.scene : DATA.lifecycle; }
  function pal(){ return DATA.palettes[preset] || DATA.palettes['signal-flow']; }
  function bfs(sc, origin, dir){
    const nodes = new Set([origin]), edges = new Set(), q = [origin];
    while(q.length){
      const cur = q.shift();
      for(const e of sc.edges){
        const hit = dir==='downstream' ? e.from===cur : e.to===cur;
        if(!hit) continue;
        const nxt = dir==='downstream' ? e.to : e.from;
        edges.add(e.id);
        if(!nodes.has(nxt)){ nodes.add(nxt); q.push(nxt); }
      }
    }
    return { origin, dir, nodes, edges };
  }
  function shortest(sc, a, b){
    if(a===b) return null;
    const prevN = new Map([[a, null]]), prevE = new Map(), q=[a];
    while(q.length){
      const u = q.shift(); if(u===b) break;
      for(const e of sc.edges){
        if(e.from!==u || e.from===e.to) continue;
        if(!prevN.has(e.to)){ prevN.set(e.to,u); prevE.set(e.to,e.id); q.push(e.to); }
      }
    }
    if(!prevN.has(b)) return null;
    const nodes=[], edges=[]; let cur=b;
    while(cur){ nodes.unshift(cur); if(prevE.has(cur)) edges.unshift(prevE.get(cur)); cur=prevN.get(cur); }
    return { nodes, edges };
  }
  function fit(){
    const sc = scene(); if(!sc) return;
    const r = stage.getBoundingClientRect();
    const k = Math.min(1.15, Math.max(0.35, Math.min((r.width-48)/sc.width, (r.height-48)/sc.height)));
    cam = { k, x: (r.width - sc.width*k)/2, y: (r.height - sc.height*k)/2 };
    applyCam();
  }
  function applyCam(){
    const vp = svg.querySelector('#vp');
    if(vp) vp.setAttribute('transform', 'translate('+cam.x+','+cam.y+') scale('+cam.k+')');
  }
  function edgeColor(p, v){ return v==='emphasis'?p.arrowEmphasis:v==='security'?p.arrowSecurity:v==='dashed'?p.arrowDashed:p.arrow; }

  function render(){
    const sc = scene(); if(!sc) return;
    const p = pal(), r = p.radius;
    const activeNodes = routeRes ? new Set(routeRes.nodes) : reach ? reach.nodes : selectedId ? new Set([selectedId, ...sc.edges.filter(e=>e.from===selectedId||e.to===selectedId).flatMap(e=>[e.from,e.to])]) : null;
    const activeEdges = routeRes ? new Set(routeRes.edges) : reach ? reach.edges : selectedId ? new Set(sc.edges.filter(e=>e.from===selectedId||e.to===selectedId).map(e=>e.id)) : null;
    btnClear.classList.toggle('hidden', !(selectedId||reach||routeMode||routeRes));

    let s = '<defs>';
    s += '<pattern id="g" width="24" height="24" patternUnits="userSpaceOnUse">'+(preset==='blueprint'?'<path d="M24 0L0 0 0 24" fill="none" stroke="'+p.grid+'" stroke-width=".7" opacity=".55"/>':'<circle cx="12" cy="12" r="1.1" fill="'+p.dot+'"/>')+'</pattern>';
    for(const [k,c] of [['default',p.arrow],['emphasis',p.arrowEmphasis],['security',p.arrowSecurity],['dashed',p.arrowDashed],['reach-up','#a78bfa'],['reach-down','#34d399']]){
      s += '<marker id="m-'+k+'" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse"><path d="M0 1.2L9 5 0 8.8z" fill="'+c+'"/></marker>';
    }
    s += '</defs><rect width="100%" height="100%" fill="url(#g)"/><g id="vp" transform="translate('+cam.x+','+cam.y+') scale('+cam.k+')">';

    for(const l of sc.lanes){
      const ex = l.variant==='exception', ac = (p.kinds[l.kind]||p.kinds.frontend).stroke;
      s += '<rect x="'+l.x+'" y="'+l.y+'" width="'+l.w+'" height="'+l.h+'" rx="'+r+'" fill="'+(ex?p.excLaneFill:p.laneFill)+'" stroke="'+(ex?p.excLaneStroke:p.laneStroke)+'"'+(ex?' stroke-dasharray="6 4"':'')+'/>';
      s += '<rect x="'+(l.x+8)+'" y="'+(l.y+10)+'" width="3.5" height="'+(l.h-20)+'" rx="2" fill="'+ac+'"/>';
      s += '<text x="'+(l.x+20)+'" y="'+(l.y+l.h/2+4)+'" font-size="11.5" font-weight="700" fill="'+(ex?p.arrowSecurity:p.text)+'">'+esc(l.label)+'</text>';
    }
    for(const e of sc.edges){
      const dim = activeEdges && !activeEdges.has(e.id);
      const col = reach && activeEdges?.has(e.id) ? (reach.dir==='upstream'?'#a78bfa':'#34d399') : edgeColor(p, e.variant);
      const mk = reach && activeEdges?.has(e.id) ? (reach.dir==='upstream'?'reach-up':'reach-down') : e.variant;
      const dash = (e.variant==='dashed'||e.isReturn)?' stroke-dasharray="5 4"':'';
      s += '<g opacity="'+(dim?0.16:0.95)+'">';
      s += '<path d="'+e.d+'" fill="none" stroke="'+p.bg+'" stroke-width="4.5" opacity=".8"/>';
      s += '<path id="ep-'+esc(e.id)+'" d="'+e.d+'" fill="none" stroke="'+col+'" stroke-width="'+(e.isMainPath||(!dim&&activeEdges)?2:1.4)+'"'+dash+' marker-end="url(#m-'+mk+')"/>';
      if(live && !dim && (e.isMainPath || activeEdges)){
        s += '<circle r="3" fill="'+col+'"><animateMotion dur="'+(2.4+(e.order%4)*0.35)+'s" repeatCount="indefinite"><mpath href="#ep-'+esc(e.id)+'"/></animateMotion></circle>';
      }
      if(e.label){
        const t = e.label.length>28?e.label.slice(0,27)+'…':e.label, pw = t.length*5.8+12;
        s += '<g transform="translate('+e.lx+','+e.ly+')"><rect x="'+(-pw/2)+'" y="-9" width="'+pw+'" height="17" rx="8.5" fill="'+p.mask+'" stroke="'+col+'" stroke-opacity=".45"/><text text-anchor="middle" y="3" font-size="9.5" class="mono" fill="'+p.muted+'">'+esc(t)+'</text></g>';
      }
      s += '</g>';
    }
    for(const n of sc.nodes){
      const k = p.kinds[n.semantic] || p.kinds.frontend;
      const dim = activeNodes && !activeNodes.has(n.id);
      const isSel = selectedId===n.id || routeFrom===n.id;
      const stroke = isSel ? p.kinds.frontend.stroke : k.stroke;
      s += '<g data-node="'+esc(n.id)+'" transform="translate('+n.x+','+n.y+')" opacity="'+(dim?0.2:1)+'" style="cursor:pointer">';
      s += '<rect width="'+n.w+'" height="'+n.h+'" rx="'+r+'" fill="'+p.mask+'"/>';
      s += '<rect width="'+n.w+'" height="'+n.h+'" rx="'+r+'" fill="'+k.fill+'" stroke="'+stroke+'" stroke-width="'+(isSel?2.5:1.4)+'"/>';
      s += '<rect x="8" y="10" width="4" height="'+(n.h-20)+'" rx="2" fill="'+k.stroke+'"/>';
      s += '<text x="19" y="19" font-size="9.5" font-weight="700" class="mono" fill="'+k.stroke+'">'+esc(n.badge||n.id)+'</text>';
      if(n.srcCount>0){
        s += '<rect x="'+(n.w-48)+'" y="7" width="40" height="14" rx="7" fill="'+p.mask+'" stroke="'+p.arrowEmphasis+'" stroke-opacity=".6"/>';
        s += '<text x="'+(n.w-28)+'" y="17" text-anchor="middle" font-size="8.5" font-weight="700" class="mono" fill="'+p.arrowEmphasis+'">SRC '+n.srcCount+'</text>';
      }
      const lb = n.label.length>28?n.label.slice(0,27)+'…':n.label;
      s += '<text x="19" y="39" font-size="11.5" font-weight="600" fill="'+p.text+'">'+esc(lb)+'</text>';
      if(n.sublabel) s += '<text x="19" y="'+(n.h-9)+'" font-size="9.5" class="mono" fill="'+p.muted+'">'+esc(n.sublabel.slice(0,30))+'</text>';
      s += '</g>';
    }
    s += '</g>';
    svg.innerHTML = s;
    svg.querySelectorAll('[data-node]').forEach(el=>el.addEventListener('click', ev=>{
      ev.stopPropagation(); onNodeClick(el.getAttribute('data-node'));
    }));
    renderHud(sc);
  }

  function renderHud(sc){
    let h = '';
    if(routeMode==='source') h += '<span class="pill" style="border-color:var(--accent);color:var(--accent)">Dò luồng: Chọn node Bắt đầu (A)</span>';
    else if(routeMode==='target') h += '<span class="pill" style="border-color:var(--accent);color:var(--accent)">Từ '+esc(routeFrom)+' → Chọn node Đích (B)</span>';
    else if(routeRes) h += '<span class="pill" style="border-color:var(--ok);color:var(--ok)">Tuyến '+routeRes.edges.length+' chặng: '+routeRes.nodes.map(esc).join(' → ')+'</span>';
    else if(reach) h += '<span class="pill" style="border-color:'+(reach.dir==='upstream'?'var(--violet)':'var(--ok)')+'">'+(reach.dir==='upstream'?'← Upstream':'Downstream →')+' ('+(reach.nodes.size-1)+' node, '+reach.edges.size+' liên kết)</span>';
    hud.innerHTML = h;
  }

  function findDetail(id){
    const st = DATA.states.find(x=>x.id===id); if(st) return { title: st.name||st.id, sub: 'Màn '+st.screen, code: st.code, extra: '' };
    for(const u of DATA.useCases){
      if(u.id===id) return { title: u.name, sub: u.trigger||'', code: u.code, extra: u.purpose||'' };
      const sp = u.steps.find(x=>x.id===id); if(sp) return { title: 'Bước '+sp.n+': '+sp.action, sub: sp.detail||'', code: sp.code, extra: sp.note||'' };
      const br = [...u.exceptions,...u.alternates].find(x=>x.id===id); if(br) return { title: br.label+': '+br.when, sub: br.then||'', code: br.code, extra: br.note||br.ui?.text||'' };
    }
    return { title: id, sub: '', code: null, extra: '' };
  }

  function renderPassport(id){
    const sc = scene(); if(!id || !sc){ passport.innerHTML='<div class="meta">Bấm vào node trên sơ đồ để xem Semantic Passport.</div>'; return; }
    const d = findDetail(id);
    const up = bfs(sc, id, 'upstream'), dn = bfs(sc, id, 'downstream');
    const codes = Array.isArray(d.code)?d.code:d.code?[d.code]:[];
    const outs = sc.edges.filter(e=>e.from===id), ins = sc.edges.filter(e=>e.to===id);
    passport.innerHTML =
      '<div class="mono" style="font-size:11px;color:var(--accent);font-weight:700">'+esc(id)+'</div>'+
      '<h2>'+esc(d.title)+'</h2>'+
      '<div style="display:flex;gap:6px;flex-wrap:wrap">'+
        '<button class="btn" id="p-up" style="color:var(--violet)">← Upstream ('+(up.nodes.size-1)+')</button>'+
        '<button class="btn" id="p-dn" style="color:var(--ok)">Downstream ('+(dn.nodes.size-1)+') →</button>'+
      '</div>'+
      (d.sub?'<div class="sec">Mô tả</div><div class="card">'+esc(d.sub)+'</div>':'')+
      (d.extra?'<div class="sec">Ghi chú</div><div class="card" style="border-color:var(--warn);color:var(--warn)">'+esc(d.extra)+'</div>':'')+
      (codes.length?'<div class="sec">Bằng chứng Code (SRC '+codes.length+')</div>'+codes.map(c=>'<div class="card mono" style="font-size:11px;word-break:break-all">'+esc(c)+'</div>').join(''):'')+
      (outs.length?'<div class="sec">Đi ra ('+outs.length+')</div>'+outs.map(e=>'<div class="card" style="cursor:pointer" data-jump="'+esc(e.to)+'"><span class="mono" style="color:var(--accent)">→ '+esc(e.to)+'</span> '+(e.label?esc(e.label):'')+'</div>').join(''):'')+
      (ins.length?'<div class="sec">Đi vào ('+ins.length+')</div>'+ins.map(e=>'<div class="card" style="cursor:pointer" data-jump="'+esc(e.from)+'"><span class="mono" style="color:var(--violet)">← '+esc(e.from)+'</span> '+(e.label?esc(e.label):'')+'</div>').join(''):'');
    document.getElementById('p-up').onclick=()=>{ reach = reach?.dir==='upstream'&&reach.origin===id?null:up; routeRes=null; render(); };
    document.getElementById('p-dn').onclick=()=>{ reach = reach?.dir==='downstream'&&reach.origin===id?null:dn; routeRes=null; render(); };
    passport.querySelectorAll('[data-jump]').forEach(el=>el.onclick=()=>onNodeClick(el.getAttribute('data-jump')));
  }

  function onNodeClick(id){
    const sc = scene();
    if(routeMode==='source'){ routeFrom=id; routeMode='target'; selectedId=id; render(); renderPassport(id); return; }
    if(routeMode==='target'){ routeRes=shortest(sc, routeFrom, id); routeMode=routeRes?'result':'target'; selectedId=id; render(); renderPassport(id); return; }
    selectedId = id; reach = null; routeRes = null; render(); renderPassport(id);
  }

  function renderTable(){
    if(tab==='rules'){
      tableShell.innerHTML = '<table><thead><tr><th>ID</th><th>UC</th><th>Owner</th><th>Nội dung</th><th>Trạng thái</th></tr></thead><tbody>'+
        DATA.rules.map(r=>'<tr><td class="mono">'+esc(r.id)+'</td><td class="mono">'+esc((r.uc||[]).join(','))+'</td><td>'+esc(r.owner||'—')+'</td><td>'+esc(r.statement)+(r.impl?.note?'<div style="color:var(--warn)">↳ '+esc(r.impl.note)+'</div>':'')+'</td><td>'+esc(r.impl?.status||'UNKNOWN')+'</td></tr>').join('')+'</tbody></table>';
    } else if(tab==='apis'){
      tableShell.innerHTML = '<table><thead><tr><th>ID</th><th>Endpoint</th><th>Dùng ở</th><th>Mã lỗi</th></tr></thead><tbody>'+
        DATA.apis.map(a=>'<tr><td class="mono">'+esc(a.id)+'</td><td class="mono">'+esc((a.method||'')+' '+(a.path||''))+'</td><td class="mono">'+esc((a.usedBy||[]).join(', '))+'</td><td>'+(a.errors||[]).map(e=>'<div class="mono"><b>'+esc(e.errorCode||e.code)+'</b>: '+esc(e.meaning)+'</div>').join('')+'</td></tr>').join('')+'</tbody></table>';
    } else {
      tableShell.innerHTML = '<table><thead><tr><th>Mức</th><th>Loại</th><th>Ref</th><th>Nội dung</th></tr></thead><tbody>'+
        DATA.gaps.map(g=>'<tr><td>'+esc(g.severity)+'</td><td>'+esc(g.kind)+'</td><td class="mono">'+esc(g.ref)+'</td><td>'+esc(g.title)+(g.note?'<div class="meta">'+esc(g.note)+'</div>':'')+'</td></tr>').join('')+'</tbody></table>';
    }
  }

  document.querySelectorAll('[data-set-preset]').forEach(b=>b.onclick=()=>{
    preset = b.getAttribute('data-set-preset'); document.documentElement.setAttribute('data-preset', preset);
    document.querySelectorAll('[data-set-preset]').forEach(x=>x.classList.toggle('active', x===b)); render();
  });
  document.querySelectorAll('[data-tab]').forEach(b=>b.onclick=()=>{
    tab = b.getAttribute('data-tab');
    document.querySelectorAll('[data-tab]').forEach(x=>x.classList.toggle('active', x===b));
    const isGraph = tab==='lifecycle'||tab==='workflow';
    graphShell.classList.toggle('hidden', !isGraph);
    tableShell.classList.toggle('hidden', isGraph);
    ucSel.classList.toggle('hidden', tab!=='workflow');
    selectedId=null; reach=null; routeMode=null; routeRes=null;
    if(isGraph){ render(); fit(); renderPassport(null); } else renderTable();
  });
  ucSel.onchange=()=>{ ucId=ucSel.value; selectedId=null; reach=null; routeRes=null; render(); fit(); renderPassport(null); };
  document.getElementById('btn-live').onclick=function(){ live=!live; this.classList.toggle('active',live); this.textContent=live?'● Live':'○ Still'; render(); };
  document.getElementById('btn-route').onclick=()=>{ routeMode=routeMode?null:'source'; routeFrom=null; routeRes=null; reach=null; render(); };
  btnClear.onclick=()=>{ selectedId=null; reach=null; routeMode=null; routeFrom=null; routeRes=null; render(); renderPassport(null); };
  document.getElementById('z-in').onclick=()=>{ cam.k=Math.min(2.4,cam.k*1.2); applyCam(); };
  document.getElementById('z-out').onclick=()=>{ cam.k=Math.max(0.3,cam.k/1.2); applyCam(); };
  document.getElementById('z-fit').onclick=fit;
  stage.addEventListener('pointerdown', e=>{ if(e.target.closest('[data-node]')) return; dragging={x:e.clientX-cam.x,y:e.clientY-cam.y}; });
  window.addEventListener('pointermove', e=>{ if(!dragging) return; cam.x=e.clientX-dragging.x; cam.y=e.clientY-dragging.y; applyCam(); });
  window.addEventListener('pointerup', ()=>{ dragging=null; });
  stage.addEventListener('wheel', e=>{ e.preventDefault(); const f=e.deltaY<0?1.1:0.9; cam.k=Math.min(2.4,Math.max(0.3,cam.k*f)); applyCam(); }, {passive:false});
  document.getElementById('q').addEventListener('keydown', e=>{
    if(e.key!=='Enter') return;
    const q=e.target.value.trim().toLowerCase(), sc=scene(); if(!q||!sc) return;
    const hit=sc.nodes.find(n=>(n.id+' '+n.label+' '+(n.sublabel||'')).toLowerCase().includes(q));
    if(hit){ onNodeClick(hit.id); }
  });
  window.addEventListener('keydown', e=>{ if(e.key==='/' && document.activeElement.tagName!=='INPUT'){ e.preventDefault(); document.getElementById('q').focus(); } if(e.key==='Escape'){ btnClear.click(); } });
  document.getElementById('btn-svg').onclick=()=>{
    const blob=new Blob([svg.outerHTML],{type:'image/svg+xml'}); const a=document.createElement('a'); a.href=URL.createObjectURL(blob); a.download='bizflow-'+tab+'.svg'; a.click();
  };

  document.querySelector('[data-set-preset="'+preset+'"]')?.classList.add('active');
  render(); setTimeout(fit, 30);
})();
</script>
</body>
</html>`;
}
