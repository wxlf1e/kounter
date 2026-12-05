// Sơ đồ nghiệp vụ (Business Flow) — types, Archify-inspired graph compiler,
// BFS reachability & route probe, guided story generator, search & Markdown export.

export type BizStatus = 'DONE' | 'PARTIAL' | 'DEVIATION' | 'MISSING' | 'BE_ONLY' | 'EXTRA' | 'UNKNOWN';
export type BizPreset = 'signal-flow' | 'blueprint' | 'light';
export type SemanticKind = 'frontend' | 'backend' | 'database' | 'cloud' | 'security' | 'messagebus' | 'external';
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

export interface BizStoryStep {
  targetId: string;
  caption: string;
  focusEdgeId?: string;
}

export interface BizStory {
  id: string;
  title: string;
  summary?: string;
  tone?: 'happy' | 'exception' | 'gap';
  steps: BizStoryStep[];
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
  mainPath?: string[];
  stories?: BizStory[];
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

export interface BizSnippetResponse {
  ok: boolean;
  ref: string;
  path: string;
  absPath: string;
  startLine: number;
  endLine: number;
  highlightStart: number;
  highlightEnd: number;
  totalLines: number;
  truncated: boolean;
  lines: { no: number; text: string }[];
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

export const SEMANTIC_META: Record<SemanticKind, { label: string; short: string }> = {
  frontend: { label: 'Web OA / Màn hình', short: 'FE' },
  backend: { label: 'Backend / Hoàn tất', short: 'BE' },
  database: { label: 'Trạng thái / Lưu trữ', short: 'DB' },
  cloud: { label: 'Chờ / Xử lý', short: 'WAIT' },
  security: { label: 'Ngoại lệ / Lỗi / Guard', short: 'ERR' },
  messagebus: { label: 'Cổng ngoài / Rẽ nhánh', short: 'EXT' },
  external: { label: 'Người dùng / Hệ thống ngoài', short: 'USR' },
};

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
// Archify-grade Unified Scene Model (Lifecycle + Horizontal Workflow Swimlane)
// ---------------------------------------------------------------------------------------------

export interface BizGraphLane {
  id: string;
  label: string;
  kind: SemanticKind;
  variant?: 'default' | 'exception';
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface BizGraphNode {
  id: string;
  selectKind: BizSelectionKind;
  label: string;
  sublabel?: string;
  tag?: string;
  badge?: string;
  semantic: SemanticKind;
  status?: BizStatus;
  srcCount: number;
  gapCount: number;
  isMainPath?: boolean;
  laneId?: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export type EdgeVariant = 'default' | 'emphasis' | 'security' | 'dashed';

export interface BizGraphEdge {
  id: string;
  from: string;
  to: string;
  label?: string;
  guard?: string;
  variant: EdgeVariant;
  isReturn?: boolean;
  isMainPath?: boolean;
  /** Orthogonal SVG path (with rounded corners) for rendering & Live comet motion. */
  d: string;
  lx: number;
  ly: number;
  /** Semantic order for staggered comet flow timing. */
  order: number;
}

export interface BizSummaryCard {
  dot: SemanticKind;
  title: string;
  items: string[];
}

export interface BizGraphScene {
  kind: 'lifecycle' | 'workflow';
  title: string;
  subtitle?: string;
  inferred?: boolean;
  width: number;
  height: number;
  lanes: BizGraphLane[];
  nodes: BizGraphNode[];
  edges: BizGraphEdge[];
  mainPath: string[];
  cards: BizSummaryCard[];
}

/** Builds a crisp orthogonal SVG path through waypoints with rounded corners (Archify style). */
export function buildOrthoPath(points: [number, number][], radius = 10): string {
  if (points.length < 2) return '';
  // Remove redundant consecutive duplicates or collinear middle points.
  const pts: [number, number][] = [];
  for (const p of points) {
    const prev = pts[pts.length - 1];
    if (!prev || Math.hypot(p[0] - prev[0], p[1] - prev[1]) > 0.5) pts.push(p);
  }
  const clean: [number, number][] = [];
  for (let i = 0; i < pts.length; i++) {
    const a = clean[clean.length - 1];
    const b = pts[i];
    const c = pts[i + 1];
    if (a && c) {
      const sameX = Math.abs(a[0] - b[0]) < 0.5 && Math.abs(b[0] - c[0]) < 0.5;
      const sameY = Math.abs(a[1] - b[1]) < 0.5 && Math.abs(b[1] - c[1]) < 0.5;
      if (sameX || sameY) continue;
    }
    clean.push(b);
  }
  if (clean.length < 2) return '';
  const cmds: string[] = [`M ${clean[0][0].toFixed(1)} ${clean[0][1].toFixed(1)}`];
  for (let i = 1; i < clean.length - 1; i++) {
    const prev = clean[i - 1];
    const cur = clean[i];
    const next = clean[i + 1];
    const d1 = Math.hypot(cur[0] - prev[0], cur[1] - prev[1]);
    const d2 = Math.hypot(next[0] - cur[0], next[1] - cur[1]);
    const r = Math.min(radius, d1 * 0.45, d2 * 0.45);
    if (r < 1) {
      cmds.push(`L ${cur[0].toFixed(1)} ${cur[1].toFixed(1)}`);
      continue;
    }
    const ax = cur[0] - ((cur[0] - prev[0]) / d1) * r;
    const ay = cur[1] - ((cur[1] - prev[1]) / d1) * r;
    const bx = cur[0] + ((next[0] - cur[0]) / d2) * r;
    const by = cur[1] + ((next[1] - cur[1]) / d2) * r;
    cmds.push(`L ${ax.toFixed(1)} ${ay.toFixed(1)}`);
    cmds.push(`Q ${cur[0].toFixed(1)} ${cur[1].toFixed(1)} ${bx.toFixed(1)} ${by.toFixed(1)}`);
  }
  const last = clean[clean.length - 1];
  cmds.push(`L ${last[0].toFixed(1)} ${last[1].toFixed(1)}`);
  return cmds.join(' ');
}

function classifyStateSemantic(s: BizState): SemanticKind {
  const id = (s.id || '').toLowerCase();
  const name = (s.name || '').toLowerCase();
  const kind = (s.kind || '').toLowerCase();
  if (id.includes('fail') || id.includes('denied') || id.includes('error') || name.includes('thất bại') || name.includes('lỗi')) {
    return 'security';
  }
  if (id.includes('success') || name.includes('thành công') || name.includes('hoàn tất')) return 'backend';
  if (kind === 'external' || id.includes('ctt') || name.includes('cổng thanh toán')) return 'messagebus';
  if (kind === 'loading' || id.includes('processing') || id.includes('check') || name.includes('đang xử lý')) return 'cloud';
  if (kind === 'terminal') return 'database';
  return 'frontend';
}

function classifyActorSemantic(actor?: BizActor, laneId?: string): SemanticKind {
  const id = (actor?.id || laneId || '').toLowerCase();
  const kind = (actor?.kind || '').toLowerCase();
  if (id === 'exception' || id === 'policy') return 'security';
  if (kind === 'human' || id === 'user') return 'external';
  if (kind === 'frontend' || id === 'fe') return 'frontend';
  if (kind === 'external' || id === 'ctt' || id === 'bccs') return 'messagebus';
  if (id === 'order') return 'database';
  if (id === 'cron') return 'cloud';
  return 'backend';
}

function classifyEdgeVariant(trigger?: string, toSemantic?: SemanticKind, isReturn?: boolean): EdgeVariant {
  const l = (trigger || '').toLowerCase();
  if (toSemantic === 'security' || l.includes('lỗi') || l.includes('thất bại') || l.includes('avt') || l.includes('ord') || l.includes('timeout')) {
    return 'security';
  }
  if (isReturn) return 'dashed';
  if (toSemantic === 'backend' || l.includes('thành công') || l.includes('hợp lệ') || l.includes('tiếp tục') || l.includes('thanh toán')) {
    return 'emphasis';
  }
  return 'default';
}

function countGapsFor(flow: BizFlow, id: string): number {
  return flow.gaps.filter((g) => g.ref === id || (g.ref && g.ref.startsWith(`${id}.`))).length;
}

/** Infers happy-path node sequence if `flow.mainPath` is not authored. */
function resolveMainPath(nodes: { id: string; semantic: SemanticKind }[], edges: { from: string; to: string; variant: EdgeVariant }[], authored?: string[]): string[] {
  const idSet = new Set(nodes.map((n) => n.id));
  if (authored && authored.length >= 2) {
    const valid = authored.filter((id) => idSet.has(id));
    if (valid.length >= 2) return valid;
  }
  if (nodes.length === 0) return [];
  const start = nodes[0].id;
  const successTarget = [...nodes].reverse().find((n) => n.semantic === 'backend')?.id ?? nodes[nodes.length - 1].id;
  if (start === successTarget) return [start];
  // BFS preferring non-security edges first
  const adj = new Map<string, string[]>();
  for (const e of edges) {
    if (e.from === e.to) continue;
    const list = adj.get(e.from) ?? [];
    if (e.variant !== 'security') list.unshift(e.to);
    else list.push(e.to);
    adj.set(e.from, list);
  }
  const prev = new Map<string, string | null>([[start, null]]);
  const q: string[] = [start];
  while (q.length > 0) {
    const u = q.shift() as string;
    if (u === successTarget) break;
    for (const v of adj.get(u) ?? []) {
      if (!prev.has(v)) {
        prev.set(v, u);
        q.push(v);
      }
    }
  }
  if (!prev.has(successTarget)) return nodes.filter((n) => n.semantic !== 'security').map((n) => n.id);
  const path: string[] = [];
  let cur: string | null = successTarget;
  while (cur) {
    path.unshift(cur);
    cur = prev.get(cur) ?? null;
  }
  return path;
}

/** Compiles the top-level Screen Lifecycle (or UC overview fallback) into an Archify scene. */
export function compileLifecycleScene(flow: BizFlow): BizGraphScene {
  const hasStates = flow.states.length > 0;
  const rawNodes = hasStates
    ? flow.states.map((s, idx) => ({
        id: s.id,
        selectKind: 'state' as BizSelectionKind,
        label: s.name || s.id,
        sublabel: s.screen ? `Màn ${s.screen}` : s.id,
        tag: s.kind || 'normal',
        badge: String(idx + 1).padStart(2, '0'),
        semantic: classifyStateSemantic(s),
        status: undefined as BizStatus | undefined,
        srcCount: asList(s.code as string[] | string | null | undefined).length,
        gapCount: countGapsFor(flow, s.id),
      }))
    : flow.useCases.map((uc) => ({
        id: uc.id,
        selectKind: 'uc' as BizSelectionKind,
        label: uc.name,
        sublabel: `${uc.steps.length} bước · ${uc.exceptions.length + uc.alternates.length} nhánh`,
        tag: uc.id,
        badge: uc.id,
        semantic: (statusOf(uc.status) === 'BE_ONLY' ? 'backend' : statusOf(uc.status) === 'MISSING' ? 'security' : 'frontend') as SemanticKind,
        status: statusOf(uc.status),
        srcCount: asList(uc.code as string[] | string | null | undefined).length + uc.steps.reduce((acc, st) => acc + asList(st.code as string[] | string | null | undefined).length, 0),
        gapCount: countGapsFor(flow, uc.id),
      }));

  const nodeMap = new Map(rawNodes.map((n) => [n.id, n]));
  const rawEdges = hasStates
    ? flow.transitions
        .filter((t) => nodeMap.has(t.from) && nodeMap.has(t.to))
        .map((t, i) => ({
          id: `tr-${i}-${t.from}-${t.to}`,
          from: t.from,
          to: t.to,
          label: truncate(t.trigger, 36),
          guard: t.guard,
          uc: t.uc,
        }))
    : rawNodes.slice(0, -1).map((n, i) => ({
        id: `uc-edge-${i}`,
        from: n.id,
        to: rawNodes[i + 1].id,
        label: truncate(flow.useCases[i + 1]?.trigger, 32),
        guard: undefined as string | undefined,
        uc: rawNodes[i + 1].id,
      }));

  const W = 216;
  const H = 74;
  const GAP_X = 96;
  const GAP_Y = 58;
  const PAD_X = 48;
  const PAD_Y = 72;

  const layout = layoutGraph(rawNodes, rawEdges, { w: W, h: H, gapX: GAP_X, gapY: GAP_Y, pad: PAD_X });
  // Shift Y down slightly so top return channels have clean headroom.
  const yShift = PAD_Y - PAD_X;

  const preEdges = rawEdges.map((e, i) => {
    const a = layout.pos.get(e.from);
    const b = layout.pos.get(e.to);
    const isReturn = layout.back.has(i) || (!!a && !!b && b.x <= a.x);
    const toSem = nodeMap.get(e.to)?.semantic;
    return { ...e, isReturn, variant: classifyEdgeVariant(e.label, toSem, isReturn) };
  });

  const mainPath = resolveMainPath(rawNodes, preEdges, flow.mainPath);
  const mainSet = new Set(mainPath);
  const mainPairSet = new Set<string>();
  for (let i = 0; i + 1 < mainPath.length; i++) mainPairSet.add(`${mainPath[i]}->${mainPath[i + 1]}`);

  const nodes: BizGraphNode[] = rawNodes.map((n) => {
    const p = layout.pos.get(n.id) ?? { x: PAD_X, y: PAD_Y };
    return {
      ...n,
      isMainPath: mainSet.has(n.id),
      x: p.x,
      y: p.y + yShift,
      w: W,
      h: H,
    };
  });
  const posById = new Map(nodes.map((n) => [n.id, n]));

  // Track port offsets & outer return lanes so edges NEVER overlap each other!
  const outCount = new Map<string, number>();
  const inCount = new Map<string, number>();
  const outTotal = new Map<string, number>();
  const inTotal = new Map<string, number>();
  for (const e of preEdges) {
    outTotal.set(e.from, (outTotal.get(e.from) ?? 0) + 1);
    inTotal.set(e.to, (inTotal.get(e.to) ?? 0) + 1);
  }
  const maxNodeBottom = nodes.reduce((m, n) => Math.max(m, n.y + n.h), 180);
  let bottomChannelIdx = 0;
  let topChannelIdx = 0;

  const edges: BizGraphEdge[] = [];
  preEdges.forEach((e, idx) => {
    const a = posById.get(e.from);
    const b = posById.get(e.to);
    if (!a || !b) return;
    const isMain = mainPairSet.has(`${e.from}->${e.to}`);
    const oi = outCount.get(e.from) ?? 0;
    outCount.set(e.from, oi + 1);
    const ii = inCount.get(e.to) ?? 0;
    inCount.set(e.to, ii + 1);
    const oSpread = ((oi + 1) / ((outTotal.get(e.from) ?? 1) + 1) - 0.5) * 28;
    const iSpread = ((ii + 1) / ((inTotal.get(e.to) ?? 1) + 1) - 0.5) * 28;

    let d = '';
    let lx = 0;
    let ly = 0;
    if (e.from === e.to) {
      // Self-loop routed cleanly over top
      const x1 = a.x + a.w * 0.35;
      const x2 = a.x + a.w * 0.65;
      const yTop = a.y - 32 - topChannelIdx * 18;
      topChannelIdx += 1;
      d = buildOrthoPath([
        [x1, a.y],
        [x1, yTop],
        [x2, yTop],
        [x2, a.y],
      ]);
      lx = (x1 + x2) / 2;
      ly = yTop - 6;
    } else if (e.isReturn) {
      // Return / retry edge routed cleanly along dedicated bottom channel
      const x1 = a.x + a.w * 0.5 + oSpread * 0.6;
      const x2 = b.x + b.w * 0.5 + iSpread * 0.6;
      const yChan = maxNodeBottom + 36 + bottomChannelIdx * 28;
      bottomChannelIdx += 1;
      d = buildOrthoPath([
        [x1, a.y + a.h],
        [x1, yChan],
        [x2, yChan],
        [x2, b.y + b.h],
      ]);
      lx = (x1 + x2) / 2;
      ly = yChan - 8;
    } else if (Math.abs(a.x - b.x) < 10) {
      // Same column vertical connection
      const goingDown = b.y > a.y;
      const x = a.x + a.w / 2 + oSpread * 0.5;
      const y1 = goingDown ? a.y + a.h : a.y;
      const y2 = goingDown ? b.y : b.y + b.h;
      d = buildOrthoPath([
        [x, y1],
        [x, y2],
      ]);
      lx = x + 12;
      ly = (y1 + y2) / 2;
    } else {
      // Forward orthogonal L/Z-route through mid-gutter
      const x1 = a.x + a.w;
      const y1 = a.y + a.h / 2 + oSpread;
      const x2 = b.x;
      const y2 = b.y + b.h / 2 + iSpread;
      const midX = x1 + Math.min(48, (x2 - x1) * 0.5) + (oi % 3 - 1) * 10;
      if (Math.abs(y1 - y2) < 4) {
        d = buildOrthoPath([
          [x1, y1],
          [x2, y1],
        ]);
        lx = (x1 + x2) / 2;
        ly = y1 - 10;
      } else {
        d = buildOrthoPath([
          [x1, y1],
          [midX, y1],
          [midX, y2],
          [x2, y2],
        ]);
        lx = midX + (x2 - midX) * 0.45;
        ly = y2 - 10;
      }
    }
    edges.push({
      id: e.id,
      from: e.from,
      to: e.to,
      label: e.label,
      guard: e.guard,
      variant: isMain && e.variant === 'default' ? 'emphasis' : e.variant,
      isReturn: e.isReturn,
      isMainPath: isMain,
      d,
      lx,
      ly,
      order: idx,
    });
  });

  const height = Math.max(layout.height + yShift, maxNodeBottom + 44 + bottomChannelIdx * 28 + 36);
  const width = Math.max(layout.width + 24, 720);

  // Executive summary cards (Archify `cards[]` pattern — conclusion first)
  const highGaps = flow.gaps.filter((g) => g.severity === 'high');
  const cards: BizSummaryCard[] = [
    {
      dot: 'frontend',
      title: 'Tuyến luồng chính',
      items: [
        `${nodes.length} ${hasStates ? 'trạng thái màn hình' : 'use case'} · ${edges.length} chuyển tiếp`,
        mainPath.length >= 2
          ? `${truncate(posById.get(mainPath[0])?.label, 28)} → ${truncate(posById.get(mainPath[mainPath.length - 1])?.label, 28)}`
          : 'Bấm một node để xem Upstream / Downstream',
      ],
    },
    {
      dot: 'backend',
      title: 'Bằng chứng Code & API',
      items: [
        `${flow.apis.length} API endpoint · ${flow.rules.length} quy tắc nghiệp vụ`,
        `${flow.persistence.length} state lưu trữ · ${flow.glossary.length} thuật ngữ đối chiếu`,
      ],
    },
    {
      dot: highGaps.length > 0 ? 'security' : 'cloud',
      title: highGaps.length > 0 ? `${highGaps.length} Gap ưu tiên cao` : 'Điểm lệch TLNV ↔ Code',
      items:
        highGaps.length > 0
          ? highGaps.slice(0, 2).map((g) => truncate(g.title, 64))
          : [`Tổng ${flow.gaps.length} mục cần kiểm tra trước khi merge`],
    },
  ];

  return {
    kind: 'lifecycle',
    title: flow.feature.name || 'Sơ đồ luồng màn hình',
    subtitle: hasStates ? 'Máy trạng thái màn hình thực tế đối chiếu từ code' : 'Chuỗi Use Case từ TLNV (chưa AI map code)',
    inferred: !hasStates,
    width,
    height,
    lanes: [],
    nodes,
    edges,
    mainPath,
    cards,
  };
}

/** Compiles one Use Case into an Archify v2 Horizontal Workflow Swimlane scene. */
export function compileWorkflowScene(flow: BizFlow, uc: BizUseCase): BizGraphScene {
  const usedActorIds: string[] = [];
  const pushActor = (id?: string | null): void => {
    if (id && !usedActorIds.includes(id)) usedActorIds.push(id);
  };
  for (const s of uc.steps) {
    pushActor(s.lane || 'fe');
    pushActor(s.to);
  }
  if (usedActorIds.length === 0) pushActor('fe');

  const actorById = new Map(flow.actors.map((a) => [a.id, a]));
  const branches = [...uc.alternates, ...uc.exceptions];
  const hasExceptionLane = branches.length > 0;

  const LANE_LABEL_W = 148;
  const NODE_W = 204;
  const NODE_H = 68;
  const COL_GAP = 64;
  const LANE_PAD_Y = 20;
  const LANE_GAP = 14;
  const TOP_PAD = 28;
  const LEFT_PAD = 20;
  const BRANCH_W = 186;
  const BRANCH_H = 58;

  // Map each step to a column index 0..steps.length-1
  const stepCol = new Map<string, number>();
  uc.steps.forEach((s, i) => stepCol.set(String(s.n ?? i + 1), i));

  // Group branches by column so stacked exceptions inside the exception lane never collide!
  const branchesByCol = new Map<number, BizBranch[]>();
  branches.forEach((b, i) => {
    const col = b.at && stepCol.has(String(b.at)) ? (stepCol.get(String(b.at)) as number) : Math.min(i, Math.max(0, uc.steps.length - 1));
    branchesByCol.set(col, [...(branchesByCol.get(col) ?? []), b]);
  });
  const maxBranchStack = Math.max(1, ...[...branchesByCol.values()].map((list) => list.length));

  const cols = Math.max(uc.steps.length, 1);
  const contentW = LANE_LABEL_W + cols * NODE_W + Math.max(0, cols - 1) * COL_GAP + 48;
  const totalW = Math.max(contentW + LEFT_PAD * 2, 760);

  const lanes: BizGraphLane[] = [];
  let curY = TOP_PAD;
  const laneY = new Map<string, { y: number; h: number }>();

  for (const aid of usedActorIds) {
    const actor = actorById.get(aid);
    const h = NODE_H + LANE_PAD_Y * 2;
    lanes.push({
      id: aid,
      label: actor?.name || aid,
      kind: classifyActorSemantic(actor, aid),
      variant: 'default',
      x: LEFT_PAD,
      y: curY,
      w: totalW - LEFT_PAD * 2,
      h,
    });
    laneY.set(aid, { y: curY, h });
    curY += h + LANE_GAP;
  }

  if (hasExceptionLane) {
    const exH = maxBranchStack * BRANCH_H + Math.max(0, maxBranchStack - 1) * 14 + LANE_PAD_Y * 2;
    lanes.push({
      id: '__exception__',
      label: 'Ngoại lệ & Rẽ nhánh',
      kind: 'security',
      variant: 'exception',
      x: LEFT_PAD,
      y: curY,
      w: totalW - LEFT_PAD * 2,
      h: exH,
    });
    laneY.set('__exception__', { y: curY, h: exH });
    curY += exH + LANE_GAP;
  }

  const colX = (col: number): number => LEFT_PAD + LANE_LABEL_W + 16 + col * (NODE_W + COL_GAP);

  const nodes: BizGraphNode[] = [];
  const mainPath: string[] = [];

  uc.steps.forEach((s, i) => {
    const laneId = s.lane || usedActorIds[0];
    const band = laneY.get(laneId) ?? { y: TOP_PAD, h: NODE_H + LANE_PAD_Y * 2 };
    const x = colX(i);
    const y = band.y + (band.h - NODE_H) / 2;
    const apis = asList(s.api);
    const rules = s.rules ?? [];
    const subParts: string[] = [];
    if (apis.length > 0) subParts.push(apis.join(', '));
    if (rules.length > 0) subParts.push(rules.slice(0, 2).join(', '));
    if (s.outcome) subParts.push(s.outcome);
    if (subParts.length === 0 && s.to) subParts.push(`→ ${actorById.get(s.to)?.name || s.to}`);
    nodes.push({
      id: s.id,
      selectKind: 'step',
      label: s.action,
      sublabel: subParts.join(' · ') || undefined,
      tag: s.to ? `→ ${s.to}` : undefined,
      badge: `B${s.n ?? i + 1}`,
      semantic: classifyActorSemantic(actorById.get(laneId), laneId),
      status: statusOf(s.status),
      srcCount: asList(s.code as string[] | string | null | undefined).length,
      gapCount: countGapsFor(flow, s.id),
      isMainPath: true,
      laneId,
      x,
      y,
      w: NODE_W,
      h: NODE_H,
    });
    mainPath.push(s.id);
  });

  if (hasExceptionLane) {
    const exBand = laneY.get('__exception__')!;
    for (const [col, list] of branchesByCol.entries()) {
      list.forEach((b, stackIdx) => {
        const isExc = b.id.includes('.E');
        const x = colX(col) + (NODE_W - BRANCH_W) / 2;
        const y = exBand.y + LANE_PAD_Y + stackIdx * (BRANCH_H + 14);
        nodes.push({
          id: b.id,
          selectKind: 'branch',
          label: truncate(b.when, 58),
          sublabel: [b.apiError, b.outcome, b.ui?.type].filter(Boolean).join(' · ') || undefined,
          tag: b.recovery ? `↺ ${b.recovery}` : undefined,
          badge: b.label || b.id,
          semantic: isExc ? 'security' : 'cloud',
          status: statusOf(b.status),
          srcCount: asList(b.code as string[] | string | null | undefined).length,
          gapCount: countGapsFor(flow, b.id),
          isMainPath: false,
          laneId: '__exception__',
          x,
          y,
          w: BRANCH_W,
          h: BRANCH_H,
        });
      });
    }
  }

  const nodeById = new Map(nodes.map((n) => [n.id, n]));
  const edges: BizGraphEdge[] = [];
  let order = 0;

  // Main sequential workflow edges between steps
  for (let i = 0; i + 1 < uc.steps.length; i++) {
    const sA = uc.steps[i];
    const sB = uc.steps[i + 1];
    const a = nodeById.get(sA.id);
    const b = nodeById.get(sB.id);
    if (!a || !b) continue;
    const x1 = a.x + a.w;
    const y1 = a.y + a.h / 2;
    const x2 = b.x;
    const y2 = b.y + b.h / 2;
    const midX = (x1 + x2) / 2;
    const d =
      Math.abs(y1 - y2) < 2
        ? buildOrthoPath([
            [x1, y1],
            [x2, y1],
          ])
        : buildOrthoPath([
            [x1, y1],
            [midX, y1],
            [midX, y2],
            [x2, y2],
          ]);
    const apis = asList(sA.api);
    edges.push({
      id: `wf-main-${sA.id}-${sB.id}`,
      from: sA.id,
      to: sB.id,
      label: apis.length > 0 ? apis.join('+') : undefined,
      variant: 'emphasis',
      isMainPath: true,
      d,
      lx: midX,
      ly: Math.abs(y1 - y2) < 2 ? y1 - 10 : (y1 + y2) / 2,
      order: order++,
    });
  }

  // Exception / alternate branch edges dropping vertically from parent step into exception lane
  for (const [col, list] of branchesByCol.entries()) {
    const parentStep = uc.steps[col];
    const pNode = parentStep ? nodeById.get(parentStep.id) : undefined;
    if (!pNode) continue;
    list.forEach((b, stackIdx) => {
      const bNode = nodeById.get(b.id);
      if (!bNode) return;
      const isExc = b.id.includes('.E');
      const startX = pNode.x + pNode.w * 0.5;
      const startY = pNode.y + pNode.h;
      let d: string;
      let lx: number;
      let ly: number;
      if (stackIdx === 0) {
        d = buildOrthoPath([
          [startX, startY],
          [bNode.x + bNode.w / 2, bNode.y],
        ]);
        lx = startX + 10;
        ly = bNode.y - 12;
      } else {
        // Route cleanly along left gutter of the branch stack to avoid cutting through upper branch cards
        const gutterX = bNode.x - 16 - (stackIdx - 1) * 6;
        d = buildOrthoPath([
          [pNode.x + 22, startY],
          [gutterX, startY + 14],
          [gutterX, bNode.y + bNode.h / 2],
          [bNode.x, bNode.y + bNode.h / 2],
        ]);
        lx = gutterX;
        ly = bNode.y + bNode.h / 2 - 8;
      }
      edges.push({
        id: `wf-br-${pNode.id}-${b.id}`,
        from: pNode.id,
        to: b.id,
        label: b.apiError || (stackIdx === 0 ? b.label : undefined),
        variant: isExc ? 'security' : 'dashed',
        isMainPath: false,
        d,
        lx,
        ly,
        order: order++,
      });
    });
  }

  const cards: BizSummaryCard[] = [
    {
      dot: 'frontend',
      title: `${uc.id} · Trigger & Tiền điều kiện`,
      items: [truncate(uc.trigger || 'Xem chi tiết trong Passport', 80), truncate(uc.pre || 'Không có tiền điều kiện riêng', 80)],
    },
    {
      dot: 'backend',
      title: 'Hậu điều kiện & Quy tắc',
      items: [
        truncate(uc.post || 'Hoàn tất bước nghiệp vụ', 80),
        (uc.rules ?? []).length > 0 ? `Áp dụng ${(uc.rules ?? []).length} BR: ${(uc.rules ?? []).slice(0, 5).join(', ')}` : 'Không gắn BR riêng',
      ],
    },
  ];

  return {
    kind: 'workflow',
    title: `${uc.id} — ${uc.name}`,
    subtitle: uc.purpose || undefined,
    width: totalW,
    height: curY + 24,
    lanes,
    nodes,
    edges,
    mainPath,
    cards,
  };
}

// ---------------------------------------------------------------------------------------------
// Archify Exploration Engines: Reachability, Route Probe, Guided Stories, Node Finder
// ---------------------------------------------------------------------------------------------

export interface BizReachResult {
  originId: string;
  direction: 'upstream' | 'downstream';
  nodeIds: Set<string>;
  edgeIds: Set<string>;
  depths: Map<string, number>;
  maxHops: number;
}

/** Authored BFS reachability (`Upstream` incoming / `Downstream` outgoing) — Archify Focus contract. */
export function computeReachability(scene: BizGraphScene, originId: string, direction: 'upstream' | 'downstream'): BizReachResult {
  const nodeIds = new Set<string>([originId]);
  const edgeIds = new Set<string>();
  const depths = new Map<string, number>([[originId, 0]]);
  const queue: string[] = [originId];
  let maxHops = 0;

  while (queue.length > 0) {
    const cur = queue.shift() as string;
    const d = depths.get(cur) ?? 0;
    for (const e of scene.edges) {
      const match = direction === 'downstream' ? e.from === cur : e.to === cur;
      if (!match) continue;
      const next = direction === 'downstream' ? e.to : e.from;
      edgeIds.add(e.id);
      if (!nodeIds.has(next)) {
        nodeIds.add(next);
        depths.set(next, d + 1);
        maxHops = Math.max(maxHops, d + 1);
        queue.push(next);
      }
    }
  }
  return { originId, direction, nodeIds, edgeIds, depths, maxHops };
}

/** Immediate 1-hop neighborhood counts for the Semantic Passport. */
export function countReach(scene: BizGraphScene, originId: string): { upstream: number; downstream: number } {
  const up = computeReachability(scene, originId, 'upstream');
  const down = computeReachability(scene, originId, 'downstream');
  return { upstream: Math.max(0, up.nodeIds.size - 1), downstream: Math.max(0, down.nodeIds.size - 1) };
}

export interface BizRouteResult {
  fromId: string;
  toId: string;
  nodeIds: string[];
  edgeIds: string[];
  hops: number;
}

/** Directed shortest path `fromId → toId` over authored edges (Archify Route Probe). */
export function computeShortestRoute(scene: BizGraphScene, fromId: string, toId: string): BizRouteResult | null {
  if (fromId === toId) return null;
  const prevNode = new Map<string, string | null>([[fromId, null]]);
  const prevEdge = new Map<string, string>();
  const q: string[] = [fromId];
  while (q.length > 0) {
    const u = q.shift() as string;
    if (u === toId) break;
    for (const e of scene.edges) {
      if (e.from !== u || e.from === e.to) continue;
      if (!prevNode.has(e.to)) {
        prevNode.set(e.to, u);
        prevEdge.set(e.to, e.id);
        q.push(e.to);
      }
    }
  }
  if (!prevNode.has(toId)) return null;
  const nodeIds: string[] = [];
  const edgeIds: string[] = [];
  let cur: string | null = toId;
  while (cur) {
    nodeIds.unshift(cur);
    const pe = prevEdge.get(cur);
    if (pe) edgeIds.unshift(pe);
    cur = prevNode.get(cur) ?? null;
  }
  return { fromId, toId, nodeIds, edgeIds, hops: edgeIds.length };
}

export function getReachableTargets(scene: BizGraphScene, fromId: string): Set<string> {
  const r = computeReachability(scene, fromId, 'downstream');
  r.nodeIds.delete(fromId);
  return r.nodeIds;
}

/** Auto-synthesizes Archify Guided Walkthrough stories for any scene (uses authored `flow.stories` if present). */
export function buildGuidedStories(flow: BizFlow, scene: BizGraphScene, uc?: BizUseCase): BizStory[] {
  const nodeById = new Map(scene.nodes.map((n) => [n.id, n]));
  const stories: BizStory[] = [];

  if (scene.kind === 'lifecycle' && flow.stories && flow.stories.length > 0) {
    for (const st of flow.stories) {
      const valid = st.steps.filter((s) => nodeById.has(s.targetId));
      if (valid.length > 0) stories.push({ ...st, steps: valid });
    }
  }

  // 1. Happy Path walkthrough
  if (scene.mainPath.length > 0) {
    const steps: BizStoryStep[] = scene.mainPath
      .filter((id) => nodeById.has(id))
      .map((id, i) => {
        const n = nodeById.get(id)!;
        const incoming = i > 0 ? scene.edges.find((e) => e.from === scene.mainPath[i - 1] && e.to === id) : undefined;
        const parts: string[] = [];
        if (incoming?.label) parts.push(`Chuyển tiếp: ${incoming.label}`);
        if (n.sublabel) parts.push(n.sublabel);
        if (n.srcCount > 0) parts.push(`${n.srcCount} đoạn code đã xác minh`);
        return {
          targetId: id,
          focusEdgeId: incoming?.id,
          caption: parts.join(' · ') || n.label,
        };
      });
    stories.push({
      id: '__happy__',
      title: scene.kind === 'lifecycle' ? 'Luồng chính (Happy Path)' : `Luồng chính ${uc?.id ?? ''}`,
      summary: `Đi từng bước từ đầu đến cuối (${steps.length} chặng)`,
      tone: 'happy',
      steps,
    });
  }

  // 2. Exception / Recovery walkthrough
  const excNodes = scene.nodes.filter((n) => n.semantic === 'security' || n.semantic === 'cloud' && n.laneId === '__exception__');
  if (excNodes.length > 0) {
    stories.push({
      id: '__exceptions__',
      title: 'Ngoại lệ & Rẽ nhánh',
      summary: `${excNodes.length} tình huống lỗi / nhánh phụ cần chú ý`,
      tone: 'exception',
      steps: excNodes.slice(0, 12).map((n) => {
        const incoming = scene.edges.find((e) => e.to === n.id);
        return {
          targetId: n.id,
          focusEdgeId: incoming?.id,
          caption: `${n.label}${n.sublabel ? ` (${n.sublabel})` : ''}`,
        };
      }),
    });
  }

  // 3. Gaps / Deviations spotlight
  const gapNodes = scene.nodes.filter((n) => n.gapCount > 0 || n.status === 'MISSING' || n.status === 'DEVIATION');
  if (gapNodes.length > 0) {
    stories.push({
      id: '__gaps__',
      title: 'Điểm lệch & Gap cần sửa',
      summary: `${gapNodes.length} điểm đang lệch TLNV hoặc còn thiếu`,
      tone: 'gap',
      steps: gapNodes.slice(0, 12).map((n) => {
        const g = flow.gaps.find((x) => x.ref === n.id || (x.ref && x.ref.startsWith(`${n.id}.`)));
        return {
          targetId: n.id,
          caption: g ? `[${g.kind ?? 'GAP'}] ${g.title}` : `${n.label} — trạng thái ${STATUS_META[statusOf(n.status)].label}`,
        };
      }),
    });
  }

  return stories;
}

export interface BizSearchHit {
  kind: BizSelectionKind;
  id: string;
  title: string;
  subtitle: string;
  ucId?: string;
  status?: BizStatus;
  view: 'journey' | 'swimlane' | 'rules' | 'errors' | 'gaps';
}

/** Searches across every node, UC, step, branch, rule, API, error code, message, and code path. */
export function searchBizflow(flow: BizFlow, query: string): BizSearchHit[] {
  const q = query.trim().toLowerCase();
  const hits: BizSearchHit[] = [];
  const push = (hit: BizSearchHit, haystack: string): void => {
    if (!q || haystack.toLowerCase().includes(q)) hits.push(hit);
  };

  for (const s of flow.states) {
    push(
      { kind: 'state', id: s.id, title: s.name || s.id, subtitle: `Màn hình ${s.screen ?? ''} · ${asList(s.code as string[] | string).join(', ')}`, view: 'journey' },
      `${s.id} ${s.name ?? ''} ${s.screen ?? ''} ${asList(s.code as string[] | string).join(' ')}`,
    );
  }
  for (const uc of flow.useCases) {
    push(
      { kind: 'uc', id: uc.id, title: `${uc.id} — ${uc.name}`, subtitle: uc.trigger || uc.purpose || '', ucId: uc.id, status: statusOf(uc.status), view: 'swimlane' },
      `${uc.id} ${uc.name} ${uc.trigger ?? ''} ${uc.purpose ?? ''} ${asList(uc.code as string[] | string).join(' ')}`,
    );
    for (const s of uc.steps) {
      push(
        { kind: 'step', id: s.id, title: `${s.id}: ${truncate(s.action, 70)}`, subtitle: [s.lane, s.outcome, ...asList(s.api), ...asList(s.code as string[] | string)].filter(Boolean).join(' · '), ucId: uc.id, status: statusOf(s.status), view: 'swimlane' },
        `${s.id} ${s.action} ${s.detail ?? ''} ${s.outcome ?? ''} ${asList(s.api).join(' ')} ${asList(s.code as string[] | string).join(' ')}`,
      );
    }
    for (const b of [...uc.exceptions, ...uc.alternates]) {
      push(
        { kind: 'branch', id: b.id, title: `${b.id}: ${truncate(b.when, 70)}`, subtitle: [b.apiError, b.outcome, b.ui?.text].filter(Boolean).join(' · '), ucId: uc.id, status: statusOf(b.status), view: 'swimlane' },
        `${b.id} ${b.when} ${b.then ?? ''} ${b.apiError ?? ''} ${b.outcome ?? ''} ${b.ui?.text ?? ''} ${asList(b.code as string[] | string).join(' ')}`,
      );
    }
  }
  for (const r of flow.rules) {
    push(
      { kind: 'rule', id: r.id, title: `${r.id}${r.title ? ` (${r.title})` : ''}`, subtitle: truncate(r.statement, 80), status: statusOf(r.impl?.status), view: 'rules' },
      `${r.id} ${r.title ?? ''} ${r.statement} ${r.owner ?? ''} ${r.impl?.note ?? ''} ${asList(r.impl?.code as string[] | string).join(' ')}`,
    );
  }
  for (const a of flow.apis) {
    const errCodes = (a.errors ?? []).map((e) => `${e.errorCode ?? e.code ?? ''} ${e.meaning ?? ''}`).join(' ');
    push(
      { kind: 'api', id: a.id, title: `${a.id}: ${(a.method ?? '').toUpperCase()} ${a.path ?? ''}`, subtitle: truncate(errCodes || asList(a.res).join(', '), 80), view: 'errors' },
      `${a.id} ${a.method ?? ''} ${a.path ?? ''} ${errCodes} ${asList(a.code as string[] | string).join(' ')}`,
    );
  }
  for (const g of flow.gaps) {
    push(
      { kind: 'gap', id: g.id, title: `[${g.kind ?? 'GAP'}] ${truncate(g.title, 70)}`, subtitle: `${g.ref ?? ''} · mức ${g.severity ?? 'low'}`, view: 'gaps' },
      `${g.id} ${g.ref ?? ''} ${g.kind ?? ''} ${g.title} ${g.note ?? ''}`,
    );
  }
  return hits.slice(0, 60);
}

// ---------------------------------------------------------------------------------------------
// Legacy layout helper (used by compileLifecycleScene)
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

/** Left→right longest-path layering; back edges (cycles) are flagged and drawn as outer channels. */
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
