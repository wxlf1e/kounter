import type { FrameRole, Screen } from './types';

export interface ComponentBranch {
  component: Screen;
  variants: Screen[];
}

export interface ScreenBranch {
  screen: Screen;
  states: Screen[];
  responsives: Screen[];
  components: ComponentBranch[];
  allIds: string[];
}

export interface FeatureFrameTree {
  screens: ScreenBranch[];
  sharedComponents: ComponentBranch[];
  references: Screen[];
  totalFrames: number;
}

export function effectiveParentId(s: Screen): string {
  const p = (s.parentScreenId ?? '').trim();
  if (p) return p;
  return (s.stateOfScreenId ?? '').trim();
}

export function effectiveFrameRole(s: Screen): FrameRole {
  if (s.frameRole) return s.frameRole;
  if (effectiveParentId(s)) return 'state';
  return 'screen';
}

/** Original raw Figma frame/layer name preserved in `meta.nodeName` (fallback `name`). */
export function rawFigmaFrameName(s: Pick<Screen, 'name' | 'meta'>): string {
  const nodeName = typeof s.meta?.nodeName === 'string' ? s.meta.nodeName.trim() : '';
  return nodeName || s.name.trim() || 'Frame';
}

/**
 * Canonical display title ordered by Screen -> Component -> State:
 * - Screen frame: `Màn hình: A - B` (or `Màn hình: A` if state is blank)
 * - Component frame: `Màn hình A - Component B` (or `Màn hình A - Component B - C` if state is set)
 * - Shared component: `Dùng chung - Component B` (or `Dùng chung - Component B - C`)
 * - Reference: `Tham khảo - <rawName>`
 * - Unassigned (no screenName yet): raw Figma frame name
 */
export function formatStructuredFrameTitle(
  s: Pick<Screen, 'name' | 'screenName' | 'frameRole' | 'stateLabel' | 'componentName' | 'meta'>,
): string {
  const role = s.frameRole ?? 'screen';
  const raw = rawFigmaFrameName(s);
  const screenName = (s.screenName ?? '').trim();
  const compName = (s.componentName ?? '').trim();
  const state = (s.stateLabel ?? '').trim();

  if (role === 'reference') {
    return `Tham khảo - ${raw}`;
  }
  if (role === 'shared-component') {
    const compLabel = compName || raw;
    return state ? `Dùng chung - Component ${compLabel} - ${state}` : `Dùng chung - Component ${compLabel}`;
  }
  if (!screenName) {
    if (role === 'component' || Boolean(compName)) {
      const compLabel = compName || raw;
      return state ? `Component ${compLabel} - ${state}` : `Component ${compLabel}`;
    }
    return state ? `${raw} - ${state}` : raw;
  }
  if (role === 'component' || Boolean(compName)) {
    const base = compName ? `Màn hình ${screenName} - Component ${compName}` : `Màn hình ${screenName} - Component`;
    return state ? `${base} - ${state}` : base;
  }
  return state ? `Màn hình: ${screenName} - ${state}` : `Màn hình: ${screenName}`;
}

export function roleLabelVi(role: FrameRole): string {
  switch (role) {
    case 'screen':
      return 'Màn hình';
    case 'component':
      return 'Component';
    case 'shared-component':
      return 'Dùng chung';
    case 'state':
      return 'Trạng thái';
    case 'responsive':
      return 'Responsive';
    case 'reference':
      return 'Tham khảo';
  }
}

export function roleBadgeCls(role: FrameRole): string {
  switch (role) {
    case 'screen':
      return 'border-accent/45 bg-accent-soft text-lavender';
    case 'component':
      return 'border-indigo/45 bg-indigo-soft text-indigo';
    case 'shared-component':
      return 'border-success/45 bg-success-soft text-success';
    case 'state':
      return 'border-fuchsia/40 bg-fuchsia-soft text-fuchsia';
    case 'responsive':
      return 'border-warning/45 bg-warning-soft text-warning';
    case 'reference':
      return 'border-line bg-surface-2 text-subtle';
  }
}

/**
 * Organizes flat Figma frames into the canonical 3-level Frontend tree:
 * - Feature -> Screens -> (States, Responsives, Components -> Component States/Responsives)
 * - Feature -> Shared Components -> (States/Responsives)
 * - Feature -> Reference frames (excluded from code prompt)
 */
export function buildFeatureFrameTree(allScreens: Screen[]): FeatureFrameTree {
  const list = allScreens ?? [];
  const validIds = new Set(list.map((s) => s.id));

  const topScreens: Screen[] = [];
  const topShared: Screen[] = [];
  const references: Screen[] = [];
  const compsByParent = new Map<string, Screen[]>();
  const variantsByParent = new Map<string, Screen[]>();

  for (const s of list) {
    const role = effectiveFrameRole(s);
    const pid = effectiveParentId(s);
    const hasParent = Boolean(pid && pid !== s.id && validIds.has(pid));

    if (role === 'reference') {
      references.push(s);
    } else if (role === 'shared-component') {
      topShared.push(s);
    } else if (role === 'component' && hasParent) {
      const arr = compsByParent.get(pid) ?? [];
      arr.push(s);
      compsByParent.set(pid, arr);
    } else if ((role === 'state' || role === 'responsive') && hasParent) {
      const arr = variantsByParent.get(pid) ?? [];
      arr.push(s);
      variantsByParent.set(pid, arr);
    } else {
      topScreens.push(s);
    }
  }

  const screens: ScreenBranch[] = topScreens.map((scr) => {
    const directVars = variantsByParent.get(scr.id) ?? [];
    const states = directVars.filter((v) => effectiveFrameRole(v) !== 'responsive');
    const responsives = directVars.filter((v) => effectiveFrameRole(v) === 'responsive');
    const rawComps = compsByParent.get(scr.id) ?? [];
    const components: ComponentBranch[] = rawComps.map((c) => ({
      component: c,
      variants: variantsByParent.get(c.id) ?? [],
    }));
    const allIds = [
      scr.id,
      ...states.map((x) => x.id),
      ...responsives.map((x) => x.id),
      ...components.flatMap((cb) => [cb.component.id, ...cb.variants.map((v) => v.id)]),
    ];
    return { screen: scr, states, responsives, components, allIds };
  });

  const sharedComponents: ComponentBranch[] = topShared.map((sc) => ({
    component: sc,
    variants: variantsByParent.get(sc.id) ?? [],
  }));

  return {
    screens,
    sharedComponents,
    references,
    totalFrames: list.length,
  };
}

export interface PixelDiffResult {
  matchPct: number;
  diffPixels: number;
  totalPixels: number;
  heatmapDataUrl: string;
}

function loadImageCors(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Không thể đọc dữ liệu ảnh để so sánh pixel.'));
    img.src = url;
  });
}

/**
 * Computes fast perceptual pixel-diff & red heatmap directly in browser Canvas (~20ms).
 * Downscales large @2x captures to max 960px wide for instant responsiveness.
 */
export async function computeCanvasPixelDiff(
  refUrl: string,
  liveUrl: string,
): Promise<PixelDiffResult> {
  const [refImg, liveImg] = await Promise.all([loadImageCors(refUrl), loadImageCors(liveUrl)]);
  const maxW = 960;
  const scale = refImg.naturalWidth > maxW ? maxW / refImg.naturalWidth : 1;
  const w = Math.max(1, Math.round(refImg.naturalWidth * scale));
  const h = Math.max(1, Math.round(refImg.naturalHeight * scale));

  const c1 = document.createElement('canvas');
  c1.width = w;
  c1.height = h;
  const ctx1 = c1.getContext('2d', { willReadFrequently: true });

  const c2 = document.createElement('canvas');
  c2.width = w;
  c2.height = h;
  const ctx2 = c2.getContext('2d', { willReadFrequently: true });

  const cOut = document.createElement('canvas');
  cOut.width = w;
  cOut.height = h;
  const ctxOut = cOut.getContext('2d');

  if (!ctx1 || !ctx2 || !ctxOut) {
    throw new Error('Trình duyệt không hỗ trợ Canvas 2D để tính Heatmap.');
  }

  ctx1.drawImage(refImg, 0, 0, w, h);
  ctx2.drawImage(liveImg, 0, 0, w, h);

  const d1 = ctx1.getImageData(0, 0, w, h).data;
  const d2 = ctx2.getImageData(0, 0, w, h).data;
  const outImg = ctxOut.createImageData(w, h);
  const out = outImg.data;

  const totalPixels = w * h;
  let diffPixels = 0;

  for (let i = 0; i < d1.length; i += 4) {
    const dr = Math.abs(d1[i] - d2[i]);
    const dg = Math.abs(d1[i + 1] - d2[i + 1]);
    const db = Math.abs(d1[i + 2] - d2[i + 2]);
    // Perceptual Manhattan distance ignoring tiny subpixel font anti-aliasing (< 28)
    const delta = dr * 0.3 + dg * 0.59 + db * 0.11;
    if (delta > 16) {
      diffPixels++;
      const intensity = Math.min(1, (delta - 16) / 60);
      out[i] = 244;
      out[i + 1] = Math.round(63 * (1 - intensity));
      out[i + 2] = Math.round(94 * (1 - intensity * 0.6));
      out[i + 3] = Math.round(165 + 90 * intensity);
    } else {
      // Dimmed neutral background so red diff islands pop immediately
      const gray = Math.round((d1[i] * 0.3 + d1[i + 1] * 0.59 + d1[i + 2] * 0.11) * 0.38);
      out[i] = gray;
      out[i + 1] = gray;
      out[i + 2] = Math.min(255, gray + 10);
      out[i + 3] = 255;
    }
  }

  ctxOut.putImageData(outImg, 0, 0);
  const matchPct = Math.max(0, Math.min(100, ((totalPixels - diffPixels) / totalPixels) * 100));

  return {
    matchPct: Math.round(matchPct * 10) / 10,
    diffPixels,
    totalPixels,
    heatmapDataUrl: cOut.toDataURL('image/png'),
  };
}
