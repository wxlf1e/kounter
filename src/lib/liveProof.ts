import type { LiveAuditCheck, LiveNormRect } from './types';

export type ProofOverlayKind = 'error' | 'missing' | 'ok';

export interface ProofOverlayEntry {
  check: LiveAuditCheck;
  badgeNumber: number | null;
  kind: ProofOverlayKind;
  figmaRect: LiveNormRect | null;
  liveRect: LiveNormRect | null;
}

export interface ProofIndexResult {
  badgeById: Record<string, number>;
  issueOverlays: ProofOverlayEntry[];
  okOverlays: ProofOverlayEntry[];
}

export interface ClampedRectPct {
  left: number;
  top: number;
  width: number;
  height: number;
}

function isValidRect(rect: LiveNormRect | null | undefined): rect is LiveNormRect {
  if (!rect) return false;
  return (
    Number.isFinite(rect.x) &&
    Number.isFinite(rect.y) &&
    Number.isFinite(rect.w) &&
    Number.isFinite(rect.h) &&
    rect.w > 0 &&
    rect.h > 0
  );
}

/**
 * Indexes all LiveAuditCheck entries with sequential 1-based badge numbers for issues
 * and separates overlay descriptors for issue boxes (red/amber) and matched boxes (green).
 */
export function buildProofIndex(checks: LiveAuditCheck[]): ProofIndexResult {
  const badgeById: Record<string, number> = {};
  const issueOverlays: ProofOverlayEntry[] = [];
  const okOverlays: ProofOverlayEntry[] = [];
  if (!checks || checks.length === 0) {
    return { badgeById, issueOverlays, okOverlays };
  }

  let nextBadge = 1;
  for (const check of checks) {
    const figmaRect = isValidRect(check.figmaRect) ? check.figmaRect : null;
    const liveRect = isValidRect(check.liveRect) ? check.liveRect : null;
    if (check.status === 'ok') {
      if (figmaRect || liveRect) {
        okOverlays.push({
          check,
          badgeNumber: null,
          kind: 'ok',
          figmaRect,
          liveRect,
        });
      }
      continue;
    }

    const badge = nextBadge++;
    badgeById[check.id] = badge;
    if (figmaRect || liveRect) {
      const kind: ProofOverlayKind = check.status === 'missing' ? 'missing' : 'error';
      issueOverlays.push({
        check,
        badgeNumber: badge,
        kind,
        figmaRect,
        liveRect,
      });
    }
  }

  return { badgeById, issueOverlays, okOverlays };
}

/**
 * Converts a normalized [0..1] rect into clamped percentage box coordinates [0..100]
 * with a minimum clickable footprint so small text labels remain easy to hover/click.
 */
export function clampRectPct(rect: LiveNormRect): ClampedRectPct {
  const rawLeft = Math.min(Math.max(rect.x * 100, 0), 98.5);
  const rawTop = Math.min(Math.max(rect.y * 100, 0), 98.0);
  const minW = 1.4;
  const minH = 1.8;
  const targetW = Math.max(rect.w * 100, minW);
  const targetH = Math.max(rect.h * 100, minH);
  const width = Math.min(targetW, 100 - rawLeft);
  const height = Math.min(targetH, 100 - rawTop);
  return {
    left: Math.round(rawLeft * 100) / 100,
    top: Math.round(rawTop * 100) / 100,
    width: Math.round(width * 100) / 100,
    height: Math.round(height * 100) / 100,
  };
}

/**
 * Returns a ready-to-paste CSS declaration block for fixing a check's failed properties.
 */
export function formatCssFixSnippet(check: LiveAuditCheck): string {
  const prebuilt = (check.cssFixBlock ?? '').trim();
  if (prebuilt) return prebuilt;

  const props = check.props ?? [];
  if (props.length === 0) return '';
  const decls: string[] = [];
  for (const p of props) {
    if (!p.ok && p.cssFix && p.cssFix.trim()) {
      decls.push(p.cssFix.trim());
    }
  }
  if (decls.length === 0) return '';
  const sel = (check.selector ?? '').trim();
  if (!sel) return decls.join('\n');
  return `${sel} {\n  ${decls.join('\n  ')}\n}`;
}

export function summarizePropCounts(check: LiveAuditCheck): { passed: number; failed: number } {
  const props = check.props ?? [];
  if (props.length === 0) {
    return { passed: 0, failed: 0 };
  }
  let passed = 0;
  let failed = 0;
  for (const p of props) {
    if (p.ok) passed += 1;
    else failed += 1;
  }
  return { passed, failed };
}

export function matchKindLabel(kind?: string): string {
  if (kind === 'exact') return 'Khớp chính xác';
  if (kind === 'spatial') return 'Data động · Khớp vị trí';
  if (kind === 'fuzzy') return 'Lệch chữ';
  if (kind === 'missing') return 'Chưa thấy trên Live';
  return 'Đã đối chiếu';
}

export interface CropRegion {
  sx: number;
  sy: number;
  sw: number;
  sh: number;
  boxX: number;
  boxY: number;
  boxW: number;
  boxH: number;
}

/**
 * Computes a padded pixel crop region around a normalized bounding rect
 * plus the target element's highlight rectangle relative to that crop.
 */
export function computeCropRegion(
  imgW: number,
  imgH: number,
  rect: LiveNormRect | null | undefined,
  opts?: { padPx?: number; minW?: number; minH?: number },
): CropRegion | null {
  if (!rect || imgW <= 0 || imgH <= 0 || rect.w <= 0 || rect.h <= 0) {
    return null;
  }
  const rx = Math.max(0, Math.min(rect.x * imgW, imgW - 1));
  const ry = Math.max(0, Math.min(rect.y * imgH, imgH - 1));
  const rw = Math.max(4, Math.min(rect.w * imgW, imgW - rx));
  const rh = Math.max(4, Math.min(rect.h * imgH, imgH - ry));

  const scale = Math.max(1, imgW / 1440);
  const padX = Math.max((opts?.padPx ?? 28) * scale, rw * 0.35);
  const padY = Math.max((opts?.padPx ?? 20) * scale, rh * 0.55);
  const minW = Math.min(imgW, (opts?.minW ?? 180) * scale);
  const minH = Math.min(imgH, (opts?.minH ?? 68) * scale);

  let sw = Math.min(imgW, Math.max(rw + padX * 2, minW));
  let sh = Math.min(imgH, Math.max(rh + padY * 2, minH));
  const cx = rx + rw / 2;
  const cy = ry + rh / 2;
  let sx = cx - sw / 2;
  let sy = cy - sh / 2;

  if (sx < 0) sx = 0;
  if (sy < 0) sy = 0;
  if (sx + sw > imgW) sx = Math.max(0, imgW - sw);
  if (sy + sh > imgH) sy = Math.max(0, imgH - sh);

  const outSx = Math.min(Math.max(0, Math.floor(sx)), Math.max(0, imgW - 1));
  const outSy = Math.min(Math.max(0, Math.floor(sy)), Math.max(0, imgH - 1));
  const outSw = Math.max(1, Math.min(Math.round(sw), imgW - outSx));
  const outSh = Math.max(1, Math.min(Math.round(sh), imgH - outSy));

  return {
    sx: outSx,
    sy: outSy,
    sw: outSw,
    sh: outSh,
    boxX: Math.max(0, rx - outSx),
    boxY: Math.max(0, ry - outSy),
    boxW: rw,
    boxH: rh,
  };
}

export interface SharedComponentInfo {
  source: string;
  reason: string;
}

const RE_SHARED_TAG_SELECTOR =
  /^(?:app-(?:base|shared|common|ui|core)-|app-(?:button|modal-layout|popup-confirm|schedule-popup|upload-modal|stepper-|sticker|image-cropper|loading-overlay|header|sidebar|navbar|footer|toast|confirm|dialog|table|pagination|breadcrumb|dropdown|select|datepicker|date-range|badge|status|chip|tag|avatar|tabs|card|empty|skeleton)|nz-|p-|mat-|cdk-|el-|mui-|ant-)/i;

const RE_SHARED_CLASS_SEGMENT =
  /^(?:ant-|nz-|p-|mat-|cdk-|el-|mui-|chakra-|ngx-toastr|toast-|oa-(?:header|nav|page|title|content|create-btn|table|status|btn|modal|card|badge|chip|input|select|tab|filter|pagination)|base-|shared-|common-|ui-|modal-|btn$|btn-|table$|table-)/i;

const RE_BARE_GLOBAL_TAG = /^(?:td|th|tr|table|thead|tbody|button|input|select|textarea|a)$/i;

/**
 * Detects whether a Live CSS audit check belongs to a reusable/shared component or global style
 * so users are warned before changing its CSS.
 */
export function detectSharedComponent(check: LiveAuditCheck): SharedComponentInfo | null {
  const explicit = (check.sharedComponent ?? '').trim();
  if (explicit) {
    return {
      source: explicit,
      reason: `Thuộc component dùng chung (${explicit}) — sửa CSS tại đây có thể ảnh hưởng các màn hình khác.`,
    };
  }

  const screenCount = Math.max(check.screenNames?.length ?? 0, check.screenIds?.length ?? 0);
  if (screenCount > 1) {
    return {
      source: `${screenCount} màn hình`,
      reason: `Xuất hiện giống nhau trên ${screenCount} màn hình — thuộc style/component dùng chung, sửa có thể ảnh hưởng nhiều nơi.`,
    };
  }

  const sel = (check.selector ?? '').trim();
  if (!sel) {
    return null;
  }

  const lowerSel = sel.toLowerCase();
  const tagName = lowerSel.split(/[.#[\s:>]/)[0] ?? '';
  if (tagName && RE_SHARED_TAG_SELECTOR.test(tagName)) {
    return {
      source: tagName,
      reason: `Thuộc thẻ component dùng chung (${tagName}) — sửa CSS có thể ảnh hưởng các màn hình khác.`,
    };
  }

  const classSegments = sel.split('.').slice(1);
  for (const rawCls of classSegments) {
    const cls = rawCls.split(/[\s:#[]/)[0]?.trim() ?? '';
    if (cls && RE_SHARED_CLASS_SEGMENT.test(cls)) {
      return {
        source: `.${cls}`,
        reason: `Class dùng chung (.${cls}) — sửa CSS trực tiếp có thể ảnh hưởng các màn hình khác.`,
      };
    }
  }

  if (!sel.includes('.') && !sel.includes('#') && RE_BARE_GLOBAL_TAG.test(lowerSel)) {
    return {
      source: lowerSel,
      reason: `Selector thẻ chung (${lowerSel}) không có class riêng — sửa CSS chung có thể ảnh hưởng nhiều bảng/màn hình khác.`,
    };
  }

  return null;
}
