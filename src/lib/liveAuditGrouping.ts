import type { LiveAuditCheck, LiveAuditPropProof } from './types';

export type AuditTolerancePx = 0 | 1 | 2;

export interface AuditIssueCluster {
  key: string;
  signature: string;
  primaryProp: string;
  items: LiveAuditCheck[];
  totalOccurrences: number;
  combinedCssFix: string;
}

export interface AuditDeltaSummary {
  prevIssues: number;
  currIssues: number;
  diff: number; // negative = improved (fewer issues)
  prevScore: number | null;
  currScore: number | null;
}

const PX_LIST_RE = /^-?\d+(?:\.\d+)?px(?:\s+-?\d+(?:\.\d+)?px)*$/i;

function parsePxNumbers(raw: string | undefined): number[] | null {
  const s = (raw ?? '').trim();
  if (!s || !PX_LIST_RE.test(s)) return null;
  const nums = s
    .split(/\s+/)
    .map((tok) => Number.parseFloat(tok.replace(/px$/i, '')))
    .filter((n) => Number.isFinite(n));
  return nums.length > 0 ? nums : null;
}

/**
 * Returns true if a single failed CSS property check is strictly a numeric `px` delta
 * within `tolerancePx` (e.g. 14px vs 14.5px or `8px 16px` vs `8px 15px`).
 * Never suppresses color, text, font-family, weight, or missing-element discrepancies.
 */
export function isPropWithinPixelTolerance(
  prop: LiveAuditPropProof,
  tolerancePx: AuditTolerancePx,
): boolean {
  if (prop.ok) return true;
  if (tolerancePx <= 0) return false;
  if (prop.swatchFigma || prop.swatchLive) return false;
  const pName = (prop.prop ?? '').toLowerCase();
  if (pName.includes('color') || pName.includes('font-family') || pName.includes('weight') || pName.includes('text')) {
    return false;
  }
  const fig = parsePxNumbers(prop.figma);
  const live = parsePxNumbers(prop.live);
  if (!fig || !live || fig.length !== live.length) return false;
  let maxDelta = 0;
  for (let i = 0; i < fig.length; i++) {
    const d = Math.abs(fig[i] - live[i]);
    if (d > maxDelta) maxDelta = d;
  }
  return maxDelta <= tolerancePx + 1e-6;
}

/**
 * Filters issue checks using a pixel tolerance threshold, returning visible issues
 * plus the count of subpixel/minor issues suppressed.
 */
export function filterChecksByTolerance(
  checks: LiveAuditCheck[],
  tolerancePx: AuditTolerancePx,
): { visible: LiveAuditCheck[]; suppressedCount: number } {
  if (!checks || checks.length === 0) {
    return { visible: [], suppressedCount: 0 };
  }
  if (tolerancePx <= 0) {
    return { visible: checks, suppressedCount: 0 };
  }
  const visible: LiveAuditCheck[] = [];
  let suppressedCount = 0;
  for (const check of checks) {
    if (check.status === 'missing' || check.category === 'missing' || check.category === 'text') {
      visible.push(check);
      continue;
    }
    const failedProps = (check.props ?? []).filter((p) => !p.ok);
    if (failedProps.length === 0) {
      visible.push(check);
      continue;
    }
    const allWithinTol = failedProps.every((p) => isPropWithinPixelTolerance(p, tolerancePx));
    if (allWithinTol) {
      suppressedCount += 1;
    } else {
      visible.push(check);
    }
  }
  return { visible, suppressedCount };
}

function buildClusterSignature(check: LiveAuditCheck): { key: string; signature: string; primaryProp: string } {
  const failed = (check.props ?? []).filter((p) => !p.ok);
  if (failed.length === 0) {
    const fallback = `${check.category}:${(check.detail || check.label).trim().slice(0, 80)}`;
    return { key: fallback, signature: check.detail || check.label, primaryProp: check.category };
  }
  const parts = failed
    .map((p) => `${(p.prop ?? '').trim()}: ${(p.live ?? '').trim()} → ${(p.figma ?? '').trim()}`)
    .sort();
  return {
    key: `${check.category}|${parts.join(' ; ')}`,
    signature: parts.join(' · '),
    primaryProp: (failed[0].prop ?? '').trim(),
  };
}

/**
 * Groups repeated CSS discrepancies with the exact same failed property diff
 * (e.g. 6 buttons all deviating `border-radius: 6px → 8px`) into deduplicated fix clusters.
 */
export function clusterAuditIssues(checks: LiveAuditCheck[]): AuditIssueCluster[] {
  if (!checks || checks.length === 0) return [];
  const map = new Map<string, AuditIssueCluster>();
  for (const check of checks) {
    const { key, signature, primaryProp } = buildClusterSignature(check);
    const existing = map.get(key);
    const occ = Math.max(1, check.occurrences ?? 1);
    if (existing) {
      existing.items.push(check);
      existing.totalOccurrences += occ;
    } else {
      const decls = (check.props ?? [])
        .filter((p) => !p.ok && p.cssFix?.trim())
        .map((p) => p.cssFix!.trim());
      map.set(key, {
        key,
        signature,
        primaryProp,
        items: [check],
        totalOccurrences: occ,
        combinedCssFix: decls.join('\n'),
      });
    }
  }
  return Array.from(map.values()).sort((a, b) => {
    if (b.items.length !== a.items.length) return b.items.length - a.items.length;
    return b.totalOccurrences - a.totalOccurrences;
  });
}

export function computeAuditDelta(
  prevIssues: number,
  currIssues: number,
  prevScore: number | null,
  currScore: number | null,
): AuditDeltaSummary {
  return {
    prevIssues,
    currIssues,
    diff: currIssues - prevIssues,
    prevScore,
    currScore,
  };
}
