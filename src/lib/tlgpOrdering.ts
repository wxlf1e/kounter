import type { TlgpBounds, TlgpBoxComponent, TlgpWorkspace } from './types';

export function newUuid(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

export function clampBoundsToArea(b: TlgpBounds, area: TlgpBounds, minSize = 8): TlgpBounds {
  const maxW = Math.max(4, Math.round(area.w));
  const maxH = Math.max(4, Math.round(area.h));
  const effMinW = Math.min(minSize, maxW);
  const effMinH = Math.min(minSize, maxH);
  const w = Math.max(effMinW, Math.min(Math.round(b.w), maxW));
  const h = Math.max(effMinH, Math.min(Math.round(b.h), maxH));
  const x = Math.max(Math.round(area.x), Math.min(Math.round(b.x), Math.round(area.x) + maxW - w));
  const y = Math.max(Math.round(area.y), Math.min(Math.round(b.y), Math.round(area.y) + maxH - h));
  return { x, y, w, h };
}

interface MergedInterval {
  start: number;
  end: number;
  objs: TlgpBoxComponent[];
}

function getMaxGap(objs: TlgpBoxComponent[], axis: 'x' | 'y'): { width: number; cut: number } | null {
  if (objs.length <= 1) return null;
  const intervals = objs.map((o) => {
    if (axis === 'x') {
      const left = o.bounds.x;
      const right = o.bounds.x + o.bounds.w;
      const tol = Math.min(2, Math.floor((right - left) / 4));
      return { start: left + tol, end: right - tol, obj: o };
    }
    const top = o.bounds.y;
    const bottom = o.bounds.y + o.bounds.h;
    const tol = Math.min(2, Math.floor((bottom - top) / 4));
    return { start: top + tol, end: bottom - tol, obj: o };
  });

  intervals.sort((a, b) => a.start - b.start);

  const merged: MergedInterval[] = [];
  for (const item of intervals) {
    if (merged.length === 0) {
      merged.push({ start: item.start, end: item.end, objs: [item.obj] });
    } else {
      const prev = merged[merged.length - 1];
      if (item.start <= prev.end) {
        prev.end = Math.max(prev.end, item.end);
        prev.objs.push(item.obj);
      } else {
        merged.push({ start: item.start, end: item.end, objs: [item.obj] });
      }
    }
  }

  if (merged.length <= 1) return null;

  let maxGapWidth = -1;
  let cutCoord = 0;
  for (let i = 0; i < merged.length - 1; i++) {
    const gapWidth = merged[i + 1].start - merged[i].end;
    if (gapWidth > maxGapWidth) {
      maxGapWidth = gapWidth;
      cutCoord = (merged[i].end + merged[i + 1].start) / 2;
    }
  }
  return { width: maxGapWidth, cut: cutCoord };
}

function compareFallback(a: TlgpBoxComponent, b: TlgpBoxComponent): number {
  const al = a.bounds.x;
  const ar = a.bounds.x + a.bounds.w;
  const at = a.bounds.y;
  const ab = a.bounds.y + a.bounds.h;

  const bl = b.bounds.x;
  const br = b.bounds.x + b.bounds.w;
  const bt = b.bounds.y;
  const bb = b.bounds.y + b.bounds.h;

  const aContainsB = al <= bl && ar >= br && at <= bt && ab >= bb;
  const bContainsA = bl <= al && br >= ar && bt <= at && bb >= ab;
  if (aContainsB && !bContainsA) return -1;
  if (bContainsA && !aContainsB) return 1;

  const cyA = (at + ab) / 2;
  const cyB = (bt + bb) / 2;
  const hLimit = Math.min(10, a.bounds.h / 4, b.bounds.h / 4);
  if (Math.abs(cyA - cyB) < hLimit) {
    const cxA = (al + ar) / 2;
    const cxB = (bl + br) / 2;
    if (cxA < cxB) return -1;
    if (cxA > cxB) return 1;
    return 0;
  }
  if (cyA < cyB) return -1;
  if (cyA > cyB) return 1;
  return 0;
}

/**
 * Binary Recursive XY-Cut reading-order sort — 1:1 port of `tlgp-tools` `sort_components_reading_order`.
 */
export function sortComponentsReadingOrder(components: TlgpBoxComponent[]): TlgpBoxComponent[] {
  if (components.length <= 1) return [...components];

  const xGap = getMaxGap(components, 'x');
  const yGap = getMaxGap(components, 'y');
  const xWidth = xGap ? xGap.width : -1;
  const yWidth = yGap ? yGap.width : -1;

  if (xWidth <= 0 && yWidth <= 0) {
    return [...components].sort(compareFallback);
  }

  if (xWidth > yWidth && xGap) {
    const leftGroup = components.filter((o) => o.bounds.x + o.bounds.w / 2 < xGap.cut);
    const rightGroup = components.filter((o) => o.bounds.x + o.bounds.w / 2 >= xGap.cut);
    if (leftGroup.length === 0 || rightGroup.length === 0) {
      return [...components].sort(compareFallback);
    }
    return [...sortComponentsReadingOrder(leftGroup), ...sortComponentsReadingOrder(rightGroup)];
  }

  if (yGap) {
    const topGroup = components.filter((o) => o.bounds.y + o.bounds.h / 2 < yGap.cut);
    const bottomGroup = components.filter((o) => o.bounds.y + o.bounds.h / 2 >= yGap.cut);
    if (topGroup.length === 0 || bottomGroup.length === 0) {
      return [...components].sort(compareFallback);
    }
    return [...sortComponentsReadingOrder(topGroup), ...sortComponentsReadingOrder(bottomGroup)];
  }

  return [...components].sort(compareFallback);
}

/**
 * Mutates a cloned `TlgpWorkspace` in place to sort all sibling lists in reading order
 * and assign `1, 2, 3...` numbers relative to each parent level.
 */
export function recalculateWorkspaceTree(ws: TlgpWorkspace): TlgpWorkspace {
  const comps = ws.components;

  function sortAndNumberChildren(parentId: string): void {
    const parent = comps[parentId];
    if (!parent) return;
    const validChildren: TlgpBoxComponent[] = [];
    for (const cid of parent.childrenIds) {
      const child = comps[cid];
      if (child) validChildren.push(child);
    }
    const sorted = sortComponentsReadingOrder(validChildren);
    parent.childrenIds = sorted.map((c) => c.id);
    sorted.forEach((child, idx) => {
      child.number = String(idx + 1);
      child.parentId = parentId;
      sortAndNumberChildren(child.id);
    });
  }

  const validRoots: TlgpBoxComponent[] = [];
  for (const rid of ws.rootComponents) {
    const r = comps[rid];
    if (r) validRoots.push(r);
  }
  const sortedRoots = sortComponentsReadingOrder(validRoots);
  ws.rootComponents = sortedRoots.map((r) => r.id);
  sortedRoots.forEach((root, idx) => {
    root.number = String(idx + 1);
    root.parentId = null;
    sortAndNumberChildren(root.id);
  });

  return ws;
}

/** Recursively shifts/clamps child boxes when a parent box is moved or resized. */
export function shiftAndClampChildren(
  ws: TlgpWorkspace,
  parentId: string,
  dx: number,
  dy: number,
): void {
  const parent = ws.components[parentId];
  if (!parent) return;
  for (const cid of parent.childrenIds) {
    const child = ws.components[cid];
    if (!child) continue;
    const shifted: TlgpBounds = {
      x: child.bounds.x + dx,
      y: child.bounds.y + dy,
      w: child.bounds.w,
      h: child.bounds.h,
    };
    const next = clampBoundsToArea(shifted, parent.bounds, 4);
    const actualDx = next.x - child.bounds.x;
    const actualDy = next.y - child.bounds.y;
    child.bounds = next;
    shiftAndClampChildren(ws, cid, actualDx, actualDy);
  }
}

/** Deletes a component and its entire subtree from `ws`. */
export function removeComponentSubtree(ws: TlgpWorkspace, targetId: string): void {
  const target = ws.components[targetId];
  if (!target) return;

  function dropIds(id: string): void {
    const node = ws.components[id];
    if (!node) return;
    for (const kid of [...node.childrenIds]) {
      dropIds(kid);
    }
    delete ws.components[id];
  }

  if (target.parentId && ws.components[target.parentId]) {
    const p = ws.components[target.parentId];
    p.childrenIds = p.childrenIds.filter((id) => id !== targetId);
  } else {
    ws.rootComponents = ws.rootComponents.filter((id) => id !== targetId);
  }

  dropIds(targetId);
  recalculateWorkspaceTree(ws);
}
