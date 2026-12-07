import type { FrameRole, Screen } from './types';

export const DEFAULT_STATE_PRESETS: readonly string[] = [
  'Mặc định',
  'Trống',
  'Lỗi',
  'Thành công',
  'Đang lọc',
  'Hết hạn',
];

export interface DefinedComponentPreset {
  key: string;
  componentName: string;
  displayCondition: string;
  count: number;
}

export interface BatchAssignOptions {
  screenName: string;
  routeHint: string;
  applyAsComp: boolean;
  componentName: string;
  displayCondition: string;
  stateLabel: string;
  notes: string;
  notesMode: 'append' | 'replace';
}

export interface BatchFrameUpdate {
  id: string;
  screenName: string;
  routeHint: string;
  stateLabel: string;
  frameRole: FrameRole;
  parentScreenId: string;
  stateOfScreenId: string;
  componentName?: string;
  displayCondition?: string;
  notes?: string;
  name: string;
  included: boolean;
}

export function normalizeScreenKey(name: string): string {
  return name.trim().toLowerCase();
}

function findMatchingKey(map: Record<string, string>, lowerKey: string): string | null {
  if (Object.prototype.hasOwnProperty.call(map, lowerKey)) return lowerKey;
  for (const k of Object.keys(map)) {
    if (normalizeScreenKey(k) === lowerKey) return k;
  }
  return null;
}

export function getScreenGroupNote(map: Record<string, string> | undefined, screenName: string): string {
  const key = normalizeScreenKey(screenName);
  if (!key || !map) return '';
  const matched = findMatchingKey(map, key);
  if (!matched) return '';
  return (map[matched] ?? '').trim();
}

export function withScreenGroupNote(
  map: Record<string, string> | undefined,
  screenName: string,
  note: string,
): Record<string, string> {
  const next: Record<string, string> = map ? { ...map } : {};
  const key = normalizeScreenKey(screenName);
  if (!key) return next;
  for (const existingKey of Object.keys(next)) {
    if (normalizeScreenKey(existingKey) === key && existingKey !== key) {
      delete next[existingKey];
    }
  }
  const trimmed = note.trim();
  if (trimmed) {
    next[key] = trimmed;
  } else {
    delete next[key];
  }
  return next;
}

export function renameScreenGroupNote(
  map: Record<string, string> | undefined,
  oldName: string,
  newName: string,
): Record<string, string> | null {
  if (!map) return null;
  const oldKey = normalizeScreenKey(oldName);
  const newKey = normalizeScreenKey(newName);
  if (!oldKey || !newKey || oldKey === newKey) return null;
  const matched = findMatchingKey(map, oldKey);
  if (!matched) return null;
  const val = (map[matched] ?? '').trim();
  const next = { ...map };
  delete next[matched];
  if (val && !findMatchingKey(next, newKey)) {
    next[newKey] = val;
  }
  return next;
}

export function removeScreenGroupNote(
  map: Record<string, string> | undefined,
  screenName: string,
): Record<string, string> | null {
  if (!map) return null;
  const key = normalizeScreenKey(screenName);
  if (!key) return null;
  const matched = findMatchingKey(map, key);
  if (!matched) return null;
  const next = { ...map };
  delete next[matched];
  return next;
}

export function collectComponentPresets(screens: Screen[]): DefinedComponentPreset[] {
  if (!screens || screens.length === 0) return [];
  const map = new Map<string, DefinedComponentPreset>();
  for (const s of screens) {
    const compName = (s.componentName ?? '').trim();
    if (!compName) continue;
    const key = compName.toLowerCase();
    const cond = (s.displayCondition ?? '').trim();
    const existing = map.get(key);
    if (!existing) {
      map.set(key, { key, componentName: compName, displayCondition: cond, count: 1 });
    } else {
      existing.count += 1;
      if (!existing.displayCondition && cond) {
        existing.displayCondition = cond;
      }
    }
  }
  return [...map.values()].sort((a, b) => {
    if (b.count !== a.count) return b.count - a.count;
    return a.componentName.localeCompare(b.componentName, 'vi');
  });
}

export function collectStatePresets(screens: Screen[], maxCount = 10): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const preset of DEFAULT_STATE_PRESETS) {
    if (out.length >= maxCount) return out;
    seen.add(preset.toLowerCase());
    out.push(preset);
  }
  if (!screens || screens.length === 0) return out;
  for (const s of screens) {
    if (out.length >= maxCount) break;
    const st = (s.stateLabel ?? '').trim();
    if (!st) continue;
    const low = st.toLowerCase();
    if (seen.has(low)) continue;
    seen.add(low);
    out.push(st);
  }
  return out;
}

export function collectDisplayConditions(screens: Screen[]): string[] {
  if (!screens || screens.length === 0) return [];
  const out: string[] = [];
  const seen = new Set<string>();
  for (const s of screens) {
    const cond = (s.displayCondition ?? '').trim();
    if (!cond) continue;
    const low = cond.toLowerCase();
    if (seen.has(low)) continue;
    seen.add(low);
    out.push(cond);
  }
  return out;
}

export function mergeFrameNotes(
  existing: string,
  incoming: string,
  mode: 'append' | 'replace',
): string {
  const cleanIncoming = incoming.trim();
  if (!cleanIncoming) return existing;
  if (mode === 'replace') return cleanIncoming;
  const cleanExisting = existing.trim();
  if (!cleanExisting) return cleanIncoming;
  if (cleanExisting.includes(cleanIncoming)) return existing;
  return `${existing.trimEnd()}\n${cleanIncoming}`;
}

export function extractStateHintFromRaw(rawName: string, screenName: string): string {
  const raw = rawName.trim();
  const sn = screenName.trim();
  if (!raw || !sn) return '';
  const lowRaw = raw.toLowerCase();
  const lowSn = sn.toLowerCase();
  if (lowRaw === lowSn) return '';
  if (lowRaw.startsWith(lowSn)) {
    const rest = raw.slice(sn.length).replace(/^[\s\-–—:|/]+/, '').trim();
    if (rest) return rest;
  }
  const parts = raw.split(/\s[-–—|:]\s/);
  if (parts.length >= 2) {
    const tail = parts.slice(1).join(' - ').trim();
    if (tail && tail.toLowerCase() !== lowSn) return tail;
  }
  return '';
}

function rawFrameLabel(s: Pick<Screen, 'name' | 'meta'>): string {
  const nodeName = typeof s.meta?.nodeName === 'string' ? s.meta.nodeName.trim() : '';
  return nodeName || s.name.trim() || 'Frame';
}

function localEffectiveRole(s: Screen): FrameRole {
  if (s.frameRole) return s.frameRole;
  const pid = (s.parentScreenId ?? '').trim() || (s.stateOfScreenId ?? '').trim();
  return pid ? 'state' : 'screen';
}

export function findSameRawNameIds(screens: Screen[], targetRawName: string): string[] {
  const key = targetRawName.trim().toLowerCase();
  if (!key || !screens || screens.length === 0) return [];
  return screens
    .filter((s) => rawFrameLabel(s).toLowerCase() === key)
    .map((s) => s.id);
}

export function buildBatchFrameUpdates(
  allScreens: Screen[],
  selectedIds: Set<string>,
  opts: BatchAssignOptions,
  formatTitle: (s: Screen) => string,
): BatchFrameUpdate[] {
  const sn = opts.screenName.trim();
  if (!sn || !allScreens || allScreens.length === 0 || selectedIds.size === 0) return [];

  const targetScreens = allScreens.filter((s) => selectedIds.has(s.id));
  if (targetScreens.length === 0) return [];

  const key = sn.toLowerCase();
  const route = opts.routeHint.trim();
  const compName = opts.componentName.trim();
  const dispCond = opts.displayCondition.trim();
  const forcedState = opts.stateLabel.trim();
  const hasNotes = Boolean(opts.notes.trim());

  const existingRoot = allScreens.find(
    (s) =>
      normalizeScreenKey(s.screenName ?? '') === key &&
      localEffectiveRole(s) === 'screen' &&
      (!opts.applyAsComp || !selectedIds.has(s.id)),
  );

  const rootId = existingRoot?.id ?? targetScreens[0].id;

  return targetScreens.map((s) => {
    const rawName = rawFrameLabel(s);
    const isRoot = !opts.applyAsComp && s.id === rootId;

    let role: FrameRole;
    if (opts.applyAsComp) {
      role = existingRoot ? 'component' : 'shared-component';
    } else {
      role = isRoot ? 'screen' : 'state';
    }

    let parentId = '';
    if (opts.applyAsComp) {
      parentId = existingRoot ? existingRoot.id : '';
    } else if (!isRoot) {
      parentId = rootId;
    }

    let stateLbl = forcedState;
    if (!stateLbl) {
      stateLbl = (s.stateLabel ?? '').trim();
    }
    if (!stateLbl) {
      const hintBase = opts.applyAsComp ? compName || sn : sn;
      stateLbl = extractStateHintFromRaw(rawName, hintBase);
    }
    if (!stateLbl && isRoot) {
      stateLbl = 'Mặc định';
    }

    const nextTitle = formatTitle({
      ...s,
      screenName: sn,
      stateLabel: stateLbl,
      componentName: opts.applyAsComp ? compName : s.componentName,
      frameRole: role,
    });

    const update: BatchFrameUpdate = {
      id: s.id,
      screenName: sn,
      routeHint: route,
      stateLabel: stateLbl,
      frameRole: role,
      parentScreenId: parentId,
      stateOfScreenId: parentId,
      name: nextTitle,
      included: true,
    };

    if (opts.applyAsComp) {
      update.componentName = compName;
      update.displayCondition = dispCond;
    }

    if (hasNotes) {
      update.notes = mergeFrameNotes(s.notes ?? '', opts.notes, opts.notesMode);
    }

    return update;
  });
}
