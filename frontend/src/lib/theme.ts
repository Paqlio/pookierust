import type { DashboardPreferences, Palette, ThemeRecord } from './types';

export const DEFAULT_DARK: Required<Palette> = {
  primary: '#EE266F', primaryContent: '#101119',
  secondary: '#7C3AED', secondaryContent: '#FFFFFF',
  accent: '#38BDF8', accentContent: '#08111A',
  neutral: '#2A2D37', neutralContent: '#F2F3F5',
  background: '#101119', surface: '#1B1D24', surfaceSecondary: '#242733',
  border: '#343741', textPrimary: '#F2F3F5', textSecondary: '#A1A7B3',
  success: '#22C55E', warning: '#F59E0B', error: '#EF4444', info: '#3B82F6',
  base100: '#101119', base200: '#1B1D24', base300: '#242733', baseContent: '#F2F3F5',
};

export const DEFAULT_LIGHT: Required<Palette> = {
  primary: '#E11D62', primaryContent: '#FFFFFF',
  secondary: '#7C3AED', secondaryContent: '#FFFFFF',
  accent: '#0EA5E9', accentContent: '#FFFFFF',
  neutral: '#E5E7EB', neutralContent: '#161821',
  background: '#F7F7FA', surface: '#FFFFFF', surfaceSecondary: '#EFF0F5',
  border: '#D9DCE5', textPrimary: '#161821', textSecondary: '#5B6070',
  success: '#16A34A', warning: '#D97706', error: '#DC2626', info: '#2563EB',
  base100: '#F7F7FA', base200: '#FFFFFF', base300: '#EFF0F5', baseContent: '#161821',
};

export const DEFAULT_PREFERENCES: DashboardPreferences = {
  themeMode: 'system',
  activeThemeId: 'pookie-pink',
  light: {},
  dark: {},
  fontFamily: 'Plus Jakarta Sans',
  monoFont: 'JetBrains Mono',
  fontScale: 1,
  headingScale: 1,
  navWeight: 500,
  sidebarWidth: 248,
  sidebarCollapsed: false,
  sidebarCompact: false,
  cardRadius: 12,
  buttonRadius: 8,
  inputRadius: 8,
  shadowIntensity: 1,
  borders: true,
  borderStyle: 'solid',
  density: 'default',
  iconScale: 1,
  animations: 'full',
  chartAnimations: true,
  dashboardLayout: 'default',
  dashboardWidgets: [],
  sidebarFavorites: [],
  sidebarRecent: [],
  sidebarOrder: [],
  sidebarSections: {},
  tablePreferences: {},
  notificationPreferences: {},
  revision: 0,
  updatedAt: 0,
  schemaVersion: 2,
};

export function mergePreferences(input: Partial<DashboardPreferences> | null | undefined): DashboardPreferences {
  const prefs = { ...DEFAULT_PREFERENCES, ...(input || {}) } as DashboardPreferences;
  prefs.light = { ...(prefs.light || {}) };
  prefs.dark = { ...(prefs.dark || {}) };
  prefs.dashboardWidgets = Array.isArray(prefs.dashboardWidgets) ? prefs.dashboardWidgets : [];
  prefs.sidebarFavorites = Array.isArray(prefs.sidebarFavorites) ? prefs.sidebarFavorites : [];
  prefs.sidebarRecent = Array.isArray(prefs.sidebarRecent) ? prefs.sidebarRecent : [];
  prefs.sidebarOrder = Array.isArray(prefs.sidebarOrder) ? prefs.sidebarOrder : [];
  prefs.sidebarSections = prefs.sidebarSections && typeof prefs.sidebarSections === 'object' ? prefs.sidebarSections : {};
  prefs.tablePreferences = prefs.tablePreferences && typeof prefs.tablePreferences === 'object' ? prefs.tablePreferences : {};
  prefs.notificationPreferences = prefs.notificationPreferences && typeof prefs.notificationPreferences === 'object' ? prefs.notificationPreferences : {};
  return prefs;
}

export function normalizeHex(input: string, fallback = '#EE266F'): string {
  const value = String(input || '').trim();
  if (/^#[0-9a-fA-F]{6}$/.test(value)) return value.toUpperCase();
  if (/^#[0-9a-fA-F]{3}$/.test(value)) {
    return ('#' + value.slice(1).split('').map(ch => ch + ch).join('')).toUpperCase();
  }
  return fallback.toUpperCase();
}

export function hexToRgb(hex: string): [number, number, number] {
  const value = normalizeHex(hex).slice(1);
  return [parseInt(value.slice(0, 2), 16), parseInt(value.slice(2, 4), 16), parseInt(value.slice(4, 6), 16)];
}

function srgbToLinear(channel: number): number {
  const c = channel / 255;
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

export function hexToOklch(hex: string): [number, number, number] {
  const [r, g, b] = hexToRgb(hex).map(srgbToLinear) as [number, number, number];
  const l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
  const m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
  const s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;
  const l_ = Math.cbrt(l), m_ = Math.cbrt(m), s_ = Math.cbrt(s);
  const L = 0.2104542553 * l_ + 0.793617785 * m_ - 0.0040720468 * s_;
  const a = 1.9779984951 * l_ - 2.428592205 * m_ + 0.4505937099 * s_;
  const b_ = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.808675766 * s_;
  let h = Math.atan2(b_, a) * (180 / Math.PI);
  if (h < 0) h += 360;
  const c = Math.sqrt(a * a + b_ * b_);
  return [L, c, h];
}

export function oklchVariable(hex: string): string {
  const [l, c, h] = hexToOklch(hex);
  return `${(l * 100).toFixed(2)}% ${c.toFixed(4)} ${h.toFixed(2)}`;
}

export function relativeLuminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map(srgbToLinear);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrastRatio(a: string, b: string): number {
  const l1 = relativeLuminance(a), l2 = relativeLuminance(b);
  const max = Math.max(l1, l2), min = Math.min(l1, l2);
  return (max + 0.05) / (min + 0.05);
}

export function pickContentColor(background: string, light = '#FFFFFF', dark = '#101119'): string {
  return contrastRatio(background, light) >= contrastRatio(background, dark) ? light : dark;
}

export function resolvePalette(prefs: DashboardPreferences, mode: 'light' | 'dark'): Required<Palette> {
  const defaults = mode === 'dark' ? DEFAULT_DARK : DEFAULT_LIGHT;
  const custom = (mode === 'dark' ? prefs.dark : prefs.light) || {};
  const merged: any = { ...defaults };
  for (const [key, value] of Object.entries(custom)) {
    if (typeof value === 'string' && /^#[0-9a-fA-F]{6}$/.test(value)) merged[key] = value.toUpperCase();
  }
  merged.base100 = merged.base100 || merged.background;
  merged.base200 = merged.base200 || merged.surface;
  merged.base300 = merged.base300 || merged.surfaceSecondary;
  merged.baseContent = merged.baseContent || merged.textPrimary;
  merged.background = merged.background || merged.base100;
  merged.surface = merged.surface || merged.base200;
  merged.surfaceSecondary = merged.surfaceSecondary || merged.base300;
  merged.textPrimary = merged.textPrimary || merged.baseContent;
  if (!custom.primaryContent) merged.primaryContent = pickContentColor(merged.primary);
  if (!custom.secondaryContent) merged.secondaryContent = pickContentColor(merged.secondary);
  if (!custom.accentContent) merged.accentContent = pickContentColor(merged.accent);
  if (!custom.neutralContent) merged.neutralContent = pickContentColor(merged.neutral);
  return merged;
}

export function resolveMode(prefs: DashboardPreferences): 'light' | 'dark' {
  if (prefs.themeMode === 'light' || prefs.themeMode === 'dark') return prefs.themeMode;
  if (typeof window !== 'undefined' && window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches) return 'light';
  return 'dark';
}

export function applyTheme(prefsInput: Partial<DashboardPreferences> | null | undefined): { mode: 'light' | 'dark'; palette: Required<Palette> } {
  const prefs = mergePreferences(prefsInput);
  const mode = resolveMode(prefs);
  const palette = resolvePalette(prefs, mode);
  const root = document.documentElement;
  root.dataset.theme = 'pookie';
  root.dataset.mode = mode;
  root.classList.toggle('dark', mode === 'dark');
  root.style.colorScheme = mode;
  const map: Array<[string, string]> = [
    ['--p', palette.primary], ['--pc', palette.primaryContent],
    ['--s', palette.secondary], ['--sc', palette.secondaryContent],
    ['--a', palette.accent], ['--ac', palette.accentContent],
    ['--n', palette.neutral], ['--nc', palette.neutralContent],
    ['--b1', palette.base100], ['--b2', palette.base200], ['--b3', palette.base300], ['--bc', palette.baseContent],
    ['--su', palette.success], ['--suc', pickContentColor(palette.success)],
    ['--wa', palette.warning], ['--wac', pickContentColor(palette.warning)],
    ['--er', palette.error], ['--erc', pickContentColor(palette.error)],
    ['--in', palette.info], ['--inc', pickContentColor(palette.info)],
  ];
  for (const [name, hex] of map) root.style.setProperty(name, oklchVariable(hex));
  root.style.setProperty('--app-primary', palette.primary);
  root.style.setProperty('--app-secondary', palette.secondary);
  root.style.setProperty('--app-accent', palette.accent);
  root.style.setProperty('--app-bg', palette.base100);
  root.style.setProperty('--app-surface', palette.base200);
  root.style.setProperty('--app-surface-2', palette.base300);
  root.style.setProperty('--app-text', palette.baseContent);
  root.style.setProperty('--app-muted', palette.textSecondary);
  root.style.setProperty('--app-border', palette.border);
  root.style.setProperty('--app-success', palette.success);
  root.style.setProperty('--app-warning', palette.warning);
  root.style.setProperty('--app-error', palette.error);
  root.style.setProperty('--app-info', palette.info);
  root.style.setProperty('--rounded-box', `${prefs.cardRadius}px`);
  root.style.setProperty('--rounded-btn', `${prefs.buttonRadius}px`);
  root.style.setProperty('--rounded-badge', '999px');
  root.style.setProperty('--app-radius-card', `${prefs.cardRadius}px`);
  root.style.setProperty('--app-radius-btn', `${prefs.buttonRadius}px`);
  root.style.setProperty('--app-radius-input', `${prefs.inputRadius}px`);
  root.style.setProperty('--app-border-width', prefs.borders && prefs.borderStyle !== 'none' ? '1px' : '0px');
  root.style.setProperty('--app-border-style', prefs.borderStyle === 'dashed' ? 'dashed' : 'solid');
  root.style.setProperty('--app-border-color', palette.border);
  root.style.setProperty('--app-font', `"${prefs.fontFamily}", "Plus Jakarta Sans", Inter, system-ui, sans-serif`);
  root.style.setProperty('--app-mono', `"${prefs.monoFont}", "JetBrains Mono", ui-monospace, monospace`);
  root.style.setProperty('--app-font-scale', String(prefs.fontScale));
  root.style.setProperty('--app-heading-scale', String(prefs.headingScale));
  root.style.setProperty('--app-icon-scale', String(prefs.iconScale));
  root.style.setProperty('--app-shadow', String(prefs.shadowIntensity));
  root.style.setProperty('--sidebar-width', `${prefs.sidebarWidth}px`);
  root.style.setProperty('--app-density', prefs.density === 'compact' ? '0.82' : prefs.density === 'comfortable' ? '1.12' : '1');
  root.dataset.density = prefs.density;
  root.dataset.animations = prefs.animations;
  root.dataset.borderStyle = prefs.borderStyle;
  root.dataset.sidebarCompact = String(prefs.sidebarCompact);
  return { mode, palette };
}

export function validatePaletteContrast(palette: Palette, mode: 'light' | 'dark'): string[] {
  const merged = { ...(mode === 'dark' ? DEFAULT_DARK : DEFAULT_LIGHT), ...palette } as Required<Palette>;
  const warnings: string[] = [];
  const pairs: Array<[string, string, string, number]> = [
    ['primary', 'primaryContent', 'Primary vs Primary Content', 4.5],
    ['secondary', 'secondaryContent', 'Secondary vs Secondary Content', 4.5],
    ['accent', 'accentContent', 'Accent vs Accent Content', 4.5],
    ['base100', 'baseContent', 'Base 100 vs Base Content', 7],
    ['surface', 'textPrimary', 'Surface vs Text Primary', 4.5],
    ['base300', 'textSecondary', 'Base 300 vs Text Secondary', 3],
    ['success', 'base100', 'Success vs Base 100', 3],
    ['error', 'base100', 'Error vs Base 100', 3],
  ];
  for (const [bgKey, fgKey, label, minimum] of pairs) {
    const bg = (merged as any)[bgKey], fg = (merged as any)[fgKey];
    const ratio = contrastRatio(bg, fg);
    if (ratio < minimum) warnings.push(`${label}: kontrast ${ratio.toFixed(2)}:1 (zalecane min. ${minimum}:1).`);
  }
  return warnings;
}

export const PALETTE_KEYS: Array<[keyof Palette, string, string]> = [
  ['primary', 'Primary', 'Główny kolor akcji i akcentów marki'],
  ['primaryContent', 'Primary Content', 'Kolor tekstu na elemencie primary'],
  ['secondary', 'Secondary', 'Drugorzędny kolor interfejsu'],
  ['secondaryContent', 'Secondary Content', 'Kolor tekstu na elemencie secondary'],
  ['accent', 'Accent', 'Kolor wyróżnień i wykresów'],
  ['accentContent', 'Accent Content', 'Kolor tekstu na elemencie accent'],
  ['neutral', 'Neutral', 'Kolor neutralny (przyciski, badge)'],
  ['neutralContent', 'Neutral Content', 'Kolor tekstu na elemencie neutral'],
  ['base100', 'Base 100', 'Tło aplikacji'],
  ['base200', 'Base 200', 'Tło kart i paneli'],
  ['base300', 'Base 300', 'Tło pól, hoverów i warstw'],
  ['baseContent', 'Base Content', 'Główny kolor tekstu'],
  ['info', 'Info', 'Kolor informacji'],
  ['success', 'Success', 'Kolor sukcesu'],
  ['warning', 'Warning', 'Kolor ostrzeżenia'],
  ['error', 'Error', 'Kolor błędu'],
];

export const THEME_PRESETS: ThemeRecord[] = [
  {
    id: 'preset-pookie-dark', name: 'Pookie Dark',
    light: { ...DEFAULT_LIGHT }, dark: { ...DEFAULT_DARK },
  },
  {
    id: 'preset-midnight', name: 'Midnight Violet',
    light: { ...DEFAULT_LIGHT, primary: '#6D28D9', accent: '#2563EB' },
    dark: { ...DEFAULT_DARK, primary: '#8B5CF6', secondary: '#6366F1', accent: '#38BDF8', background: '#0B0D16', surface: '#131624', surfaceSecondary: '#1B2032', border: '#2C3350' },
  },
  {
    id: 'preset-emerald', name: 'Emerald Ops',
    light: { ...DEFAULT_LIGHT, primary: '#059669', accent: '#0891B2' },
    dark: { ...DEFAULT_DARK, primary: '#10B981', secondary: '#14B8A6', accent: '#22D3EE', background: '#0B1210', surface: '#12201B', surfaceSecondary: '#193029', border: '#2A463C' },
  },
  {
    id: 'preset-ember', name: 'Ember Amber',
    light: { ...DEFAULT_LIGHT, primary: '#D97706', accent: '#EA580C' },
    dark: { ...DEFAULT_DARK, primary: '#F59E0B', secondary: '#F97316', accent: '#FB7185', background: '#14100B', surface: '#211A12', surfaceSecondary: '#2D2318', border: '#493827' },
  },
  {
    id: 'preset-light', name: 'Pookie Light',
    light: { ...DEFAULT_LIGHT }, dark: { ...DEFAULT_DARK },
  },
];

export function exportTheme(prefs: DashboardPreferences): string {
  return JSON.stringify({
    format: 'pookie-theme', version: 1, exportedAt: new Date().toISOString(),
    preferences: {
      themeMode: prefs.themeMode, light: prefs.light, dark: prefs.dark,
      fontFamily: prefs.fontFamily, monoFont: prefs.monoFont, fontScale: prefs.fontScale,
      headingScale: prefs.headingScale, cardRadius: prefs.cardRadius, buttonRadius: prefs.buttonRadius,
      inputRadius: prefs.inputRadius, borderStyle: prefs.borderStyle, borders: prefs.borders,
      density: prefs.density, animations: prefs.animations, shadowIntensity: prefs.shadowIntensity,
      sidebarWidth: prefs.sidebarWidth,
    },
  }, null, 2);
}

export function parseThemeImport(text: string): Partial<DashboardPreferences> {
  const parsed = JSON.parse(text);
  const source = parsed?.preferences || parsed;
  if (!source || typeof source !== 'object') throw new Error('Nieprawidłowy plik motywu.');
  const allowed: Array<keyof DashboardPreferences> = [
    'themeMode', 'light', 'dark', 'fontFamily', 'monoFont', 'fontScale', 'headingScale',
    'cardRadius', 'buttonRadius', 'inputRadius', 'borderStyle', 'borders', 'density',
    'animations', 'shadowIntensity', 'sidebarWidth',
  ];
  const result: any = {};
  for (const key of allowed) if (key in source) result[key] = source[key];
  return result;
}
