// Sơ đồ nghiệp vụ (Business Flow) — types + pure helpers shared by the Bizflow views.

export type BizStatus = 'DONE' | 'PARTIAL' | 'DEVIATION' | 'MISSING' | 'BE_ONLY' | 'EXTRA' | 'UNKNOWN';
export type CodeRefs = string | string[] | null | undefined;

export interface BizActor {
  id: string;
  name: string;
  kind?: 'human' | 'frontend' | 'backend' | 'external' | string;
}

export interface BizStep {
  id: string;
  n?: number;
  lane?: string | null;
  to?: string | null;
  via?: string[];
  action: string;
  detail?: string;
  rules?: string[];
  api?: string[] | string;
  state?: unknown;
  outcome?: string | null;
  code?: CodeRefs;
  note?: string | null;
  status?: BizStatus;
}

export interface BizBranch {
  id: string;
  label?: string;
  at?: string | null;
  when: string;
  then?: string;
  detail?: string;
  ui?: { type?: string; msg?: string | null; text?: string | null };
  recovery?: string | null;
  apiError?: string | null;
  outcome?: string | null;
  rules?: string[];
  api?: string[] | string;
  code?: CodeRefs;
  note?: string | null;
  status?: BizStatus;
}

export interface BizTable {
  title?: string;
  header: string[];
  rows: string[][];
}

export interface BizUseCase {
  id: string;
  name: string;
  heading?: string;
  actor?: string;
  secondaryActors?: string | null;
  purpose?: string | null;
  trigger?: string | null;
  pre?: string | null;
  post?: string | null;
  status?: BizStatus;
  tlnv?: {
    source?: string;
    line?: number;
    main?: string | null;
    alternate?: string | null;
    exception?: string | null;
    rules?: string | null;
  };
  steps: BizStep[];
  sequence?: BizStep[] | null;
  alternates: BizBranch[];
  exceptions: BizBranch[];
  rules?: string[];
  screens?: string[];
  figma?: string[];
  links?: string[];
  notes?: string[];
  tables?: BizTable[];
  code?: CodeRefs;
  note?: string | null;
}

export interface BizRule {
  id: string;
  origId?: string;
  uc?: string[];
  title?: string | null;
  type?: string;
  statement: string;
  owner?: 'FE' | 'BE' | 'BOTH' | string | null;
  impl?: { status?: BizStatus; code?: CodeRefs; note?: string | null };
}

export interface BizApiError {
  errorCode?: string;
  code?: string;
  meaning?: string;
  handledBy?: string;
  ui?: string;
}

export interface BizApi {
  id: string;
  method?: string;
  path?: string;
  req?: string[] | string;
  res?: string[] | string;
  usedBy?: string[];
  errors?: BizApiError[];
  code?: CodeRefs;
  note?: string | null;
}

export interface BizMessage {
  id: string;
  tlnv?: string | null;
  code?: string | null;
  i18nKey?: string | null;
  match?: boolean | null;
  usedBy?: string[];
}

export interface BizState {
  id: string;
  name?: string;
  screen?: string;
  kind?: 'normal' | 'loading' | 'external' | 'terminal' | string;
  code?: CodeRefs;
}

export interface BizTransition {
  from: string;
  to: string;
  trigger?: string;
  guard?: string;
  uc?: string;
  code?: CodeRefs;
}

export interface BizScreenField {
  no?: string;
  name?: string;
  component?: string;
  required?: string;
  default?: string;
  rule?: string;
  section?: boolean;
}

export interface BizScreen {
  id: string;
  name: string;
  uc?: string[];
  blocks?: { id: string; name: string; fields: BizScreenField[] }[];
  figma?: string[];
}

export interface BizGap {
  id: string;
  ref?: string;
  kind?: string;
  severity?: 'high' | 'medium' | 'low' | string;
  title: string;
  note?: string | null;
  source?: string;
}

export interface BizGlossary {
  term: string;
  formula?: string;
  fields?: string[];
  owner?: string;
}

export interface BizPersistence {
  key: string;
  storage?: string[] | string;
  payload?: string;
  clearedBy?: string;
  risk?: string | null;
}

export interface BizFlow {
  version?: number;
  feature: {
    id?: string;
    name?: string;
    doc?: { title?: string; version?: string | null; sources?: { name: string; path: string }[]; diagrams?: string[] };
    repo?: { path?: string; branch?: string | null; commit?: string | null; root?: string | null };
  };
  glossary: BizGlossary[];
  actors: BizActor[];
  screens: BizScreen[];
  states: BizState[];
  transitions: BizTransition[];
  useCases: BizUseCase[];
  rules: BizRule[];
  apis: BizApi[];
  messages: BizMessage[];
  persistence: BizPersistence[];
  gaps: BizGap[];
  meta?: {
    parsedAt?: string;
    mappedAt?: string | null;
    updatedAt?: string;
    stats?: {
      useCases?: number;
      steps?: number;
      branches?: number;
      rules?: number;
      apis?: number;
      gaps?: number;
      byStatus?: Record<string, number>;
      gapsBySeverity?: Record<string, number>;
    };
  };
}

export interface BizValidationIssue {
  level: 'error' | 'warning';
  at: string;
  message: string;
}

export interface BizValidation {
  ok: boolean;
  errors: number;
  warnings: number;
  checkedRefs: number;
  brokenRefs: number;
  issues: BizValidationIssue[];
}

export interface BizflowResponse {
  ok: boolean;
  exists: boolean;
  flow: BizFlow | null;
  validation: BizValidation | null;
  path: string;
  tlnvCount: number;
}

export type BizSelectionKind = 'uc' | 'step' | 'branch' | 'rule' | 'api' | 'state' | 'message' | 'gap';
export interface BizSelection {
  kind: BizSelectionKind;
  id: string;
}

export type BadgeTone = 'neutral' | 'accent' | 'orchid' | 'indigo' | 'fuchsia' | 'success' | 'warning' | 'danger' | 'info';

export const STATUS_META: Record<BizStatus, { label: string; tone: BadgeTone; color: string }> = {
  DONE: { label: 'Đã làm', tone: 'success', color: 'var(--success)' },
  PARTIAL: { label: 'Một phần', tone: 'warning', color: 'var(--warning)' },
  DEVIATION: { label: 'Lệch TLNV', tone: 'fuchsia', color: 'var(--fuchsia)' },
  MISSING: { label: 'Chưa làm', tone: 'danger', color: 'var(--danger)' },
  BE_ONLY: { label: 'BE làm', tone: 'info', color: 'var(--info)' },
  EXTRA: { label: 'Làm thêm', tone: 'indigo', color: 'var(--indigo)' },
  UNKNOWN: { label: 'Chưa map', tone: 'neutral', color: 'var(--fg-subtle)' },
};

export const STATUS_ORDER: BizStatus[] = ['DONE', 'PARTIAL', 'DEVIATION', 'MISSING', 'BE_ONLY', 'EXTRA', 'UNKNOWN'];

export function statusOf(s: string | null | undefined): BizStatus {
  const up = (s || 'UNKNOWN').toUpperCase();
  return (STATUS_ORDER as string[]).includes(up) ? (up as BizStatus) : 'UNKNOWN';
}

export const SEVERITY_META: Record<string, { label: string; tone: BadgeTone }> = {
  high: { label: 'Cao', tone: 'danger' },
  medium: { label: 'Trung bình', tone: 'warning' },
  low: { label: 'Thấp', tone: 'neutral' },
};

export function asList(v: string[] | string | null | undefined): string[] {
  if (Array.isArray(v)) return v.filter((x) => typeof x === 'string' && x.length > 0);
  if (typeof v === 'string' && v.trim()) return [v];
  return [];
}

export function truncate(s: string | null | undefined, n: number): string {
  const t = (s ?? '').trim();
  return t.length > n ? `${t.slice(0, n - 1).trimEnd()}…` : t;
}

export function emptyFlow(): BizFlow {
  return {
    feature: {},
    glossary: [],
    actors: [],
    screens: [],
    states: [],
    transitions: [],
    useCases: [],
    rules: [],
    apis: [],
    messages: [],
    persistence: [],
    gaps: [],
  };
}

/** Indexes every addressable item by id (UC, step, branch, rule, api, state, message, gap). */
export function indexFlow(flow: BizFlow): Map<string, { kind: BizSelectionKind; item: unknown; uc?: BizUseCase }> {
  const map = new Map<string, { kind: BizSelectionKind; item: unknown; uc?: BizUseCase }>();
  for (const uc of flow.useCases) {
    map.set(uc.id, { kind: 'uc', item: uc, uc });
    for (const s of uc.steps ?? []) map.set(s.id, { kind: 'step', item: s, uc });
    for (const b of [...(uc.alternates ?? []), ...(uc.exceptions ?? [])]) map.set(b.id, { kind: 'branch', item: b, uc });
  }
  for (const r of flow.rules) map.set(r.id, { kind: 'rule', item: r });
  for (const a of flow.apis) map.set(a.id, { kind: 'api', item: a });
  for (const s of flow.states) map.set(s.id, { kind: 'state', item: s });
  for (const m of flow.messages) map.set(m.id, { kind: 'message', item: m });
  for (const g of flow.gaps) map.set(g.id, { kind: 'gap', item: g });
  return map;
}

// ---------------------------------------------------------------------------------------------
// Journey graph (state machine or UC chain fallback) + layered layout
// ---------------------------------------------------------------------------------------------

export interface JourneyNode {
  id: string;
  label: string;
  sub?: string;
  kind: string;
  status?: BizStatus;
  selectKind: BizSelectionKind;
}

export interface JourneyEdge {
  from: string;
  to: string;
  label?: string;
  guard?: string;
  inferred?: boolean;
}

export function deriveJourney(flow: BizFlow): { nodes: JourneyNode[]; edges: JourneyEdge[]; inferred: boolean } {
  if (flow.states.length > 0) {
    const nodes = flow.states.map<JourneyNode>((s) => ({
      id: s.id,
      label: s.name || s.id,
      sub: s.screen,
      kind: s.kind || 'normal',
      selectKind: 'state',
    }));
    const ids = new Set(nodes.map((n) => n.id));
    const edges = flow.transitions
      .filter((t) => ids.has(t.from) && ids.has(t.to))
      .map<JourneyEdge>((t) => ({ from: t.from, to: t.to, label: t.trigger, guard: t.guard }));
    return { nodes, edges, inferred: false };
  }
  const nodes = flow.useCases.map<JourneyNode>((uc) => ({
    id: uc.id,
    label: uc.name,
    sub: uc.id,
    kind: 'uc',
    status: statusOf(uc.status),
    selectKind: 'uc',
  }));
  const edges: JourneyEdge[] = [];
  for (let i = 0; i + 1 < nodes.length; i++) {
    edges.push({
      from: nodes[i].id,
      to: nodes[i + 1].id,
      label: truncate(flow.useCases[i + 1].trigger, 40),
      inferred: true,
    });
  }
  return { nodes, edges, inferred: true };
}

export interface LayoutResult {
  pos: Map<string, { x: number; y: number }>;
  width: number;
  height: number;
  back: Set<number>;
}

/** Left→right longest-path layering; back edges (cycles) are flagged and drawn as arcs. */
export function layoutGraph(
  nodes: { id: string }[],
  edges: { from: string; to: string }[],
  opts: { w: number; h: number; gapX: number; gapY: number; pad: number },
): LayoutResult {
  const order = new Map(nodes.map((n, i) => [n.id, i]));
  const out = new Map<string, number[]>();
  edges.forEach((e, i) => {
    if (!order.has(e.from) || !order.has(e.to)) return;
    out.set(e.from, [...(out.get(e.from) ?? []), i]);
  });
  const indeg = new Map<string, number>(nodes.map((n) => [n.id, 0]));
  for (const e of edges) if (indeg.has(e.to) && e.from !== e.to) indeg.set(e.to, (indeg.get(e.to) ?? 0) + 1);

  // DFS to find back edges.
  const back = new Set<number>();
  const color = new Map<string, number>();
  const visit = (id: string): void => {
    color.set(id, 1);
    for (const ei of out.get(id) ?? []) {
      const t = edges[ei].to;
      if (t === id) {
        back.add(ei);
        continue;
      }
      const c = color.get(t) ?? 0;
      if (c === 1) back.add(ei);
      else if (c === 0) visit(t);
    }
    color.set(id, 2);
  };
  const roots = nodes.filter((n) => (indeg.get(n.id) ?? 0) === 0).map((n) => n.id);
  for (const r of roots.length > 0 ? roots : nodes.slice(0, 1).map((n) => n.id)) if (!color.get(r)) visit(r);
  for (const n of nodes) if (!color.get(n.id)) visit(n.id);

  // Longest path layering over forward edges (Kahn).
  const layer = new Map<string, number>(nodes.map((n) => [n.id, 0]));
  const fIn = new Map<string, number>(nodes.map((n) => [n.id, 0]));
  edges.forEach((e, i) => {
    if (!back.has(i) && fIn.has(e.to) && order.has(e.from)) fIn.set(e.to, (fIn.get(e.to) ?? 0) + 1);
  });
  const queue = nodes.filter((n) => (fIn.get(n.id) ?? 0) === 0).map((n) => n.id);
  while (queue.length > 0) {
    const id = queue.shift() as string;
    for (const ei of out.get(id) ?? []) {
      if (back.has(ei)) continue;
      const t = edges[ei].to;
      layer.set(t, Math.max(layer.get(t) ?? 0, (layer.get(id) ?? 0) + 1));
      const left = (fIn.get(t) ?? 1) - 1;
      fIn.set(t, left);
      if (left === 0) queue.push(t);
    }
  }

  // Wrap very long chains (UC fallback) into rows of max 5 columns.
  const maxLayer = Math.max(0, ...layer.values());
  const wrap = maxLayer >= 6 && edges.every((_, i) => !back.has(i)) && nodes.length === maxLayer + 1;
  const cols = wrap ? 5 : maxLayer + 1;
  const rowsInLayer = new Map<number, number>();
  const pos = new Map<string, { x: number; y: number }>();
  for (const n of nodes) {
    const l = layer.get(n.id) ?? 0;
    let col = l;
    let row: number;
    if (wrap) {
      col = l % cols;
      row = Math.floor(l / cols);
    } else {
      row = rowsInLayer.get(l) ?? 0;
      rowsInLayer.set(l, row + 1);
    }
    pos.set(n.id, { x: opts.pad + col * (opts.w + opts.gapX), y: opts.pad + row * (opts.h + opts.gapY) });
  }
  const maxRow = Math.max(0, ...[...pos.values()].map((p) => p.y));
  return {
    pos,
    width: opts.pad * 2 + cols * opts.w + Math.max(0, cols - 1) * opts.gapX,
    height: maxRow + opts.h + opts.pad + 40,
    back,
  };
}

// ---------------------------------------------------------------------------------------------
// Markdown + Mermaid export
// ---------------------------------------------------------------------------------------------

function mm(s: string | null | undefined, n = 60): string {
  return truncate((s ?? '').replace(/[;:"`{}<>#|]/g, ' ').replace(/\s+/g, ' '), n);
}

function cell(s: string | null | undefined, n = 160): string {
  return truncate((s ?? '').replace(/\|/g, '\\|').replace(/\s+/g, ' '), n);
}

function refs(c: CodeRefs): string {
  return asList(c as string[] | string | null | undefined)
    .map((r) => `\`${r}\``)
    .join('<br>');
}

export function journeyMermaid(flow: BizFlow): string {
  const { nodes, edges, inferred } = deriveJourney(flow);
  const alias = new Map(nodes.map((n, i) => [n.id, `s${i}`]));
  const lines: string[] = [];
  if (inferred) {
    lines.push('flowchart LR');
    for (const n of nodes) lines.push(`    ${alias.get(n.id)}["${mm(`${n.id} ${n.label}`, 48)}"]`);
    for (const e of edges) lines.push(`    ${alias.get(e.from)} --> ${alias.get(e.to)}`);
  } else {
    lines.push('stateDiagram-v2');
    for (const n of nodes) lines.push(`    state "${mm(n.label, 40)}" as ${alias.get(n.id)}`);
    for (const e of edges) {
      const label = mm([e.label, e.guard ? `[${e.guard}]` : ''].filter(Boolean).join(' '), 50);
      lines.push(`    ${alias.get(e.from)} --> ${alias.get(e.to)}${label ? `: ${label}` : ''}`);
    }
  }
  return lines.join('\n');
}

export function sequenceMermaid(flow: BizFlow, uc: BizUseCase): string {
  const used = new Set<string>();
  for (const s of uc.steps) {
    if (s.lane) used.add(s.lane);
    if (s.to) used.add(s.to);
  }
  const lines = ['sequenceDiagram'];
  for (const a of flow.actors.filter((x) => used.has(x.id))) {
    lines.push(`    ${a.kind === 'human' ? 'actor' : 'participant'} ${a.id} as ${mm(a.name, 30)}`);
  }
  for (const s of uc.steps) {
    const from = s.lane || 'fe';
    const to = s.to || from;
    lines.push(`    ${from}->>${to}: ${s.n ?? ''} ${mm(s.action, 70)}`);
    const branches = [...uc.exceptions, ...uc.alternates].filter((b) => b.at && String(b.at) === String(s.n));
    if (branches.length > 0) {
      lines.push(`    alt ${mm(branches[0].label, 12)} ${mm(branches[0].when, 50)}`);
      lines.push(`        ${to}-->>${from}: ${mm(branches[0].then || branches[0].ui?.text, 60)}`);
      for (const b of branches.slice(1)) {
        lines.push(`    else ${mm(b.label, 12)} ${mm(b.when, 50)}`);
        lines.push(`        ${to}-->>${from}: ${mm(b.then || b.ui?.text, 60)}`);
      }
      lines.push('    end');
    }
  }
  return lines.join('\n');
}

export function buildMarkdown(flow: BizFlow): string {
  const st = flow.meta?.stats;
  const repo = flow.feature.repo;
  const out: string[] = [];
  out.push(`# Sơ đồ nghiệp vụ — ${flow.feature.name || flow.feature.id || 'Feature'}`);
  out.push('');
  out.push(`- TLNV: ${flow.feature.doc?.title ?? ''}${flow.feature.doc?.version ? ` (v${flow.feature.doc.version})` : ''}`);
  if (repo?.branch) out.push(`- Code: \`${repo.branch}\`${repo.commit ? ` @ \`${repo.commit}\`` : ''}${repo.root ? ` — \`${repo.root}\`` : ''}`);
  if (st) {
    const by = STATUS_ORDER.filter((s) => st.byStatus?.[s])
      .map((s) => `${STATUS_META[s].label}: ${st.byStatus?.[s]}`)
      .join(' · ');
    out.push(`- ${st.useCases ?? 0} UC · ${st.steps ?? 0} bước · ${st.branches ?? 0} nhánh · ${st.rules ?? 0} rule · ${st.apis ?? 0} API · ${st.gaps ?? 0} gap`);
    if (by) out.push(`- Trạng thái UC: ${by}`);
  }
  out.push('', '## 1. Luồng màn hình', '', '```mermaid', journeyMermaid(flow), '```', '');

  if (flow.glossary.length > 0) {
    out.push('## 2. Thuật ngữ ↔ field', '', '| Thuật ngữ | Công thức | Field | Owner |', '|---|---|---|---|');
    for (const g of flow.glossary) out.push(`| ${cell(g.term)} | ${cell(g.formula)} | ${cell((g.fields ?? []).join(', '))} | ${g.owner ?? ''} |`);
    out.push('');
  }

  out.push('## 3. Use case');
  for (const uc of flow.useCases) {
    out.push('', `### ${uc.id} — ${uc.name} · ${STATUS_META[statusOf(uc.status)].label}`, '');
    if (uc.trigger) out.push(`- **Trigger:** ${cell(uc.trigger, 300)}`);
    if (uc.pre) out.push(`- **Tiền điều kiện:** ${cell(uc.pre, 300)}`);
    if (uc.post) out.push(`- **Hậu điều kiện:** ${cell(uc.post, 300)}`);
    if (uc.steps.length > 0) {
      out.push('', '```mermaid', sequenceMermaid(flow, uc), '```', '');
      out.push('| # | Lane | Hành động | Rule | API | Code | Trạng thái |', '|---|---|---|---|---|---|---|');
      for (const s of uc.steps) {
        out.push(
          `| ${s.n ?? ''} | ${s.lane ?? ''}${s.to ? ` → ${s.to}` : ''} | ${cell(s.action)} | ${(s.rules ?? []).join(', ')} | ${asList(s.api).join(', ')} | ${refs(s.code)} | ${STATUS_META[statusOf(s.status)].label} |`,
        );
      }
    }
    const branches = [...uc.alternates, ...uc.exceptions];
    if (branches.length > 0) {
      out.push('', '| Nhánh | Tại bước | Khi | UI | Recovery | Code | Trạng thái |', '|---|---|---|---|---|---|---|');
      for (const b of branches) {
        out.push(
          `| ${b.label ?? b.id} | ${b.at ?? ''} | ${cell(b.when)} | ${b.ui?.type ?? ''}${b.ui?.text ? `: ${cell(b.ui.text, 90)}` : ''} | ${b.recovery ?? ''} | ${refs(b.code)} | ${STATUS_META[statusOf(b.status)].label} |`,
        );
      }
    }
  }

  if (flow.rules.length > 0) {
    out.push('', '## 4. Quy tắc nghiệp vụ', '', '| ID | UC | Loại | Nội dung | Owner | Code | Trạng thái |', '|---|---|---|---|---|---|---|');
    for (const r of flow.rules) {
      out.push(
        `| ${r.id} | ${(r.uc ?? []).join(', ')} | ${r.type ?? ''} | ${cell(r.statement, 220)} | ${r.owner ?? ''} | ${refs(r.impl?.code)} | ${STATUS_META[statusOf(r.impl?.status)].label}${r.impl?.note ? ` — ${cell(r.impl.note, 120)}` : ''} |`,
      );
    }
  }

  if (flow.apis.length > 0) {
    out.push('', '## 5. API & mã lỗi', '', '| ID | Endpoint | Dùng ở | Mã lỗi → xử lý |', '|---|---|---|---|');
    for (const a of flow.apis) {
      const errs = (a.errors ?? []).map((e) => `${e.errorCode ?? e.code ?? ''}: ${cell(e.meaning, 60)}${e.handledBy ? ` → ${e.handledBy}` : ''}`).join('<br>');
      out.push(`| ${a.id} | \`${a.method ?? ''} ${a.path ?? ''}\` | ${(a.usedBy ?? []).join(', ')} | ${errs} |`);
    }
  }

  const textDiff = flow.messages.filter((m) => m.match === false);
  if (textDiff.length > 0) {
    out.push('', '## 6. Text lệch TLNV', '', '| ID | TLNV | Code |', '|---|---|---|');
    for (const m of textDiff) out.push(`| ${m.id} | ${cell(m.tlnv)} | ${cell(m.code)} |`);
  }

  if (flow.persistence.length > 0) {
    out.push('', '## 7. State lưu trữ', '', '| Key | Storage | Payload | Xoá khi | Rủi ro |', '|---|---|---|---|---|');
    for (const p of flow.persistence) out.push(`| \`${p.key}\` | ${asList(p.storage).join(', ')} | ${cell(p.payload)} | ${cell(p.clearedBy)} | ${cell(p.risk)} |`);
  }

  if (flow.gaps.length > 0) {
    out.push('', '## 8. Gap TLNV ↔ code', '', '| Mức | Loại | Tham chiếu | Nội dung |', '|---|---|---|---|');
    const rank = (s?: string): number => ({ high: 0, medium: 1, low: 2 })[s ?? 'low'] ?? 3;
    for (const g of [...flow.gaps].sort((a, b) => rank(a.severity) - rank(b.severity))) {
      out.push(`| ${SEVERITY_META[g.severity ?? 'low']?.label ?? g.severity} | ${g.kind ?? ''} | ${g.ref ?? ''} | ${cell(g.title, 200)}${g.note ? ` — ${cell(g.note, 160)}` : ''} |`);
    }
  }
  out.push('');
  return out.join('\n');
}
