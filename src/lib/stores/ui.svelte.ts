import type { AppInfo, EnvCheckResponse, TabId } from '../types';
import type { BridgeState } from '../api';
import { isTauri } from '../api';

const THEME_KEY = 'studio.theme';
const PRESET_KEY = 'studio.themePreset.v2';
const CUSTOM_ACCENT_KEY = 'studio.customAccent.v1';
const BG_OPACITY_KEY = 'studio.bgOpacity.v1';
const CORNER_GLOW_KEY = 'studio.cornerGlow.v1';
const SIDEBAR_KEY = 'studio.sidebarCollapsed.lg.v1';
const SIDEBAR_WIDTH_KEY = 'studio.sidebarWidth.lg.v1';
const CONFIG_KEY = 'studio.configCollapsed.v2';
const GLASS_LITE_KEY = 'studio.glassLite.v1';
const REDUCE_MOTION_KEY = 'studio.reduceMotion.v1';

export type Theme = 'dark' | 'light';
export type ThemePresetId = 'cobalt' | 'violet' | 'emerald' | 'ember' | 'rose' | 'custom';

export interface ThemePreset {
  id: Exclude<ThemePresetId, 'custom'>;
  name: string;
  tagline: string;
  swatch: string;
  swatch2: string;
  /** Dark mode WCAG-calibrated accent tokens */
  dark: {
    accent: string;
    accent2: string;
    btnTop: string;
    btnBottom: string;
    orchid: string;
    lavender: string;
    soft: string;
    glow: string;
  };
  /** Light mode WCAG-calibrated accent tokens */
  light: {
    accent: string;
    accent2: string;
    btnTop: string;
    btnBottom: string;
    orchid: string;
    lavender: string;
    soft: string;
    glow: string;
  };
}

export const THEME_PRESETS: ThemePreset[] = [
  {
    id: 'cobalt',
    name: 'Fintech Blue',
    tagline: 'Electric Cobalt & Ice Cyan',
    swatch: '#3b82f6',
    swatch2: '#38bdf8',
    dark: {
      accent: '#3b82f6',
      accent2: '#38bdf8',
      btnTop: '#2563eb',
      btnBottom: '#1d4ed8',
      orchid: '#60a5fa',
      lavender: '#93c5fd',
      soft: 'rgba(59, 130, 246, 0.16)',
      glow: 'rgba(59, 130, 246, 0.44)',
    },
    light: {
      accent: '#1d4ed8',
      accent2: '#0284c7',
      btnTop: '#2563eb',
      btnBottom: '#1d4ed8',
      orchid: '#1d4ed8',
      lavender: '#1e40af',
      soft: 'rgba(37, 99, 235, 0.11)',
      glow: 'rgba(37, 99, 235, 0.28)',
    },
  },
  {
    id: 'violet',
    name: 'Cyber Violet',
    tagline: 'Neon Indigo & Amethyst',
    swatch: '#8b5cf6',
    swatch2: '#c084fc',
    dark: {
      accent: '#8b5cf6',
      accent2: '#a78bfa',
      btnTop: '#7c3aed',
      btnBottom: '#6d28d9',
      orchid: '#a78bfa',
      lavender: '#c4b5fd',
      soft: 'rgba(139, 92, 246, 0.17)',
      glow: 'rgba(139, 92, 246, 0.44)',
    },
    light: {
      accent: '#6d28d9',
      accent2: '#7c3aed',
      btnTop: '#7c3aed',
      btnBottom: '#5b21b6',
      orchid: '#6d28d9',
      lavender: '#5b21b6',
      soft: 'rgba(109, 40, 217, 0.11)',
      glow: 'rgba(124, 58, 237, 0.28)',
    },
  },
  {
    id: 'emerald',
    name: 'Quant Mint',
    tagline: 'Emerald Terminal & Teal',
    swatch: '#10b981',
    swatch2: '#2dd4bf',
    dark: {
      accent: '#10b981',
      accent2: '#2dd4bf',
      btnTop: '#059669',
      btnBottom: '#047857',
      orchid: '#34d399',
      lavender: '#6ee7b7',
      soft: 'rgba(16, 185, 129, 0.16)',
      glow: 'rgba(16, 185, 129, 0.40)',
    },
    light: {
      accent: '#047857',
      accent2: '#0f766e',
      btnTop: '#059669',
      btnBottom: '#047857',
      orchid: '#047857',
      lavender: '#065f46',
      soft: 'rgba(4, 120, 87, 0.11)',
      glow: 'rgba(5, 150, 105, 0.25)',
    },
  },
  {
    id: 'ember',
    name: 'Obsidian Ember',
    tagline: 'Flame Orange & Warm Amber',
    swatch: '#ff6b2c',
    swatch2: '#f59e0b',
    dark: {
      accent: '#ff6b2c',
      accent2: '#f59e0b',
      btnTop: '#d9480f',
      btnBottom: '#b8370a',
      orchid: '#ff8547',
      lavender: '#fdba74',
      soft: 'rgba(255, 107, 44, 0.16)',
      glow: 'rgba(255, 107, 44, 0.42)',
    },
    light: {
      accent: '#c2410c',
      accent2: '#d97706',
      btnTop: '#d9480f',
      btnBottom: '#b8370a',
      orchid: '#c2410c',
      lavender: '#9a3412',
      soft: 'rgba(217, 72, 15, 0.11)',
      glow: 'rgba(217, 72, 15, 0.26)',
    },
  },
  {
    id: 'rose',
    name: 'Velvet Rose',
    tagline: 'Crimson Pulse & Magenta',
    swatch: '#f43f5e',
    swatch2: '#fb7185',
    dark: {
      accent: '#f43f5e',
      accent2: '#ec4899',
      btnTop: '#e11d48',
      btnBottom: '#be123c',
      orchid: '#fb7185',
      lavender: '#fda4af',
      soft: 'rgba(244, 63, 94, 0.16)',
      glow: 'rgba(244, 63, 94, 0.42)',
    },
    light: {
      accent: '#be123c',
      accent2: '#db2777',
      btnTop: '#e11d48',
      btnBottom: '#be123c',
      orchid: '#be123c',
      lavender: '#9f1239',
      soft: 'rgba(190, 18, 60, 0.11)',
      glow: 'rgba(225, 29, 72, 0.26)',
    },
  },
];

export interface ConfirmRequest {
  title: string;
  message?: string;
  confirmLabel?: string;
  danger?: boolean;
  resolve: (ok: boolean) => void;
}

export interface LastAgyDone {
  taskId: string;
  runId: string;
  status?: string;
  code?: number | null;
  error?: string;
  seq: number;
}

function readBool(key: string, fallback: boolean): boolean {
  try {
    const v = localStorage.getItem(key);
    return v === null ? fallback : v === '1';
  } catch {
    return fallback;
  }
}

function writeBool(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? '1' : '0');
  } catch {
    // storage unavailable
  }
}

function readNum(key: string, fallback: number, min: number, max: number): number {
  try {
    const raw = Number(localStorage.getItem(key));
    if (Number.isFinite(raw) && raw >= min && raw <= max) return raw;
  } catch {
    // ignore
  }
  return fallback;
}

function readTheme(): Theme {
  try {
    return localStorage.getItem(THEME_KEY) === 'light' ? 'light' : 'dark';
  } catch {
    return 'dark';
  }
}

function readPreset(): ThemePresetId {
  try {
    const v = localStorage.getItem(PRESET_KEY);
    if (v === 'cobalt' || v === 'violet' || v === 'emerald' || v === 'ember' || v === 'rose' || v === 'custom') {
      return v;
    }
  } catch {
    // ignore
  }
  return 'cobalt';
}

function readCustomAccent(): string {
  try {
    const v = localStorage.getItem(CUSTOM_ACCENT_KEY);
    if (v && /^#[0-9a-fA-F]{6}$/.test(v)) return v;
  } catch {
    // ignore
  }
  return '#3b82f6';
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace('#', '');
  const n = Number.parseInt(clean.length === 6 ? clean : '3b82f6', 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

export function normalizeTab(tab: string | undefined | null): TabId {
  if (tab === 'live' || tab === 'vdi' || tab === 'tlgp' || tab === 'inputs' || tab === 'bizflow') return tab;
  return 'inputs';
}

class UiStore {
  activeTab = $state<TabId>('inputs');
  theme = $state<Theme>(readTheme());
  themePreset = $state<ThemePresetId>(readPreset());
  customAccent = $state<string>(readCustomAccent());
  /** Translucent background opacity percentage (35%–98%, default 72%). */
  bgOpacity = $state<number>(readNum(BG_OPACITY_KEY, 72, 35, 98));
  /** Fintech dark card corner gradient glow switch. */
  cornerGlow = $state<boolean>(readBool(CORNER_GLOW_KEY, true));

  /** Collapsible Features sidebar island. */
  sidebarCollapsed = $state(readBool(SIDEBAR_KEY, false));
  sidebarWidth = $state(readNum(SIDEBAR_WIDTH_KEY, 256, 210, 340));
  configCollapsed = $state(readBool(CONFIG_KEY, true));
  glassLite = $state(readBool(GLASS_LITE_KEY, false));
  reduceMotion = $state(readBool(REDUCE_MOTION_KEY, false));

  paletteOpen = $state(false);
  settingsOpen = $state(false);
  notificationsOpen = $state(false);
  themePopoverOpen = $state(false);
  agentDrawerOpen = $state(false);
  lightboxSrc = $state<string | null>(null);
  confirmRequest = $state<ConfirmRequest | null>(null);

  bridge = $state<BridgeState>('connecting');
  appInfo = $state<AppInfo>({});
  envCheck = $state<EnvCheckResponse | null>(null);
  featureFilter = $state('');

  /** Bumped on `agy-done` so data-backed tabs can refresh themselves. */
  refreshTick = $state(0);
  /** Bumped in realtime whenever the Rust `.git` watcher detects commits/checkouts/edits in IDE. */
  gitTick = $state(0);
  lastGitRepo = $state('');
  lastGitAt = $state('');
  /** Carries exact completion status/error from `agy-done`. */
  lastAgyDone = $state<LastAgyDone | null>(null);
  /** Set by palette/shortcuts; views watch it to trigger actions. */
  pendingAction = $state<'vdi-pack' | 'tlgp-annotator' | null>(null);
  /** Active Google OAuth URL emitted by `gdocs auth login` so UI can show a clickable fallback. */
  gdocsAuthUrl = $state('');
  /** Optional screenId pre-selected when jumping from InputsView into the Soi Live tab. */
  liveInitialScreenId = $state<string | null>(null);

  applyTheme(): void {
    const el = document.documentElement;
    const isDark = this.theme === 'dark';
    el.classList.toggle('dark', isDark);
    el.classList.toggle('is-tauri', isTauri);
    el.classList.toggle('glass-lite', this.glassLite);
    el.classList.toggle('reduce-motion', this.reduceMotion);
    el.classList.toggle('no-corner-glow', !this.cornerGlow);
    el.dataset.preset = this.themePreset;

    // Translucent background & clay card opacity cascade
    const bgA = Math.max(0.35, Math.min(0.98, this.bgOpacity / 100));
    const surfaceA = Math.min(0.95, bgA + (isDark ? 0.08 : 0.14));
    const chromeA = Math.min(0.94, bgA + (isDark ? 0.05 : 0.12));
    const sidebarA = Math.min(0.95, bgA + (isDark ? 0.07 : 0.13));

    el.style.setProperty('--bg-alpha', bgA.toFixed(2));
    el.style.setProperty('--surface-alpha', surfaceA.toFixed(2));
    el.style.setProperty('--chrome-alpha', chromeA.toFixed(2));
    el.style.setProperty('--sidebar-alpha', sidebarA.toFixed(2));

    if (this.themePreset === 'custom') {
      const hex = this.customAccent;
      const [r, g, b] = hexToRgb(hex);
      el.style.setProperty('--accent', isDark ? hex : `color-mix(in srgb, ${hex} 78%, #000000)`);
      el.style.setProperty('--accent-2', `color-mix(in srgb, ${hex} 68%, #38bdf8)`);
      el.style.setProperty('--accent-hover', `color-mix(in srgb, ${hex} 85%, #ffffff)`);
      el.style.setProperty('--accent-deep', `color-mix(in srgb, ${hex} 72%, #000000)`);
      el.style.setProperty('--accent-btn-top', `color-mix(in srgb, ${hex} 88%, #000000)`);
      el.style.setProperty('--accent-btn-bottom', `color-mix(in srgb, ${hex} 68%, #000000)`);
      el.style.setProperty('--accent-soft', `rgba(${r}, ${g}, ${b}, ${isDark ? 0.17 : 0.11})`);
      el.style.setProperty('--orchid', isDark ? `color-mix(in srgb, ${hex} 78%, #ffffff)` : `color-mix(in srgb, ${hex} 72%, #000000)`);
      el.style.setProperty('--orchid-soft', `rgba(${r}, ${g}, ${b}, ${isDark ? 0.17 : 0.11})`);
      el.style.setProperty('--lavender', isDark ? `color-mix(in srgb, ${hex} 58%, #ffffff)` : `color-mix(in srgb, ${hex} 64%, #000000)`);
      el.style.setProperty('--glass-glow', `rgba(${r}, ${g}, ${b}, ${isDark ? 0.44 : 0.26})`);
      el.style.setProperty('--accent-rgb', `${r}, ${g}, ${b}`);
    } else {
      const preset = THEME_PRESETS.find((p) => p.id === this.themePreset) ?? THEME_PRESETS[0];
      const pal = isDark ? preset.dark : preset.light;
      const [r, g, b] = hexToRgb(pal.accent);
      el.style.setProperty('--accent', pal.accent);
      el.style.setProperty('--accent-2', pal.accent2);
      el.style.setProperty('--accent-hover', pal.orchid);
      el.style.setProperty('--accent-deep', pal.btnBottom);
      el.style.setProperty('--accent-btn-top', pal.btnTop);
      el.style.setProperty('--accent-btn-bottom', pal.btnBottom);
      el.style.setProperty('--accent-soft', pal.soft);
      el.style.setProperty('--orchid', pal.orchid);
      el.style.setProperty('--orchid-soft', pal.soft);
      el.style.setProperty('--lavender', pal.lavender);
      el.style.setProperty('--glass-glow', pal.glow);
      el.style.setProperty('--accent-rgb', `${r}, ${g}, ${b}`);
    }
  }

  toggleTheme(): void {
    this.theme = this.theme === 'dark' ? 'light' : 'dark';
    try {
      localStorage.setItem(THEME_KEY, this.theme);
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  setThemePreset(id: ThemePresetId): void {
    this.themePreset = id;
    try {
      localStorage.setItem(PRESET_KEY, id);
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  setCustomAccent(hex: string): void {
    if (!/^#[0-9a-fA-F]{6}$/.test(hex)) return;
    this.customAccent = hex.toLowerCase();
    this.themePreset = 'custom';
    try {
      localStorage.setItem(CUSTOM_ACCENT_KEY, this.customAccent);
      localStorage.setItem(PRESET_KEY, 'custom');
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  setBgOpacity(pct: number): void {
    const clamped = Math.max(35, Math.min(98, Math.round(pct)));
    this.bgOpacity = clamped;
    try {
      localStorage.setItem(BG_OPACITY_KEY, String(clamped));
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  toggleCornerGlow(): void {
    this.cornerGlow = !this.cornerGlow;
    writeBool(CORNER_GLOW_KEY, this.cornerGlow);
    this.applyTheme();
  }

  toggleGlassLite(): void {
    this.glassLite = !this.glassLite;
    writeBool(GLASS_LITE_KEY, this.glassLite);
    this.applyTheme();
  }

  toggleReduceMotion(): void {
    this.reduceMotion = !this.reduceMotion;
    writeBool(REDUCE_MOTION_KEY, this.reduceMotion);
    this.applyTheme();
  }

  toggleSidebar(): void {
    this.sidebarCollapsed = !this.sidebarCollapsed;
    writeBool(SIDEBAR_KEY, this.sidebarCollapsed);
  }

  setSidebarWidth(w: number): void {
    const clamped = Math.max(210, Math.min(340, Math.round(w)));
    this.sidebarWidth = clamped;
    try {
      localStorage.setItem(SIDEBAR_WIDTH_KEY, String(clamped));
    } catch {
      // ignore
    }
  }

  toggleConfig(): void {
    this.configCollapsed = !this.configCollapsed;
    writeBool(CONFIG_KEY, this.configCollapsed);
  }

  setTab(tab: TabId | string): void {
    this.activeTab = normalizeTab(tab);
  }

  openAgentDrawer(): void {
    this.agentDrawerOpen = true;
    this.notificationsOpen = false;
    this.themePopoverOpen = false;
  }

  closeAgentDrawer(): void {
    this.agentDrawerOpen = false;
  }

  toggleNotifications(): void {
    this.notificationsOpen = !this.notificationsOpen;
    if (this.notificationsOpen) this.themePopoverOpen = false;
  }

  toggleThemePopover(): void {
    this.themePopoverOpen = !this.themePopoverOpen;
    if (this.themePopoverOpen) this.notificationsOpen = false;
  }

  openLightbox(src: string): void {
    this.lightboxSrc = src;
  }

  closeLightbox(): void {
    this.lightboxSrc = null;
  }

  confirm(opts: Omit<ConfirmRequest, 'resolve'>): Promise<boolean> {
    this.confirmRequest?.resolve(false);
    return new Promise((resolve) => {
      this.confirmRequest = { ...opts, resolve };
    });
  }

  settleConfirm(ok: boolean): void {
    const req = this.confirmRequest;
    this.confirmRequest = null;
    req?.resolve(ok);
  }
}

export const ui = new UiStore();
