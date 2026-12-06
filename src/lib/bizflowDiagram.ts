import type {
  BusinessHandbook,
  HandbookAction,
  HandbookFieldMapping,
  HandbookScreen,
} from './bizflowHandbook';

export type HandbookDiagramMode = 'flowchart' | 'sequence';

export interface HandbookDiagramScope {
  screenId?: string;
  actionId?: string;
}

export interface GeneratedHandbookDiagram {
  chart: string;
  mode: HandbookDiagramMode;
  title: string;
  subtitle: string;
  emptyReason: string;
  hasApis: boolean;
}

const RESERVED_KEYWORDS = new Set([
  'end',
  'subgraph',
  'classdef',
  'class',
  'style',
  'click',
  'linkstyle',
  'direction',
  'graph',
  'flowchart',
  'sequencediagram',
  'participant',
  'actor',
  'note',
  'loop',
  'alt',
  'else',
  'opt',
  'par',
  'and',
  'critical',
  'break',
  'rect',
  'activate',
  'deactivate',
]);

/** Sanitizes Vietnamese labels so Mermaid flowchart and sequence parsers never choke on brackets, quotes, arrows, or reserved keywords. */
export function sanitizeMermaidLabel(raw: string, maxLen = 64): string {
  let s = (raw ?? '')
    .replace(/[\r\n\t]+/g, ' ')
    .replace(/-->>/g, ' - ')
    .replace(/->>/g, ' - ')
    .replace(/-->/g, ' - ')
    .replace(/---/g, ' - ')
    .replace(/\$\$/g, ' USD ')
    .replace(/["`]/g, "'")
    .replace(/[\[\]{}()<>]/g, ' ')
    .replace(/[|;#]/g, ' · ')
    .replace(/:/g, ' - ')
    .replace(/\s+/g, ' ')
    .trim();

  if (!s) return 'Trống';

  if (RESERVED_KEYWORDS.has(s.toLowerCase())) {
    s = `Mục ${s}`;
  }

  const chars = Array.from(s);
  if (maxLen > 3 && chars.length > maxLen) {
    return `${chars.slice(0, maxLen - 1).join('').trimEnd()}…`;
  }
  return s;
}

function formatFieldSummary(fields: HandbookFieldMapping[], direction?: 'request' | 'response'): string {
  const filtered = fields.filter((f) => {
    if (!direction) return true;
    return f.direction === direction || f.direction === 'both';
  });
  if (filtered.length === 0) return '';
  const names = filtered
    .slice(0, 3)
    .map((f) => sanitizeMermaidLabel(f.apiField || f.uiLabel, 24))
    .filter(Boolean);
  if (names.length === 0) return '';
  const extra = filtered.length > 3 ? ` +${filtered.length - 3}` : '';
  return `${names.join(', ')}${extra}`;
}

function collectActionWarnings(handbook: BusinessHandbook, screenId: string, action: HandbookAction): number {
  const devCount = (action.codeDeviations ?? []).length;
  const openGapCount = (handbook.gaps ?? []).filter(
    (g) => !g.resolved && g.screenId === screenId && (!g.actionId || g.actionId === action.id),
  ).length;
  return devCount + openGapCount;
}

function resolveScreenAndActions(
  handbook: BusinessHandbook,
  scope: HandbookDiagramScope,
): { screen: HandbookScreen | null; actions: HandbookAction[] } {
  const screens = handbook.screens ?? [];
  if (screens.length === 0) return { screen: null, actions: [] };
  const sid = (scope.screenId ?? '').trim();
  const screen = sid ? screens.find((s) => s.id === sid) ?? screens[0] : null;
  if (!screen) return { screen: null, actions: [] };
  const allActions = screen.actions ?? [];
  const aid = (scope.actionId ?? '').trim();
  if (aid) {
    const matched = allActions.find((a) => a.id === aid);
    return { screen, actions: matched ? [matched] : allActions };
  }
  return { screen, actions: allActions };
}

function buildFeatureOverviewFlowchart(handbook: BusinessHandbook): GeneratedHandbookDiagram {
  const screens = handbook.screens ?? [];
  const lines: string[] = ['flowchart TD'];
  const featureLabel = sanitizeMermaidLabel(handbook.featureName || 'Tính năng', 48);
  lines.push(`  ROOT["${featureLabel}"]`);

  let hasApis = false;
  const warnNodeIds: string[] = [];
  const apiNodeIds: string[] = [];

  for (let si = 0; si < screens.length; si++) {
    const scr = screens[si];
    const scrNodeId = `S${si}`;
    const scrLabel = sanitizeMermaidLabel(scr.name || scr.id, 42);
    lines.push(`  ${scrNodeId}["${scrLabel}"]`);
    lines.push(`  ROOT --> ${scrNodeId}`);

    const actions = scr.actions ?? [];
    if (actions.length === 0) {
      const emptyActId = `A${si}_empty`;
      lines.push(`  ${emptyActId}["Chưa tách thao tác chi tiết"]`);
      lines.push(`  ${scrNodeId} --> ${emptyActId}`);
      continue;
    }

    for (let ai = 0; ai < actions.length; ai++) {
      const act = actions[ai];
      const actNodeId = `A${si}_${ai}`;
      const apis = act.apis ?? [];
      if (apis.length > 0) hasApis = true;

      const warnCount = collectActionWarnings(handbook, scr.id, act);
      const parts: string[] = [sanitizeMermaidLabel(act.name || act.id, 42)];
      if (apis.length > 0) {
        const firstApi = apis[0];
        const apiHint = sanitizeMermaidLabel(`${firstApi.method} ${firstApi.endpoint}`, 44);
        parts.push(apis.length > 1 ? `${apiHint} (+${apis.length - 1})` : apiHint);
      }
      if (warnCount > 0) {
        parts.push(`⚠ ${warnCount} lưu ý / lệch TLNV`);
        warnNodeIds.push(actNodeId);
      } else if (apis.length > 0) {
        apiNodeIds.push(actNodeId);
      }

      lines.push(`  ${actNodeId}["${parts.join('<br/>')}"]`);
      lines.push(`  ${scrNodeId} --> ${actNodeId}`);
    }
  }

  if (warnNodeIds.length > 0) {
    lines.push('  classDef warnNode stroke:#d97706,stroke-width:2px');
    lines.push(`  class ${warnNodeIds.join(',')} warnNode`);
  }
  if (apiNodeIds.length > 0) {
    lines.push('  classDef apiNode stroke:#0284c7,stroke-width:1.5px');
    lines.push(`  class ${apiNodeIds.join(',')} apiNode`);
  }

  return {
    chart: lines.join('\n'),
    mode: 'flowchart',
    title: handbook.featureName?.trim() || 'Toàn bộ Feature',
    subtitle: `${screens.length} màn hình · Chọn riêng 1 màn hình để xem rõ API, trường & nhánh lỗi`,
    emptyReason: '',
    hasApis,
  };
}

/** Builds a Mermaid flowchart for either the full feature overview or a scoped screen/action deep dive. */
export function buildFlowchartMermaid(
  handbook: BusinessHandbook,
  scope: HandbookDiagramScope = {},
): GeneratedHandbookDiagram {
  const screens = handbook.screens ?? [];
  if (screens.length === 0) {
    return {
      chart: '',
      mode: 'flowchart',
      title: 'Luồng nghiệp vụ',
      subtitle: '',
      emptyReason: 'Chưa có màn hình nào trong sổ tay để vẽ sơ đồ.',
      hasApis: false,
    };
  }

  if (!(scope.screenId ?? '').trim()) {
    return buildFeatureOverviewFlowchart(handbook);
  }

  const { screen, actions } = resolveScreenAndActions(handbook, scope);
  if (!screen) {
    return buildFeatureOverviewFlowchart(handbook);
  }

  const lines: string[] = ['flowchart TD'];
  const scrLabel = sanitizeMermaidLabel(screen.name || screen.id, 48);
  lines.push(`  SCR["${scrLabel}"]`);

  if (actions.length === 0) {
    lines.push('  EMPTY["Chưa tách thao tác chi tiết cho màn hình này"]');
    lines.push('  SCR --> EMPTY');
    return {
      chart: lines.join('\n'),
      mode: 'flowchart',
      title: screen.name || screen.id,
      subtitle: 'Chưa có thao tác chi tiết',
      emptyReason: '',
      hasApis: false,
    };
  }

  let hasApis = false;
  const warnIds: string[] = [];
  const apiIds: string[] = [];

  for (let ai = 0; ai < actions.length; ai++) {
    const act = actions[ai];
    const actId = `ACT_${ai}`;
    const triggerText = act.trigger?.trim()
      ? sanitizeMermaidLabel(act.trigger, 48)
      : sanitizeMermaidLabel(act.name || act.id, 48);
    lines.push(`  ${actId}["${sanitizeMermaidLabel(act.name || act.id, 42)}<br/>Khi: ${triggerText}"]`);
    lines.push(`  SCR --> ${actId}`);

    let tailId = actId;

    const rules = (act.rules ?? []).slice(0, 3);
    if (rules.length > 0) {
      const ruleId = `RULE_${ai}`;
      const ruleLines = rules.map((r) => `• ${sanitizeMermaidLabel(r, 46)}`);
      lines.push(`  ${ruleId}["Điều kiện / Nghiệp vụ<br/>${ruleLines.join('<br/>')}"]`);
      lines.push(`  ${tailId} --> ${ruleId}`);
      tailId = ruleId;
    }

    const apis = act.apis ?? [];
    if (apis.length > 0) {
      hasApis = true;
      for (let ki = 0; ki < apis.length; ki++) {
        const api = apis[ki];
        const apiId = `API_${ai}_${ki}`;
        const reqFields = formatFieldSummary(api.fields ?? [], 'request');
        const resFields = formatFieldSummary(api.fields ?? [], 'response');
        const apiLines: string[] = [
          sanitizeMermaidLabel(`${api.method || 'API'} ${api.endpoint}`, 48),
        ];
        if (reqFields) apiLines.push(`Gửi: ${reqFields}`);
        if (resFields) apiLines.push(`Nhận: ${resFields}`);
        lines.push(`  ${apiId}["${apiLines.join('<br/>')}"]`);
        lines.push(`  ${tailId} --> ${apiId}`);
        apiIds.push(apiId);
      }
      tailId = `API_${ai}_0`;
    }

    const edgeCases = (act.edgeCases ?? []).slice(0, 4);
    for (let ei = 0; ei < edgeCases.length; ei++) {
      const ec = edgeCases[ei];
      const ecId = `EC_${ai}_${ei}`;
      const scen = sanitizeMermaidLabel(ec.scenario, 38);
      const outcome = sanitizeMermaidLabel(ec.actualInCode?.trim() || ec.expectedByTlnv, 44);
      lines.push(`  ${ecId}{"${scen}"}`);
      lines.push(`  ${tailId} -->|"${outcome}"| ${ecId}`);
      if (ec.status === 'missing' || ec.status === 'mismatch') {
        warnIds.push(ecId);
      }
    }

    const devs = act.codeDeviations ?? [];
    if (devs.length > 0) {
      const devId = `DEV_${ai}`;
      const devText = sanitizeMermaidLabel(devs[0].description, 46);
      lines.push(`  ${devId}["⚠ Lệch TLNV: ${devText}"]`);
      lines.push(`  ${actId} -.-> ${devId}`);
      warnIds.push(devId);
    }
  }

  if (warnIds.length > 0) {
    lines.push('  classDef warnNode stroke:#d97706,stroke-width:2px');
    lines.push(`  class ${warnIds.join(',')} warnNode`);
  }
  if (apiIds.length > 0) {
    lines.push('  classDef apiNode stroke:#0284c7,stroke-width:1.5px');
    lines.push(`  class ${apiIds.join(',')} apiNode`);
  }

  const singleActionTitle = actions.length === 1 ? ` · ${actions[0].name}` : '';
  return {
    chart: lines.join('\n'),
    mode: 'flowchart',
    title: `${screen.name || screen.id}${singleActionTitle}`,
    subtitle: `${actions.length} thao tác · Hiển thị điều kiện, API/trường & nhánh lỗi`,
    emptyReason: '',
    hasApis,
  };
}

/** Builds a User ↔ FE ↔ BE sequence diagram scoped to a screen (or single action) so flows stay crisp for meetings. */
export function buildSequenceMermaid(
  handbook: BusinessHandbook,
  scope: HandbookDiagramScope = {},
): GeneratedHandbookDiagram {
  const screens = handbook.screens ?? [];
  if (screens.length === 0) {
    return {
      chart: '',
      mode: 'sequence',
      title: 'Trình tự User ↔ FE ↔ BE',
      subtitle: '',
      emptyReason: 'Chưa có màn hình nào trong sổ tay để vẽ trình tự.',
      hasApis: false,
    };
  }

  const resolvedScope: HandbookDiagramScope = {
    screenId: (scope.screenId ?? '').trim() || screens[0].id,
    actionId: scope.actionId,
  };
  const { screen, actions } = resolveScreenAndActions(handbook, resolvedScope);
  if (!screen) {
    return {
      chart: '',
      mode: 'sequence',
      title: 'Trình tự User ↔ FE ↔ BE',
      subtitle: '',
      emptyReason: 'Không tìm thấy màn hình cần vẽ.',
      hasApis: false,
    };
  }

  if (actions.length === 0) {
    return {
      chart: '',
      mode: 'sequence',
      title: screen.name || screen.id,
      subtitle: '',
      emptyReason: `Màn hình "${screen.name || screen.id}" chưa có thao tác chi tiết để vẽ trình tự.`,
      hasApis: false,
    };
  }

  const hasApis = actions.some((a) => (a.apis ?? []).length > 0);
  const lines: string[] = ['sequenceDiagram'];
  lines.push('  participant U as Người dùng');

  if (hasApis) {
    const feName = sanitizeMermaidLabel(screen.name || 'Màn hình FE', 28);
    lines.push(`  participant FE as FE ${feName}`);
    lines.push('  participant BE as Backend API');
  } else {
    lines.push('  participant SYS as Hệ thống (theo TLNV)');
  }

  const clientParticipant = hasApis ? 'FE' : 'SYS';

  for (const act of actions) {
    const triggerMsg = sanitizeMermaidLabel(act.trigger?.trim() || act.name || act.id, 60);
    lines.push(`  U->>${clientParticipant}: ${triggerMsg}`);

    if ((act.rules ?? []).length > 0) {
      const topRule = sanitizeMermaidLabel(act.rules[0], 60);
      lines.push(`  Note over ${clientParticipant}: Điều kiện - ${topRule}`);
    }

    if (hasApis) {
      const apis = act.apis ?? [];
      for (const api of apis) {
        const reqSummary = formatFieldSummary(api.fields ?? [], 'request');
        const reqPart = reqSummary ? ` · gửi ${reqSummary}` : '';
        const callMsg = sanitizeMermaidLabel(`${api.method || 'CALL'} ${api.endpoint}${reqPart}`, 68);
        lines.push(`  FE->>BE: ${callMsg}`);

        const resSummary = formatFieldSummary(api.fields ?? [], 'response');
        const resMsg = resSummary
          ? sanitizeMermaidLabel(`Trả về ${resSummary}`, 64)
          : sanitizeMermaidLabel(api.purpose || 'Trả kết quả thành công', 64);
        lines.push(`  BE-->>FE: ${resMsg}`);
      }
    }

    const edgeCases = (act.edgeCases ?? []).slice(0, 3);
    for (const ec of edgeCases) {
      const scen = sanitizeMermaidLabel(ec.scenario, 46);
      const handle = sanitizeMermaidLabel(ec.actualInCode?.trim() || ec.expectedByTlnv, 64);
      lines.push(`  opt ${scen}`);
      lines.push(`    ${clientParticipant}-->>U: ${handle}`);
      lines.push('  end');
    }

    if ((act.codeDeviations ?? []).length > 0) {
      const devMsg = sanitizeMermaidLabel(act.codeDeviations[0].description, 60);
      lines.push(`  Note over ${clientParticipant}: Lệch TLNV - ${devMsg}`);
    }
  }

  const singleActionTitle = actions.length === 1 ? ` · ${actions[0].name}` : '';
  return {
    chart: lines.join('\n'),
    mode: 'sequence',
    title: `${screen.name || screen.id}${singleActionTitle}`,
    subtitle: hasApis
      ? `3 cột User ↔ FE ↔ Backend (${actions.length} thao tác)`
      : `2 cột theo TLNV (${actions.length} thao tác)`,
    emptyReason: '',
    hasApis,
  };
}
