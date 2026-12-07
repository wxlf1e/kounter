import type { DocFile } from './types';

function normalizeText(s: string): string {
  return s
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd');
}

export type HandbookFieldDirection = 'request' | 'response' | 'both';
export type HandbookActionPhase = 'on_load' | 'user_action' | 'background';
export type HandbookBehaviorStatus = 'spec_only' | 'ok' | 'missing' | 'mismatch';
export type HandbookEdgeStatus = 'tlnv_only' | 'ok' | 'missing' | 'mismatch';
export type HandbookGapSeverity = 'high' | 'medium';
export type HandbookGapCategory =
  | 'missing_case'
  | 'missing_rule'
  | 'ambiguous'
  | 'conflict'
  | 'api_mismatch'
  | 'code_deviation'
  | (string & {});
export type HandbookGapSource =
  | 'tlnv'
  | 'api_vs_tlnv'
  | 'figma_vs_tlnv'
  | 'api_vs_figma'
  | 'code_diff';

export interface HandbookSource {
  name: string;
  absPath: string;
}

export interface HandbookFieldMapping {
  uiLabel: string;
  apiField: string;
  direction: HandbookFieldDirection;
  uiTarget?: string;
  note: string;
}

export interface HandbookResponseBehavior {
  condition: string;
  uiHandling: string;
  status: HandbookBehaviorStatus;
  actualInCode?: string | null;
}

export interface HandbookActionApi {
  method: string;
  endpoint: string;
  purpose: string;
  codeRef?: string | null;
  fields: HandbookFieldMapping[];
  responseBehaviors?: HandbookResponseBehavior[];
}

export interface HandbookEdgeCase {
  scenario: string;
  expectedByTlnv: string;
  actualInCode?: string | null;
  status: HandbookEdgeStatus;
}

export interface HandbookDeviation {
  description: string;
  tlnvSays: string;
  codeDoes: string;
  codeRef?: string | null;
  severity: HandbookGapSeverity;
}

export interface HandbookAction {
  id: string;
  name: string;
  phase?: HandbookActionPhase;
  trigger: string;
  codeRef?: string | null;
  rules: string[];
  apis: HandbookActionApi[];
  edgeCases: HandbookEdgeCase[];
  codeDeviations: HandbookDeviation[];
}

export interface HandbookScreen {
  id: string;
  name: string;
  summary: string;
  route?: string | null;
  componentFile?: string | null;
  figmaScreenNames?: string[];
  uiDisplayRules?: string[];
  actions: HandbookAction[];
}

export interface HandbookGap {
  id: string;
  severity: HandbookGapSeverity;
  category: HandbookGapCategory;
  title: string;
  detail: string;
  screenId?: string | null;
  actionId?: string | null;
  questionForTeam: string;
  source: HandbookGapSource;
  resolved: boolean;
  resolutionNote: string;
}

export interface BusinessHandbook {
  schemaVersion: number;
  featureName: string;
  summary: string;
  tlnvSources: HandbookSource[];
  apiSources?: HandbookSource[];
  figmaScreens?: string[];
  featureScope: string;
  summarizedAt?: string | null;
  mappedAt?: string | null;
  repoBranch?: string | null;
  repoHead?: string | null;
  screens: HandbookScreen[];
  gaps: HandbookGap[];
}

export interface HandbookFigmaScreenInfo {
  id: string;
  name: string;
  frameRole?: string;
  parentScreenId?: string | null;
  stateOfScreenId?: string | null;
  stateLabel?: string;
  included?: boolean;
  routeHint?: string;
  displayCondition?: string;
  notes?: string;
  hasReferencePng?: boolean;
  hasDesignSummary?: boolean;
}

export interface HandbookDriftReport {
  changedFiles: string[];
  affectedFiles: string[];
  staleScreenIds: string[];
  staleActionIds: string[];
  workingTreeDirty: boolean;
}

export interface BizflowHandbookResponse {
  ok: boolean;
  exists: boolean;
  handbook: BusinessHandbook | null;
  tlnvFiles: DocFile[];
  apiFiles?: DocFile[];
  apiNote?: string;
  figmaScreens?: HandbookFigmaScreenInfo[];
  featureDirs: string[];
  defaultScope: string;
  isStale?: boolean;
  staleReasons?: string[];
  drift?: HandbookDriftReport;
  lastParseError?: string;
}

export interface HandbookApiLookupRow {
  screenId: string;
  screenName: string;
  actionId: string;
  actionName: string;
  phase?: HandbookActionPhase;
  method: string;
  endpoint: string;
  purpose: string;
  codeRef: string;
  fields: HandbookFieldMapping[];
  responseBehaviors?: HandbookResponseBehavior[];
  errorCases: HandbookEdgeCase[];
}

export interface FilteredHandbookResult {
  screens: HandbookScreen[];
  gaps: HandbookGap[];
  matchedActionIds: Set<string>;
  matchedScreenIds: Set<string>;
  totalMatches: number;
}

function matchesTokens(haystack: string, tokens: string[]): boolean {
  if (tokens.length === 0) return true;
  const norm = normalizeText(haystack);
  return tokens.every((tok) => norm.includes(tok));
}

function buildScreenSearchText(screen: HandbookScreen): string {
  return [
    screen.name,
    screen.summary,
    screen.route ?? '',
    ...(screen.figmaScreenNames ?? []),
    ...(screen.uiDisplayRules ?? []),
  ]
    .filter(Boolean)
    .join(' ');
}

function buildActionSearchText(action: HandbookAction): string {
  const phaseLabel = action.phase === 'on_load' ? 'vao man on_load' : '';
  const parts: string[] = [action.name, phaseLabel, action.trigger, ...(action.rules ?? [])];

  for (const api of action.apis ?? []) {
    parts.push(api.method, api.endpoint, api.purpose);
    for (const field of api.fields ?? []) {
      parts.push(field.uiLabel, field.apiField, field.uiTarget ?? '', field.note);
    }
    for (const rb of api.responseBehaviors ?? []) {
      parts.push(rb.condition, rb.uiHandling, rb.actualInCode ?? '');
    }
  }

  for (const ec of action.edgeCases ?? []) {
    parts.push(ec.scenario, ec.expectedByTlnv, ec.actualInCode ?? '');
  }

  for (const dev of action.codeDeviations ?? []) {
    parts.push(dev.description, dev.tlnvSays, dev.codeDoes);
  }

  return parts.filter(Boolean).join(' ');
}

function buildGapSearchText(gap: HandbookGap): string {
  return [gap.title, gap.detail, gap.questionForTeam, gap.resolutionNote, gap.category]
    .filter(Boolean)
    .join(' ');
}

/** Filters screens, actions, and gaps using diacritic-insensitive multi-token AND matching. */
export function filterHandbook(handbook: BusinessHandbook, query: string): FilteredHandbookResult {
  const allScreens = handbook.screens ?? [];
  const allGaps = handbook.gaps ?? [];
  const tokens = normalizeText(query).trim().split(/\s+/).filter(Boolean);

  if (tokens.length === 0) {
    const matchedScreenIds = new Set<string>();
    const matchedActionIds = new Set<string>();
    let totalActionCount = 0;

    for (const screen of allScreens) {
      matchedScreenIds.add(screen.id);
      const actions = screen.actions ?? [];
      for (const action of actions) {
        matchedActionIds.add(action.id);
        totalActionCount += 1;
      }
      if (actions.length === 0) {
        totalActionCount += 1;
      }
    }

    return {
      screens: allScreens,
      gaps: allGaps,
      matchedActionIds,
      matchedScreenIds,
      totalMatches: totalActionCount + allGaps.length,
    };
  }

  const filteredScreens: HandbookScreen[] = [];
  const matchedScreenIds = new Set<string>();
  const matchedActionIds = new Set<string>();
  let screenOrActionMatches = 0;

  for (const screen of allScreens) {
    const screenMatched = matchesTokens(buildScreenSearchText(screen), tokens);
    const actions = screen.actions ?? [];
    const matchingActions: HandbookAction[] = [];

    for (const action of actions) {
      if (matchesTokens(buildActionSearchText(action), tokens)) {
        matchingActions.push(action);
        matchedActionIds.add(action.id);
      }
    }

    if (matchingActions.length > 0) {
      matchedScreenIds.add(screen.id);
      filteredScreens.push({ ...screen, actions: matchingActions });
      screenOrActionMatches += matchingActions.length;
    } else if (screenMatched) {
      matchedScreenIds.add(screen.id);
      filteredScreens.push({ ...screen, actions: [...actions] });
      screenOrActionMatches += 1;
    }
  }

  const filteredGaps = allGaps.filter((gap) => matchesTokens(buildGapSearchText(gap), tokens));

  return {
    screens: filteredScreens,
    gaps: filteredGaps,
    matchedActionIds,
    matchedScreenIds,
    totalMatches: screenOrActionMatches + filteredGaps.length,
  };
}

/** Flattens APIs across screens and actions, deduplicating same (screenId, actionId, method, endpoint). */
export function flattenHandbookApis(handbook: BusinessHandbook): HandbookApiLookupRow[] {
  const rows: HandbookApiLookupRow[] = [];
  const seen = new Set<string>();

  for (const screen of handbook.screens ?? []) {
    for (const action of screen.actions ?? []) {
      for (const api of action.apis ?? []) {
        const method = (api.method ?? '').trim().toUpperCase();
        const endpoint = (api.endpoint ?? '').trim();
        const dedupeKey = `${screen.id}::${action.id}::${method}::${endpoint}`;
        if (seen.has(dedupeKey)) continue;
        seen.add(dedupeKey);

        const apiCodeRef = (api.codeRef ?? '').trim();
        const actionCodeRef = (action.codeRef ?? '').trim();
        const codeRef = apiCodeRef || actionCodeRef;

        rows.push({
          screenId: screen.id,
          screenName: screen.name,
          actionId: action.id,
          actionName: action.name,
          phase: action.phase,
          method,
          endpoint,
          purpose: api.purpose ?? '',
          codeRef,
          fields: [...(api.fields ?? [])],
          responseBehaviors: [...(api.responseBehaviors ?? [])],
          errorCases: [...(action.edgeCases ?? [])],
        });
      }
    }
  }

  return rows;
}

/** Parses code references such as `src/app/a.ts:142`, `@src/app/a.ts#L142-L150`, or `src/app/a.ts`. */
export function parseCodeRefLocation(codeRef?: string | null): { file: string; line?: number } | null {
  if (!codeRef) return null;
  const cleaned = codeRef.trim().replace(/^@+/, '').replace(/^`+|`+$/g, '').trim();
  if (!cleaned) return null;

  const hashMatch = /^(.+?)#L(\d+)(?:-L?\d+)?$/i.exec(cleaned);
  if (hashMatch) {
    const file = hashMatch[1].trim();
    const line = Number.parseInt(hashMatch[2], 10);
    if (!file) return null;
    if (Number.isFinite(line) && line > 0) {
      return { file, line };
    }
    return { file };
  }

  const colonMatch = /^(.+?):(\d+)(?::\d+|-\d+)?$/.exec(cleaned);
  if (colonMatch) {
    const file = colonMatch[1].trim();
    const line = Number.parseInt(colonMatch[2], 10);
    if (!file) return null;
    if (Number.isFinite(line) && line > 0) {
      return { file, line };
    }
    return { file };
  }

  return { file: cleaned };
}

function escapeMdCell(value: string): string {
  return (value ?? '').replace(/\|/g, '\\|').replace(/\r?\n/g, ' ').trim();
}

/** Exports the Business Handbook as clean, readable Vietnamese Markdown. */
export function handbookToMarkdown(handbook: BusinessHandbook): string {
  const lines: string[] = [];
  const title = (handbook.featureName ?? '').trim() || 'Sổ tay Nghiệp vụ';
  lines.push(`# ${title}`);

  if (handbook.summary?.trim()) {
    lines.push('', handbook.summary.trim());
  }

  const metaLines: string[] = [];
  if (handbook.featureScope?.trim()) {
    metaLines.push(`- **Phạm vi code:** \`${handbook.featureScope.trim()}\``);
  }
  if (handbook.repoBranch?.trim() || handbook.repoHead?.trim()) {
    const branch = handbook.repoBranch?.trim() || '?';
    const head = handbook.repoHead?.trim() ? ` (${handbook.repoHead.trim()})` : '';
    metaLines.push(`- **Nhánh Git:** \`${branch}\`${head}`);
  }
  if ((handbook.tlnvSources ?? []).length > 0) {
    const sourceNames = handbook.tlnvSources.map((s) => s.name).filter(Boolean).join(', ');
    if (sourceNames) {
      metaLines.push(`- **Tài liệu TLNV:** ${sourceNames}`);
    }
  }
  if ((handbook.apiSources ?? []).length > 0) {
    const apiNames = (handbook.apiSources ?? []).map((s) => s.name).filter(Boolean).join(', ');
    if (apiNames) {
      metaLines.push(`- **Tài liệu API:** ${apiNames}`);
    }
  }
  if ((handbook.figmaScreens ?? []).length > 0) {
    metaLines.push(`- **Màn hình Figma:** ${(handbook.figmaScreens ?? []).join(', ')}`);
  }
  if (metaLines.length > 0) {
    lines.push('', ...metaLines);
  }

  const screens = handbook.screens ?? [];
  lines.push('', '## Màn hình & Thao tác');
  if (screens.length === 0) {
    lines.push('', '_Chưa có màn hình nào được ghi nhận._');
  } else {
    for (const screen of screens) {
      const routeSuffix = screen.route?.trim() ? ` (\`${screen.route.trim()}\`)` : '';
      lines.push('', `### ${screen.name || screen.id}${routeSuffix}`);
      if (screen.summary?.trim()) {
        lines.push('', screen.summary.trim());
      }
      if ((screen.figmaScreenNames ?? []).length > 0) {
        lines.push('', `- **Frame Figma:** ${(screen.figmaScreenNames ?? []).join(', ')}`);
      }
      if (screen.componentFile?.trim()) {
        lines.push('', `- **Component:** \`${screen.componentFile.trim()}\``);
      }
      if ((screen.uiDisplayRules ?? []).length > 0) {
        lines.push('', '**Logic hiển thị UI:**');
        for (const uiRule of screen.uiDisplayRules ?? []) {
          lines.push(`- ${uiRule}`);
        }
      }

      for (const action of screen.actions ?? []) {
        const phaseBadge = action.phase === 'on_load' ? '[Vào màn] ' : '';
        lines.push('', `#### ${phaseBadge}${action.name || action.id}`);
        if (action.trigger?.trim()) {
          lines.push(`- **Kích hoạt:** ${action.trigger.trim()}`);
        }
        if (action.codeRef?.trim()) {
          lines.push(`- **Code:** \`${action.codeRef.trim()}\``);
        }

        if ((action.rules ?? []).length > 0) {
          lines.push('', '**Quy tắc nghiệp vụ:**');
          for (const rule of action.rules) {
            lines.push(`- ${rule}`);
          }
        }

        if ((action.apis ?? []).length > 0) {
          lines.push('', '**API liên quan:**');
          for (const api of action.apis) {
            const method = (api.method ?? '').trim().toUpperCase();
            const endpoint = (api.endpoint ?? '').trim();
            const purpose = api.purpose?.trim() ? ` — ${api.purpose.trim()}` : '';
            const ref = api.codeRef?.trim() ? ` (\`${api.codeRef.trim()}\`)` : '';
            lines.push(`- \`${method} ${endpoint}\`${purpose}${ref}`);

            if ((api.fields ?? []).length > 0) {
              lines.push('');
              lines.push('| Nhãn UI | Trường API | Chiều | Vùng UI | Ghi chú |');
              lines.push('| --- | --- | --- | --- | --- |');
              for (const field of api.fields) {
                lines.push(
                  `| ${escapeMdCell(field.uiLabel)} | \`${escapeMdCell(field.apiField)}\` | ${escapeMdCell(field.direction)} | ${escapeMdCell(field.uiTarget ?? '')} | ${escapeMdCell(field.note)} |`,
                );
              }
              lines.push('');
            }

            if ((api.responseBehaviors ?? []).length > 0) {
              lines.push('', '| BE trả về | UI xử lý | Trạng thái |');
              lines.push('| --- | --- | --- |');
              for (const rb of api.responseBehaviors ?? []) {
                const statusInfo = rb.actualInCode?.trim()
                  ? `${rb.status} (${rb.actualInCode.trim()})`
                  : rb.status;
                lines.push(
                  `| ${escapeMdCell(rb.condition)} | ${escapeMdCell(rb.uiHandling)} | ${escapeMdCell(statusInfo)} |`,
                );
              }
              lines.push('');
            }
          }
        }

        if ((action.edgeCases ?? []).length > 0) {
          lines.push('', '**Ngoại lệ / Case biên:**');
          for (const ec of action.edgeCases) {
            const actual = ec.actualInCode?.trim() ? ` · Code: ${ec.actualInCode.trim()}` : '';
            lines.push(`- [${ec.status}] **${ec.scenario}** — TLNV: ${ec.expectedByTlnv}${actual}`);
          }
        }

        if ((action.codeDeviations ?? []).length > 0) {
          lines.push('', '**Sai lệch Code vs TLNV:**');
          for (const dev of action.codeDeviations) {
            const ref = dev.codeRef?.trim() ? ` (\`${dev.codeRef.trim()}\`)` : '';
            lines.push(
              `- [${dev.severity}] ${dev.description}${ref} — TLNV: ${dev.tlnvSays} / Code: ${dev.codeDoes}`,
            );
          }
        }
      }
    }
  }

  const gaps = handbook.gaps ?? [];
  lines.push('', '## Điểm cần làm rõ & Sai lệch (Gaps)');
  if (gaps.length === 0) {
    lines.push('', '_Không có điểm cần làm rõ nào._');
  } else {
    for (const gap of gaps) {
      const resolvedTag = gap.resolved ? '[Đã chốt] ' : '';
      const severityTag = `[${(gap.severity || 'medium').toUpperCase()}]`;
      lines.push('', `- ${resolvedTag}${severityTag} **${gap.title}** (\`${gap.category}\`, nguồn: \`${gap.source}\`)`);
      if (gap.detail?.trim()) {
        lines.push(`  - Chi tiết: ${gap.detail.trim()}`);
      }
      if (gap.questionForTeam?.trim()) {
        lines.push(`  - Câu hỏi cho team: ${gap.questionForTeam.trim()}`);
      }
      if (gap.resolutionNote?.trim()) {
        lines.push(`  - Hướng chốt: ${gap.resolutionNote.trim()}`);
      }
    }
  }

  return lines.join('\n').trim() + '\n';
}
