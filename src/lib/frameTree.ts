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
