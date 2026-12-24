import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Link, NavLink, Outlet, useLocation, useNavigate } from 'react-router-dom';
import {
  Bell, CheckCheck, ChevronDown, ChevronRight, Command as CommandIcon, ExternalLink, LogOut, Menu,
  PanelLeftClose, PanelLeftOpen, Palette, Search, Settings, Star, Trash2, User, X, Wifi, WifiOff,
  GripVertical, ArrowUp, ArrowDown, Check, AlertTriangle, Info,
} from 'lucide-react';
import { useApp } from '../lib/store';
import { ALL_NAV_ITEMS, NAV_GROUPS, breadcrumbsFor, findNavItem } from '../lib/nav';
import { cx, formatDate } from '../lib/format';
import { CommandPalette } from './CommandPalette';
import { UserInspectorHost } from './UserInspector';

function SidebarContent({ onNavigate, mobile = false }: { onNavigate?: () => void; mobile?: boolean }) {
  const { preferences, updatePreferences, hasPermission, unreadNotifications, status, guild } = useApp();
  const location = useLocation();
  const [query, setQuery] = useState('');
  const collapsed = !mobile && preferences.sidebarCollapsed;
  const compact = preferences.sidebarCompact;
  const term = query.trim().toLowerCase();

  const accessibleGroups = useMemo(() => NAV_GROUPS.map(group => ({
    ...group,
    items: group.items.filter(item => !item.permission || hasPermission(item.permission)),
  })).filter(group => group.items.length > 0), [hasPermission]);

  const allAccessible = useMemo(() => accessibleGroups.flatMap(group => group.items), [accessibleGroups]);
  const favorites = preferences.sidebarFavorites
    .map(id => allAccessible.find(item => item.id === id))
    .filter(Boolean) as typeof allAccessible;
  const recent = preferences.sidebarRecent
    .map(path => allAccessible.find(item => item.path === path))
    .filter(Boolean) as typeof allAccessible;

  const filteredGroups = useMemo(() => {
    if (!term) return accessibleGroups;
    return accessibleGroups.map(group => ({
      ...group,
      items: group.items.filter(item =>
        item.label.toLowerCase().includes(term) ||
        item.description.toLowerCase().includes(term) ||
        item.path.toLowerCase().includes(term) ||
        (item.keywords || []).some(keyword => keyword.includes(term))
      ),
    })).filter(group => group.items.length > 0);
  }, [accessibleGroups, term]);

  const toggleFavorite = (id: string) => {
    const exists = preferences.sidebarFavorites.includes(id);
    const next = exists ? preferences.sidebarFavorites.filter(item => item !== id) : [...preferences.sidebarFavorites, id];
    void updatePreferences({ sidebarFavorites: next });
  };
  const moveFavorite = (id: string, direction: -1 | 1) => {
    const list = [...preferences.sidebarFavorites];
    const index = list.indexOf(id);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= list.length) return;
    [list[index], list[target]] = [list[target], list[index]];
    void updatePreferences({ sidebarFavorites: list });
  };
  const toggleSection = (id: string) => {
    const sections = { ...(preferences.sidebarSections || {}) };
    sections[id] = sections[id] === false ? true : false;
    void updatePreferences({ sidebarSections: sections });
  };

  const badgeFor = (id: string): number => {
    if (id === 'notifications') return unreadNotifications;
    if (id === 'modules' && Array.isArray(status?.modules)) {
      return status.modules.filter((module: any) => module.active === false).length;
    }
    return 0;
  };

  const renderItem = (item: typeof allAccessible[number], allowFavoriteControls = false) => {
    const Icon = item.icon;
    const active = location.pathname === item.path || (item.path !== '/' && location.pathname.startsWith(item.path));
    const badge = badgeFor(item.id);
    const inner = (
      <>
        <Icon size={16} />
        {!collapsed && <span className="truncate grow">{item.label}</span>}
        {!collapsed && badge > 0 && <span className="badge badge-xs badge-error">{badge}</span>}
        {!collapsed && !allowFavoriteControls && (
          <span
            role="button"
            tabIndex={0}
            className={cx('btn btn-ghost btn-xs btn-square opacity-0 group-hover:opacity-100', preferences.sidebarFavorites.includes(item.id) && 'opacity-100 text-warning')}
            onClick={event => { event.preventDefault(); event.stopPropagation(); toggleFavorite(item.id); }}
            onKeyDown={event => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); event.stopPropagation(); toggleFavorite(item.id); } }}
            aria-label={preferences.sidebarFavorites.includes(item.id) ? 'Usuń z ulubionych' : 'Dodaj do ulubionych'}
            title="Ulubione"
          >
            <Star size={12} fill={preferences.sidebarFavorites.includes(item.id) ? 'currentColor' : 'none'} />
          </span>
        )}
        {allowFavoriteControls && !collapsed && (
          <>
            <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={event => { event.preventDefault(); moveFavorite(item.id, -1); }} aria-label="Przesuń w górę"><ArrowUp size={11} /></button>
            <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={event => { event.preventDefault(); moveFavorite(item.id, 1); }} aria-label="Przesuń w dół"><ArrowDown size={11} /></button>
            <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={event => { event.preventDefault(); toggleFavorite(item.id); }} aria-label="Usuń z ulubionych"><X size={11} /></button>
          </>
        )}
      </>
    );
    if (item.external) {
      return (
        <a key={item.id} href={item.path} target="_blank" rel="noreferrer" className="app-nav-item group" title={collapsed ? item.label : undefined} onClick={onNavigate}>
          {inner}
        </a>
      );
    }
    return (
      <NavLink key={item.id} to={item.path} className="app-nav-item group" data-active={active} title={collapsed ? item.label : undefined} onClick={onNavigate}>
        {inner}
      </NavLink>
    );
  };

  return (
    <>
      {!collapsed && (
        <div className="px-2.5 pt-2.5 pb-2">
          <label className="input input-bordered input-xs flex items-center gap-1.5 w-full">
            <Search size={12} className="text-base-content/45" />
            <input value={query} onChange={event => setQuery(event.target.value)} placeholder="Szukaj podstron…" className="grow bg-transparent outline-none" aria-label="Szukaj podstron" />
            {query && <button type="button" onClick={() => setQuery('')} aria-label="Wyczyść"><X size={11} /></button>}
          </label>
        </div>
      )}
      <div className={cx('overflow-y-auto px-2 pb-3 grow', compact && 'app-nav-compact')}>
        {!term && favorites.length > 0 && (
          <div className="mb-1">
            {!collapsed && <div className="app-nav-section-title flex items-center gap-1"><Star size={10} /> Ulubione</div>}
            {favorites.map(item => renderItem(item, !collapsed))}
          </div>
        )}
        {!term && recent.length > 0 && !collapsed && (
          <div className="mb-1">
            <div className="app-nav-section-title">Ostatnio odwiedzane</div>
            {recent.slice(0, 5).map(item => renderItem(item))}
          </div>
        )}
        {filteredGroups.map(group => {
          const sectionCollapsed = term ? false : preferences.sidebarSections?.[group.id] === false;
          return (
            <div key={group.id} className="mb-1">
              {!collapsed ? (
                <button type="button" className="app-nav-section-title w-full flex items-center justify-between hover:text-base-content" onClick={() => toggleSection(group.id)} aria-expanded={!sectionCollapsed}>
                  <span>{group.label}</span>
                  <ChevronDown size={11} className={cx('transition-transform', sectionCollapsed && '-rotate-90')} />
                </button>
              ) : <div className="h-2" />}
              {!sectionCollapsed && group.items.map(item => renderItem(item))}
            </div>
          );
        })}
        {filteredGroups.length === 0 && !collapsed && <div className="text-xs text-base-content/45 px-2 py-4">Brak podstron spełniających kryteria.</div>}
      </div>
      {!mobile && (
        <div className="border-t border-base-300 p-2 flex items-center justify-between gap-1">
          <button type="button" className="btn btn-ghost btn-xs grow justify-start" onClick={() => void updatePreferences({ sidebarCollapsed: !preferences.sidebarCollapsed })} title={collapsed ? 'Rozwiń sidebar' : 'Zwiń sidebar'}>
            {collapsed ? <PanelLeftOpen size={14} /> : <PanelLeftClose size={14} />}
            {!collapsed && <span>Zwiń</span>}
          </button>
          {!collapsed && (
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => void updatePreferences({ sidebarCompact: !preferences.sidebarCompact })} title="Tryb kompaktowy" aria-pressed={preferences.sidebarCompact}>
              <GripVertical size={13} /> {preferences.sidebarCompact ? 'Kompakt' : 'Standard'}
            </button>
          )}
        </div>
      )}
      {!collapsed && guild && (
        <div className="px-3 py-2 border-t border-base-300 text-[10px] text-base-content/40 truncate">ID serwera: {guild.id}</div>
      )}
    </>
  );
}

function SystemStatusPill() {
  const { connection, liveStatus, status } = useApp();
  const botOnline = liveStatus?.bot ?? status?.jdaStatus === 'CONNECTED';
  const ping = liveStatus?.gatewayPing ?? status?.gatewayPing;
  const color = connection === 'connected' ? 'bg-success' : connection === 'reconnecting' || connection === 'connecting' ? 'bg-warning' : 'bg-error';
  return (
    <div className="hidden md:flex items-center gap-2 rounded-full border border-base-300 bg-base-200/60 px-2.5 py-1 text-[11px] text-base-content/70" title={`SSE: ${connection} • Bot: ${botOnline ? 'online' : 'offline'}`}>
      <span className={cx('w-2 h-2 rounded-full', color)} />
      <span className="tabular-nums">{ping !== undefined && ping >= 0 ? `${ping} ms` : 'ping —'}</span>
      <span className="opacity-40">•</span>
      {connection === 'connected' ? <Wifi size={12} className="text-success" /> : <WifiOff size={12} className="text-error" />}
      <span>{botOnline ? 'Bot online' : 'Bot offline'}</span>
    </div>
  );
}

function NotificationBell() {
  const { notifications, unreadNotifications, markNotificationRead, markAllNotificationsRead, clearReadNotifications } = useApp();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState<'all' | 'unread'>('all');
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const handler = (event: MouseEvent) => { if (ref.current && !ref.current.contains(event.target as Node)) setOpen(false); };
    window.addEventListener('mousedown', handler);
    return () => window.removeEventListener('mousedown', handler);
  }, []);
  const list = notifications.filter(item => filter === 'all' || item.unread || !item.readAt);
  return (
    <div className="relative" ref={ref}>
      <button type="button" className="btn btn-ghost btn-sm btn-circle" onClick={() => setOpen(value => !value)} aria-label="Centrum powiadomień" aria-expanded={open}>
        <Bell size={17} />
        {unreadNotifications > 0 && <span className="badge badge-error badge-xs absolute -top-0.5 -right-0.5">{unreadNotifications > 99 ? '99+' : unreadNotifications}</span>}
      </button>
      {open && (
        <div className="absolute right-0 top-10 z-50 w-[min(380px,calc(100vw-1.5rem))] panel shadow-2xl overflow-hidden">
          <div className="flex items-center justify-between gap-2 px-3 py-2.5 border-b border-base-300">
            <div className="font-semibold text-sm">Powiadomienia</div>
            <div className="flex items-center gap-1">
              <button type="button" className={cx('btn btn-xs', filter === 'all' ? 'btn-primary' : 'btn-ghost')} onClick={() => setFilter('all')}>Wszystkie</button>
              <button type="button" className={cx('btn btn-xs', filter === 'unread' ? 'btn-primary' : 'btn-ghost')} onClick={() => setFilter('unread')}>Nieprzeczytane</button>
            </div>
          </div>
          <div className="max-h-80 overflow-auto">
            {list.length === 0 ? (
              <div className="text-center text-xs text-base-content/45 py-8">Brak powiadomień.</div>
            ) : list.slice(0, 30).map(item => {
              const unread = item.unread || !item.readAt;
              return (
                <button key={item.id} type="button" className={cx('w-full text-left px-3 py-2.5 border-b border-base-300/60 hover:bg-base-300/50', unread && 'bg-primary/5')} onClick={() => { void markNotificationRead(item.id); }}>
                  <div className="flex items-start gap-2">
                    <span className={cx('mt-1 w-2 h-2 rounded-full shrink-0', unread ? 'bg-primary' : 'bg-base-content/20')} />
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="text-xs font-medium truncate">{item.title || item.type || 'Powiadomienie'}</span>
                        {item.level && <span className={cx('badge badge-xs', item.level === 'error' || item.level === 'critical' ? 'badge-error' : item.level === 'warning' ? 'badge-warning' : 'badge-ghost')}>{item.level}</span>}
                      </div>
                      {item.detail && <div className="text-[11px] text-base-content/55 mt-0.5 break-words">{item.detail}</div>}
                      <div className="text-[10px] text-base-content/40 mt-1">{item.module ? `${item.module} • ` : ''}{formatDate(item.createdAt || item.timestamp, 'short')}</div>
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
          <div className="flex items-center justify-between gap-1 px-3 py-2 border-t border-base-300">
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => void markAllNotificationsRead()}><CheckCheck size={13} /> Oznacz wszystkie</button>
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => void clearReadNotifications()}><Trash2 size={13} /> Wyczyść przeczytane</button>
          </div>
        </div>
      )}
    </div>
  );
}

function UserMenu() {
  const { user, guild, preferences, updatePreferences, logout } = useApp();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const handler = (event: MouseEvent) => { if (ref.current && !ref.current.contains(event.target as Node)) setOpen(false); };
    window.addEventListener('mousedown', handler);
    return () => window.removeEventListener('mousedown', handler);
  }, []);
  const mode = preferences.themeMode;
  const cycleMode = () => {
    const next = mode === 'system' ? 'light' : mode === 'light' ? 'dark' : 'system';
    void updatePreferences({ themeMode: next });
  };
  return (
    <div className="relative flex items-center gap-1.5" ref={ref}>
      <button type="button" className="btn btn-ghost btn-sm btn-circle" onClick={cycleMode} title={`Motyw: ${mode}`} aria-label="Zmień tryb motywu">
        {mode === 'light' ? <Palette size={16} /> : mode === 'dark' ? <Palette size={16} /> : <Palette size={16} />}
      </button>
      <button type="button" className="btn btn-ghost btn-sm px-2 gap-2" onClick={() => setOpen(value => !value)} aria-expanded={open}>
        {user?.avatar ? <img src={user.avatar} alt="" className="w-6 h-6 rounded-full object-cover" /> : <span className="avatar placeholder"><span className="bg-primary text-primary-content rounded-full w-6 flex items-center justify-center text-xs">{user?.username?.slice(0, 1).toUpperCase() || 'P'}</span></span>}
        <span className="hidden sm:inline text-xs font-medium max-w-28 truncate">{user?.username || 'Użytkownik'}</span>
        <ChevronDown size={13} />
      </button>
      {open && (
        <div className="absolute right-0 top-10 z-50 w-64 panel shadow-2xl p-2">
          <div className="px-2 py-2 border-b border-base-300 mb-1">
            <div className="font-semibold text-sm truncate">{user?.username}</div>
            <div className="text-[11px] text-base-content/50 truncate">ID {user?.id} {guild ? `• ${guild.name}` : ''}</div>
            <div className="text-[10px] text-base-content/40 mt-0.5">Poziom dostępu: {guild?.level || user?.level || '—'}</div>
          </div>
          <Link to="/appearance" className="app-nav-item" onClick={() => setOpen(false)}><Palette size={14} /> Personalization Studio</Link>
          <Link to="/config" className="app-nav-item" onClick={() => setOpen(false)}><Settings size={14} /> Konfiguracja</Link>
          <a href="/legacy.html" target="_blank" rel="noreferrer" className="app-nav-item"><ExternalLink size={14} /> Legacy Dashboard</a>
          <button type="button" className="app-nav-item" onClick={() => { setOpen(false); void logout(); }}><LogOut size={14} /> Wyloguj</button>
        </div>
      )}
    </div>
  );
}

function Toasts() {
  const { toasts, dismissToast } = useApp();
  return (
    <div className="fixed right-4 bottom-4 z-[90] flex flex-col gap-2 max-w-sm" aria-live="polite">
      {toasts.map(toast => (
        <div key={toast.id} className={cx('alert shadow-lg text-xs py-2.5', toast.kind === 'success' ? 'alert-success' : toast.kind === 'error' ? 'alert-error' : 'alert-info')} role="status">
          {toast.kind === 'success' ? <Check size={14} /> : toast.kind === 'error' ? <AlertTriangle size={14} /> : <Info size={14} />}
          <span className="grow">{toast.message}</span>
          <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => dismissToast(toast.id)} aria-label="Zamknij"><X size={12} /></button>
        </div>
      ))}
    </div>
  );
}

function MobileDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') onClose(); };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div className="fixed inset-0 z-[70] lg:hidden">
      <div className="absolute inset-0 bg-black/55" onClick={onClose} />
      <aside className="absolute left-0 top-0 bottom-0 w-[min(310px,88vw)] app-sidebar flex" role="dialog" aria-modal="true" aria-label="Nawigacja">
        <div className="flex items-center justify-between px-3 py-2.5 border-b border-base-300">
          <span className="font-semibold text-sm">Pookie-chan</span>
          <button type="button" className="btn btn-ghost btn-xs btn-circle" onClick={onClose} aria-label="Zamknij nawigację"><X size={14} /></button>
        </div>
        <SidebarContent onNavigate={onClose} mobile />
      </aside>
    </div>
  );
}

export function Shell() {
  const { guild, selectedGuildId, guilds, selectGuild, setPaletteOpen, preferences, updatePreferences } = useApp();
  const location = useLocation();
  const [mobileOpen, setMobileOpen] = useState(false);
  const current = findNavItem(location.pathname);
  const crumbs = breadcrumbsFor(location.pathname, guild?.name);

  useEffect(() => {
    const path = location.pathname === '/' ? '/' : location.pathname;
    if (preferences.sidebarRecent[0] === path) return;
    const next = [path, ...preferences.sidebarRecent.filter(item => item !== path)].slice(0, 12);
    void updatePreferences({ sidebarRecent: next });
  }, [location.pathname]);

  useEffect(() => {
    document.title = `${current?.label || 'Dashboard'} — Pookie-chan`;
  }, [current]);

  return (
    <div className="app-shell" data-collapsed={preferences.sidebarCollapsed}>
      <aside className="app-sidebar hidden lg:flex">
        <div className="flex items-center gap-2 px-3.5 py-3 border-b border-base-300">
          <img src="/brand/astodash-icon-32.png?v=2" alt="" className="w-7 h-7 rounded-lg" onError={event => { (event.target as HTMLImageElement).style.display = 'none'; }} />
          {!preferences.sidebarCollapsed && (
            <div className="min-w-0">
              <div className="font-semibold text-sm leading-tight truncate">Pookie-chan</div>
              <div className="text-[10px] text-base-content/45 truncate">Control Center 3.0</div>
            </div>
          )}
        </div>
        <SidebarContent />
      </aside>
      <div className="app-main min-w-0">
        <header className="app-topbar">
          <div className="flex items-center gap-2 px-3.5 py-2.5">
            <button type="button" className="btn btn-ghost btn-sm btn-square lg:hidden" onClick={() => setMobileOpen(true)} aria-label="Otwórz nawigację"><Menu size={18} /></button>
            <nav aria-label="Breadcrumbs" className="hidden sm:flex items-center gap-1 text-xs text-base-content/55 min-w-0">
              {crumbs.map((crumb, index) => (
                <React.Fragment key={`${crumb.label}-${index}`}>
                  {index > 0 && <ChevronRight size={12} className="text-base-content/30 shrink-0" />}
                  <span className={cx('truncate max-w-44', index === crumbs.length - 1 && 'text-base-content/85 font-medium')}>{crumb.label}</span>
                </React.Fragment>
              ))}
            </nav>
            <div className="sm:hidden font-semibold text-sm truncate">{current?.label || 'Dashboard'}</div>
            <div className="grow" />
            <button type="button" className="btn btn-sm btn-outline gap-2 max-w-md hidden md:flex" onClick={() => setPaletteOpen(true)} aria-label="Otwórz globalne wyszukiwanie">
              <Search size={14} /> <span className="text-base-content/50 text-xs font-normal truncate">Szukaj w dashboardzie…</span>
              <kbd className="kbd kbd-xs ml-auto">Ctrl K</kbd>
            </button>
            <button type="button" className="btn btn-ghost btn-sm btn-square md:hidden" onClick={() => setPaletteOpen(true)} aria-label="Szukaj"><Search size={17} /></button>
            {guilds.length > 1 && (
              <select className="select select-bordered select-xs max-w-40 hidden sm:block" value={selectedGuildId} onChange={event => selectGuild(event.target.value)} aria-label="Wybór serwera">
                {guilds.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
              </select>
            )}
            <SystemStatusPill />
            <NotificationBell />
            <UserMenu />
          </div>
        </header>
        <main className="app-content">
          <Outlet />
        </main>
      </div>
      <MobileDrawer open={mobileOpen} onClose={() => setMobileOpen(false)} />
      <CommandPalette />
      <UserInspectorHost />
      <Toasts />
    </div>
  );
}
