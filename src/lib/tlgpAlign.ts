import { clampBoundsToArea, recalculateWorkspaceTree, shiftAndClampChildren } from './tlgpOrdering';
import type {
  TlgpBadgePlacement,
  TlgpBadgePosition,
  TlgpBounds,
  TlgpBoxComponent,
  TlgpPillCorner,
  TlgpWorkspace,
} from './types';

export interface GuideLine {
  axis: 'x' | 'y';
  coord: number;
  from: number;
  to: number;
}

interface WorkingRect {
  id: string;
  left: number;
  top: number;
  right: number;
  bottom: number;
  minChildLeft: number | null;
  minChildTop: number | null;
  maxChildRight: number | null;
  maxChildBottom: number | null;
}

function median(values: number[]): number {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  if (sorted.length % 2 === 1) return Math.round(sorted[mid]);
  return Math.round((sorted[mid - 1] + sorted[mid]) / 2);
}

/** Clusters 1D coordinate entries within `tolerance` and snaps each cluster to its median. */
function cluster1D(entries: { idx: number; val: number }[], tolerance: number): Map<number, number> {
  const result = new Map<number, number>();
  if (entries.length === 0) return result;

  const sorted = [...entries].sort((a, b) => a.val - b.val);
  const groups: { idx: number; val: number }[][] = [];

  for (const item of sorted) {
    if (groups.length === 0) {
      groups.push([item]);
      continue;
    }
    const curGroup = groups[groups.length - 1];
    const groupStart = curGroup[0].val;
    const prevVal = curGroup[curGroup.length - 1].val;
    if (item.val - prevVal <= tolerance && item.val - groupStart <= tolerance * 1.6) {
      curGroup.push(item);
    } else {
      groups.push([item]);
    }
  }

  for (const g of groups) {
    if (g.length < 2) {
      result.set(g[0].idx, Math.round(g[0].val));
      continue;
    }
    const target = median(g.map((x) => x.val));
    for (const item of g) {
      result.set(item.idx, target);
    }
  }
  return result;
}

function nearestCorner(pos: TlgpBadgePosition): TlgpPillCorner {
  switch (pos) {
    case 'top_right':
    case 'middle_right':
      return 'top_right';
    case 'bottom_left':
      return 'bottom_left';
    case 'bottom_center':
    case 'bottom_right':
      return 'bottom_right';
    default:
      return 'top_left';
  }
}

function computePillRect(
  b: TlgpBounds,
  pos: TlgpBadgePosition,
  place: TlgpBadgePlacement,
  pillSize = 18,
): TlgpBounds {
  const pw = pillSize;
  const ph = pillSize;
  const bx1 = b.x;
  const by1 = b.y;
  const bx2 = b.x + b.w;
  const by2 = b.y + b.h;
  const gap = 2;

  let px = bx1;
  if (pos === 'top_center' || pos === 'bottom_center') {
    px = bx1 + (b.w - pw) / 2;
  } else if (pos === 'top_right' || pos === 'middle_right' || pos === 'bottom_right') {
    if (place === 'outside') {
      px = pos === 'middle_right' ? bx2 + gap : bx2 - pw;
    } else if (place === 'inside') {
      px = bx2 - pw - 1;
    } else {
      px = bx2 - pw / 2;
    }
  } else {
    if (place === 'outside') {
      px = pos === 'middle_left' ? bx1 - pw - gap : bx1;
    } else if (place === 'inside') {
      px = bx1 + 1;
    } else {
      px = bx1 - pw / 2;
    }
  }

  let py = by1;
  if (pos === 'middle_left' || pos === 'middle_right') {
    py = by1 + (b.h - ph) / 2;
  } else if (pos === 'bottom_left' || pos === 'bottom_center' || pos === 'bottom_right') {
    if (place === 'outside') py = by2 + gap;
    else if (place === 'inside') py = by2 - ph - 1;
    else py = by2 - ph / 2;
  } else {
    if (place === 'outside') py = by1 - ph - gap;
    else if (place === 'inside') py = by1 + 1;
    else py = by1 - ph / 2;
  }

  return { x: Math.round(px), y: Math.round(py), w: pw, h: ph };
}

function rectsOverlap(a: TlgpBounds, b: TlgpBounds, pad = 2): boolean {
  return (
    a.x - pad < b.x + b.w &&
    a.x + a.w + pad > b.x &&
    a.y - pad < b.y + b.h &&
    a.y + a.h + pad > b.y
  );
}

function oneContainsOther(a: WorkingRect, b: WorkingRect): boolean {
  const aInB = a.left >= b.left - 2 && a.right <= b.right + 2 && a.top >= b.top - 2 && a.bottom <= b.bottom + 2;
  const bInA = b.left >= a.left - 2 && b.right <= a.right + 2 && b.top >= a.top - 2 && b.bottom <= a.bottom + 2;
  return aInB || bInA;
}

/**
 * 4-pass smart layout beautifier for annotation boxes at `parentId` level:
 * 1. Harmonizes row `top` & `bottom` (and heights) for horizontally aligned sibling controls.
 * 2. Harmonizes column `left` & `right` rails across stacked controls.
 * 3. Cleans accidental micro-overlaps / double-border touches (`3px` clean gutter).
 * 4. De-conflicts any overlapping number badges so numbers never touch each other.
 */
export function autoAlignLevelBoxes(
  ws: TlgpWorkspace,
  parentId: string | null,
  activeArea: TlgpBounds,
): { alignedCount: number; badgeMovedCount: number } {
  const levelIds = parentId ? (ws.components[parentId]?.childrenIds ?? []) : ws.rootComponents;
  const boxes = levelIds
    .map((id) => ws.components[id])
    .filter((b): b is TlgpBoxComponent => Boolean(b));

  if (boxes.length <= 1) {
    return { alignedCount: 0, badgeMovedCount: 0 };
  }

  const tolX = Math.max(8, Math.min(18, Math.round(activeArea.w * 0.012)));
  const tolY = Math.max(8, Math.min(16, Math.round(activeArea.h * 0.014)));

  const rects: WorkingRect[] = boxes.map((b) => {
    let minCL: number | null = null;
    let minCT: number | null = null;
    let maxCR: number | null = null;
    let maxCB: number | null = null;
    for (const cid of b.childrenIds) {
      const child = ws.components[cid];
      if (!child) continue;
      minCL = minCL === null ? child.bounds.x : Math.min(minCL, child.bounds.x);
      minCT = minCT === null ? child.bounds.y : Math.min(minCT, child.bounds.y);
      maxCR = maxCR === null ? child.bounds.x + child.bounds.w : Math.max(maxCR, child.bounds.x + child.bounds.w);
      maxCB = maxCB === null ? child.bounds.y + child.bounds.h : Math.max(maxCB, child.bounds.y + child.bounds.h);
    }
    return {
      id: b.id,
      left: b.bounds.x,
      top: b.bounds.y,
      right: b.bounds.x + b.bounds.w,
      bottom: b.bounds.y + b.bounds.h,
      minChildLeft: minCL,
      minChildTop: minCT,
      maxChildRight: maxCR,
      maxChildBottom: maxCB,
    };
  });

  // Pass 1: Row grouping — boxes on the same visual row with similar height get unified top & bottom
  const visitedRow = new Set<number>();
  for (let i = 0; i < rects.length; i++) {
    if (visitedRow.has(i)) continue;
    const seed = rects[i];
    const seedH = seed.bottom - seed.top;
    const rowIndices = [i];

    for (let j = i + 1; j < rects.length; j++) {
      if (visitedRow.has(j)) continue;
      const cand = rects[j];
      if (oneContainsOther(seed, cand)) continue;
      const candH = cand.bottom - cand.top;
      const overlapY = Math.min(seed.bottom, cand.bottom) - Math.max(seed.top, cand.top);
      const minH = Math.max(1, Math.min(seedH, candH));
      const maxH = Math.max(1, Math.max(seedH, candH));
      if (overlapY / minH >= 0.58 && minH / maxH >= 0.68) {
        rowIndices.push(j);
      }
    }

    if (rowIndices.length >= 2) {
      for (const idx of rowIndices) visitedRow.add(idx);
      const medTop = median(rowIndices.map((idx) => rects[idx].top));
      const medBottom = median(rowIndices.map((idx) => rects[idx].bottom));
      if (medBottom - medTop >= 8) {
        for (const idx of rowIndices) {
          if (Math.abs(rects[idx].top - medTop) <= tolY * 1.5) {
            rects[idx].top = medTop;
          }
          if (Math.abs(rects[idx].bottom - medBottom) <= tolY * 1.5) {
            rects[idx].bottom = medBottom;
          }
        }
      }
    }
  }

  // Pass 2: Global Rail Clustering on Left, Right, Top, Bottom edges
  const snappedLefts = cluster1D(
    rects.map((r, idx) => ({ idx, val: r.left })),
    tolX,
  );
  const snappedRights = cluster1D(
    rects.map((r, idx) => ({ idx, val: r.right })),
    tolX,
  );
  const snappedTops = cluster1D(
    rects.map((r, idx) => ({ idx, val: r.top })),
    tolY,
  );
  const snappedBottoms = cluster1D(
    rects.map((r, idx) => ({ idx, val: r.bottom })),
    tolY,
  );

  for (let i = 0; i < rects.length; i++) {
    const nl = snappedLefts.get(i) ?? rects[i].left;
    const nr = snappedRights.get(i) ?? rects[i].right;
    const nt = snappedTops.get(i) ?? rects[i].top;
    const nb = snappedBottoms.get(i) ?? rects[i].bottom;
    if (nr - nl >= 8) {
      rects[i].left = nl;
      rects[i].right = nr;
    }
    if (nb - nt >= 8) {
      rects[i].top = nt;
      rects[i].bottom = nb;
    }
  }

  // Pass 3: Equalize widths of similar sibling controls
  const widthsClusters = cluster1D(
    rects.map((r, idx) => ({ idx, val: r.right - r.left })),
    Math.max(6, Math.round(tolX * 0.7)),
  );
  for (let i = 0; i < rects.length; i++) {
    const curW = rects[i].right - rects[i].left;
    const targetW = widthsClusters.get(i) ?? curW;
    const rightHasPeer = rects.some((other, j) => j !== i && Math.abs(other.right - rects[i].right) <= 1);
    if (!rightHasPeer && Math.abs(targetW - curW) <= tolX && targetW >= 8) {
      rects[i].right = rects[i].left + targetW;
    }
  }

  // Pass 4: Clean micro-overlaps or 0..1px border collisions between adjacent siblings (`3px` crisp gap)
  const GUTTER = 3;
  for (let i = 0; i < rects.length; i++) {
    for (let j = i + 1; j < rects.length; j++) {
      const a = rects[i];
      const b = rects[j];
      if (oneContainsOther(a, b)) continue;

      const vOverlap = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      const hOverlap = Math.min(a.right, b.right) - Math.max(a.left, b.left);

      if (vOverlap > 6) {
        const [leftBox, rightBox] = a.left <= b.left ? [a, b] : [b, a];
        const overlapX = leftBox.right - rightBox.left;
        if (overlapX > -GUTTER && overlapX <= 14) {
          const mid = Math.round((leftBox.right + rightBox.left) / 2);
          const nextLR = mid - Math.floor(GUTTER / 2);
          const nextRL = nextLR + GUTTER;
          if (nextLR - leftBox.left >= 8 && rightBox.right - nextRL >= 8) {
            leftBox.right = nextLR;
            rightBox.left = nextRL;
          }
        }
      }

      if (hOverlap > 6) {
        const [topBox, botBox] = a.top <= b.top ? [a, b] : [b, a];
        const overlapY = topBox.bottom - botBox.top;
        if (overlapY > -GUTTER && overlapY <= 12) {
          const mid = Math.round((topBox.bottom + botBox.top) / 2);
          const nextTB = mid - Math.floor(GUTTER / 2);
          const nextBT = nextTB + GUTTER;
          if (nextTB - topBox.top >= 8 && botBox.bottom - nextBT >= 8) {
            topBox.bottom = nextTB;
            botBox.top = nextBT;
          }
        }
      }
    }
  }

  let alignedCount = 0;
  for (const r of rects) {
    const comp = ws.components[r.id];
    if (!comp) continue;

    let left = r.left;
    let top = r.top;
    let right = r.right;
    let bottom = r.bottom;
    if (r.minChildLeft !== null) left = Math.min(left, r.minChildLeft - 2);
    if (r.minChildTop !== null) top = Math.min(top, r.minChildTop - 2);
    if (r.maxChildRight !== null) right = Math.max(right, r.maxChildRight + 2);
    if (r.maxChildBottom !== null) bottom = Math.max(bottom, r.maxChildBottom + 2);

    const nextB = clampBoundsToArea(
      { x: left, y: top, w: Math.max(8, right - left), h: Math.max(8, bottom - top) },
      activeArea,
      8,
    );

    if (
      nextB.x !== comp.bounds.x ||
      nextB.y !== comp.bounds.y ||
      nextB.w !== comp.bounds.w ||
      nextB.h !== comp.bounds.h
    ) {
      alignedCount++;
      comp.bounds = nextB;
      shiftAndClampChildren(ws, comp.id, 0, 0);
    }
  }

  recalculateWorkspaceTree(ws);

  // Pass 5: De-conflict overlapping number badges
  const defPos = ws.renderStyle?.defaultPosition ?? 'top_left';
  const defPlace = ws.renderStyle?.badgePlacement ?? 'edge';
  const orderedIds = parentId ? (ws.components[parentId]?.childrenIds ?? []) : ws.rootComponents;
  const orderedComps = orderedIds
    .map((id) => ws.components[id])
    .filter((b): b is TlgpBoxComponent => Boolean(b));

  const CANDIDATE_POSITIONS: TlgpBadgePosition[] = [
    defPos,
    'top_left',
    'top_right',
    'bottom_left',
    'bottom_right',
    'top_center',
    'middle_left',
    'middle_right',
    'bottom_center',
  ];

  const placedPills: TlgpBounds[] = [];
  let badgeMovedCount = 0;

  for (const comp of orderedComps) {
    const curPos: TlgpBadgePosition = comp.style?.badgePosition ?? defPos;
    const curPlace: TlgpBadgePlacement = comp.style?.badgePlacement ?? defPlace;
    const curPill = computePillRect(comp.bounds, curPos, curPlace);

    const collides = placedPills.some((p) => rectsOverlap(curPill, p, 2));
    if (!collides) {
      placedPills.push(curPill);
      continue;
    }

    let chosenPos = curPos;
    let chosenPill = curPill;
    for (const altPos of CANDIDATE_POSITIONS) {
      const altPill = computePillRect(comp.bounds, altPos, curPlace);
      const insideArea =
        altPill.x >= activeArea.x &&
        altPill.y >= activeArea.y &&
        altPill.x + altPill.w <= activeArea.x + activeArea.w &&
        altPill.y + altPill.h <= activeArea.y + activeArea.h;
      if (insideArea && !placedPills.some((p) => rectsOverlap(altPill, p, 2))) {
        chosenPos = altPos;
        chosenPill = altPill;
        break;
      }
    }

    if (chosenPos !== curPos) {
      comp.style = {
        ...comp.style,
        pillCorner: nearestCorner(chosenPos),
        badgePosition: chosenPos,
      };
      badgeMovedCount++;
    }
    placedPills.push(chosenPill);
  }

  return { alignedCount, badgeMovedCount };
}

/**
 * Pixel-aware UI Widget Snap: inspects raw image pixels around each box,
 * detects background color vs foreground UI borders/text, hugs the control with `pad` px,
 * and then runs `autoAlignLevelBoxes`.
 */
export function snapBoxesToImageContentAndAlign(
  ws: TlgpWorkspace,
  parentId: string | null,
  activeArea: TlgpBounds,
  imgEl: HTMLImageElement,
  pad = 4,
): { alignedCount: number; badgeMovedCount: number } {
  const natW = imgEl.naturalWidth;
  const natH = imgEl.naturalHeight;
  if (natW <= 0 || natH <= 0) {
    return autoAlignLevelBoxes(ws, parentId, activeArea);
  }

  const canvas = document.createElement('canvas');
  canvas.width = natW;
  canvas.height = natH;
  const ctx = canvas.getContext('2d');
  if (!ctx) {
    return autoAlignLevelBoxes(ws, parentId, activeArea);
  }
  ctx.drawImage(imgEl, 0, 0, natW, natH);

  const scaleX = natW / Math.max(1, ws.image.width);
  const scaleY = natH / Math.max(1, ws.image.height);

  const levelIds = parentId ? (ws.components[parentId]?.childrenIds ?? []) : ws.rootComponents;
  for (const id of levelIds) {
    const comp = ws.components[id];
    if (!comp || comp.childrenIds.length > 0) continue;

    const margin = 6;
    const rx = Math.max(0, Math.floor((comp.bounds.x - margin) * scaleX));
    const ry = Math.max(0, Math.floor((comp.bounds.y - margin) * scaleY));
    const rx2 = Math.min(natW, Math.ceil((comp.bounds.x + comp.bounds.w + margin) * scaleX));
    const ry2 = Math.min(natH, Math.ceil((comp.bounds.y + comp.bounds.h + margin) * scaleY));
    const rw = rx2 - rx;
    const rh = ry2 - ry;
    if (rw < 10 || rh < 10 || rw * rh > 1_200_000) continue;

    let imgData: Uint8ClampedArray;
    try {
      imgData = ctx.getImageData(rx, ry, rw, rh).data;
    } catch {
      return autoAlignLevelBoxes(ws, parentId, activeArea);
    }

    let rSum = 0;
    let gSum = 0;
    let bSum = 0;
    let count = 0;
    const addSample = (px: number, py: number): void => {
      const off = (py * rw + px) * 4;
      rSum += imgData[off];
      gSum += imgData[off + 1];
      bSum += imgData[off + 2];
      count++;
    };
    for (let x = 0; x < rw; x += 2) {
      addSample(x, 0);
      addSample(x, rh - 1);
    }
    for (let y = 1; y < rh - 1; y += 2) {
      addSample(0, y);
      addSample(rw - 1, y);
    }
    if (count === 0) continue;
    const bgR = rSum / count;
    const bgG = gSum / count;
    const bgB = bSum / count;

    const threshold = 22;
    let minX = rw;
    let minY = rh;
    let maxX = -1;
    let maxY = -1;

    for (let y = 1; y < rh - 1; y++) {
      for (let x = 1; x < rw - 1; x++) {
        const off = (y * rw + x) * 4;
        const diff =
          Math.abs(imgData[off] - bgR) +
          Math.abs(imgData[off + 1] - bgG) +
          Math.abs(imgData[off + 2] - bgB);
        if (diff > threshold) {
          if (x < minX) minX = x;
          if (x > maxX) maxX = x;
          if (y < minY) minY = y;
          if (y > maxY) maxY = y;
        }
      }
    }

    if (maxX > minX + 4 && maxY > minY + 4) {
      const detectedLeft = Math.round((rx + minX) / scaleX) - pad;
      const detectedTop = Math.round((ry + minY) / scaleY) - pad;
      const detectedRight = Math.round((rx + maxX + 1) / scaleX) + pad;
      const detectedBottom = Math.round((ry + maxY + 1) / scaleY) + pad;
      const detW = detectedRight - detectedLeft;
      const detH = detectedBottom - detectedTop;

      if (detW >= comp.bounds.w * 0.45 && detH >= comp.bounds.h * 0.45) {
        comp.bounds = clampBoundsToArea(
          { x: detectedLeft, y: detectedTop, w: detW, h: detH },
          activeArea,
          8,
        );
      }
    }
  }

  return autoAlignLevelBoxes(ws, parentId, activeArea);
}

/**
 * Live magnetic edge snapping while moving or resizing a box (Figma-style guide lines).
 */
export function snapBoundsWithGuides(
  draft: TlgpBounds,
  peers: TlgpBoxComponent[],
  excludeId: string | null,
  snapDistImgPx: number,
  mode: 'move' | 'resize' | 'draw',
  resizeHandle?: string,
): { bounds: TlgpBounds; guides: GuideLine[] } {
  const guides: GuideLine[] = [];
  if (peers.length === 0 || snapDistImgPx <= 0) {
    return { bounds: draft, guides };
  }

  let { x, y, w, h } = draft;
  let bestX: { diff: number; kind: 'left' | 'right'; guide: GuideLine } | null = null;
  let bestY: { diff: number; kind: 'top' | 'bottom'; guide: GuideLine } | null = null;

  const snapLeft = mode !== 'resize' || !resizeHandle || resizeHandle.includes('w');
  const snapRight = mode !== 'resize' || !resizeHandle || resizeHandle.includes('e');
  const snapTop = mode !== 'resize' || !resizeHandle || resizeHandle.includes('n');
  const snapBottom = mode !== 'resize' || !resizeHandle || resizeHandle.includes('s');

  for (const peer of peers) {
    if (peer.id === excludeId) continue;
    const pl = peer.bounds.x;
    const pr = peer.bounds.x + peer.bounds.w;
    const pt = peer.bounds.y;
    const pb = peer.bounds.y + peer.bounds.h;

    const xPairs: { my: number; target: number; kind: 'left' | 'right' }[] = [];
    if (snapLeft) {
      xPairs.push({ my: x, target: pl, kind: 'left' }, { my: x, target: pr, kind: 'left' });
    }
    if (snapRight) {
      xPairs.push({ my: x + w, target: pr, kind: 'right' }, { my: x + w, target: pl, kind: 'right' });
    }

    for (const xp of xPairs) {
      const diff = xp.target - xp.my;
      if (Math.abs(diff) <= snapDistImgPx && (!bestX || Math.abs(diff) < Math.abs(bestX.diff))) {
        bestX = {
          diff,
          kind: xp.kind,
          guide: {
            axis: 'x',
            coord: xp.target,
            from: Math.min(y, pt) - 8,
            to: Math.max(y + h, pb) + 8,
          },
        };
      }
    }

    const yPairs: { my: number; target: number; kind: 'top' | 'bottom' }[] = [];
    if (snapTop) {
      yPairs.push({ my: y, target: pt, kind: 'top' }, { my: y, target: pb, kind: 'top' });
    }
    if (snapBottom) {
      yPairs.push({ my: y + h, target: pb, kind: 'bottom' }, { my: y + h, target: pt, kind: 'bottom' });
    }

    for (const yp of yPairs) {
      const diff = yp.target - yp.my;
      if (Math.abs(diff) <= snapDistImgPx && (!bestY || Math.abs(diff) < Math.abs(bestY.diff))) {
        bestY = {
          diff,
          kind: yp.kind,
          guide: {
            axis: 'y',
            coord: yp.target,
            from: Math.min(x, pl) - 8,
            to: Math.max(x + w, pr) + 8,
          },
        };
      }
    }
  }

  if (bestX) {
    if (mode === 'move') {
      x += bestX.diff;
    } else if (bestX.kind === 'left') {
      x += bestX.diff;
      w -= bestX.diff;
    } else {
      w += bestX.diff;
    }
    guides.push(bestX.guide);
  }

  if (bestY) {
    if (mode === 'move') {
      y += bestY.diff;
    } else if (bestY.kind === 'top') {
      y += bestY.diff;
      h -= bestY.diff;
    } else {
      h += bestY.diff;
    }
    guides.push(bestY.guide);
  }

  return {
    bounds: { x: Math.round(x), y: Math.round(y), w: Math.max(8, Math.round(w)), h: Math.max(8, Math.round(h)) },
    guides,
  };
}
