import type { AppInfo, EnvCheckResponse, PromptImageAttachment, RunMode, TabId } from '../types';
import type { BridgeState } from '../api';
import { isTauri } from '../api';
import { buildChatMcpPrompt, handoffToIde } from '../ideHandoff';

const THEME_ID_KEY = 'studio.lhThemeId.v1';
const CUSTOM_ACCENT_KEY = 'studio.lhCustomAccent.v1';
const CUSTOM_ACCENT_ENABLED_KEY = 'studio.lhCustomAccentEnabled.v1';
const SERIF_TITLES_KEY = 'studio.lhSerifTitles.v1';

export const CURATED_ACCENT_SWATCHES: { name: string; hex: string }[] = [
  { name: 'Amber', hex: '#f59e0b' },
  { name: 'Tangerine', hex: '#f97316' },
  { name: 'Rose', hex: '#f43f5e' },
  { name: 'Violet', hex: '#8b5cf6' },
  { name: 'Cobalt', hex: '#3b82f6' },
  { name: 'Cyan', hex: '#06b6d4' },
  { name: 'Emerald', hex: '#22c55e' },
  { name: 'Ivory', hex: '#eae4d3' },
];
const COMPACT_LIST_KEY = 'studio.lhCompactList.v1';
const SIDEBAR_KEY = 'studio.sidebarCollapsed.lg.v1';
const SIDEBAR_WIDTH_KEY = 'studio.sidebarWidth.lg.v1';
const AGENT_DOCKED_KEY = 'studio.agentDocked.v2';
const AI_MODE_KEY = 'studio.aiExecutionMode.v1';
const AGENT_WIDTH_KEY = 'studio.agentPaneWidth.v1';
const TERMINAL_HEIGHT_KEY = 'studio.terminalHeight.v1';
const REDUCE_MOTION_KEY = 'studio.reduceMotion.v1';

export type Theme = 'dark' | 'light';
export type AiExecutionMode = 'ide-mcp' | 'builtin';

function readAiMode(): AiExecutionMode {
  try {
    const raw = localStorage.getItem(AI_MODE_KEY);
    if (raw === 'builtin' || raw === 'ide-mcp') return raw;
  } catch {
    // ignore storage errors
  }
  return 'ide-mcp';
}

export type SettingsSectionId =
  | 'agent'
  | 'permissions'
  | 'extensions'
  | 'workspace'
  | 'appearance'
  | 'environment'
  | 'keyboard';

export interface LearnHarnessThemeColors {
  background: string;
  surface: string;
  border: string;
  text: string;
  textMuted: string;
  accent: string;
  bold: string;
  italic: string;
  code: string;
  error: string;
  success: string;
  warning: string;
}

export type ThemePresetId =
  | 'default'
  | 'catppuccin-latte'
  | 'catppuccin-frappe'
  | 'catppuccin-macchiato'
  | 'catppuccin-mocha'
  | 'rose-pine'
  | 'rose-pine-dawn'
  | 'gruvbox-dark'
  | 'ivory'
  | 'pastel'
  | 'nvchad-onedark'
  | 'tokyo-night'
  | 'tokyo-night-storm'
  | 'kanagawa-wave'
  | 'everforest-dark'
  | 'nord'
  | 'dracula'
  | 'github-dark'
  | 'vesper'
  | 'ayu-mirage'
  | 'monokai-pro'
  | 'gruvbox-light'
  | 'everforest-light'
  | 'github-light'
  | 'tokyo-night-day'
  | 'custom';

export interface ThemePreset {
  id: Exclude<ThemePresetId, 'custom'>;
  name: string;
  mode: Theme;
  tagline: string;
  swatch: string;
  swatch2: string;
  colors: LearnHarnessThemeColors;
}

/** Exact 11 built-in themes ported verbatim from LearnHarness (src/core/themes.ts). */
export const THEME_PRESETS: ThemePreset[] = [
  {
    id: 'default',
    name: 'Default',
    mode: 'dark',
    tagline: 'Obsidian #141414 · Graphite Monochrome',
    swatch: '#141414',
    swatch2: '#8d8d8d',
    colors: {
      background: '#141414',
      surface: '#1c1c1c',
      border: '#434343',
      text: '#e6e6e6',
      textMuted: '#8d8d8d',
      accent: '#8d8d8d',
      bold: '#e6e6e6',
      italic: '#e6e6e6',
      code: '#e6e6e6',
      error: '#ef4444',
      success: '#22c55e',
      warning: '#f59e0b',
    },
  },
  {
    id: 'catppuccin-latte',
    name: 'Catppuccin Latte',
    mode: 'light',
    tagline: 'Soft Porcelain · Mauve Accent',
    swatch: '#eff1f5',
    swatch2: '#8839ef',
    colors: {
      background: '#eff1f5',
      surface: '#e6e9ef',
      border: '#ccd0da',
      text: '#4c4f69',
      textMuted: '#6c6f85',
      accent: '#8839ef',
      bold: '#7287fd',
      italic: '#ea76cb',
      code: '#fe640b',
      error: '#d20f39',
      success: '#40a02b',
      warning: '#df8e1d',
    },
  },
  {
    id: 'catppuccin-frappe',
    name: 'Catppuccin Frappé',
    mode: 'dark',
    tagline: 'Muted Slate · Soft Mauve',
    swatch: '#303446',
    swatch2: '#ca9ee6',
    colors: {
      background: '#303446',
      surface: '#414559',
      border: '#51576d',
      text: '#c6d0f5',
      textMuted: '#a5adce',
      accent: '#ca9ee6',
      bold: '#eebebe',
      italic: '#f4b8e4',
      code: '#ef9f76',
      error: '#e78284',
      success: '#a6d189',
      warning: '#e5c890',
    },
  },
  {
    id: 'catppuccin-macchiato',
    name: 'Catppuccin Macchiato',
    mode: 'dark',
    tagline: 'Deep Indigo · Lavender',
    swatch: '#24273a',
    swatch2: '#c6a0f6',
    colors: {
      background: '#24273a',
      surface: '#363a4f',
      border: '#494d64',
      text: '#cad3f5',
      textMuted: '#a5adcb',
      accent: '#c6a0f6',
      bold: '#b7bdf8',
      italic: '#f5bde6',
      code: '#f5a97f',
      error: '#ed8796',
      success: '#a6da95',
      warning: '#eed49f',
    },
  },
  {
    id: 'catppuccin-mocha',
    name: 'Catppuccin Mocha',
    mode: 'dark',
    tagline: 'Rich Mocha · Mauve',
    swatch: '#1e1e2e',
    swatch2: '#cba6f7',
    colors: {
      background: '#1e1e2e',
      surface: '#313244',
      border: '#45475a',
      text: '#cdd6f4',
      textMuted: '#a6adc8',
      accent: '#cba6f7',
      bold: '#b4befe',
      italic: '#f5c2e7',
      code: '#fab387',
      error: '#f38ba8',
      success: '#a6e3a1',
      warning: '#f9e2af',
    },
  },
  {
    id: 'rose-pine',
    name: 'Rosé Pine',
    mode: 'dark',
    tagline: 'Midnight Ink · Iris & Rose',
    swatch: '#191724',
    swatch2: '#c4a7e7',
    colors: {
      background: '#191724',
      surface: '#1f1d2e',
      border: '#403d52',
      text: '#e0def4',
      textMuted: '#908caa',
      accent: '#c4a7e7',
      bold: '#c4a7e7',
      italic: '#ebbcba',
      code: '#f6c177',
      error: '#eb6f92',
      success: '#9ccfd8',
      warning: '#f6c177',
    },
  },
  {
    id: 'rose-pine-dawn',
    name: 'Rosé Pine Dawn',
    mode: 'light',
    tagline: 'Warm Parchment · Soft Iris',
    swatch: '#faf4ed',
    swatch2: '#907aa9',
    colors: {
      background: '#faf4ed',
      surface: '#fffaf3',
      border: '#dfdad9',
      text: '#575279',
      textMuted: '#797593',
      accent: '#907aa9',
      bold: '#907aa9',
      italic: '#d7827e',
      code: '#ea9d34',
      error: '#b4637a',
      success: '#56949f',
      warning: '#ea9d34',
    },
  },
  {
    id: 'gruvbox-dark',
    name: 'Gruvbox Dark',
    mode: 'dark',
    tagline: 'Retro Charcoal · Warm Orange',
    swatch: '#282828',
    swatch2: '#fe8019',
    colors: {
      background: '#282828',
      surface: '#32302f',
      border: '#504945',
      text: '#ebdbb2',
      textMuted: '#a89984',
      accent: '#fe8019',
      bold: '#83a598',
      italic: '#d3869b',
      code: '#8ec07c',
      error: '#fb4934',
      success: '#b8bb26',
      warning: '#fabd2f',
    },
  },
  {
    id: 'ivory',
    name: 'Ivory',
    mode: 'light',
    tagline: 'Editorial Paper · Terracotta',
    swatch: '#faf9f5',
    swatch2: '#d97757',
    colors: {
      background: '#faf9f5',
      surface: '#f0eee6',
      border: '#e0ddd2',
      text: '#3d3d3a',
      textMuted: '#83827d',
      accent: '#d97757',
      bold: '#3266c9',
      italic: '#3f8f6b',
      code: '#c4613f',
      error: '#c43d3d',
      success: '#3f8f6b',
      warning: '#b8822a',
    },
  },
  {
    id: 'pastel',
    name: 'Pastel',
    mode: 'light',
    tagline: 'Warm Stone · Sage Green',
    swatch: '#f2f0e8',
    swatch2: '#4f8a46',
    colors: {
      background: '#f2f0e8',
      surface: '#e8e6dc',
      border: '#d6d3c6',
      text: '#4a4842',
      textMuted: '#8f8b80',
      accent: '#4f8a46',
      bold: '#4f8a46',
      italic: '#8a5cb5',
      code: '#b8623b',
      error: '#c0533f',
      success: '#4f8a46',
      warning: '#b8862c',
    },
  },
  {
    id: 'nvchad-onedark',
    name: 'NvChad Onedark',
    mode: 'dark',
    tagline: 'OneDark Base46 · Sky Blue',
    swatch: '#1e222a',
    swatch2: '#61afef',
    colors: {
      background: '#1e222a',
      surface: '#282c34',
      border: '#42464e',
      text: '#abb2bf',
      textMuted: '#565c64',
      accent: '#61afef',
      bold: '#c882e7',
      italic: '#a3b8ef',
      code: '#e7c787',
      error: '#e06c75',
      success: '#98c379',
      warning: '#e7c787',
    },
  },
  {
    id: 'tokyo-night',
    name: 'Tokyo Night',
    mode: 'dark',
    tagline: 'Midnight Neon · Cobalt Blue',
    swatch: '#1a1b26',
    swatch2: '#7aa2f7',
    colors: {
      background: '#1a1b26',
      surface: '#24283b',
      border: '#3b4261',
      text: '#c0caf5',
      textMuted: '#787c99',
      accent: '#7aa2f7',
      bold: '#bb9af7',
      italic: '#c0caf5',
      code: '#ff9e64',
      error: '#f7768e',
      success: '#9ece6a',
      warning: '#e0af68',
    },
  },
  {
    id: 'tokyo-night-storm',
    name: 'Tokyo Night Storm',
    mode: 'dark',
    tagline: 'Storm Indigo · Electric Cyan',
    swatch: '#24283b',
    swatch2: '#7dcfff',
    colors: {
      background: '#24283b',
      surface: '#292e42',
      border: '#414868',
      text: '#c0caf5',
      textMuted: '#7982a9',
      accent: '#7dcfff',
      bold: '#bb9af7',
      italic: '#7aa2f7',
      code: '#ff9e64',
      error: '#f7768e',
      success: '#9ece6a',
      warning: '#e0af68',
    },
  },
  {
    id: 'kanagawa-wave',
    name: 'Kanagawa Wave',
    mode: 'dark',
    tagline: 'Sumi Ink · Crystal Blue',
    swatch: '#1f1f28',
    swatch2: '#7e9cd8',
    colors: {
      background: '#1f1f28',
      surface: '#2a2a37',
      border: '#363646',
      text: '#dcd7ba',
      textMuted: '#727169',
      accent: '#7e9cd8',
      bold: '#957fb8',
      italic: '#d27e99',
      code: '#ffa066',
      error: '#e46876',
      success: '#98bb6c',
      warning: '#e6c384',
    },
  },
  {
    id: 'everforest-dark',
    name: 'Everforest Dark',
    mode: 'dark',
    tagline: 'Forest Charcoal · Sage Olive',
    swatch: '#2d353b',
    swatch2: '#a7c080',
    colors: {
      background: '#2d353b',
      surface: '#343f44',
      border: '#475258',
      text: '#d3c6aa',
      textMuted: '#859289',
      accent: '#a7c080',
      bold: '#7fbbb3',
      italic: '#d699b6',
      code: '#e69875',
      error: '#e67e80',
      success: '#a7c080',
      warning: '#dbbc7f',
    },
  },
  {
    id: 'nord',
    name: 'Nord',
    mode: 'dark',
    tagline: 'Polar Night · Frost Cyan',
    swatch: '#2e3440',
    swatch2: '#88c0d0',
    colors: {
      background: '#2e3440',
      surface: '#3b4252',
      border: '#4c566a',
      text: '#eceff4',
      textMuted: '#9aa5b8',
      accent: '#88c0d0',
      bold: '#81a1c1',
      italic: '#b48ead',
      code: '#d08770',
      error: '#bf616a',
      success: '#a3be8c',
      warning: '#ebcb8b',
    },
  },
  {
    id: 'dracula',
    name: 'Dracula',
    mode: 'dark',
    tagline: 'Night Vampire · Electric Purple',
    swatch: '#282a36',
    swatch2: '#bd93f9',
    colors: {
      background: '#282a36',
      surface: '#343746',
      border: '#44475a',
      text: '#f8f8f2',
      textMuted: '#8f9bc0',
      accent: '#bd93f9',
      bold: '#ff79c6',
      italic: '#8be9fd',
      code: '#ffb86c',
      error: '#ff5555',
      success: '#50fa7b',
      warning: '#f1fa8c',
    },
  },
  {
    id: 'github-dark',
    name: 'GitHub Dark',
    mode: 'dark',
    tagline: 'Obsidian Slate · GitHub Blue',
    swatch: '#0d1117',
    swatch2: '#58a6ff',
    colors: {
      background: '#0d1117',
      surface: '#161b22',
      border: '#30363d',
      text: '#e6edf3',
      textMuted: '#8b949e',
      accent: '#58a6ff',
      bold: '#d2a8ff',
      italic: '#79c0ff',
      code: '#ffa657',
      error: '#f85149',
      success: '#3fb950',
      warning: '#d29922',
    },
  },
  {
    id: 'vesper',
    name: 'Vesper',
    mode: 'dark',
    tagline: 'Pure Noir · Warm Peppermint',
    swatch: '#101010',
    swatch2: '#ffc799',
    colors: {
      background: '#101010',
      surface: '#181818',
      border: '#2e2e2e',
      text: '#ececec',
      textMuted: '#8b8b8b',
      accent: '#ffc799',
      bold: '#99ffe4',
      italic: '#ffc799',
      code: '#ffc799',
      error: '#ff8080',
      success: '#99ffe4',
      warning: '#ffc799',
    },
  },
  {
    id: 'ayu-mirage',
    name: 'Ayu Mirage',
    mode: 'dark',
    tagline: 'Deep Twilight · Warm Amber',
    swatch: '#1f2430',
    swatch2: '#ffcc66',
    colors: {
      background: '#1f2430',
      surface: '#242b38',
      border: '#384152',
      text: '#cccac2',
      textMuted: '#707a8c',
      accent: '#ffcc66',
      bold: '#73d0ff',
      italic: '#dfbfff',
      code: '#ffad66',
      error: '#f28779',
      success: '#bae67e',
      warning: '#ffd173',
    },
  },
  {
    id: 'monokai-pro',
    name: 'Monokai Pro',
    mode: 'dark',
    tagline: 'Warm Graphite · Vibrant Gold',
    swatch: '#2d2a2e',
    swatch2: '#ffd866',
    colors: {
      background: '#2d2a2e',
      surface: '#373339',
      border: '#4f4a52',
      text: '#fcfcfa',
      textMuted: '#939293',
      accent: '#ffd866',
      bold: '#ff6188',
      italic: '#ab9df2',
      code: '#fc9867',
      error: '#ff6188',
      success: '#a9dc76',
      warning: '#ffd866',
    },
  },
  {
    id: 'gruvbox-light',
    name: 'Gruvbox Light',
    mode: 'light',
    tagline: 'Vintage Parchment · Burnt Rust',
    swatch: '#fbf1c7',
    swatch2: '#af3a03',
    colors: {
      background: '#fbf1c7',
      surface: '#f2e5bc',
      border: '#d5c4a1',
      text: '#3c3836',
      textMuted: '#7c6f64',
      accent: '#af3a03',
      bold: '#076678',
      italic: '#8f3f71',
      code: '#b57614',
      error: '#9d0006',
      success: '#79740e',
      warning: '#b57614',
    },
  },
  {
    id: 'everforest-light',
    name: 'Everforest Light',
    mode: 'light',
    tagline: 'Warm Cream · Botanical Green',
    swatch: '#fdf6e3',
    swatch2: '#8da101',
    colors: {
      background: '#fdf6e3',
      surface: '#f4f0d9',
      border: '#dfd9c2',
      text: '#5c6a72',
      textMuted: '#829181',
      accent: '#8da101',
      bold: '#3a94c5',
      italic: '#df69ba',
      code: '#f57d26',
      error: '#f85552',
      success: '#35a77c',
      warning: '#dfa000',
    },
  },
  {
    id: 'github-light',
    name: 'GitHub Light',
    mode: 'light',
    tagline: 'Crisp Paper · Primer Blue',
    swatch: '#ffffff',
    swatch2: '#0969da',
    colors: {
      background: '#ffffff',
      surface: '#f6f8fa',
      border: '#d0d7de',
      text: '#1f2328',
      textMuted: '#656d76',
      accent: '#0969da',
      bold: '#8250df',
      italic: '#0550ae',
      code: '#bc4c00',
      error: '#cf222e',
      success: '#1a7f37',
      warning: '#9a6700',
    },
  },
  {
    id: 'tokyo-night-day',
    name: 'Tokyo Night Day',
    mode: 'light',
    tagline: 'Cool Mist · Azure Ink',
    swatch: '#e1e2e7',
    swatch2: '#2e7de9',
    colors: {
      background: '#e1e2e7',
      surface: '#d5d6db',
      border: '#b8bcc8',
      text: '#343b58',
      textMuted: '#6172b0',
      accent: '#2e7de9',
      bold: '#9854f1',
      italic: '#007197',
      code: '#b15c00',
      error: '#f52a65',
      success: '#587539',
      warning: '#8c6c3e',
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

export function readBool(key: string, fallback: boolean): boolean {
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

function readPreset(): ThemePresetId {
  try {
    const v = localStorage.getItem(THEME_ID_KEY);
    if (v && v !== 'custom' && THEME_PRESETS.some((p) => p.id === v)) return v as ThemePresetId;
  } catch {
    // ignore
  }
  return 'default';
}

function readCustomAccent(): string {
  try {
    const v = localStorage.getItem(CUSTOM_ACCENT_KEY);
    if (v && /^#[0-9a-fA-F]{6}$/.test(v)) return v.toLowerCase();
  } catch {
    // ignore
  }
  return '#f59e0b';
}

function readCustomAccentEnabled(): boolean {
  try {
    if (localStorage.getItem(CUSTOM_ACCENT_ENABLED_KEY) === '1') return true;
    return localStorage.getItem(THEME_ID_KEY) === 'custom';
  } catch {
    return false;
  }
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace('#', '');
  let full = '8d8d8d';
  if (clean.length === 3) {
    full = clean
      .split('')
      .map((c) => c + c)
      .join('');
  } else if (clean.length === 6) {
    full = clean;
  }
  const n = Number.parseInt(full, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function contrastInk(hex: string): string {
  const [r, g, b] = hexToRgb(hex);
  const toLinear = (v: number): number => {
    const srgb = v / 255;
    if (srgb <= 0.03928) return srgb / 12.92;
    return ((srgb + 0.055) / 1.055) ** 2.4;
  };
  const lum = 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
  return lum > 0.42 ? '#111111' : '#ffffff';
}

function normalizeHex(raw: string): string | null {
  const trimmed = raw.trim();
  const withHash = trimmed.startsWith('#') ? trimmed : `#${trimmed}`;
  if (!/^#[0-9a-fA-F]{6}$/.test(withHash)) return null;
  return withHash.toLowerCase();
}

/** Exact LearnHarness channel shift helper (src/core/themes.ts shiftHex). */
function shiftHex(hex: string, delta: number): string {
  const [r, g, b] = hexToRgb(hex);
  const clamp = (v: number) => Math.min(255, Math.max(0, v + delta)).toString(16).padStart(2, '0');
  return `#${clamp(r)}${clamp(g)}${clamp(b)}`;
}

export function normalizeTab(tab: string | undefined | null): TabId {
  if (
    tab === 'live' ||
    tab === 'bugfix' ||
    tab === 'code' ||
    tab === 'vdi' ||
    tab === 'tlgp' ||
    tab === 'inputs' ||
    tab === 'bizflow'
  ) {
    return tab;
  }
  return 'bugfix';
}

export interface AgentChatDispatch {
  prompt: string;
  contextLabel?: string;
  sourceTab?: TabId;
  mode?: RunMode;
  images?: PromptImageAttachment[];
  autoSend?: boolean;
  newChat?: boolean;
  directChat?: boolean;
  seq: number;
}

class UiStore {
  activeTab = $state<TabId>('bugfix');
  previousTab = $state<TabId | null>(null);
  themePreset = $state<ThemePresetId>(readPreset());
  theme = $state<Theme>(
    (THEME_PRESETS.find((p) => p.id === readPreset())?.mode ?? 'dark') as Theme,
  );
  customAccent = $state<string>(readCustomAccent());
  customAccentEnabled = $state<boolean>(readCustomAccentEnabled());
  /** LearnHarness Appearance switches */
  serifTitles = $state<boolean>(readBool(SERIF_TITLES_KEY, false));
  compactList = $state<boolean>(readBool(COMPACT_LIST_KEY, false));

  /** Collapsible LearnHarness flush sidebar (default 272px, collapses cleanly to 0). */
  sidebarCollapsed = $state(readBool(SIDEBAR_KEY, false));
  sidebarWidth = $state(readNum(SIDEBAR_WIDTH_KEY, 272, 220, 340));
  reduceMotion = $state(readBool(REDUCE_MOTION_KEY, false));

  paletteOpen = $state(false);
  settingsOpen = $state(false);
  settingsSection = $state<SettingsSectionId>('agent');
  agentDraftPrompt = $state('');
  agentChatDispatch = $state<AgentChatDispatch | null>(null);
  notificationsOpen = $state(false);
  themePopoverOpen = $state(false);
  agentDrawerOpen = $state(false);
  /** Default false: slide-over Run Drawer so Kounter's main workspace stays 100% full-width. */
  agentDocked = $state<boolean>(readBool(AGENT_DOCKED_KEY, false));
  /** Where AI tasks execute: 'ide-mcp' hands off to Antigravity/Cursor IDE via MCP; 'builtin' runs inside Kounter. */
  aiMode = $state<AiExecutionMode>(readAiMode());
  agentPaneWidth = $state<number>(readNum(AGENT_WIDTH_KEY, 540, 380, 960));
  terminalOpen = $state<boolean>(false);
  terminalHeight = $state<number>(readNum(TERMINAL_HEIGHT_KEY, 240, 140, 560));
  /** Cross-tab deep-link request to open a repo file (and optional line) in the embedded Code tab. */
  pendingCodeFile = $state<{ relPath: string; line?: number; seq: number } | null>(null);
  lightboxSrc = $state<string | null>(null);
  confirmRequest = $state<ConfirmRequest | null>(null);

  bridge = $state<BridgeState>('connecting');
  appInfo = $state<AppInfo>({});
  envCheck = $state<EnvCheckResponse | null>(null);
  /** Provider id of the AI agent CLI currently wired (agy / claude / codex / gemini / custom). */
  activeAgentProvider = $state<string>('');
  featureFilter = $state('');

  refreshTick = $state(0);
  gitTick = $state(0);
  lastGitRepo = $state('');
  lastGitAt = $state('');
  lastAgyDone = $state<LastAgyDone | null>(null);
  pendingAction = $state<'vdi-pack' | 'tlgp-annotator' | null>(null);
  gdocsAuthUrl = $state('');
  liveInitialScreenId = $state<string | null>(null);

  /** Default local dev-server origin for the detected stack (used only as a hint when none is detected). */
  get devServerHint(): string {
    switch (this.envCheck?.stackProfile?.id) {
      case 'angular':
        return 'http://localhost:4200';
      case 'vue':
      case 'svelte':
        return 'http://localhost:5173';
      case 'nextjs':
      case 'nuxt':
      case 'react':
      case 'node':
        return 'http://localhost:3000';
      default:
        return 'http://localhost:3000';
    }
  }

  /** Human-facing name of the active AI agent, used in UI labels instead of a hardcoded brand. */
  get agentLabel(): string {
    switch (this.activeAgentProvider) {
      case 'agy':
        return 'Antigravity';
      case 'claude':
        return 'Claude';
      case 'codex':
        return 'Codex';
      case 'gemini':
        return 'Gemini';
      default:
        return 'AI';
    }
  }

  effectiveAccent(): string {
    if (this.customAccentEnabled && normalizeHex(this.customAccent)) {
      return this.customAccent;
    }
    return this.activePreset().colors.accent;
  }

  activePreset(): ThemePreset {
    return THEME_PRESETS.find((p) => p.id === this.themePreset) ?? THEME_PRESETS[0];
  }

  applyTheme(): void {
    const el = document.documentElement;
    const preset = this.activePreset();
    const isDark = preset.mode === 'dark';
    this.theme = isDark ? 'dark' : 'light';

    const c = preset.colors;
    const usingCustomAccent = this.customAccentEnabled && normalizeHex(this.customAccent) !== null;
    const accentHex = usingCustomAccent ? this.customAccent : c.accent;
    const primaryBg = usingCustomAccent ? accentHex : c.text;
    const primaryFg = usingCustomAccent ? contrastInk(accentHex) : c.background;
    const strongAccent = usingCustomAccent ? accentHex : c.bold;
    const hoverSurface = shiftHex(c.surface, isDark ? 14 : -14);
    const activeSurface = shiftHex(c.surface, isDark ? 24 : -24);
    const borderStrong = shiftHex(c.border, isDark ? 24 : -24);
    const [ar, ag, ab] = hexToRgb(accentHex);

    el.classList.toggle('dark', isDark);
    el.classList.toggle('light', !isDark);
    el.classList.toggle('is-tauri', isTauri);
    el.classList.toggle('reduce-motion', this.reduceMotion);
    el.classList.toggle('lh-serif-titles', this.serifTitles);
    el.classList.toggle('lh-compact-list', this.compactList);
    el.dataset.preset = this.themePreset;

    // Exact LearnHarness flat monochrome & themed surfaces
    el.style.setProperty('--bg', c.background);
    el.style.setProperty('--bg-solid', c.background);
    el.style.setProperty('--bg-canvas', c.background);
    el.style.setProperty('--chrome', c.background);
    el.style.setProperty('--sidebar', c.background);
    el.style.setProperty('--surface', c.surface);
    el.style.setProperty('--surface-2', hoverSurface);
    el.style.setProperty('--surface-3', activeSurface);
    el.style.setProperty('--line', c.border);
    el.style.setProperty('--line-strong', borderStrong);
    el.style.setProperty('--clay-border', c.border);

    el.style.setProperty('--fg', c.text);
    el.style.setProperty('--fg-strong', c.text);
    el.style.setProperty('--fg-muted', c.textMuted);
    el.style.setProperty('--fg-subtle', c.textMuted);

    // Primary interactive fill tokens (track custom accent when enabled, crisp monochrome otherwise)
    el.style.setProperty('--primary-bg', primaryBg);
    el.style.setProperty('--primary-fg', primaryFg);

    // Accent & syntax emphasis tokens
    el.style.setProperty('--accent', accentHex);
    el.style.setProperty('--accent-2', strongAccent);
    el.style.setProperty('--accent-hover', shiftHex(accentHex, isDark ? 16 : -16));
    el.style.setProperty('--accent-deep', shiftHex(accentHex, isDark ? -18 : -24));
    el.style.setProperty('--accent-soft', `rgba(${ar}, ${ag}, ${ab}, ${isDark ? 0.16 : 0.12})`);
    el.style.setProperty('--accent-rgb', `${ar}, ${ag}, ${ab}`);

    // Legacy Kounter color aliases cleanly bound to LearnHarness palette
    el.style.setProperty('--orchid', accentHex);
    el.style.setProperty('--orchid-soft', `rgba(${ar}, ${ag}, ${ab}, ${isDark ? 0.16 : 0.12})`);
    el.style.setProperty('--lavender', strongAccent);
    el.style.setProperty('--indigo', strongAccent);
    el.style.setProperty('--indigo-soft', `color-mix(in srgb, ${strongAccent} 14%, transparent)`);
    el.style.setProperty('--fuchsia', c.italic);
    el.style.setProperty('--fuchsia-soft', `color-mix(in srgb, ${c.italic} 14%, transparent)`);

    // Semantic status inks (LearnHarness exact)
    el.style.setProperty('--success', c.success);
    el.style.setProperty('--success-soft', `color-mix(in srgb, ${c.success} 14%, transparent)`);
    el.style.setProperty('--warning', c.warning);
    el.style.setProperty('--warning-soft', `color-mix(in srgb, ${c.warning} 14%, transparent)`);
    el.style.setProperty('--danger', c.error);
    el.style.setProperty('--danger-soft', `color-mix(in srgb, ${c.error} 14%, transparent)`);
    el.style.setProperty('--info', strongAccent);
    el.style.setProperty('--info-soft', `color-mix(in srgb, ${strongAccent} 14%, transparent)`);

    el.style.setProperty('--lh-ink-strong', strongAccent);
    el.style.setProperty('--lh-ink-italic', c.italic);
    el.style.setProperty('--lh-ink-code', c.code);
    el.style.setProperty('--scrollbar', c.border);
    el.style.setProperty('--overlay', isDark ? 'rgba(0, 0, 0, 0.62)' : 'rgba(15, 23, 42, 0.36)');
    el.style.colorScheme = isDark ? 'dark' : 'light';
  }

  toggleTheme(): void {
    // Flip cleanly between Default (dark) and Ivory (light) — LearnHarness's signature dark/light pair
    const nextId: ThemePresetId = this.theme === 'dark' ? 'ivory' : 'default';
    this.setThemePreset(nextId);
  }

  setThemePreset(id: ThemePresetId): void {
    if (id === 'custom') {
      this.customAccentEnabled = true;
      writeBool(CUSTOM_ACCENT_ENABLED_KEY, true);
      this.applyTheme();
      return;
    }
    this.themePreset = id;
    const preset = THEME_PRESETS.find((p) => p.id === id);
    if (preset) this.theme = preset.mode;
    this.customAccentEnabled = false;
    try {
      localStorage.setItem(THEME_ID_KEY, id);
      localStorage.setItem(CUSTOM_ACCENT_ENABLED_KEY, '0');
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  setCustomAccent(hex: string): void {
    const normalized = normalizeHex(hex);
    if (!normalized) return;
    this.customAccent = normalized;
    this.customAccentEnabled = true;
    try {
      localStorage.setItem(CUSTOM_ACCENT_KEY, normalized);
      localStorage.setItem(CUSTOM_ACCENT_ENABLED_KEY, '1');
    } catch {
      // ignore
    }
    this.applyTheme();
  }

  clearCustomAccent(): void {
    this.customAccentEnabled = false;
    writeBool(CUSTOM_ACCENT_ENABLED_KEY, false);
    this.applyTheme();
  }

  toggleSerifTitles(): void {
    this.serifTitles = !this.serifTitles;
    writeBool(SERIF_TITLES_KEY, this.serifTitles);
    this.applyTheme();
  }

  toggleCompactList(): void {
    this.compactList = !this.compactList;
    writeBool(COMPACT_LIST_KEY, this.compactList);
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

  setSidebarWidth(w: number, persist = true): void {
    const clamped = Math.max(220, Math.min(340, Math.round(w)));
    this.sidebarWidth = clamped;
    if (!persist) return;
    try {
      localStorage.setItem(SIDEBAR_WIDTH_KEY, String(clamped));
    } catch {
      // ignore
    }
  }

  openSettings(section: SettingsSectionId = 'agent'): void {
    this.settingsSection = section;
    this.settingsOpen = true;
    this.notificationsOpen = false;
    this.themePopoverOpen = false;
  }

  setTab(tab: TabId | string): void {
    const next = normalizeTab(tab);
    if (next === 'code' && this.activeTab !== 'code') {
      this.previousTab = this.activeTab;
    } else if (next !== 'code') {
      this.previousTab = null;
    }
    this.activeTab = next;
  }

  openAgentDrawer(): void {
    this.agentDrawerOpen = true;
    this.notificationsOpen = false;
    this.themePopoverOpen = false;
  }

  setAiMode(mode: AiExecutionMode): void {
    this.aiMode = mode;
    try {
      localStorage.setItem(AI_MODE_KEY, mode);
    } catch {
      // ignore
    }
    if (mode === 'ide-mcp') {
      this.agentDrawerOpen = false;
    }
  }

  toggleAiMode(): void {
    this.setAiMode(this.aiMode === 'ide-mcp' ? 'builtin' : 'ide-mcp');
  }

  sendToAgentChat(req: Omit<AgentChatDispatch, 'seq'>): void {
    if (this.aiMode === 'ide-mcp') {
      const prompt = buildChatMcpPrompt(null, req.prompt, req.contextLabel);
      void handoffToIde(prompt, req.contextLabel || 'Hỏi AI');
      return;
    }
    this.agentChatDispatch = {
      ...req,
      seq: (this.agentChatDispatch?.seq ?? 0) + 1,
    };
    this.openAgentDrawer();
  }

  closeAgentDrawer(): void {
    this.agentDrawerOpen = false;
  }

  toggleAgentDocked(): void {
    this.agentDocked = !this.agentDocked;
    writeBool(AGENT_DOCKED_KEY, this.agentDocked);
  }

  setAgentPaneWidth(w: number, persist = true): void {
    const clamped = Math.max(380, Math.min(960, Math.round(w)));
    this.agentPaneWidth = clamped;
    if (!persist) return;
    try {
      localStorage.setItem(AGENT_WIDTH_KEY, String(clamped));
    } catch {
      // ignore
    }
  }

  toggleTerminal(): void {
    this.terminalOpen = !this.terminalOpen;
  }

  setTerminalHeight(h: number, persist = true): void {
    const clamped = Math.max(140, Math.min(560, Math.round(h)));
    this.terminalHeight = clamped;
    if (!persist) return;
    try {
      localStorage.setItem(TERMINAL_HEIGHT_KEY, String(clamped));
    } catch {
      // ignore
    }
  }

  openCodeFile(relPath: string, line?: number): void {
    const clean = relPath.trim().replace(/^\/+/, '');
    if (!clean) return;
    if (this.activeTab !== 'code') {
      this.previousTab = this.activeTab;
    }
    this.pendingCodeFile = {
      relPath: clean,
      line,
      seq: (this.pendingCodeFile?.seq ?? 0) + 1,
    };
    this.activeTab = 'code';
  }

  returnFromCodeViewer(): void {
    const target = this.previousTab && this.previousTab !== 'code' ? this.previousTab : 'bugfix';
    this.previousTab = null;
    this.activeTab = target;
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
