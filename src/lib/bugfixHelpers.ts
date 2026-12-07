import type { BugBatchStrategy, BugFixBrief, BugItem, BugTypeCheckResult } from './types';

const RE_HT_PREFIX =
  /^(?:[-*•]\s*)?(?:hiện\s*tại(?:\s*\(\s*ht\s*\)|\s+ht)?|thực\s*tế|actual|ht)\s*[:\-]\s*(.*)$/i;
const RE_MM_PREFIX =
  /^(?:[-*•]\s*)?(?:mong\s*muốn(?:\s*\(\s*mm\s*\)|\s+mm)?|kỳ\s*vọng|expected|mm)\s*[:\-]\s*(.*)$/i;
const RE_EXTRA_PREFIX =
  /^(?:[-*•]\s*)?(?:bối\s*cảnh(?:\s*thêm)?|context|extra(?:\s*context)?)\s*[:\-]\s*(.*)$/i;

const TITLE_MAX_LEN = 90;

/** Chooses the leanest effective Antigravity effort level so small UI/text fixes finish quickly. */
export function chooseBugfixEffort(
  targetBugs: Pick<BugItem, 'category' | 'status'>[],
  strategy: BugBatchStrategy,
  taskEffort?: string,
): 'low' | 'medium' | 'high' {
  if (strategy === 'fast') {
    if (targetBugs.length === 0) return 'low';
    const isSmallUiBatch =
      targetBugs.length <= 2 &&
      targetBugs.every((b) => b.status !== 'failed' && (b.category === 'i18n-text' || b.category === 'ui-style'));
    return isSmallUiBatch ? 'low' : 'medium';
  }
  if (strategy === 'plan-only') {
    return 'medium';
  }
  if (taskEffort === 'low' || taskEffort === 'medium' || taskEffort === 'high') {
    return taskEffort;
  }
  if (targetBugs.some((b) => b.status === 'failed')) {
    return 'high';
  }
  return 'medium';
}

/** Uses a fresh conversation for new bug fixes when warm sessions are off or turn cap is reached. */
export function shouldResetConversationForFix(
  targetBugs: Pick<BugItem, 'status' | 'latestFailNote'>[],
  opts?: { warmSession?: boolean; warmTurns?: number; maxWarmTurns?: number },
): boolean {
  if (opts?.warmSession === true) {
    const turns = opts.warmTurns ?? 0;
    const maxTurns = opts.maxWarmTurns ?? 6;
    return turns >= maxTurns;
  }
  if (targetBugs.length === 0) return true;
  return !targetBugs.some((b) => b.status === 'failed' || Boolean(b.latestFailNote?.trim()));
}

/** Formats bug HT/MM/extraContext into a single editable description string (plain HT when MM and extraContext are empty). */
export function formatBugDescription(
  bug: Pick<BugItem, 'title' | 'ht' | 'mm' | 'extraContext'>,
): string {
  const ht = (bug.ht ?? '').trim();
  const mm = (bug.mm ?? '').trim();
  const extra = (bug.extraContext ?? '').trim();
  const title = (bug.title ?? '').trim();

  if (!mm && !extra) {
    if (ht) return ht;
    return title;
  }

  const parts: string[] = [];
  if (ht) parts.push(`HT: ${ht}`);
  if (mm) parts.push(`MM: ${mm}`);
  if (extra) parts.push(`Bối cảnh: ${extra}`);
  return parts.join('\n');
}

function deriveShortTitle(ht: string, mm: string, extraContext: string): string {
  let source = '';
  if (mm && mm.length <= 72) {
    source = mm;
  } else if (ht) {
    source = ht;
  } else if (mm) {
    source = mm;
  } else {
    source = extraContext;
  }

  const firstLine = source
    .split('\n')
    .map((line) => line.trim())
    .find((line) => line.length > 0);
  const clean = firstLine ?? '';
  if (clean.length <= TITLE_MAX_LEN) {
    return clean;
  }
  return `${clean.slice(0, TITLE_MAX_LEN - 1).trimEnd()}…`;
}

/** Parses an inline bug description (with optional HT:/MM:/Bối cảnh: prefixes or freeform text) into structured patch fields. */
export function parseBugDescriptionPatch(raw: string): {
  title: string;
  ht: string;
  mm: string;
  extraContext: string;
} {
  const normalized = (raw ?? '').replace(/\r\n/g, '\n').replace(/\r/g, '\n').trim();
  if (!normalized) {
    return { title: '', ht: '', mm: '', extraContext: '' };
  }

  const htLines: string[] = [];
  const mmLines: string[] = [];
  const extraLines: string[] = [];
  let activeField: 'ht' | 'mm' | 'extra' | 'none' = 'none';

  const appendToActive = (line: string): void => {
    if (activeField === 'mm') {
      mmLines.push(line);
      return;
    }
    if (activeField === 'extra') {
      extraLines.push(line);
      return;
    }
    activeField = 'ht';
    htLines.push(line);
  };

  for (const rawLine of normalized.split('\n')) {
    const line = rawLine.trim();
    if (!line) {
      continue;
    }

    const htMatch = RE_HT_PREFIX.exec(line);
    if (htMatch) {
      activeField = 'ht';
      const body = (htMatch[1] ?? '').trim();
      if (body) htLines.push(body);
      continue;
    }

    const mmMatch = RE_MM_PREFIX.exec(line);
    if (mmMatch) {
      activeField = 'mm';
      const body = (mmMatch[1] ?? '').trim();
      if (body) mmLines.push(body);
      continue;
    }

    const extraMatch = RE_EXTRA_PREFIX.exec(line);
    if (extraMatch) {
      activeField = 'extra';
      const body = (extraMatch[1] ?? '').trim();
      if (body) extraLines.push(body);
      continue;
    }

    appendToActive(line);
  }

  const ht = htLines.join('\n').trim();
  const mm = mmLines.join('\n').trim();
  const extraContext = extraLines.join('\n').trim();
  const title = deriveShortTitle(ht, mm, extraContext);

  return { title, ht, mm, extraContext };
}

function formatEndpointLabel(prefix: string, rawUrl: string): string {
  const cleaned = rawUrl.trim();
  if (!cleaned) {
    return `${prefix} · yêu cầu HTTP`;
  }
  let displayPath = cleaned;
  try {
    const parsed = new URL(cleaned);
    displayPath = parsed.pathname && parsed.pathname !== '/' ? parsed.pathname : parsed.host;
  } catch {
    const qIdx = cleaned.indexOf('?');
    displayPath = qIdx >= 0 ? cleaned.slice(0, qIdx) : cleaned;
  }
  if (displayPath.length > 48) {
    displayPath = `${displayPath.slice(0, 47)}…`;
  }
  return `${prefix} · ${displayPath}`;
}

/** Summarizes pasted DevTools Network payload (JSON, cURL/fetch, or plain text) into a short Vietnamese badge label. */
export function summarizeNetworkSnippet(raw: string): {
  kind: 'empty' | 'json' | 'curl' | 'text';
  label: string;
} {
  const trimmed = (raw ?? '').trim();
  if (!trimmed) {
    return { kind: 'empty', label: 'Chưa dán log Network' };
  }

  if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (Array.isArray(parsed)) {
        return { kind: 'json', label: `JSON · ${parsed.length} phần tử` };
      }
      if (parsed !== null && typeof parsed === 'object') {
        const keyCount = Object.keys(parsed as Record<string, unknown>).length;
        return { kind: 'json', label: `JSON · ${keyCount} trường` };
      }
    } catch {
      // Malformed or truncated JSON falls through safely to text summary
    }
  }

  if (/^curl\b/i.test(trimmed)) {
    const urlMatch = /https?:\/\/[^\s'"`\\)]+/i.exec(trimmed);
    const extractedUrl = urlMatch ? urlMatch[0] : '';
    return { kind: 'curl', label: formatEndpointLabel('cURL', extractedUrl) };
  }

  if (/^fetch\s*\(/i.test(trimmed)) {
    const fetchMatch = /^fetch\s*\(\s*['"`]([^'"`]+)['"`]/i.exec(trimmed);
    const extractedUrl = fetchMatch ? (fetchMatch[1] ?? '') : '';
    return { kind: 'curl', label: formatEndpointLabel('fetch', extractedUrl) };
  }

  const lineCount = trimmed.split(/\r?\n/).length;
  if (lineCount > 1) {
    return { kind: 'text', label: `Văn bản · ${lineCount} dòng` };
  }
  return { kind: 'text', label: `Văn bản · ${trimmed.length} ký tự` };
}

/** Determines whether the Fix Brief summary card should be displayed for a bug. */
export function shouldShowFixBriefCard(
  bug: Pick<BugItem, 'fixBrief' | 'changedFiles' | 'status'> & { typeCheck?: BugTypeCheckResult | null },
): boolean {
  if (bug.fixBrief || bug.typeCheck) {
    return true;
  }
  if (Array.isArray(bug.changedFiles) && bug.changedFiles.length > 0) {
    return true;
  }
  return (
    bug.status === 'ready_to_test' ||
    bug.status === 'done' ||
    bug.status === 'failed' ||
    bug.status === 'committed'
  );
}

/** Returns `bug.fixBrief` when present, or synthesizes a readable Vietnamese fallback from legacy `rootCause` / `selfTestHint` / `attempts`. */
export function buildFallbackFixBrief(
  bug: Pick<BugItem, 'fixBrief' | 'rootCause' | 'selfTestHint' | 'attempts'>,
): BugFixBrief | null {
  if (bug.fixBrief) {
    return bug.fixBrief;
  }

  const attempts = Array.isArray(bug.attempts) ? bug.attempts : [];
  const latestAttempt = attempts.length > 0 ? attempts[attempts.length - 1] : undefined;

  const rootCause = (bug.rootCause ?? '').trim() || (latestAttempt?.rootCause ?? '').trim();
  const summary = (latestAttempt?.summary ?? '').trim();
  const selfTestHint = (bug.selfTestHint ?? '').trim() || (latestAttempt?.selfTestHint ?? '').trim();
  const changedFiles = Array.isArray(latestAttempt?.changedFiles)
    ? latestAttempt.changedFiles.map((f) => f.trim()).filter((f) => f.length > 0)
    : [];

  if (!rootCause && !summary && !selfTestHint && changedFiles.length === 0) {
    return null;
  }

  const whatChanged: string[] = [];
  if (summary) {
    whatChanged.push(summary);
  }
  if (rootCause && rootCause !== summary) {
    whatChanged.push(`Nguyên nhân gốc: ${rootCause}`);
  }
  if (whatChanged.length === 0 && changedFiles.length > 0) {
    whatChanged.push(`Đã cập nhật ${changedFiles.length} file: ${changedFiles.slice(0, 3).join(', ')}`);
  }

  const localTestSteps = selfTestHint
    ? selfTestHint
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line.length > 0)
    : [];

  let testerReply = 'Đã cập nhật code xử lý cho lỗi này, nhờ bạn kiểm tra lại.';
  if (summary) {
    testerReply = `Đã xử lý xong: ${summary}`;
  } else if (rootCause) {
    testerReply = `Đã khắc phục nguyên nhân: ${rootCause}`;
  } else if (selfTestHint) {
    testerReply = `Đã cập nhật xử lý. Nhờ bạn kiểm tra lại: ${selfTestHint}`;
  }

  const updatedAt = (latestAttempt?.finishedAt ?? latestAttempt?.startedAt ?? '').trim();

  return {
    whatChanged,
    localTestSteps,
    testerReply,
    updatedAt,
  };
}

/** Parses `file(line,col): error TS...` or `file:line:col - error TS...|NG...` diagnostic lines. */
export function parseTscErrorLocation(line: string): { file: string; line: number; col: number } | null {
  const clean = (line ?? '').trim();
  if (!clean) return null;

  const parenMatch = /^(.+?)\((\d+),(\d+)\):\s*error\s+(?:TS|NG)\d+/i.exec(clean);
  if (parenMatch) {
    const file = (parenMatch[1] ?? '').trim().replace(/\\/g, '/').replace(/^\.\//, '');
    const lineNum = Number(parenMatch[2]);
    const colNum = Number(parenMatch[3]);
    if (file && Number.isFinite(lineNum) && Number.isFinite(colNum)) {
      return { file, line: lineNum, col: colNum };
    }
  }

  const colonMatch = /^(.+?):(\d+):(\d+)\s*[-:]\s*error\s+(?:TS|NG)\d+/i.exec(clean);
  if (colonMatch) {
    const file = (colonMatch[1] ?? '').trim().replace(/\\/g, '/').replace(/^\.\//, '');
    const lineNum = Number(colonMatch[2]);
    const colNum = Number(colonMatch[3]);
    if (file && Number.isFinite(lineNum) && Number.isFinite(colNum)) {
      return { file, line: lineNum, col: colNum };
    }
  }

  return null;
}
