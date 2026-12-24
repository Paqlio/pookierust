import React, { useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  Activity, Bell, BookOpen, Bot, Boxes, Command, ExternalLink, FileText, FlaskConical, Gavel, Gift,
  Hash, History, LayoutDashboard, Loader2, MessageSquare, Package, Palette, Receipt, Search, Settings,
  Shield, Sparkles, Tag, Terminal, Users, Wallet, X,
} from 'lucide-react';
import { useApp } from '../lib/store';
import { ALL_NAV_ITEMS, QUICK_ACTIONS, canAccess, findNavItem } from '../lib/nav';
import { useDebouncedValue } from '../lib/api';
import { api, ApiError } from '../lib/api';

interface ResultItem {
  id: string;
  category: string;
  label: string;
  description?: string;
  icon?: React.ReactNode;
  path?: string;
  action?: () => void;
  meta?: React.ReactNode;
}

const CATEGORY_LABELS: Record<string, string> = {
  quick: 'Szybkie akcje',
  pages: 'Podstrony',
  users: 'Użytkownicy',
  channels: 'Kanały',
  roles: 'Role',
  commands: 'Komendy',
  anime: 'Postacie anime',
  items: 'Przedmioty',
  auctions: 'Aukcje',
  quests: 'Zadania',
  transactions: 'Transakcje',
  moderation: 'Moderacja',
  automations: 'Automatyzacje',
  settings: 'Ustawienia',
  audit: 'Audyt',
  events: 'Zdarzenia członków',
  tickets: 'Tickety',
  giveaways: 'Giveaway',
  polls: 'Ankiety',
  suggestions: 'Propozycje',
  questions: 'Pytania',
};

const CATEGORY_ICONS: Record<string, React.ReactNode> = {
  quick: <Command size={14} />, pages: <LayoutDashboard size={14} />, users: <Users size={14} />,
  channels: <Hash size={14} />, roles: <Tag size={14} />, commands: <Terminal size={14} />,
  anime: <Sparkles size={14} />, items: <Package size={14} />, auctions: <Gavel size={14} />,
  quests: <BookOpen size={14} />, transactions: <Receipt size={14} />, moderation: <Shield size={14} />,
  automations: <Bot size={14} />, settings: <Settings size={14} />, audit: <History size={14} />,
  events: <Activity size={14} />, tickets: <MessageSquare size={14} />, giveaways: <Gift size={14} />,
  polls: <FileText size={14} />, suggestions: <MessageSquare size={14} />, questions: <BookOpen size={14} />,
};

const RECENT_KEY = 'pookie:recent-searches';

export function CommandPalette() {
  const { paletteOpen, setPaletteOpen, selectedGuildId, hasPermission, pushToast, notifications } = useApp();
  const navigate = useNavigate();
  const [query, setQuery] = useState('');
  const debounced = useDebouncedValue(query, 220);
  const [searchData, setSearchData] = useState<any>(null);
  const [settingsResults, setSettingsResults] = useState<any[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recent, setRecent] = useState<string[]>(() => {
    try { return JSON.parse(localStorage.getItem(RECENT_KEY) || '[]'); } catch { return []; }
  });
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!paletteOpen) return;
    setQuery('');
    setActiveIndex(0);
    setError(null);
    window.setTimeout(() => inputRef.current?.focus(), 30);
  }, [paletteOpen]);

  useEffect(() => {
    if (!paletteOpen) return;
    const controller = new AbortController();
    const raw = debounced.trim();
    if (raw.length < 2) {
      setSearchData(null);
      setSettingsResults([]);
      setLoading(false);
      setError(null);
      return;
    }
    setLoading(true);
    setError(null);
    const tasks: Promise<any>[] = [
      api<any>(`/api/v1/guilds/${selectedGuildId}/search?q=${encodeURIComponent(raw)}`, { signal: controller.signal }),
    ];
    if (hasPermission('config.view')) {
      tasks.push(api<any>(`/api/v1/guilds/${selectedGuildId}/config/search?q=${encodeURIComponent(raw)}`, { signal: controller.signal }).catch(() => ({ items: [] })));
    } else {
      tasks.push(Promise.resolve({ items: [] }));
    }
    Promise.all(tasks)
      .then(([search, settings]) => {
        if (controller.signal.aborted) return;
        setSearchData(search);
        setSettingsResults(Array.isArray(settings?.items) ? settings.items.slice(0, 20) : []);
      })
      .catch(err => {
        if (controller.signal.aborted || err?.name === 'AbortError') return;
        if (err instanceof ApiError && err.status === 403) {
          setSearchData(null);
          setSettingsResults([]);
          setError('Wyszukiwanie globalne wymaga dostępu do modułów. Wyświetlam tylko podstrony i szybkie akcje.');
        } else setError(err instanceof Error ? err.message : 'Błąd wyszukiwania.');
      })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [debounced, paletteOpen, selectedGuildId, hasPermission]);

  const items = useMemo<ResultItem[]>(() => {
    const raw = query.trim().toLowerCase();
    const out: ResultItem[] = [];
    const recentQueries = recent.filter(value => raw === '' || value.toLowerCase().includes(raw));
    for (const value of recentQueries.slice(0, 5)) {
      out.push({ id: `recent:${value}`, category: 'quick', label: `Szukaj: ${value}`, description: 'Ostatnie wyszukiwanie', icon: <Search size={14} />, action: () => setQuery(value) });
    }
    for (const action of QUICK_ACTIONS) {
      if (!raw || action.label.toLowerCase().includes(raw) || action.keywords.some(keyword => keyword.includes(raw) || raw.includes(keyword))) {
        if (!raw || action.path === '/appearance' || hasPermission(findNavItem(action.path)?.permission)) {
          out.push({ id: action.id, category: 'quick', label: action.label, description: 'Szybka akcja', icon: <action.icon size={14} />, path: action.path });
        }
      }
    }
    for (const item of ALL_NAV_ITEMS) {
      if (!canAccess(item, hasPermission('dashboard.view') ? undefined : [])) {
        // canAccess with undefined skips permission check; we explicitly check unified permissions below.
      }
      if (item.permission && !hasPermission(item.permission)) continue;
      if (raw && !item.label.toLowerCase().includes(raw) && !item.description.toLowerCase().includes(raw) && !(item.keywords || []).some(keyword => keyword.includes(raw)) && !item.path.toLowerCase().includes(raw)) continue;
      out.push({ id: `page:${item.id}`, category: 'pages', label: item.label, description: item.description, icon: <item.icon size={14} />, path: item.path });
    }
    if (raw && searchData) {
      const map: Array<[string, string, (entry: any) => ResultItem]> = [
        ['users', 'users', entry => ({ id: `user:${entry.id}`, category: 'users', label: entry.name || entry.id, description: `${entry.role ? entry.role + ' • ' : ''}ID ${entry.id}`, icon: entry.avatar ? <img src={entry.avatar} alt="" className="w-4 h-4 rounded-full" /> : <Users size={14} />, path: `/members?user=${entry.id}` })],
        ['channels', 'channels', entry => ({ id: `channel:${entry.id}`, category: 'channels', label: `#${entry.name}`, description: `${entry.kind || 'kanał'} • ID ${entry.id}`, icon: <Hash size={14} />, path: `/permissions?channel=${entry.id}` })],
        ['roles', 'roles', entry => ({ id: `role:${entry.id}`, category: 'roles', label: entry.name, description: `ID ${entry.id}`, icon: <Tag size={14} />, path: `/permissions?role=${entry.id}` })],
        ['commands', 'commands', entry => ({ id: `command:${entry.id}`, category: 'commands', label: entry.name, description: entry.description, icon: <Terminal size={14} />, action: () => { void navigator.clipboard?.writeText(entry.name); pushToast(`Skopiowano ${entry.name} do schowka.`, 'success'); } })],
        ['anime', 'anime', entry => ({ id: `anime:${entry.id}`, category: 'anime', label: entry.name, description: `${entry.series || ''} • ${entry.rarity || ''}`, icon: <Sparkles size={14} />, path: `/anime?character=${entry.id}` })],
        ['items', 'items', entry => ({ id: `item:${entry.id}`, category: 'items', label: entry.name, description: `${entry.id} • ${entry.type || ''} • ${entry.rarity || ''}`, icon: <Package size={14} />, path: `/progression/items?item=${entry.id}` })],
        ['auctions', 'auctions', entry => ({ id: `auction:${entry.id}`, category: 'auctions', label: entry.name, description: `${entry.status || ''} • ID ${entry.id}`, icon: <Gavel size={14} />, path: `/progression/auctions?auction=${entry.id}` })],
        ['quests', 'quests', entry => ({ id: `quest:${entry.id}`, category: 'quests', label: entry.name, description: `${entry.id} • ${entry.difficulty || ''}`, icon: <BookOpen size={14} />, path: `/progression/quest-library?quest=${entry.id}` })],
        ['transactions', 'transactions', entry => ({ id: `tx:${entry.id}`, category: 'transactions', label: `${entry.amount} • ${entry.kind}`, description: `${entry.reason || ''} • ID ${entry.id}`, icon: <Receipt size={14} />, path: `/economy/transactions?tx=${entry.id}` })],
        ['moderation', 'moderation', entry => ({ id: `mod:${entry.id}`, category: 'moderation', label: `Ostrzeżenie: ${entry.reason}`, description: `Moderator ${entry.moderator} • użytkownik ${entry.userId}`, icon: <Shield size={14} />, path: `/members?user=${entry.userId}` })],
        ['automations', 'automations', entry => ({ id: `auto:${entry.id}`, category: 'automations', label: entry.name, description: `${entry.kind || ''} • ${entry.description || ''}`, icon: <Bot size={14} />, path: entry.kind === 'custom_command' ? '/custom-commands' : '/workflows' })],
        ['audit', 'audit', entry => ({ id: `audit:${entry.id}`, category: 'audit', label: entry.action || 'Akcja audytu', description: `${entry.module || ''} • ${entry.target || ''}`, icon: <History size={14} />, path: `/audit?q=${encodeURIComponent(entry.id || '')}` })],
        ['events', 'events', entry => ({ id: `event:${entry.id}`, category: 'events', label: `${entry.name} • ${entry.type}`, description: `ID ${entry.userId}`, icon: <Activity size={14} />, path: `/members?user=${entry.userId}` })],
        ['tickets', 'tickets', entry => ({ id: `ticket:${entry.id}`, category: 'tickets', label: `#${entry.name}`, description: entry.id, icon: <MessageSquare size={14} />, path: `/activity` })],
        ['giveaways', 'giveaways', entry => ({ id: `giveaway:${entry.id}`, category: 'giveaways', label: entry.prize, description: `Uczestnicy: ${entry.participants}`, icon: <Gift size={14} />, path: `/activity` })],
        ['polls', 'polls', entry => ({ id: `poll:${entry.id}`, category: 'polls', label: entry.question, description: entry.author, icon: <FileText size={14} />, path: `/activity` })],
        ['suggestions', 'suggestions', entry => ({ id: `sugg:${entry.id}`, category: 'suggestions', label: entry.content, description: `${entry.author} • ${entry.status}`, icon: <MessageSquare size={14} />, path: `/activity` })],
        ['questions', 'questions', entry => ({ id: `question:${entry.id}`, category: 'questions', label: entry.text, description: `${entry.category || ''} • ${entry.active ? 'aktywne' : 'nieaktywne'}`, icon: <BookOpen size={14} />, path: '/config' })],
      ];
      for (const [sourceKey, category, build] of map) {
        const list = Array.isArray(searchData[sourceKey]) ? searchData[sourceKey] : [];
        if (category === 'settings') continue;
        for (const entry of list) out.push(build(entry));
      }
    }
    for (const entry of settingsResults) {
      out.push({
        id: `setting:${entry.id}`, category: 'settings', label: entry.label || entry.key,
        description: `${entry.module || ''} • ${entry.description || ''}`,
        icon: <Settings size={14} />, path: `/config?setting=${encodeURIComponent(entry.key)}&module=${encodeURIComponent(entry.module || '')}`,
      });
    }
    return out;
  }, [query, recent, searchData, settingsResults, hasPermission, selectedGuildId, pushToast]);

  const grouped = useMemo(() => {
    const map = new Map<string, ResultItem[]>();
    for (const item of items) {
      if (!map.has(item.category)) map.set(item.category, []);
      map.get(item.category)!.push(item);
    }
    return Array.from(map.entries());
  }, [items]);

  const flatVisible = useMemo(() => {
    const visible: ResultItem[] = [];
    for (const [category, list] of grouped) {
      const limit = expanded[category] ? list.length : Math.min(5, list.length);
      visible.push(...list.slice(0, limit));
    }
    return visible;
  }, [grouped, expanded]);

  useEffect(() => {
    if (activeIndex >= flatVisible.length) setActiveIndex(0);
  }, [flatVisible.length, activeIndex]);

  const choose = (item: ResultItem) => {
    const raw = query.trim();
    if (raw.length >= 2) {
      const nextRecents = [raw, ...recent.filter(value => value !== raw)].slice(0, 8);
      setRecent(nextRecents);
      try { localStorage.setItem(RECENT_KEY, JSON.stringify(nextRecents)); } catch { /* ignore */ }
    }
    if (item.action) item.action();
    if (item.path) navigate(item.path);
    setPaletteOpen(false);
  };

  useEffect(() => {
    if (!paletteOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); setPaletteOpen(false); }
      if (event.key === 'ArrowDown') { event.preventDefault(); setActiveIndex(index => Math.min(flatVisible.length - 1, index + 1)); }
      if (event.key === 'ArrowUp') { event.preventDefault(); setActiveIndex(index => Math.max(0, index - 1)); }
      if (event.key === 'Enter') {
        event.preventDefault();
        const item = flatVisible[activeIndex];
        if (item) choose(item);
        else if (query.trim().length >= 2) {
          const nextRecents = [query.trim(), ...recent.filter(value => value !== query.trim())].slice(0, 8);
          setRecent(nextRecents);
          try { localStorage.setItem(RECENT_KEY, JSON.stringify(nextRecents)); } catch { /* ignore */ }
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  useEffect(() => {
    const node = listRef.current?.querySelector<HTMLElement>(`[data-index="${activeIndex}"]`);
    node?.scrollIntoView({ block: 'nearest' });
  }, [activeIndex]);

  if (!paletteOpen) return null;
  let runningIndex = -1;
  return (
    <div className="app-command-overlay" onMouseDown={event => { if (event.target === event.currentTarget) setPaletteOpen(false); }}>
      <div className="app-command-box" role="dialog" aria-modal="true" aria-label="Globalne wyszukiwanie i paleta komend">
        <div className="flex items-center gap-2 px-4 py-3 border-b border-base-300">
          <Search size={16} className="text-base-content/50" />
          <input
            ref={inputRef}
            value={query}
            onChange={event => { setQuery(event.target.value); setActiveIndex(0); }}
            className="grow bg-transparent outline-none text-sm"
            placeholder="Szukaj podstron, użytkowników, przedmiotów, aukcji, ustawień…"
            aria-label="Globalne wyszukiwanie"
            autoComplete="off"
            spellCheck={false}
          />
          {loading && <Loader2 size={15} className="animate-spin text-base-content/45" />}
          <kbd className="kbd kbd-sm">Esc</kbd>
          <button type="button" className="btn btn-ghost btn-xs btn-circle" onClick={() => setPaletteOpen(false)} aria-label="Zamknij wyszukiwarkę"><X size={14} /></button>
        </div>
        {error && <div className="px-4 py-2 text-[11px] text-warning border-b border-base-300">{error}</div>}
        <div className="overflow-auto p-2" ref={listRef}>
          {flatVisible.length === 0 && !loading ? (
            <div className="text-center py-10 text-sm text-base-content/50">
              {query.trim().length < 2 ? 'Wpisz co najmniej 2 znaki, aby wyszukać w modułach serwera.' : 'Brak wyników spełniających kryteria.'}
            </div>
          ) : null}
          {grouped.map(([category, list]) => {
            const limit = expanded[category] ? list.length : Math.min(5, list.length);
            const visible = list.slice(0, limit);
            return (
              <div key={category} className="mb-2">
                <div className="flex items-center justify-between px-2 py-1 text-[10px] uppercase tracking-wider text-base-content/45">
                  <span className="flex items-center gap-1.5">{CATEGORY_ICONS[category] || <Search size={12} />} {CATEGORY_LABELS[category] || category}</span>
                  <span>{list.length}</span>
                </div>
                {visible.map(item => {
                  runningIndex += 1;
                  const idx = runningIndex;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      data-index={idx}
                      className={`w-full flex items-center gap-3 rounded-lg px-3 py-2 text-left ${idx === activeIndex ? 'bg-base-300' : 'hover:bg-base-300/60'}`}
                      onMouseEnter={() => setActiveIndex(idx)}
                      onClick={() => choose(item)}
                    >
                      <span className="w-7 h-7 rounded-md bg-base-300/80 flex items-center justify-center shrink-0 text-base-content/70">{item.icon}</span>
                      <span className="min-w-0 grow">
                        <span className="block text-sm font-medium truncate">{item.label}</span>
                        {item.description && <span className="block text-[11px] text-base-content/55 truncate">{item.description}</span>}
                      </span>
                      {item.path && <ExternalLink size={12} className="text-base-content/30 shrink-0" />}
                    </button>
                  );
                })}
                {list.length > 5 && (
                  <button type="button" className="btn btn-ghost btn-xs ml-2" onClick={() => setExpanded(prev => ({ ...prev, [category]: !prev[category] }))}>
                    {expanded[category] ? 'Zwiń' : `Pokaż wszystkie (${list.length})`}
                  </button>
                )}
              </div>
            );
          })}
        </div>
        <div className="flex items-center justify-between gap-2 border-t border-base-300 px-4 py-2 text-[10px] text-base-content/45">
          <span><kbd className="kbd kbd-xs">↑</kbd> <kbd className="kbd kbd-xs">↓</kbd> nawigacja • <kbd className="kbd kbd-xs">Enter</kbd> wybierz</span>
          <span className="flex items-center gap-1"><Bell size={11} /> Nieprzeczytane powiadomienia: {notifications.filter(item => item.unread || !item.readAt).length}</span>
        </div>
      </div>
    </div>
  );
}
