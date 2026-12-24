import React, { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import {
  Activity, AlertTriangle, ArrowLeft, ArrowRight, BarChart3, Bell, Boxes, CheckCircle2, Clock,
  Cpu, DollarSign, Gavel, HeartPulse, LayoutDashboard, MemoryStick, MessageSquare, Plus, RefreshCw,
  RotateCcw, Settings2, Shield, Sparkles, Trash2, TrendingUp, Users, Wallet, Wifi, X,
} from 'lucide-react';
import { useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, formatBytes, formatDate, formatMs, formatNumber, formatPercent } from '../lib/format';
import { ActivityTimeline, BarChart, EmptyState, ErrorState, PageHeader, Skeleton, StatCard, StatusIndicator } from '../components/ui';

type WidgetSize = 'small' | 'medium' | 'large' | 'wide' | 'full';
interface WidgetInstance { id: string; size: WidgetSize }

const WIDGETS: Array<{ id: string; label: string; description: string; defaultSize: WidgetSize }> = [
  { id: 'members', label: 'Liczba członków', description: 'Aktualna liczba członków serwera i stan cache.', defaultSize: 'small' },
  { id: 'activeUsers', label: 'Aktywni użytkownicy', description: 'Unikalni aktywni użytkownicy w dzisiejszym okresie.', defaultSize: 'small' },
  { id: 'messagesToday', label: 'Wiadomości dzisiaj', description: 'Liczba wiadomości zebranych przez analitykę dziś.', defaultSize: 'small' },
  { id: 'voiceToday', label: 'Aktywność głosowa', description: 'Łączny czas voice dzisiaj.', defaultSize: 'small' },
  { id: 'newMembers', label: 'Nowi członkowie', description: 'Wejścia na serwer dzisiaj.', defaultSize: 'small' },
  { id: 'retention', label: 'Retencja', description: 'Wskaźnik retencji z analityki, jeśli jest dostępny.', defaultSize: 'small' },
  { id: 'moneySupply', label: 'Pieniądze w obiegu', description: 'Łączna podaż waluty w ekonomii.', defaultSize: 'small' },
  { id: 'activeAuctions', label: 'Aktywne aukcje', description: 'Liczba aktywnych aukcji w Auction House.', defaultSize: 'small' },
  { id: 'questsCompleted', label: 'Ukończone zadania', description: 'Łączna liczba ukończonych zadań.', defaultSize: 'small' },
  { id: 'popularCharacters', label: 'Najpopularniejsze postacie', description: 'Top 5 postaci według ulubionych.', defaultSize: 'medium' },
  { id: 'recentModeration', label: 'Ostatnie zmiany administracyjne', description: 'Ostatnie wpisy audytu, w tym moderacja.', defaultSize: 'medium' },
  { id: 'moduleStatus', label: 'Status modułów', description: 'Aktywne i nieaktywne moduły bota.', defaultSize: 'medium' },
  { id: 'ram', label: 'Zużycie RAM', description: 'Pamięć procesu bota.', defaultSize: 'small' },
  { id: 'cpu', label: 'Zużycie CPU', description: 'CPU procesu bota.', defaultSize: 'small' },
  { id: 'gatewayLatency', label: 'Gateway Latency', description: 'Opóźnienie połączenia Discord gateway.', defaultSize: 'small' },
  { id: 'recentErrors', label: 'Ostatnie błędy', description: 'Ostatnie zdarzenia ERROR z bufora logów.', defaultSize: 'medium' },
  { id: 'scheduledEvents', label: 'Zaplanowane wydarzenia', description: 'Aktywne giveawaye i zadania w tle.', defaultSize: 'medium' },
  { id: 'recentConfigChanges', label: 'Ostatnie zmiany konfiguracji', description: 'Najnowsze zmiany konfiguracji z audytu.', defaultSize: 'medium' },
];

const DEFAULT_INSTANCES: WidgetInstance[] = [
  { id: 'members', size: 'small' }, { id: 'activeUsers', size: 'small' }, { id: 'messagesToday', size: 'small' },
  { id: 'voiceToday', size: 'small' }, { id: 'moneySupply', size: 'small' }, { id: 'activeAuctions', size: 'small' },
  { id: 'questsCompleted', size: 'small' }, { id: 'gatewayLatency', size: 'small' },
  { id: 'popularCharacters', size: 'medium' }, { id: 'recentModeration', size: 'medium' }, { id: 'moduleStatus', size: 'medium' },
  { id: 'ram', size: 'small' }, { id: 'cpu', size: 'small' }, { id: 'recentErrors', size: 'medium' },
];

function normalizeInstances(raw: Array<string | { id: string; size: string }>): WidgetInstance[] {
  if (!Array.isArray(raw) || raw.length === 0) return DEFAULT_INSTANCES;
  return raw.map(item => typeof item === 'string' ? { id: item, size: (WIDGETS.find(widget => widget.id === item)?.defaultSize || 'medium') as WidgetSize } : { id: item.id, size: (['small', 'medium', 'large', 'wide', 'full'].includes(item.size) ? item.size : 'medium') as WidgetSize })
    .filter(item => WIDGETS.some(widget => widget.id === item.id));
}

function sizeClass(size: WidgetSize): string {
  switch (size) {
    case 'small': return 'col-span-12 sm:col-span-6 xl:col-span-3';
    case 'medium': return 'col-span-12 lg:col-span-6';
    case 'large': return 'col-span-12 lg:col-span-8';
    case 'wide': return 'col-span-12';
    case 'full': return 'col-span-12';
    default: return 'col-span-12 lg:col-span-6';
  }
}

function WidgetShell({ id, title, description, size, editing, onRemove, onResize, onMove, children, onDragStart, onDrop }: {
  id: string; title: string; description?: string; size: WidgetSize; editing: boolean;
  onRemove: () => void; onResize: (size: WidgetSize) => void; onMove: (direction: -1 | 1) => void;
  children: React.ReactNode; onDragStart: () => void; onDrop: () => void;
}) {
  return (
    <section
      className={cx('panel min-w-0 flex flex-col', editing && 'ring-1 ring-primary/50')}
      draggable={editing}
      onDragStart={onDragStart}
      onDragOver={event => { if (editing) event.preventDefault(); }}
      onDrop={onDrop}
    >
      <div className="flex items-start justify-between gap-2 px-4 pt-3">
        <div className="min-w-0">
          <div className="text-xs font-semibold uppercase tracking-wide text-base-content/55">{title}</div>
          {description && <div className="text-[10px] text-base-content/40 mt-0.5 truncate">{description}</div>}
        </div>
        {editing && (
          <div className="flex items-center gap-0.5 shrink-0">
            <select className="select select-bordered select-xs w-20" value={size} onChange={event => onResize(event.target.value as WidgetSize)} aria-label={`Rozmiar widgetu ${title}`}>
              {['small', 'medium', 'large', 'wide'].map(value => <option key={value} value={value}>{value === 'small' ? 'S' : value === 'medium' ? 'M' : value === 'large' ? 'L' : 'XL'}</option>)}
            </select>
            <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => onMove(-1)} aria-label="Przenieś widget wcześniej"><ArrowLeft size={12} /></button>
            <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => onMove(1)} aria-label="Przenieś widget później"><ArrowRight size={12} /></button>
            <button type="button" className="btn btn-ghost btn-xs btn-square text-error" onClick={onRemove} aria-label="Usuń widget"><Trash2 size={12} /></button>
          </div>
        )}
      </div>
      <div className="p-4 pt-2 grow min-w-0">{children}</div>
    </section>
  );
}

export function OverviewPage() {
  const { selectedGuildId, preferences, updatePreferences, liveStatus, connection } = useApp();
  const apiState = useApi<any>(selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/dashboard/widgets` : null, { live: true, refreshMs: 30000 });
  const [editing, setEditing] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const data = apiState.data;
  const instances = useMemo(() => normalizeInstances(preferences.dashboardWidgets as any), [preferences.dashboardWidgets]);
  const saveInstances = (next: WidgetInstance[]) => {
    void updatePreferences({ dashboardWidgets: next.map(item => ({ id: item.id, size: item.size })) });
  };
  const removeWidget = (id: string) => saveInstances(instances.filter(item => item.id !== id));
  const resizeWidget = (id: string, size: WidgetSize) => saveInstances(instances.map(item => item.id === id ? { ...item, size } : item));
  const moveWidget = (index: number, direction: -1 | 1) => {
    const target = index + direction;
    if (target < 0 || target >= instances.length) return;
    const next = [...instances];
    [next[index], next[target]] = [next[target], next[index]];
    saveInstances(next);
  };
  const addWidget = (id: string) => {
    if (instances.some(item => item.id === id)) return;
    const definition = WIDGETS.find(widget => widget.id === id);
    if (!definition) return;
    saveInstances([...instances, { id, size: definition.defaultSize }]);
    setAddOpen(false);
  };
  const resetLayout = () => saveInstances(DEFAULT_INSTANCES);

  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  const today = data?.today || {};
  const system = data?.system || {};
  const economy = data?.economy || {};
  const progression = data?.progression || {};
  const moderation = data?.moderation || {};
  const guild = data?.guild || {};
  const livePing = liveStatus?.gatewayPing ?? system.gatewayPing;

  const renderWidget = (instance: WidgetInstance, index: number) => {
    const definition = WIDGETS.find(widget => widget.id === instance.id)!;
    const content = (() => {
      switch (instance.id) {
        case 'members':
          return <StatCard label="Członkowie" value={formatNumber(guild.members)} hint={`W cache: ${formatNumber(guild.membersCached)} • kanały: ${formatNumber(guild.channels)}`} icon={<Users size={16} />} loading={apiState.loading} />;
        case 'activeUsers':
          return <StatCard label="Aktywni dzisiaj" value={formatNumber(today.activeUsers)} hint="Unikalni użytkownicy w dzisiejszej analityce" icon={<Activity size={16} />} loading={apiState.loading} />;
        case 'messagesToday':
          return <StatCard label="Wiadomości dzisiaj" value={formatNumber(today.messages)} hint="Z analityki serwera" icon={<MessageSquare size={16} />} loading={apiState.loading} />;
        case 'voiceToday':
          return <StatCard label="Voice dzisiaj" value={formatMs(Number(today.voiceSeconds || 0) * 1000)} hint="Łączny czas kanałów głosowych" icon={<Wifi size={16} />} loading={apiState.loading} />;
        case 'newMembers':
          return <StatCard label="Nowi członkowie" value={formatNumber(today.joins)} hint={`Odejścia: ${formatNumber(today.leaves)} • bilans: ${formatNumber(today.netMembers)}`} icon={<TrendingUp size={16} />} loading={apiState.loading} />;
        case 'retention':
          return <StatCard label="Retencja" value={today.retention !== undefined || today.retentionRate !== undefined ? formatPercent(today.retention ?? today.retentionRate) : '—'} hint={today.retention !== undefined || today.retentionRate !== undefined ? 'Wskaźnik retencji' : 'Analityka nie udostępnia wskaźnika retencji'} icon={<HeartPulse size={16} />} loading={apiState.loading} />;
        case 'moneySupply':
          return <StatCard label="Pieniądze w obiegu" value={formatNumber(economy.totalSupply)} hint={`Aktywne konta: ${formatNumber(economy.activeAccounts)} • transakcje: ${formatNumber(economy.transactionCount)}`} icon={<Wallet size={16} />} loading={apiState.loading} />;
        case 'activeAuctions':
          return <StatCard label="Aktywne aukcje" value={formatNumber(progression.auctions?.active)} hint={`Sprzedane: ${formatNumber(progression.auctions?.sold)} • oferty: ${formatNumber(progression.auctions?.bids)}`} icon={<Gavel size={16} />} loading={apiState.loading} />;
        case 'questsCompleted':
          return <StatCard label="Ukończone zadania" value={formatNumber(progression.quests?.completed)} hint={`Przypisania: ${formatNumber(progression.quests?.assignments)} • bonusy: ${formatNumber(progression.quests?.bonuses)}`} icon={<CheckCircle2 size={16} />} loading={apiState.loading} />;
        case 'popularCharacters':
          return (data?.popularCharacters || []).length ? (
            <div className="space-y-2">
              {(data.popularCharacters || []).map((character: any) => (
                <Link key={character.id} to={`/anime?character=${character.id}`} className="flex items-center justify-between gap-2 text-xs rounded-md px-1.5 py-1 hover:bg-base-300/50">
                  <span className="truncate font-medium">{character.name}</span>
                  <span className="text-base-content/50 shrink-0">{character.series} • ♥ {formatNumber(character.favourites)}</span>
                </Link>
              ))}
            </div>
          ) : <EmptyState title="Brak postaci" description="Anime Collection nie ma jeszcze danych o postaciach." />;
        case 'recentModeration':
          return (data?.recentAudit || []).length ? (
            <ActivityTimeline items={(data.recentAudit || []).slice(0, 6).map((item: any) => ({ ...item, id: String(item.id), timestamp: item.timestamp, title: item.action, detail: `${item.module} • ${item.target || ''}` }))} />
          ) : <EmptyState title="Brak wpisów audytu" />;
        case 'moduleStatus': {
          const modules = data?.modules || [];
          return (
            <div>
              <div className="flex items-center justify-between text-xs mb-2"><span className="text-base-content/60">Aktywne: <b>{system.modulesActive}/{system.modulesTotal}</b></span><StatusIndicator status={system.modulesActive === system.modulesTotal ? 'healthy' : 'degraded'} label={system.modulesActive === system.modulesTotal ? 'Wszystkie aktywne' : 'Część wyłączona'} /></div>
              <div className="flex flex-wrap gap-1.5 max-h-36 overflow-auto">
                {modules.map((module: any) => <span key={module.name} className={cx('badge badge-sm', module.active ? 'badge-success badge-outline' : 'badge-ghost')}>{module.name}</span>)}
              </div>
            </div>
          );
        }
        case 'ram':
          return <StatCard label="RAM procesu" value={formatBytes(system.memoryUsed)} hint={`Limit: ${formatBytes(system.memoryTotal)} • wątki: ${formatNumber(system.threads)}`} icon={<MemoryStick size={16} />} loading={apiState.loading} />;
        case 'cpu':
          return <StatCard label="CPU procesu" value={`${Number(system.cpuPercent || 0).toFixed(1)}%`} hint="Metryka procesu bota (sysinfo)" icon={<Cpu size={16} />} loading={apiState.loading} />;
        case 'gatewayLatency':
          return <StatCard label="Gateway Latency" value={livePing !== undefined && livePing >= 0 ? `${livePing} ms` : 'niedostępne'} hint={`SSE: ${connection} • ${system.online ? 'bot online' : 'bot offline'}`} icon={<Wifi size={16} />} tone={livePing > 300 ? 'warning' : 'default'} loading={apiState.loading} />;
        case 'recentErrors':
          return (data?.recentErrors || []).length ? (
            <div className="space-y-1.5 max-h-44 overflow-auto">
              {(data.recentErrors || []).map((entry: any, index: number) => (
                <div key={index} className="text-[11px] border border-error/25 bg-error/5 rounded-md px-2 py-1.5">
                  <div className="flex items-center justify-between gap-2"><span className="font-medium text-error truncate">{entry.module}</span><span className="text-base-content/45">{formatDate(entry.timestamp, 'short')}</span></div>
                  <div className="text-base-content/65 break-words line-clamp-2">{entry.message}</div>
                </div>
              ))}
            </div>
          ) : <div className="text-xs text-base-content/50 py-4 text-center">Brak błędów w buforze logów.</div>;
        case 'scheduledEvents':
          return (
            <div className="space-y-2 text-xs">
              {(data?.scheduledGiveaways || []).length > 0 ? (data.scheduledGiveaways || []).map((item: any) => (
                <div key={item.id} className="flex items-center justify-between gap-2 border border-base-300 rounded-md px-2 py-1.5">
                  <span className="truncate">🎁 {item.prize}</span><span className="text-base-content/50 shrink-0">do {formatDate(item.endUnix, 'short')} • {item.participants} os.</span>
                </div>
              )) : <div className="text-base-content/50">Brak aktywnych giveawayów.</div>}
              <div className="text-base-content/50">Zadania w tle: {formatNumber(system.jobsRunning)} aktywne / {formatNumber(system.jobsTotal)} łącznie.</div>
            </div>
          );
        case 'recentConfigChanges': {
          const rows = (data?.recentAudit || []).filter((entry: any) => String(entry.module || '').includes('config') || String(entry.action || '').toLowerCase().includes('config')).slice(0, 6);
          return rows.length ? <ActivityTimeline items={rows.map((item: any) => ({ ...item, id: String(item.id), timestamp: item.timestamp, title: item.action, detail: `${item.module} • ${item.target || ''}` }))} /> : <div className="text-xs text-base-content/50 py-4 text-center">Brak zmian konfiguracji w ostatnim audycie.</div>;
        }
        default:
          return null;
      }
    })();
    if (instance.id !== 'members' && instance.id !== 'activeUsers' && instance.id !== 'messagesToday' && instance.id !== 'voiceToday' && instance.id !== 'newMembers' && instance.id !== 'retention' && instance.id !== 'moneySupply' && instance.id !== 'activeAuctions' && instance.id !== 'questsCompleted' && instance.id !== 'ram' && instance.id !== 'cpu' && instance.id !== 'gatewayLatency') {
      return (
        <WidgetShell key={instance.id} id={instance.id} title={definition.label} description={definition.description} size={instance.size} editing={editing}
          onRemove={() => removeWidget(instance.id)} onResize={size => resizeWidget(instance.id, size)} onMove={direction => moveWidget(index, direction)}
          onDragStart={() => setDragIndex(index)} onDrop={() => { if (dragIndex !== null && dragIndex !== index) { const next = [...instances]; const [moved] = next.splice(dragIndex, 1); next.splice(index, 0, moved); saveInstances(next); } setDragIndex(null); }}>
          {content}
        </WidgetShell>
      );
    }
    return (
      <div key={instance.id} className={sizeClass(instance.size)} draggable={editing}
        onDragStart={() => setDragIndex(index)} onDragOver={event => { if (editing) event.preventDefault(); }}
        onDrop={() => { if (dragIndex !== null && dragIndex !== index) { const next = [...instances]; const [moved] = next.splice(dragIndex, 1); next.splice(index, 0, moved); saveInstances(next); } setDragIndex(null); }}>
        <div className={cx('relative h-full', editing && 'ring-1 ring-primary/50 rounded-xl')}>
          {editing && (
            <div className="absolute right-1.5 top-1.5 z-10 flex items-center gap-0.5 panel p-0.5">
              <select className="select select-bordered select-xs w-14" value={instance.size} onChange={event => resizeWidget(instance.id, event.target.value as WidgetSize)} aria-label="Rozmiar widgetu">
                {['small', 'medium', 'large', 'wide'].map(value => <option key={value} value={value}>{value === 'small' ? 'S' : value === 'medium' ? 'M' : value === 'large' ? 'L' : 'XL'}</option>)}
              </select>
              <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => moveWidget(index, -1)} aria-label="Przenieś widget wcześniej"><ArrowLeft size={11} /></button>
              <button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => moveWidget(index, 1)} aria-label="Przenieś widget później"><ArrowRight size={11} /></button>
              <button type="button" className="btn btn-ghost btn-xs btn-square text-error" onClick={() => removeWidget(instance.id)} aria-label="Usuń widget"><Trash2 size={11} /></button>
            </div>
          )}
          {content}
        </div>
      </div>
    );
  };

  return (
    <div>
      <PageHeader
        title={`Witaj${data?.guild?.name ? ` w ${data.guild.name}` : ''}`}
        description="Personalizowany przegląd serwera i bota. Widgety korzystają wyłącznie z rzeczywistych danych z backendu, a układ jest zapisany na Twoim koncie."
        actions={
          <>
            <button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload} disabled={apiState.refreshing}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>
            <button type="button" className={cx('btn btn-sm', editing ? 'btn-primary' : 'btn-outline')} onClick={() => setEditing(value => !value)}><Settings2 size={14} /> {editing ? 'Gotowe' : 'Edytuj układ'}</button>
            <button type="button" className="btn btn-sm btn-outline" onClick={resetLayout}><RotateCcw size={14} /> Domyślny układ</button>
            <div className="relative">
              <button type="button" className="btn btn-sm btn-primary" onClick={() => setAddOpen(value => !value)}><Plus size={14} /> Dodaj widget</button>
              {addOpen && (
                <div className="absolute right-0 top-10 z-40 w-80 max-h-96 overflow-auto panel p-2 shadow-2xl">
                  <div className="px-2 py-1 text-xs font-semibold">Dodaj widget</div>
                  {WIDGETS.map(widget => {
                    const used = instances.some(item => item.id === widget.id);
                    return (
                      <button key={widget.id} type="button" disabled={used} className="w-full text-left px-2 py-1.5 rounded-md hover:bg-base-300 disabled:opacity-40" onClick={() => addWidget(widget.id)}>
                        <div className="text-xs font-medium flex items-center justify-between gap-2">{widget.label}{used && <span className="badge badge-ghost badge-xs">dodany</span>}</div>
                        <div className="text-[10px] text-base-content/50">{widget.description}</div>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          </>
        }
      />
      {editing && <div className="alert alert-info text-xs py-2 mb-3"><LayoutDashboard size={14} /><span>Tryb edycji: przeciągnij widgety, użyj strzałek, zmień rozmiar lub usuń niepotrzebne. Zmiany zapisują się automatycznie na koncie.</span></div>}
      {apiState.loading && !data ? (
        <div className="grid grid-cols-12 gap-3">{Array.from({ length: 8 }).map((_, index) => <div key={index} className="col-span-12 sm:col-span-6 xl:col-span-3 panel p-4"><Skeleton rows={3} /></div>)}</div>
      ) : (
        <div className={cx('grid gap-3', preferences.dashboardLayout === 'compact' ? 'grid-cols-12 gap-2' : 'grid-cols-12')}>
          {instances.map(renderWidget)}
        </div>
      )}
      {instances.length === 0 && <EmptyState title="Brak widgetów" description="Dodaj widgety z menu „Dodaj widget” lub przywróć domyślny układ." />}
      <div className="mt-4 panel p-3 flex flex-wrap items-center gap-2 text-[11px] text-base-content/50">
        <AlertTriangle size={12} /> Widgety odświeżają się automatycznie przez wspólne SSE co 30 s oraz po mutacjach API.
        <span className="ml-auto">Aktywni użytkownicy i retencja pochodzą z modułu analityki; brak danych nie jest wyświetlany jako zero.</span>
      </div>
    </div>
  );
}
