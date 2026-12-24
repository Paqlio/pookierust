import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { ApiError, api, apiJson, notifyMutation, setCsrfToken } from './api';
import { applyTheme, mergePreferences } from './theme';
import type { AuthUser, DashboardPreferences, GuildSummary, ThemeRecord, UserPreferencesResponse } from './types';

type ConnectionState = 'connecting' | 'connected' | 'reconnecting' | 'offline';

interface Toast {
  id: number;
  kind: 'success' | 'error' | 'info';
  message: string;
}

interface AppContextValue {
  user: AuthUser | null;
  authLoading: boolean;
  loginRequired: boolean;
  refreshAuth: () => Promise<void>;
  logout: () => Promise<void>;
  guilds: GuildSummary[];
  selectedGuildId: string;
  selectGuild: (id: string) => void;
  guild: GuildSummary | null;
  permissions: string[];
  hasPermission: (permission?: string) => boolean;
  refreshGuild: () => void;
  preferences: DashboardPreferences;
  themes: ThemeRecord[];
  preferencesLoading: boolean;
  preferencesSaving: boolean;
  preferencesError: string | null;
  updatePreferences: (patch: Partial<DashboardPreferences>) => Promise<boolean>;
  replacePreferences: (next: Partial<DashboardPreferences>) => Promise<boolean>;
  saveTheme: (theme: Partial<ThemeRecord> & { name: string; light?: any; dark?: any }) => Promise<ThemeRecord | null>;
  deleteTheme: (id: string) => Promise<boolean>;
  resetPreferences: () => Promise<void>;
  connection: ConnectionState;
  liveStatus: any;
  status: any;
  refreshStatus: () => void;
  notifications: any[];
  unreadNotifications: number;
  refreshNotifications: () => void;
  markNotificationRead: (id: string) => Promise<void>;
  markAllNotificationsRead: () => Promise<void>;
  clearReadNotifications: () => Promise<void>;
  toasts: Toast[];
  pushToast: (message: string, kind?: Toast['kind']) => void;
  dismissToast: (id: number) => void;
  paletteOpen: boolean;
  setPaletteOpen: (open: boolean) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const context = useContext(AppContext);
  if (!context) throw new Error('useApp musi być użyty wewnątrz AppProvider');
  return context;
}

export function AppProvider({ children }: { children: React.ReactNode }) {
  const [user, setUser] = useState<AuthUser | null>(null);
  const [authLoading, setAuthLoading] = useState(true);
  const [loginRequired, setLoginRequired] = useState(false);
  const [guilds, setGuilds] = useState<GuildSummary[]>([]);
  const [selectedGuildId, setSelectedGuildId] = useState<string>(() => localStorage.getItem('pookie:guild') || '');
  const [guild, setGuild] = useState<GuildSummary | null>(null);
  const [guildNonce, setGuildNonce] = useState(0);
  const [preferences, setPreferences] = useState<DashboardPreferences>(() => {
    const initial = mergePreferences((() => { try { return JSON.parse(localStorage.getItem('pookie:prefs-cache') || '{}'); } catch { return {}; } })());
    applyTheme(initial);
    return initial;
  });
  const [themes, setThemes] = useState<ThemeRecord[]>([]);
  const [preferencesLoading, setPreferencesLoading] = useState(true);
  const [preferencesSaving, setPreferencesSaving] = useState(false);
  const [preferencesError, setPreferencesError] = useState<string | null>(null);
  const [connection, setConnection] = useState<ConnectionState>('connecting');
  const [liveStatus, setLiveStatus] = useState<any>(null);
  const [status, setStatus] = useState<any>(null);
  const [notifications, setNotifications] = useState<any[]>([]);
  const [unreadNotifications, setUnreadNotifications] = useState(0);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const eventSourceRef = useRef<EventSource | null>(null);
  const retryRef = useRef(0);
  const retryTimerRef = useRef<number | null>(null);

  const pushToast = useCallback((message: string, kind: Toast['kind'] = 'info') => {
    const id = Date.now() + Math.floor(Math.random() * 1000);
    setToasts(prev => [...prev.slice(-4), { id, kind, message }]);
    window.setTimeout(() => setToasts(prev => prev.filter(item => item.id !== id)), 5500);
  }, []);
  const dismissToast = useCallback((id: number) => setToasts(prev => prev.filter(item => item.id !== id)), []);

  const refreshAuth = useCallback(async () => {
    setAuthLoading(true);
    try {
      const me = await apiJson.get<AuthUser>('/api/v1/auth/me');
      setUser(me);
      setCsrfToken(me.csrf || me.csrfToken || '');
      setLoginRequired(false);
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) {
        setLoginRequired(true);
        setUser(null);
      }
    } finally {
      setAuthLoading(false);
    }
  }, []);

  useEffect(() => { void refreshAuth(); }, [refreshAuth]);

  useEffect(() => {
    const onUnauthorized = () => {
      setUser(null);
      setLoginRequired(true);
    };
    window.addEventListener('pookie:unauthorized', onUnauthorized);
    return () => window.removeEventListener('pookie:unauthorized', onUnauthorized);
  }, []);

  const loadGuilds = useCallback(async () => {
    if (!user) return;
    try {
      const list = await apiJson.get<GuildSummary[]>('/api/v1/guilds');
      setGuilds(list);
      if (list.length > 0 && !list.some(item => item.id === selectedGuildId)) {
        const next = list[0].id;
        setSelectedGuildId(next);
        localStorage.setItem('pookie:guild', next);
      }
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się pobrać listy serwerów.', 'error');
    }
  }, [user, selectedGuildId, pushToast]);

  useEffect(() => { void loadGuilds(); }, [loadGuilds]);

  useEffect(() => {
    if (!user || !selectedGuildId) { setGuild(null); return; }
    let active = true;
    apiJson.get<GuildSummary>(`/api/v1/guilds/${selectedGuildId}`)
      .then(value => { if (active) setGuild(value); })
      .catch(() => { if (active) setGuild(guilds.find(item => item.id === selectedGuildId) || null); });
    return () => { active = false; };
  }, [user, selectedGuildId, guildNonce, guilds]);

  const refreshGuild = useCallback(() => setGuildNonce(value => value + 1), []);
  const selectGuild = useCallback((id: string) => {
    setSelectedGuildId(id);
    localStorage.setItem('pookie:guild', id);
  }, []);

  const loadPreferences = useCallback(async () => {
    if (!user) return;
    setPreferencesLoading(true);
    try {
      const response = await apiJson.get<UserPreferencesResponse>('/api/v1/me/preferences');
      setPreferences(response.preferences);
      setThemes(response.themes || []);
      setPreferencesError(null);
      applyTheme(response.preferences);
    } catch (error) {
      setPreferencesError(error instanceof Error ? error.message : 'Nie udało się wczytać preferencji.');
    } finally {
      setPreferencesLoading(false);
    }
  }, [user]);

  useEffect(() => { void loadPreferences(); }, [loadPreferences]);

  useEffect(() => {
    applyTheme(preferences);
    try { localStorage.setItem('pookie:prefs-cache', JSON.stringify(preferences)); } catch { /* ignore */ }
  }, [preferences]);

  useEffect(() => {
    if (!window.matchMedia) return;
    const media = window.matchMedia('(prefers-color-scheme: light)');
    const handler = () => { if (preferences.themeMode === 'system') applyTheme(preferences); };
    media.addEventListener?.('change', handler);
    return () => media.removeEventListener?.('change', handler);
  }, [preferences]);

  const updatePreferences = useCallback(async (patch: Partial<DashboardPreferences>): Promise<boolean> => {
    const optimistic = { ...preferences, ...patch } as DashboardPreferences;
    setPreferences(optimistic);
    applyTheme(optimistic);
    setPreferencesSaving(true);
    setPreferencesError(null);
    try {
      const response = await apiJson.patch<UserPreferencesResponse>('/api/v1/me/preferences', { patch, revision: preferences.revision });
      setPreferences(response.preferences);
      setThemes(response.themes || []);
      applyTheme(response.preferences);
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status === 409) {
        const body = (error as any).payload;
        setPreferencesError('Wygląd został zmieniony w innej sesji. Wczytano najnowszą wersję.');
        await loadPreferences();
        return false;
      }
      setPreferencesError(error instanceof Error ? error.message : 'Nie udało się zapisać preferencji.');
      await loadPreferences();
      return false;
    } finally {
      setPreferencesSaving(false);
    }
  }, [preferences, loadPreferences]);

  const replacePreferences = useCallback(async (next: Partial<DashboardPreferences>): Promise<boolean> => {
    const merged = { ...preferences, ...next };
    return updatePreferences(merged);
  }, [preferences, updatePreferences]);

  const saveTheme = useCallback(async (theme: Partial<ThemeRecord> & { name: string; light?: any; dark?: any }): Promise<ThemeRecord | null> => {
    try {
      const saved = await apiJson.post<ThemeRecord>('/api/v1/me/themes', theme);
      setThemes(prev => {
        const filtered = prev.filter(item => item.id !== saved.id);
        return [saved, ...filtered];
      });
      return saved;
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać motywu.', 'error');
      return null;
    }
  }, [pushToast]);

  const deleteTheme = useCallback(async (id: string): Promise<boolean> => {
    try {
      await apiJson.delete(`/api/v1/me/themes/${encodeURIComponent(id)}`);
      setThemes(prev => prev.filter(item => item.id !== id));
      return true;
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się usunąć motywu.', 'error');
      return false;
    }
  }, [pushToast]);

  const resetPreferences = useCallback(async () => {
    setPreferencesSaving(true);
    try {
      const response = await apiJson.post<UserPreferencesResponse>('/api/v1/me/preferences/reset');
      setPreferences(response.preferences);
      setThemes(response.themes || []);
      applyTheme(response.preferences);
    } catch (error) {
      setPreferencesError(error instanceof Error ? error.message : 'Nie udało się przywrócić ustawień.');
    } finally { setPreferencesSaving(false); }
  }, []);

  const logout = useCallback(async () => {
    try { await apiJson.post('/api/v1/auth/logout'); } catch { /* ignore */ }
    setUser(null);
    setLoginRequired(true);
  }, []);

  const refreshStatus = useCallback(() => {
    if (!user) return;
    apiJson.get('/api/v1/system/status').then(setStatus).catch(() => { /* user may lack system.view */ });
  }, [user]);

  useEffect(() => { refreshStatus(); }, [refreshStatus]);

  const refreshNotifications = useCallback(() => {
    if (!user || !selectedGuildId) return;
    apiJson.get(`/api/v1/guilds/${selectedGuildId}/notifications?limit=50`)
      .then(response => {
        setNotifications(Array.isArray(response?.items) ? response.items : []);
        setUnreadNotifications(Number(response?.unread || 0));
      })
      .catch(() => { /* ignore */ });
  }, [user, selectedGuildId]);

  useEffect(() => { refreshNotifications(); }, [refreshNotifications]);

  const markNotificationRead = useCallback(async (id: string) => {
    if (!selectedGuildId) return;
    try {
      const response = await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/notifications/${encodeURIComponent(id)}`, { read: true });
      setNotifications(prev => prev.map(item => item.id === id ? { ...item, readAt: Date.now() / 1000, unread: false } : item));
      setUnreadNotifications(Number(response?.unread ?? Math.max(0, unreadNotifications - 1)));
    } catch { /* ignore */ }
  }, [selectedGuildId, unreadNotifications]);

  const markAllNotificationsRead = useCallback(async () => {
    if (!selectedGuildId) return;
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/notifications/read-all`);
      setNotifications(prev => prev.map(item => ({ ...item, readAt: Date.now() / 1000, unread: false })));
      setUnreadNotifications(0);
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się oznaczyć powiadomień.', 'error'); }
  }, [selectedGuildId, pushToast]);

  const clearReadNotifications = useCallback(async () => {
    if (!selectedGuildId) return;
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/notifications/clear-read`);
      setNotifications(prev => prev.filter(item => !item.readAt));
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się wyczyścić powiadomień.', 'error'); }
  }, [selectedGuildId, pushToast]);

  // Realtime SSE with exponential backoff and a single shared connection.
  useEffect(() => {
    if (!user) return;
    let disposed = false;
    const connect = () => {
      if (disposed) return;
      setConnection(retryRef.current > 0 ? 'reconnecting' : 'connecting');
      try {
        const source = new EventSource('/api/v1/events');
        eventSourceRef.current = source;
        const markConnected = () => {
          retryRef.current = 0;
          setConnection('connected');
          refreshStatus();
          refreshNotifications();
        };
        source.onopen = markConnected;
        source.addEventListener('connected', event => {
          markConnected();
          try { setLiveStatus(JSON.parse((event as MessageEvent).data)); } catch { /* ignore */ }
        });
        source.addEventListener('status', event => {
          try { setLiveStatus(JSON.parse((event as MessageEvent).data)); } catch { /* ignore */ }
        });
        source.addEventListener('data', event => {
          try {
            const payload = JSON.parse((event as MessageEvent).data);
            if (payload?.path) notifyMutation(String(payload.path));
          } catch { /* ignore */ }
          refreshStatus();
          refreshNotifications();
        });
        source.addEventListener('config.updated', event => {
          try {
            const payload = JSON.parse((event as MessageEvent).data);
            if (payload?.module) pushToast(`Konfiguracja modułu ${payload.module} została zaktualizowana (v${payload.version || '?'}).`, 'info');
          } catch { /* ignore */ }
          refreshStatus();
        });
        source.onerror = () => {
          source.close();
          if (disposed) return;
          retryRef.current = Math.min(retryRef.current + 1, 6);
          const delay = Math.min(30000, 1000 * Math.pow(2, retryRef.current - 1));
          setConnection(retryRef.current > 1 ? 'offline' : 'reconnecting');
          retryTimerRef.current = window.setTimeout(connect, delay);
        };
      } catch {
        setConnection('offline');
      }
    };
    connect();
    return () => {
      disposed = true;
      if (retryTimerRef.current) window.clearTimeout(retryTimerRef.current);
      eventSourceRef.current?.close();
    };
  }, [user, refreshStatus, refreshNotifications, pushToast]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setPaletteOpen(true);
      }
    };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, []);

  const permissions = useMemo(() => {
    if (guild?.permissions && guild.permissions.length > 0) return guild.permissions;
    return user?.permissions || [];
  }, [guild, user]);

  const hasPermission = useCallback((permission?: string) => {
    if (!permission) return true;
    if (permissions.includes(permission)) return true;
    if (permissions.includes('administrator')) return true;
    return false;
  }, [permissions]);

  const value: AppContextValue = {
    user, authLoading, loginRequired, refreshAuth, logout,
    guilds, selectedGuildId, selectGuild, guild, permissions, hasPermission, refreshGuild,
    preferences, themes, preferencesLoading, preferencesSaving, preferencesError,
    updatePreferences, replacePreferences, saveTheme, deleteTheme, resetPreferences,
    connection, liveStatus, status, refreshStatus,
    notifications, unreadNotifications, refreshNotifications,
    markNotificationRead, markAllNotificationsRead, clearReadNotifications,
    toasts, pushToast, dismissToast, paletteOpen, setPaletteOpen,
  };

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}
