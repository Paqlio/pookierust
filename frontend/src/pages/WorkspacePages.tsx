import React, { useEffect, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import {
  Activity, ArrowDownRight, ArrowUpRight, Bell, CalendarRange, CheckCheck, Download, Filter, Info,
  RefreshCw, Search, Trash2, TrendingUp, Users,
} from 'lucide-react';
import { useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatMs, formatNumber, formatPercent, toCsv } from '../lib/format';
import {
  ActivityTimeline, BarChart, ChartContainer, DataTable, DetailDrawer, EmptyState, ErrorState, FilterBar,
  JsonBlock, LineChart, LoadingState, Notice, PageHeader, SearchInput, StatCard,
} from '../components/ui';

export function ActivityPage() {
  const { selectedGuildId, hasPermission } = useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [filters, setFilters] = useState({
    category: searchParams.get('category') || '', module: searchParams.get('module') || '', q: searchParams.get('q') || '',
    userId: searchParams.get('userId') || '', from: searchParams.get('from') || '', to: searchParams.get('to') || '',
  });
  const [selected, setSelected] = useState<any>(null);
  const query = new URLSearchParams();
  query.set('limit', '200');
  if (filters.category) query.set('category', filters.category);
  if (filters.module) query.set('module', filters.module);
  if (filters.q) query.set('q', filters.q);
  if (filters.userId) query.set('userId', filters.userId);
  if (filters.from) query.set('from', String(Math.floor(new Date(filters.from + 'T00:00:00').getTime() / 1000)));
  if (filters.to) query.set('to', String(Math.floor(new Date(filters.to + 'T23:59:59').getTime() / 1000)));
  const apiState = useApi<any>(selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/activity?${query.toString()}` : null, { live: true });
  const items = apiState.data?.items || [];
  const categories: string[] = apiState.data?.categories || [];
  const apply = () => {
    const next = new URLSearchParams(searchParams);
    for (const [key, value] of Object.entries(filters)) { if (value) next.set(key, value); else next.delete(key); }
    setSearchParams(next, { replace: true });
  };
  useEffect(() => { apply(); }, [filters.category, filters.module, filters.userId]);
  const reset = () => setFilters({ category: '', module: '', q: '', userId: '', from: '', to: '' });
  const exportJson = () => downloadFile(`activity-${new Date().toISOString().slice(0, 10)}.json`, JSON.stringify(items, null, 2));
  const exportCsv = () => downloadFile(`activity-${new Date().toISOString().slice(0, 10)}.csv`, toCsv(items.map((item: any) => ({ id: item.id, timestamp: item.timestamp, category: item.category, module: item.module, type: item.type, title: item.title, detail: item.detail, userId: item.userId || '' })), ['timestamp', 'category', 'module', 'type', 'title', 'detail', 'userId']), 'text/csv');
  if (!hasPermission('dashboard.view') && !hasPermission('audit.view')) return <ErrorState permission />;
  return (
    <div>
      <PageHeader title="Global Activity Timeline" description="Wspólna oś czasu zdarzeń z audytu, ekonomii, ekwipunku, aukcji, zadań i moderacji. Filtry są synchronizowane z adresem URL, więc widok można udostępnić."
        actions={<>
          <button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={exportJson}><Download size={14} /> JSON</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={exportCsv}><Download size={14} /> CSV</button>
        </>} />
      <FilterBar onReset={reset}>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Kategoria</span><select className="select select-bordered select-sm" value={filters.category} onChange={event => setFilters({ ...filters, category: event.target.value })}><option value="">Wszystkie</option>{categories.map(category => <option key={category} value={category}>{category}</option>)}</select></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Moduł</span><input className="input input-bordered input-sm w-36" placeholder="np. economy" value={filters.module} onChange={event => setFilters({ ...filters, module: event.target.value })} /></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Użytkownik (ID)</span><input className="input input-bordered input-sm w-44" placeholder="ID Discord" value={filters.userId} onChange={event => setFilters({ ...filters, userId: event.target.value })} /></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Od</span><input type="date" className="input input-bordered input-sm" value={filters.from} onChange={event => setFilters({ ...filters, from: event.target.value })} /></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Do</span><input type="date" className="input input-bordered input-sm" value={filters.to} onChange={event => setFilters({ ...filters, to: event.target.value })} /></label>
        <div className="grow min-w-48"><span className="label-text text-[11px] mb-1 block">Szukaj</span><SearchInput value={filters.q} onChange={value => setFilters({ ...filters, q: value })} placeholder="Tytuł, powód, ID…" onClear={apply} /></div>
        <button type="button" className="btn btn-primary btn-sm" onClick={apply}><Filter size={13} /> Zastosuj</button>
      </FilterBar>
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : apiState.loading && !apiState.data ? <LoadingState /> : items.length === 0 ? (
        <EmptyState title="Brak zdarzeń" description="Nie znaleziono zdarzeń dla wybranych filtrów. Zmniejsz zakres czasu lub wyczyść filtry." />
      ) : (
        <div className="panel p-4">
          <div className="text-xs text-base-content/50 mb-3">Wyświetlono {items.length} z {apiState.data.total} zdarzeń.</div>
          <ActivityTimeline items={items} onSelect={setSelected} />
        </div>
      )}
      <DetailDrawer open={Boolean(selected)} onClose={() => setSelected(null)} title={selected?.title || 'Szczegóły zdarzenia'} subtitle={selected ? formatDate(selected.timestamp, 'long') : ''}>
        {selected && (
          <>
            <div className="flex flex-wrap gap-1.5"><span className="badge badge-primary badge-sm">{selected.category}</span><span className="badge badge-outline badge-sm">{selected.module}</span><span className="badge badge-ghost badge-sm">{selected.type}</span></div>
            {selected.detail && <p className="text-sm text-base-content/75">{selected.detail}</p>}
            <div className="grid grid-cols-2 gap-2 text-xs">
              <div className="panel-subtle p-2.5"><div className="text-base-content/45">ID zdarzenia</div><code className="break-all">{selected.id}</code></div>
              <div className="panel-subtle p-2.5"><div className="text-base-content/45">Użytkownik</div>{selected.userId || '—'}</div>
              <div className="panel-subtle p-2.5"><div className="text-base-content/45">Wykonawca</div>{selected.actorId || '—'}</div>
              <div className="panel-subtle p-2.5"><div className="text-base-content/45">Czas</div>{formatDate(selected.timestamp, 'long')}</div>
            </div>
            {selected.userId && <button type="button" className="btn btn-sm btn-outline" onClick={() => window.dispatchEvent(new CustomEvent('pookie:inspect-user', { detail: selected.userId }))}><Users size={14} /> Otwórz inspektora użytkownika</button>}
            <JsonBlock value={selected} />
          </>
        )}
      </DetailDrawer>
    </div>
  );
}

const PERIODS: Array<[string, string]> = [
  ['today', 'Dzisiaj'], ['yesterday', 'Wczoraj'], ['last_7_days', 'Ostatnie 7 dni'], ['last_30_days', 'Ostatnie 30 dni'],
  ['last_90_days', 'Ostatnie 90 dni'], ['this_week', 'Ten tydzień'], ['this_month', 'Ten miesiąc'], ['custom', 'Własny zakres'],
];

function delta(current: number, previous?: number | null): { value: string; positive: boolean; available: boolean } {
  if (previous === null || previous === undefined || !Number.isFinite(Number(previous))) return { value: 'brak porównania', positive: true, available: false };
  const prev = Number(previous);
  if (prev === 0 && current === 0) return { value: '0%', positive: true, available: true };
  if (prev === 0) return { value: 'nowy ruch', positive: true, available: true };
  const change = (current - prev) / prev;
  return { value: `${change >= 0 ? '+' : ''}${(change * 100).toFixed(1)}%`, positive: change >= 0, available: true };
}

export function AnalyticsPage() {
  const { selectedGuildId, hasPermission } = useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [period, setPeriod] = useState(searchParams.get('period') || 'last_7_days');
  const [from, setFrom] = useState(searchParams.get('from') || '');
  const [to, setTo] = useState(searchParams.get('to') || '');
  const query = new URLSearchParams({ period });
  if (period === 'custom') { if (from) query.set('from', from); if (to) query.set('to', to); }
  const apiState = useApi<any>(selectedGuildId && hasPermission('analytics.view') ? `/api/v1/guilds/${selectedGuildId}/analytics?${query.toString()}` : null, { live: true });
  useEffect(() => {
    const next = new URLSearchParams(searchParams); next.set('period', period);
    if (period === 'custom') { if (from) next.set('from', from); if (to) next.set('to', to); } else { next.delete('from'); next.delete('to'); }
    setSearchParams(next, { replace: true });
  }, [period, from, to]);
  if (!hasPermission('analytics.view')) return <ErrorState permission />;
  const data = apiState.data || {};
  const totals = data.totals || data;
  const previous = data.previous?.totals || data.previous || null;
  const activity: any[] = Array.isArray(data.activity) ? data.activity : [];
  const hasActivity = activity.some(point => Number(point.messages || 0) > 0 || Number(point.voiceSeconds || 0) > 0);
  const topUsers: any[] = data.topActive || data.topMessages || data.users || [];
  const topMessages: any[] = data.topMessages || [];
  const topVoice: any[] = data.topVoice || [];
  const messagePoints = activity.map(point => ({ label: String(point.date || '').slice(5), value: Number(point.messages || 0) }));
  const voicePoints = activity.map(point => ({ label: String(point.date || '').slice(5), value: Math.round(Number(point.voiceSeconds || 0) / 60) }));
  const kpis = [
    ['Wiadomości', formatNumber(totals.messages), totals.messages, previous?.messages],
    ['Czas voice', formatMs(Number(totals.voiceSeconds || 0) * 1000), totals.voiceSeconds, previous?.voiceSeconds],
    ['Aktywni użytkownicy', formatNumber(totals.activeUsers), totals.activeUsers, previous?.activeUsers],
    ['Nowi członkowie', formatNumber(totals.joins), totals.joins, previous?.joins],
    ['Odejścia', formatNumber(totals.leaves), totals.leaves, previous?.leaves],
    ['Zdobyte XP', formatNumber(totals.xp ?? totals.totalXp), totals.xp ?? totals.totalXp, previous?.xp ?? previous?.totalXp],
    ['Reakcje', formatNumber(totals.reactionsGiven), totals.reactionsGiven, previous?.reactionsGiven],
    ['Poziomy', formatNumber(totals.levels), totals.levels, previous?.levels],
  ] as const;
  const exportData = () => downloadFile(`analytics-${period}-${new Date().toISOString().slice(0, 10)}.json`, JSON.stringify(data, null, 2));
  const exportCsv = () => downloadFile(`analytics-activity-${period}.csv`, toCsv(activity.map(point => ({ date: point.date, messages: point.messages, voiceMinutes: Math.round(Number(point.voiceSeconds || 0) / 60) })), ['date', 'messages', 'voiceMinutes']), 'text/csv');
  return (
    <div>
      <PageHeader title="Analytics" description="Ujednolicona analityka aktywności z porównaniem do poprzedniego okresu, wykresami i eksportem. Brak danych jest rozróżniany od wartości zero."
        actions={<>
          <button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={exportData}><Download size={14} /> JSON</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={exportCsv}><Download size={14} /> CSV</button>
        </>} />
      <FilterBar>
        <div className="flex flex-wrap items-center gap-1.5">
          {PERIODS.map(([value, label]) => <button key={value} type="button" className={cx('btn btn-xs', period === value ? 'btn-primary' : 'btn-outline')} onClick={() => setPeriod(value)}>{label}</button>)}
        </div>
        {period === 'custom' && (
          <>
            <label className="form-control"><span className="label-text text-[11px] mb-1">Od</span><input type="date" className="input input-bordered input-sm" value={from} onChange={event => setFrom(event.target.value)} /></label>
            <label className="form-control"><span className="label-text text-[11px] mb-1">Do</span><input type="date" className="input input-bordered input-sm" value={to} onChange={event => setTo(event.target.value)} /></label>
          </>
        )}
        <div className="ml-auto text-xs text-base-content/50 flex items-center gap-1.5"><CalendarRange size={13} /> {data.periodLabel || data.period?.label || '—'}</div>
      </FilterBar>
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : apiState.loading && !apiState.data ? <LoadingState /> : (
        <>
          {!hasActivity && activity.length === 0 && <Notice kind="info">Brak zebranych danych aktywności dla wybranego okresu — nie oznacza to, że aktywność wynosiła zero; analityka mogła nie mieć jeszcze danych.</Notice>}
          <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2.5 mb-3">
            {kpis.map(([label, value, current, prev]) => {
              const change = delta(Number(current || 0), prev as any);
              return <StatCard key={label} label={label} value={value} trend={change.available ? <span className={cx('inline-flex items-center gap-0.5', change.positive ? 'text-success' : 'text-error')}>{change.positive ? <ArrowUpRight size={11} /> : <ArrowDownRight size={11} />}{change.value}</span> : <span className="text-base-content/40">brak porównania</span>} hint={data.period?.label || 'okres bieżący'} />;
            })}
          </div>
          <div className="grid lg:grid-cols-2 gap-3 mb-3">
            <ChartContainer title="Wiadomości w czasie" subtitle="Dzienne lub miesięczne grupowanie zależnie od długości okresu" loading={apiState.loading && !apiState.data} empty={!hasActivity}>
              <LineChart points={messagePoints} />
            </ChartContainer>
            <ChartContainer title="Voice w czasie (minuty)" subtitle="Rzeczywisty czas kanałów głosowych" loading={apiState.loading && !apiState.data} empty={!hasActivity}>
              <LineChart points={voicePoints} />
            </ChartContainer>
            <ChartContainer title="Najaktywniejsi użytkownicy" subtitle="Ranking według aktywności" empty={topUsers.length === 0} height={190}>
              <BarChart data={topUsers.slice(0, 10).map(user => ({ label: user.name || user.id, value: Number(user.totalXp || user.xp || user.messages || 0) }))} />
            </ChartContainer>
            <ChartContainer title="Kanały tekstowe" subtitle="Największa liczba wiadomości" empty={!(data.textChannels || []).length} height={190}>
              <BarChart data={(data.textChannels || []).slice(0, 10).map((channel: any) => ({ label: channel.name || channel.id, value: Number(channel.messages || 0) }))} />
            </ChartContainer>
          </div>
          <DataTable tableId="analytics-users" rows={topUsers} rowKey={(row: any) => String(row.id || row.rank)} columns={[
            { key: 'rank', header: '#', width: 50 }, { key: 'name', header: 'Użytkownik', render: (row: any) => <button type="button" className="link link-hover text-left" onClick={() => window.dispatchEvent(new CustomEvent('pookie:inspect-user', { detail: row.id }))}>{row.name || row.id}</button> },
            { key: 'messages', header: 'Wiadomości', align: 'right', sortable: true }, { key: 'voiceSeconds', header: 'Voice', align: 'right', render: (row: any) => formatMs(Number(row.voiceSeconds || 0) * 1000) },
            { key: 'totalXp', header: 'XP', align: 'right', render: (row: any) => formatNumber(row.totalXp || row.xp) },
            { key: 'activeDays', header: 'Aktywne dni', align: 'right' }, { key: 'topTextChannelName', header: 'Top kanał', render: (row: any) => row.topTextChannelName || row.topTextChannel || '—' },
          ]} emptyTitle="Brak danych użytkowników" emptyHint="Analityka nie ma jeszcze użytkowników w wybranym okresie." />
          <div className="grid lg:grid-cols-2 gap-3 mt-3">
            <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Top kanały głosowe</h3><DataTable tableId="analytics-voice-channels" rows={data.voiceChannels || []} rowKey={(row: any) => String(row.id)} columns={[{ key: 'name', header: 'Kanał', render: (row: any) => row.name || row.id }, { key: 'voiceSeconds', header: 'Czas', align: 'right', render: (row: any) => formatMs(Number(row.voiceSeconds || 0) * 1000) }]} emptyTitle="Brak danych voice" /></div>
            <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Podsumowanie porównania</h3>{previous ? <div className="space-y-1.5 text-xs">{kpis.slice(0, 6).map(([label, , current, prev]) => { const change = delta(Number(current || 0), prev as any); return <div key={label} className="flex items-center justify-between gap-2 border-b border-base-300/50 pb-1"><span>{label}</span><span className="tabular-nums text-base-content/60">{formatNumber(prev)} → <b>{formatNumber(current)}</b> <span className={change.positive ? 'text-success' : 'text-error'}>{change.available ? change.value : ''}</span></span></div>; })}</div> : <div className="text-xs text-base-content/50">Backend nie udostępnił poprzedniego okresu dla wybranego zakresu.</div>}</div>
          </div>
        </>
      )}
    </div>
  );
}

export function NotificationsPage() {
  const { notifications, unreadNotifications, markNotificationRead, markAllNotificationsRead, clearReadNotifications, preferences, updatePreferences, refreshNotifications } = useApp();
  const [filter, setFilter] = useState<'all' | 'unread'>('all');
  const [level, setLevel] = useState('');
  const [search, setSearch] = useState('');
  const list = notifications.filter(item => (filter === 'all' || item.unread || !item.readAt) && (!level || item.level === level) && (!search || `${item.title || ''} ${item.detail || ''} ${item.module || ''}`.toLowerCase().includes(search.toLowerCase())));
  const prefs = preferences.notificationPreferences || {};
  const togglePref = (key: string) => void updatePreferences({ notificationPreferences: { ...prefs, [key]: !prefs[key] } });
  const linkFor = (item: any): string => {
    const module = String(item.module || '').toLowerCase();
    if (module.includes('config')) return '/config';
    if (module.includes('economy') || module.includes('marketplace')) return '/economy';
    if (module.includes('auction')) return '/progression/auctions';
    if (module.includes('quest')) return '/progression/quests';
    if (module.includes('moderation') || module.includes('automod')) return '/moderation';
    if (module.includes('backup') || module.includes('release')) return '/diagnostics';
    if (module.includes('job') || module.includes('scheduler')) return '/developer';
    return '/activity';
  };
  return (
    <div>
      <PageHeader title="Notification Center" description="Powiadomienia systemowe, operacyjne i administracyjne. Oznaczaj jako przeczytane, filtruj i przechodź do powiązanej podstrony."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={refreshNotifications}><RefreshCw size={14} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={() => void markAllNotificationsRead()}><CheckCheck size={14} /> Oznacz wszystkie</button><button type="button" className="btn btn-sm btn-outline" onClick={() => void clearReadNotifications()}><Trash2 size={14} /> Wyczyść przeczytane</button></>} />
      <div className="grid lg:grid-cols-[1fr_280px] gap-3">
        <div>
          <FilterBar>
            <div className="flex gap-1.5"><button type="button" className={cx('btn btn-xs', filter === 'all' ? 'btn-primary' : 'btn-outline')} onClick={() => setFilter('all')}>Wszystkie ({notifications.length})</button><button type="button" className={cx('btn btn-xs', filter === 'unread' ? 'btn-primary' : 'btn-outline')} onClick={() => setFilter('unread')}>Nieprzeczytane ({unreadNotifications})</button></div>
            <select className="select select-bordered select-sm w-36" value={level} onChange={event => setLevel(event.target.value)}><option value="">Każdy poziom</option><option value="info">Info</option><option value="warning">Warning</option><option value="error">Error</option><option value="critical">Critical</option></select>
            <div className="grow min-w-48"><SearchInput value={search} onChange={setSearch} placeholder="Szukaj powiadomień…" /></div>
          </FilterBar>
          {list.length === 0 ? <EmptyState title="Brak powiadomień" description="Nie ma powiadomień spełniających wybrane filtry." icon={<Bell size={28} />} /> : (
            <div className="space-y-2">
              {list.map(item => {
                const unread = item.unread || !item.readAt;
                return (
                  <div key={item.id} className={cx('panel p-3.5 flex items-start gap-3', unread && 'border-primary/40')}>
                    <span className={cx('mt-1.5 w-2.5 h-2.5 rounded-full shrink-0', unread ? 'bg-primary' : 'bg-base-content/20')} />
                    <div className="min-w-0 grow">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-semibold text-sm">{item.title || item.type || 'Powiadomienie'}</span>
                        {item.level && <span className={cx('badge badge-xs', item.level === 'error' || item.level === 'critical' ? 'badge-error' : item.level === 'warning' ? 'badge-warning' : 'badge-ghost')}>{item.level}</span>}
                        {item.module && <span className="badge badge-outline badge-xs">{item.module}</span>}
                        <span className="text-[11px] text-base-content/45 ml-auto">{formatDate(item.createdAt || item.timestamp, 'long')}</span>
                      </div>
                      {item.detail && <p className="text-xs text-base-content/65 mt-1 whitespace-pre-line">{item.detail}</p>}
                      <div className="flex flex-wrap gap-2 mt-2">
                        {unread && <button type="button" className="btn btn-ghost btn-xs" onClick={() => void markNotificationRead(item.id)}><CheckCheck size={12} /> Oznacz przeczytane</button>}
                        <Link to={linkFor(item)} className="btn btn-ghost btn-xs">Przejdź do modułu</Link>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
        <aside className="space-y-3">
          <div className="panel p-4">
            <div className="font-semibold text-sm mb-2">Preferencje powiadomień</div>
            <div className="space-y-2 text-xs">
              {[['system', 'System i błędy'], ['moderation', 'Moderacja'], ['economy', 'Ekonomia'], ['auctions', 'Aukcje'], ['configuration', 'Konfiguracja'], ['security', 'Bezpieczeństwo'], ['scheduled', 'Zaplanowane zadania']].map(([key, label]) => (
                <label key={key} className="flex items-center justify-between gap-3 cursor-pointer">
                  <span>{label}</span>
                  <input type="checkbox" className="toggle toggle-sm toggle-primary" checked={prefs[key] !== false} onChange={() => togglePref(key)} />
                </label>
              ))}
            </div>
            <div className="text-[10px] text-base-content/45 mt-3">Preferencje są zapisywane na koncie użytkownika przez `/api/v1/me/preferences`. Powiadomienia systemowe generuje backend i deduplikuje je kluczem `dedupeKey`.</div>
          </div>
          <div className="panel p-4 text-xs text-base-content/55">
            <div className="font-semibold text-sm text-base-content mb-1.5 flex items-center gap-1.5"><Info size={14} /> Kategorie</div>
            Powiadomienia pochodzą z istniejącego magazynu `/notifications` (operacje, błędy, integracje). Nowe zdarzenia pojawiają się na żywo przez SSE.
          </div>
        </aside>
      </div>
    </div>
  );
}
