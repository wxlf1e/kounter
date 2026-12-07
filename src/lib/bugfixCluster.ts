import type { BugConflictGroup, BugItem } from './types';

export interface BugRootCauseCluster {
  id: string;
  label: string;
  sharedFiles: string[];
  bugs: BugItem[];
  fixableIds: string[];
}

function normalizePath(raw: string | null | undefined): string {
  return (raw ?? '').trim().replace(/\\/g, '/').replace(/^\.\//, '');
}

function fileBasename(path: string): string {
  const parts = path.split('/').filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

function isFixableBug(bug: BugItem): boolean {
  return (
    bug.status !== 'committed' &&
    bug.status !== 'fixing' &&
    bug.status !== 'tracing' &&
    bug.status !== 'be_issue' &&
    bug.status !== 'done'
  );
}

function formatClusterLabel(sharedFiles: string[], memberCount: number): string {
  if (sharedFiles.length === 1) {
    return fileBasename(sharedFiles[0]);
  }
  if (sharedFiles.length > 1) {
    return `${fileBasename(sharedFiles[0])} (+${sharedFiles.length - 1})`;
  }
  return `${memberCount} bug chung luồng`;
}

function collectBugFiles(bug: BugItem): string[] {
  const set = new Set<string>();
  for (const f of bug.changedFiles ?? []) {
    const n = normalizePath(f);
    if (n) set.add(n);
  }
  const traceFile = normalizePath(bug.trace?.codeFile);
  if (traceFile) set.add(traceFile);

  const activeCandidates = (bug.candidates ?? [])
    .filter((c) => !c.excluded)
    .sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      return b.score - a.score;
    })
    .slice(0, 3);
  for (const c of activeCandidates) {
    const n = normalizePath(c.relPath);
    if (n) set.add(n);
  }
  return Array.from(set);
}

/**
 * Groups bugs that touch overlapping files (or appear in the same backend conflict group)
 * into root-cause clusters of size >= 2 using Union-Find so devs can batch-fix related bugs together.
 */
export function clusterBugsByRootCause(
  bugs: BugItem[],
  conflictGroups: BugConflictGroup[] = [],
): BugRootCauseCluster[] {
  if (!bugs || bugs.length < 2) return [];

  const byId = new Map<string, BugItem>();
  const parent = new Map<string, string>();
  const filesByBug = new Map<string, string[]>();

  for (const bug of bugs) {
    byId.set(bug.id, bug);
    parent.set(bug.id, bug.id);
    filesByBug.set(bug.id, collectBugFiles(bug));
  }

  const find = (id: string): string => {
    let cur = id;
    while (parent.get(cur) !== cur) {
      cur = parent.get(cur) ?? cur;
    }
    let node = id;
    while (parent.get(node) !== cur) {
      const next = parent.get(node) ?? cur;
      parent.set(node, cur);
      node = next;
    }
    return cur;
  };

  const union = (a: string, b: string): void => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) parent.set(rb, ra);
  };

  // 1. Link bugs sharing any localized/changed file
  const fileOwners = new Map<string, string[]>();
  for (const bug of bugs) {
    for (const file of filesByBug.get(bug.id) ?? []) {
      const list = fileOwners.get(file);
      if (list) {
        list.push(bug.id);
      } else {
        fileOwners.set(file, [bug.id]);
      }
    }
  }
  for (const ids of fileOwners.values()) {
    if (ids.length < 2) continue;
    for (let i = 1; i < ids.length; i++) {
      union(ids[0], ids[i]);
    }
  }

  // 2. Link bugs flagged by backend conflict report (shared stores/files)
  for (const cg of conflictGroups ?? []) {
    const valid = (cg.bugIds ?? []).filter((id) => byId.has(id));
    for (let i = 1; i < valid.length; i++) {
      union(valid[0], valid[i]);
    }
  }

  // 3. Assemble clusters with >= 2 bugs
  const grouped = new Map<string, BugItem[]>();
  for (const bug of bugs) {
    const root = find(bug.id);
    const list = grouped.get(root);
    if (list) {
      list.push(bug);
    } else {
      grouped.set(root, [bug]);
    }
  }

  const clusters: BugRootCauseCluster[] = [];
  for (const members of grouped.values()) {
    if (members.length < 2) continue;
    const freq = new Map<string, number>();
    for (const m of members) {
      for (const f of filesByBug.get(m.id) ?? []) {
        freq.set(f, (freq.get(f) ?? 0) + 1);
      }
    }
    const sharedFiles = Array.from(freq.entries())
      .filter(([, count]) => count >= 2)
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
      .map(([f]) => f);

    const primaryLabel = formatClusterLabel(sharedFiles, members.length);

    clusters.push({
      id: members.map((m) => m.id).join('+'),
      label: primaryLabel,
      sharedFiles,
      bugs: members,
      fixableIds: members.filter(isFixableBug).map((m) => m.id),
    });
  }

  return clusters.sort((a, b) => b.bugs.length - a.bugs.length || a.id.localeCompare(b.id));
}

const RE_SPREADSHEET_FORMULA = /^[=+\-@]/;

function sanitizeTsvCell(raw: string | null | undefined): string {
  let clean = (raw ?? '')
    .replace(/\r\n/g, '\n')
    .replace(/\r/g, '\n')
    .replace(/\t/g, ' ')
    .replace(/\n+/g, ' | ')
    .trim();
  // Prevent RFC-4180 quote parsing in Excel/Sheets from eating subsequent tab-delimited columns
  if (clean.startsWith('"')) {
    clean = `'${clean}`;
  }
  // Neutralize spreadsheet formula injection (=, +, -, @) when pasting into Excel/Google Sheets
  if (RE_SPREADSHEET_FORMULA.test(clean)) {
    clean = `'${clean}`;
  }
  return clean;
}

function statusLabelVi(status: string): string {
  switch (status) {
    case 'done':
      return 'Đã sửa xong';
    case 'committed':
      return 'Đã commit';
    case 'ready_to_test':
      return 'Chờ Tester kiểm tra';
    case 'be_issue':
      return 'Lỗi BE';
    case 'failed':
      return 'Vẫn lỗi';
    case 'fixing':
      return 'Đang sửa';
    case 'tracing':
      return 'Đang soi';
    default:
      return 'Chờ sửa';
  }
}

/**
 * Formats one or more bugs into clean Excel / Google Sheets / Jira TSV rows.
 * Includes a header row when exporting multiple bugs (or when `includeHeader` is true).
 */
export function formatBugRepliesAsTsv(
  bugs: BugItem[],
  opts?: { includeHeader?: boolean },
): string {
  if (!bugs || bugs.length === 0) return '';
  const includeHeader = opts?.includeHeader ?? bugs.length > 1;
  const rows: string[] = [];
  if (includeHeader) {
    rows.push(
      ['Mã bug', 'Trạng thái', 'Mô tả', 'Nguyên nhân gốc', 'Nội dung đã sửa', 'Phản hồi Tester', 'Commit'].join('\t'),
    );
  }
  for (const bug of bugs) {
    const whatChanged = (bug.fixBrief?.whatChanged ?? []).join('; ');
    let reply = bug.fixBrief?.testerReply?.trim() ?? '';
    if (!reply && bug.status === 'be_issue' && bug.trace?.handoffMessage?.trim()) {
      reply = bug.trace.handoffMessage.trim();
    }
    if (!reply && whatChanged) {
      reply = `Đã sửa: ${whatChanged}`;
    }
    const cols = [
      bug.id,
      statusLabelVi(bug.status),
      bug.title?.trim() || bug.ht?.trim() || bug.mm?.trim() || '',
      bug.rootCause?.trim() || bug.trace?.verdictHeadline?.trim() || '',
      whatChanged || (bug.changedFiles ?? []).join(', '),
      reply,
      bug.commitHash ? `#${bug.commitHash}` : '',
    ].map(sanitizeTsvCell);
    rows.push(cols.join('\t'));
  }
  return rows.join('\n');
}
