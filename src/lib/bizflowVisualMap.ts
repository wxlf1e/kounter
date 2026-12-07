import type {
  BusinessHandbook,
  HandbookFigmaScreenInfo,
  HandbookGap,
  HandbookScreen,
} from './bizflowHandbook';

export interface FigmaNodeBox {
  nodeId: string;
  name: string;
  text: string;
  kind: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface FigmaScreenBoxes {
  screenId: string;
  width: number;
  height: number;
  boxes: FigmaNodeBox[];
}

export interface HandbookPinOverride {
  pinKey: string;
  figmaScreenId: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface BizflowVisualMapResponse {
  ok: boolean;
  pins: HandbookPinOverride[];
  figmaBoxesByScreen: Record<string, FigmaScreenBoxes>;
}

export type VisualPinKind = 'output' | 'input' | 'action';
export type VisualPinSource = 'manual' | 'auto' | 'unplaced';

export interface VisualPin {
  pinKey: string;
  number: number;
  kind: VisualPinKind;
  label: string;
  apiField: string;
  uiTarget: string;
  actionId: string;
  actionName: string;
  method: string;
  endpoint: string;
  note: string;
  source: VisualPinSource;
  x: number;
  y: number;
  w: number;
  h: number;
  warningCount: number;
}

export interface ResponseStoryCase {
  condition: string;
  uiHandling: string;
  status: string;
}

export interface ActionStoryStep {
  actionId: string;
  actionName: string;
  isOnLoad: boolean;
  isBackground: boolean;
  whenLabel: string;
  inputPins: VisualPin[];
  serverTitle: string;
  apiBadges: { method: string; endpoint: string }[];
  hasApi: boolean;
  successPins: VisualPin[];
  successRules: string[];
  emptyCases: ResponseStoryCase[];
  errorCases: ResponseStoryCase[];
  openGaps: HandbookGap[];
}

export interface ScreenStoryboardSummary {
  screenId: string;
  name: string;
  onLoadApiCount: number;
  userActionCount: number;
  openGapCount: number;
  primaryFigmaScreen: HandbookFigmaScreenInfo | null;
}

function normalizeVi(s: string): string {
  return (s ?? '')
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd')
    .replace(/\s+/g, ' ')
    .trim();
}

function tokenizeVi(s: string): string[] {
  return normalizeVi(s)
    .split(/[^a-z0-9]+/)
    .filter((t) => t.length >= 2);
}

/** Resolves the most relevant imported Figma frames for a HandbookScreen, putting matched ones with screenshots first. */
export function resolveLinkedFigmaScreens(
  screen: HandbookScreen,
  figmaScreens: HandbookFigmaScreenInfo[],
): HandbookFigmaScreenInfo[] {
  if (!figmaScreens || figmaScreens.length === 0) return [];

  const declaredNames = (screen.figmaScreenNames ?? [])
    .map((n) => normalizeVi(n))
    .filter(Boolean);
  const screenNameNorm = normalizeVi(screen.name);

  const scored = figmaScreens.map((fs, index) => {
    const fname = normalizeVi(fs.name);
    let score = 0;

    for (const decl of declaredNames) {
      if (fname === decl) {
        score = Math.max(score, 100);
      } else if (fname && (fname.includes(decl) || decl.includes(fname))) {
        score = Math.max(score, 75);
      }
    }

    if (score === 0 && screenNameNorm && fname) {
      if (fname === screenNameNorm) {
        score = 60;
      } else if (fname.includes(screenNameNorm) || screenNameNorm.includes(fname)) {
        score = 45;
      }
    }

    const pngBoost = fs.hasReferencePng ? 10 : 0;
    const roleBoost = (fs.frameRole ?? 'screen') === 'screen' ? 5 : 0;
    return { fs, score, rank: score + pngBoost + roleBoost, index };
  });

  const matched = scored
    .filter((x) => x.score > 0)
    .sort((a, b) => b.rank - a.rank || a.index - b.index)
    .map((x) => x.fs);

  if (matched.length > 0) {
    return matched;
  }

  return scored
    .filter((x) => Boolean(x.fs.hasReferencePng))
    .sort((a, b) => b.rank - a.rank || a.index - b.index)
    .map((x) => x.fs);
}

/** Summarizes each screen for the top storyboard strip so users can scan API load counts and warnings at a glance. */
export function buildScreenStoryboardSummaries(
  handbook: BusinessHandbook,
  figmaScreens: HandbookFigmaScreenInfo[],
): ScreenStoryboardSummary[] {
  const screens = handbook.screens ?? [];
  const gaps = handbook.gaps ?? [];

  return screens.map((screen) => {
    const linked = resolveLinkedFigmaScreens(screen, figmaScreens);
    const primaryFigmaScreen =
      linked.find((f) => Boolean(f.hasReferencePng)) ?? linked[0] ?? null;

    let onLoadApiCount = 0;
    let userActionCount = 0;

    for (const act of screen.actions ?? []) {
      const apiLen = (act.apis ?? []).length;
      if (act.phase === 'on_load') {
        onLoadApiCount += Math.max(apiLen, 1);
      } else {
        userActionCount += 1;
      }
    }

    const openGapCount = gaps.filter((g) => !g.resolved && g.screenId === screen.id).length;

    return {
      screenId: screen.id,
      name: screen.name || screen.id,
      onLoadApiCount,
      userActionCount,
      openGapCount,
      primaryFigmaScreen,
    };
  });
}

function scoreBoxForPin(
  pin: { kind: VisualPinKind; label: string; uiTarget: string; apiField: string; actionName: string },
  box: FigmaNodeBox,
  usedNodeIds: Set<string>,
): number {
  const boxText = normalizeVi(box.text);
  const boxName = normalizeVi(box.name);
  const candidates = [pin.label, pin.uiTarget, pin.actionName, pin.apiField]
    .map((s) => normalizeVi(s))
    .filter((s) => s.length >= 2);

  if (candidates.length === 0 || (!boxText && !boxName)) return 0;

  let best = 0;
  for (const cand of candidates) {
    if (boxText && boxText === cand) {
      best = Math.max(best, 100);
      continue;
    }
    if (boxText && (boxText.includes(cand) || cand.includes(boxText))) {
      best = Math.max(best, 65);
    }

    const candTokens = tokenizeVi(cand);
    if (candTokens.length > 0 && boxText) {
      const boxTokens = new Set(tokenizeVi(boxText));
      const hits = candTokens.filter((t) => boxTokens.has(t)).length;
      if (hits > 0) {
        best = Math.max(best, Math.round(45 * (hits / candTokens.length)));
      }
    }

    if (boxName === cand) {
      best = Math.max(best, 55);
    } else if (candTokens.length > 0 && boxName) {
      const nameTokens = new Set(tokenizeVi(boxName));
      const hits = candTokens.filter((t) => nameTokens.has(t)).length;
      if (hits > 0) {
        best = Math.max(best, Math.round(30 * (hits / candTokens.length)));
      }
    }
  }

  if (best === 0) return 0;

  if (box.w < 0.65 && box.h < 0.25) best += 12;
  if ((box.kind ?? '').toUpperCase() === 'TEXT') best += 8;
  if (usedNodeIds.has(box.nodeId)) best -= 20;

  return best;
}

interface RawPinCandidate {
  pinKey: string;
  dedupeKey: string;
  kind: VisualPinKind;
  label: string;
  apiField: string;
  uiTarget: string;
  actionId: string;
  actionName: string;
  method: string;
  endpoint: string;
  note: string;
}

/** Collects numbered UI/API pins for a screen, honoring manual overrides first and auto-matching remaining items to Figma IR boxes. */
export function buildVisualPinsForScreen(
  screen: HandbookScreen,
  gaps: HandbookGap[],
  figmaScreenId: string,
  figmaBoxes: FigmaNodeBox[],
  pinOverrides: HandbookPinOverride[],
): VisualPin[] {
  const candidates: RawPinCandidate[] = [];
  const seen = new Set<string>();

  for (const action of screen.actions ?? []) {
    const isInteractive = action.phase !== 'on_load' && action.phase !== 'background';
    const triggerLabel = (action.name || action.trigger || '').trim();
    if (isInteractive && triggerLabel) {
      const normTrigger = normalizeVi(triggerLabel);
      const dedupeKey = `action::${normTrigger}`;
      if (!seen.has(dedupeKey)) {
        seen.add(dedupeKey);
        const firstApi = (action.apis ?? [])[0];
        candidates.push({
          pinKey: `${screen.id}::${action.id}::action::${normTrigger}`,
          dedupeKey,
          kind: 'action',
          label: triggerLabel,
          apiField: '',
          uiTarget: action.trigger?.trim() || triggerLabel,
          actionId: action.id,
          actionName: action.name,
          method: firstApi ? (firstApi.method ?? '').toUpperCase() : '',
          endpoint: firstApi ? firstApi.endpoint : '',
          note: action.trigger?.trim() || '',
        });
      }
    }

    for (const api of action.apis ?? []) {
      const method = (api.method ?? '').trim().toUpperCase();
      const endpoint = (api.endpoint ?? '').trim();

      for (const field of api.fields ?? []) {
        const label = (field.uiLabel || field.uiTarget || field.apiField || '').trim();
        if (!label) continue;
        const kind: VisualPinKind = field.direction === 'request' ? 'input' : 'output';
        const dedupeKey = `${kind}::${normalizeVi(label)}::${normalizeVi(field.apiField || '')}`;
        if (seen.has(dedupeKey)) continue;
        seen.add(dedupeKey);

        const keyField = (field.apiField || label).trim();
        candidates.push({
          pinKey: `${screen.id}::${action.id}::${kind}::${normalizeVi(keyField)}`,
          dedupeKey,
          kind,
          label,
          apiField: field.apiField ?? '',
          uiTarget: field.uiTarget?.trim() || label,
          actionId: action.id,
          actionName: action.name,
          method,
          endpoint,
          note: field.note ?? '',
        });
      }
    }
  }

  const overrideMap = new Map<string, HandbookPinOverride>();
  for (const ov of pinOverrides ?? []) {
    if (ov.figmaScreenId === figmaScreenId) {
      overrideMap.set(ov.pinKey, ov);
    }
  }

  const usedNodeIds = new Set<string>();
  const screenOpenGaps = (gaps ?? []).filter((g) => !g.resolved && g.screenId === screen.id);

  return candidates.map((cand, index) => {
    const number = index + 1;
    const warningCount = screenOpenGaps.filter(
      (g) => !g.actionId || g.actionId === cand.actionId,
    ).length;

    const manual = overrideMap.get(cand.pinKey);
    if (manual) {
      return {
        pinKey: cand.pinKey,
        number,
        kind: cand.kind,
        label: cand.label,
        apiField: cand.apiField,
        uiTarget: cand.uiTarget,
        actionId: cand.actionId,
        actionName: cand.actionName,
        method: cand.method,
        endpoint: cand.endpoint,
        note: cand.note,
        source: 'manual',
        x: manual.x,
        y: manual.y,
        w: manual.w,
        h: manual.h,
        warningCount,
      };
    }

    let bestBox: FigmaNodeBox | null = null;
    let bestScore = 0;
    for (const box of figmaBoxes ?? []) {
      const sc = scoreBoxForPin(cand, box, usedNodeIds);
      if (sc > bestScore) {
        bestScore = sc;
        bestBox = box;
      }
    }

    if (bestBox && bestScore >= 25) {
      usedNodeIds.add(bestBox.nodeId);
      return {
        pinKey: cand.pinKey,
        number,
        kind: cand.kind,
        label: cand.label,
        apiField: cand.apiField,
        uiTarget: cand.uiTarget,
        actionId: cand.actionId,
        actionName: cand.actionName,
        method: cand.method,
        endpoint: cand.endpoint,
        note: cand.note,
        source: 'auto',
        x: bestBox.x,
        y: bestBox.y,
        w: bestBox.w,
        h: bestBox.h,
        warningCount,
      };
    }

    return {
      pinKey: cand.pinKey,
      number,
      kind: cand.kind,
      label: cand.label,
      apiField: cand.apiField,
      uiTarget: cand.uiTarget,
      actionId: cand.actionId,
      actionName: cand.actionName,
      method: cand.method,
      endpoint: cand.endpoint,
      note: cand.note,
      source: 'unplaced',
      x: 0,
      y: 0,
      w: 0.08,
      h: 0.04,
      warningCount,
    };
  });
}

function classifyResponseCaseKind(condition: string, uiHandling: string): 'empty' | 'success' | 'error' {
  const hay = normalizeVi(`${condition} ${uiHandling}`);
  const emptyTerms = [
    'rong',
    'empty',
    'khong co du lieu',
    'khong co ket qua',
    'khong tim thay du lieu',
    '0 ban ghi',
    'trang thai trong',
    '[]',
  ];
  if (emptyTerms.some((term) => hay.includes(term))) {
    return 'empty';
  }

  const errorTerms = [
    'loi',
    'err_',
    'error',
    '400',
    '401',
    '403',
    '404',
    '409',
    '422',
    '500',
    '502',
    '503',
    '504',
    'timeout',
    'that bai',
    'het han',
    'khong hop le',
    'mat mang',
    'tu choi',
  ];
  if (errorTerms.some((term) => hay.includes(term))) {
    return 'error';
  }

  if (hay.includes('200') || hay.includes('thanh cong') || hay.includes('hop le')) {
    return 'success';
  }

  return 'error';
}

/** Converts technical HandbookActions into a plain-Vietnamese 3-step textbook flow linked to numbered Figma pins. */
export function buildActionStorySteps(
  screen: HandbookScreen,
  pins: VisualPin[],
  gaps: HandbookGap[],
): ActionStoryStep[] {
  const actions = screen.actions ?? [];
  const screenGaps = (gaps ?? []).filter((g) => !g.resolved && g.screenId === screen.id);

  return actions.map((action) => {
    const isOnLoad = action.phase === 'on_load';
    const isBackground = action.phase === 'background';
    let whenLabel = (action.trigger ?? '').trim() || action.name || action.id;
    if (isOnLoad) {
      whenLabel = 'Vừa mở màn hình';
    } else if (isBackground) {
      whenLabel = 'Tự động chạy nền';
    }

    const actionPins = pins.filter((p) => p.actionId === action.id);
    const inputPins = actionPins.filter((p) => p.kind === 'input' || p.kind === 'action');
    const successPins = actionPins.filter((p) => p.kind === 'output');

    const apis = action.apis ?? [];
    const hasApi = apis.length > 0;
    const apiBadges = apis.map((api) => ({
      method: (api.method ?? 'API').trim().toUpperCase() || 'API',
      endpoint: (api.endpoint ?? '').trim() || '—',
    }));

    const firstPurpose = apis.map((a) => (a.purpose ?? '').trim()).find(Boolean) ?? '';
    let serverTitle = 'Xử lý trực tiếp trên màn hình (không cần hỏi máy chủ)';
    if (hasApi) {
      serverTitle = firstPurpose || 'Gọi máy chủ lấy hoặc lưu dữ liệu';
    }

    const successRules: string[] = [...(action.rules ?? [])];
    const emptyCases: ResponseStoryCase[] = [];
    const errorCases: ResponseStoryCase[] = [];

    for (const api of apis) {
      for (const rb of api.responseBehaviors ?? []) {
        const cls = classifyResponseCaseKind(rb.condition, rb.uiHandling);
        if (cls === 'empty') {
          emptyCases.push({
            condition: rb.condition,
            uiHandling: rb.uiHandling,
            status: rb.status,
          });
        } else if (cls === 'success') {
          successRules.push(`${rb.condition}: ${rb.uiHandling}`);
        } else {
          errorCases.push({
            condition: rb.condition,
            uiHandling: rb.uiHandling,
            status: rb.status,
          });
        }
      }
    }

    for (const ec of action.edgeCases ?? []) {
      const uiHandling = ec.actualInCode?.trim() || ec.expectedByTlnv;
      const cls = classifyResponseCaseKind(ec.scenario, uiHandling);
      if (cls === 'empty') {
        emptyCases.push({
          condition: ec.scenario,
          uiHandling,
          status: ec.status,
        });
      } else {
        errorCases.push({
          condition: ec.scenario,
          uiHandling,
          status: ec.status,
        });
      }
    }

    const openGaps = screenGaps.filter((g) => g.actionId === action.id);

    return {
      actionId: action.id,
      actionName: action.name || action.id,
      isOnLoad,
      isBackground,
      whenLabel,
      inputPins,
      serverTitle,
      apiBadges,
      hasApi,
      successPins,
      successRules,
      emptyCases,
      errorCases,
      openGaps,
    };
  });
}
