export type Json = Record<string, any>;

export interface AuthUser {
  id: string;
  username: string;
  avatar?: string;
  csrf: string;
  csrfToken?: string;
  level?: string;
  permissions?: string[];
}

export interface GuildSummary {
  id: string;
  name: string;
  icon?: string | null;
  members?: number;
  channels?: number;
  roles?: number;
  level?: string;
  permissions?: string[];
}

export interface Palette {
  [key: string]: string | undefined;
  primary?: string;
  primaryContent?: string;
  secondary?: string;
  secondaryContent?: string;
  accent?: string;
  accentContent?: string;
  neutral?: string;
  neutralContent?: string;
  background?: string;
  surface?: string;
  surfaceSecondary?: string;
  border?: string;
  textPrimary?: string;
  textSecondary?: string;
  success?: string;
  warning?: string;
  error?: string;
  info?: string;
  base100?: string;
  base200?: string;
  base300?: string;
  baseContent?: string;
}

export interface DashboardPreferences {
  themeMode: 'light' | 'dark' | 'system';
  activeThemeId: string;
  light: Palette;
  dark: Palette;
  fontFamily: string;
  monoFont: string;
  fontScale: number;
  headingScale: number;
  navWeight: number;
  sidebarWidth: number;
  sidebarCollapsed: boolean;
  sidebarCompact: boolean;
  cardRadius: number;
  buttonRadius: number;
  inputRadius: number;
  shadowIntensity: number;
  borders: boolean;
  borderStyle: string;
  density: 'compact' | 'default' | 'comfortable';
  iconScale: number;
  animations: 'off' | 'limited' | 'full';
  chartAnimations: boolean;
  dashboardLayout: 'default' | 'compact' | 'wide';
  dashboardWidgets: Array<string | { id: string; size: string }>;
  sidebarFavorites: string[];
  sidebarRecent: string[];
  sidebarOrder: string[];
  sidebarSections: Record<string, boolean>;
  tablePreferences: Record<string, any>;
  notificationPreferences: Record<string, boolean>;
  revision: number;
  updatedAt: number;
  schemaVersion: number;
}

export interface ThemeRecord {
  id: string;
  name: string;
  light: Palette;
  dark: Palette;
  createdAt?: number;
  updatedAt?: number;
}

export interface UserPreferencesResponse {
  preferences: DashboardPreferences;
  revision: number;
  themes: ThemeRecord[];
}
