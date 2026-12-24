import React, { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import {
  BookOpen, CalendarClock, Copy, Download, FlaskConical, Gavel, Gift, Plus, RefreshCw, Save, Trash2, Upload,
} from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatNumber } from '../lib/format';
import { inspectUser } from '../components/UserInspector';
import { DiscordComponentPreview, type PreviewMessage } from '../components/ComponentPreview';
import {
  ActivityTimeline, BarChart, ChartContainer, ConfirmDialog, DataTable, DetailDrawer, EmptyState, ErrorState,
  FilterBar, FormField, JsonBlock, LoadingState, Notice, PageHeader, SearchInput, SettingsSection, StatCard,
} from '../components/ui';

export function ProgressionAuctionsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [searchParams] = useSearchParams();
  const [tab, setTab] = useState<'list' | 'config'>('list');
  const [filters, setFilters] = useState({ tab: 'all', rarity: '', search: '', sort: 'newest', sourceType: '', minPrice: '', maxPrice: '', endingWithin: '' });
  const [openAuction, setOpenAuction] = useState<string | null>(searchParams.get('auction'));
  const [detail, setDetail] = useState<any>(null);
  const [cancelReason, setCancelReason] = useState('');
  const [settings, setSettings] = useState<any>(null);
  const [confirmCancel, setConfirmCancel] = useState(false);

  const progApi = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: true });
  const q = new URLSearchParams();
  Object.entries(filters).forEach(([key, value]) => { if (value !== '') q.set(key, String(value)); });
  const listApi = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression/auctions?${q.toString()}` : null, { live: true });
  const detailApi = useApi<any>(selectedGuildId && openAuction ? `/api/v1/guilds/${selectedGuildId}/progression/auctions/${encodeURIComponent(openAuction)}` : null, { live: false });

  useEffect(() => { if (progApi.data?.auctions?.settings && !settings) setSettings({ ...progApi.data.auctions.settings }); }, [progApi.data, settings]);
  useEffect(() => { if (detailApi.data) setDetail(detailApi.data); }, [detailApi.data]);
  useEffect(() => { if (searchParams.get('auction')) setOpenAuction(searchParams.get('auction')); }, [searchParams]);

  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (progApi.error) return <ErrorState error={progApi.error} onRetry={progApi.reload} />;
  if (progApi.loading && !progApi.data) return <LoadingState />;
  const prog = progApi.data || {};
  const stats = prog.auctions?.stats || {};
  const analytics = prog.auctions?.analytics || {};
  const rows: any[] = listApi.data?.items || [];

  const saveSettings = async () => {
    try {
      const response = await apiJson.patch<any>(`/api/v1/guilds/${selectedGuildId}/progression/auctions/settings`, { settings });
      setSettings({ ...response.settings }); pushToast('Zapisano konfigurację aukcji. Aktywne aukcje zachowują swoje warunki.', 'success'); progApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać konfiguracji.', 'error'); }
  };
  const cancelAuction = async () => {
    if (!openAuction || !cancelReason.trim()) { pushToast('Podaj powód anulowania.', 'error'); return; }
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/auctions/${encodeURIComponent(openAuction)}/cancel`, { reason: cancelReason.trim() });
      pushToast('Aukcja anulowana administracyjnie.', 'success'); setConfirmCancel(false); setCancelReason(''); setOpenAuction(null); setDetail(null); listApi.reload(); progApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się anulować aukcji.', 'error'); }
  };
  const feeCalc = settings ? { price: 1000, feePercent: Number(settings.feePercent) || 5 } : null;

  return (
    <div>
      <PageHeader title="Auction House" description="Przegląd aukcji postaci i przedmiotów, ofert, rezerwacji, rozliczeń i konfiguracji z pełnym audytem operacji administracyjnych."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={() => { progApi.reload(); listApi.reload(); }}><RefreshCw size={14} className={listApi.refreshing ? 'animate-spin' : ''} /> Odśwież</button><button type="button" className={`btn btn-sm ${tab === 'config' ? 'btn-primary' : 'btn-outline'}`} onClick={() => setTab(tab === 'list' ? 'config' : 'list')}>{tab === 'list' ? 'Konfiguracja' : 'Lista aukcji'}</button></>} />
      <div className="grid grid-cols-2 md:grid-cols-3 xl:grid-cols-6 gap-2.5 mb-3">
        <StatCard label="Aktywne aukcje" value={formatNumber(stats.active)} />
        <StatCard label="Zakończone sprzedaże" value={formatNumber(stats.sold)} />
        <StatCard label="Łączny obrót" value={formatNumber(stats.volume)} />
        <StatCard label="Pobrane prowizje" value={formatNumber(stats.fees)} />
        <StatCard label="Zarezerwowane środki" value={formatNumber(stats.reserved)} hint={`Oferty: ${formatNumber(stats.bids)}`} />
        <StatCard label="Średnia sprzedaż" value={formatNumber(Math.round(Number(stats.avgPrice || 0)))} />
      </div>
      {tab === 'list' && (
        <>
          <div className="grid lg:grid-cols-2 gap-3 mb-3">
            <ChartContainer title="Obrót w czasie" subtitle="Rozliczone aukcje" empty={!(analytics.turnoverByDay || []).length}>
              <BarChart data={(analytics.turnoverByDay || []).slice().reverse().map((item: any) => ({ label: item.day || '—', value: Number(item.volume || 0) }))} />
            </ChartContainer>
            <ChartContainer title="Liczba ofert w czasie" subtitle="Rzeczywiste zdarzenia licytacji" empty={!(analytics.bidsByDay || []).length}>
              <BarChart data={(analytics.bidsByDay || []).slice().reverse().map((item: any) => ({ label: item.day || '—', value: Number(item.bids || 0) }))} color="var(--app-secondary)" />
            </ChartContainer>
          </div>
          <FilterBar onReset={() => setFilters({ tab: 'all', rarity: '', search: '', sort: 'newest', sourceType: '', minPrice: '', maxPrice: '', endingWithin: '' })}>
            <select className="select select-bordered select-sm" value={filters.tab} onChange={event => setFilters({ ...filters, tab: event.target.value })}><option value="all">Wszystkie</option><option value="characters">Postacie anime</option><option value="items">Przedmioty</option><option value="mine">Moje aukcje</option><option value="bids">Moje oferty</option><option value="watchlist">Obserwowane</option><option value="history">Historia</option></select>
            <select className="select select-bordered select-sm" value={filters.sourceType} onChange={event => setFilters({ ...filters, sourceType: event.target.value })}><option value="">Wszystkie źródła</option><option value="character">Postać</option><option value="item">Przedmiot</option></select>
            <select className="select select-bordered select-sm" value={filters.rarity} onChange={event => setFilters({ ...filters, rarity: event.target.value })}><option value="">Wszystkie rzadkości</option>{['common', 'uncommon', 'rare', 'epic', 'legendary', 'mythic', 'limited'].map(rarity => <option key={rarity} value={rarity}>{rarity}</option>)}</select>
            <input className="input input-bordered input-sm w-28" placeholder="Cena od" type="number" value={filters.minPrice} onChange={event => setFilters({ ...filters, minPrice: event.target.value })} />
            <input className="input input-bordered input-sm w-28" placeholder="Cena do" type="number" value={filters.maxPrice} onChange={event => setFilters({ ...filters, maxPrice: event.target.value })} />
            <input className="input input-bordered input-sm w-36" placeholder="Kończy się w (s)" type="number" value={filters.endingWithin} onChange={event => setFilters({ ...filters, endingWithin: event.target.value })} />
            <div className="grow min-w-44"><SearchInput value={filters.search} onChange={value => setFilters({ ...filters, search: value })} placeholder="Szukaj aukcji…" /></div>
            <select className="select select-bordered select-sm" value={filters.sort} onChange={event => setFilters({ ...filters, sort: event.target.value })}><option value="newest">Najnowsze</option><option value="ending">Kończące się najwcześniej</option><option value="cheap">Najtańsze</option><option value="expensive">Najdroższe</option><option value="bids">Najwięcej ofert</option></select>
          </FilterBar>
          <div className="panel p-4">
            {listApi.error ? <ErrorState error={listApi.error} onRetry={listApi.reload} /> : (
              <DataTable tableId="auctions" rows={rows} rowKey={(row: any) => String(row.id)} loading={listApi.loading} refreshing={listApi.refreshing} onRowClick={(row: any) => { setOpenAuction(String(row.id)); setDetail(null); setCancelReason(''); }} columns={[
                { key: 'item_name', header: 'Przedmiot', render: (row: any) => <span>{row.source_type === 'character' ? '🃏' : '📦'} {row.item_name} <span className="badge badge-ghost badge-xs">{row.rarity}</span></span> },
                { key: 'seller_id', header: 'Sprzedający', render: (row: any) => <button type="button" className="link link-hover" onClick={event => { event.stopPropagation(); inspectUser(String(row.seller_id)); }}>ID {row.seller_id}</button> },
                { key: 'current_bidder_id', header: 'Prowadzący', render: (row: any) => row.current_bidder_id ? `ID ${row.current_bidder_id}` : '—' },
                { key: 'current_price', header: 'Aktualna cena', align: 'right', render: (row: any) => formatNumber(row.current_price) },
                { key: 'buy_now', header: 'Kup teraz', align: 'right', render: (row: any) => row.buy_now ? formatNumber(row.buy_now) : '—' },
                { key: 'bid_count', header: 'Oferty', align: 'right' },
                { key: 'ends_at', header: 'Koniec', render: (row: any) => formatDate(row.ends_at) },
                { key: 'status', header: 'Status', render: (row: any) => <span className={cx('badge badge-xs', row.status === 'ACTIVE' ? 'badge-success' : row.status === 'SOLD' ? 'badge-primary' : 'badge-ghost')}>{row.status}</span> },
              ]} emptyTitle="Brak aukcji" emptyHint="Zmień filtry lub sprawdź zakładkę Historia." />
            )}
          </div>
        </>
      )}
      {tab === 'config' && settings && (
        <div className="panel p-4 max-w-5xl">
          <h3 className="font-semibold text-sm mb-1">Konfiguracja Auction House</h3>
          <p className="text-xs text-base-content/55 mb-3">Zmiany zapisują się jako nowa wersja konfiguracji i nie modyfikują warunków już trwających aukcji.</p>
          <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
            {Object.entries(settings).map(([key, value]) => {
              if (key === 'allowedItemTypes' || key === 'allowedChannels' || key === 'excludedRoles') return <FormField key={key} label={key} description="Lista oddzielona przecinkami"><input className="input input-bordered input-sm" value={(value as string[] | undefined)?.join(', ') || ''} onChange={event => setSettings({ ...settings, [key]: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>;
              if (typeof value === 'boolean') return <label key={key} className="flex items-center gap-2 text-xs pt-5 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={value} onChange={event => setSettings({ ...settings, [key]: event.target.checked })} /> {key}</label>;
              if (typeof value === 'number') return <FormField key={key} label={key}><input type="number" step="any" className="input input-bordered input-sm" value={value} onChange={event => setSettings({ ...settings, [key]: Number(event.target.value) })} /></FormField>;
              return <FormField key={key} label={key}><input className="input input-bordered input-sm" value={String(value ?? '')} onChange={event => setSettings({ ...settings, [key]: event.target.value })} /></FormField>;
            })}
          </div>
          {feeCalc && <div className="panel-subtle p-3 mt-3 text-xs">Kalkulator prowizji: przy cenie 1000 monet i prowizji {feeCalc.feePercent}% sprzedający otrzyma <b>{formatNumber(1000 - Math.floor(1000 * feeCalc.feePercent / 100))}</b> monet, prowizja <b>{formatNumber(Math.floor(1000 * feeCalc.feePercent / 100))}</b> monet.</div>}
          <button type="button" className="btn btn-primary btn-sm mt-3" onClick={() => void saveSettings()}><Save size={14} /> Zapisz konfigurację</button>
        </div>
      )}
      <DetailDrawer open={Boolean(openAuction)} title={detail?.item_name ? `Aukcja: ${detail.item_name}` : 'Szczegóły aukcji'} subtitle={openAuction ? `ID ${openAuction}` : ''} onClose={() => { setOpenAuction(null); setDetail(null); }} width={720}>
        {detailApi.error ? <Notice kind="error">{detailApi.error.message}</Notice> : !detail ? <LoadingState /> : (
          <>
            <div className="flex flex-wrap gap-1.5"><span className="badge badge-outline badge-sm">{detail.source_type}</span><span className="badge badge-ghost badge-sm">{detail.rarity}</span><span className="badge badge-primary badge-sm">{detail.status}</span><span className="badge badge-ghost badge-sm">obserwujących: {detail.watchers}</span></div>
            <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 text-xs">
              {[['Sprzedający', `ID ${detail.seller_id}`], ['Prowadzący', detail.current_bidder_id ? `ID ${detail.current_bidder_id}` : 'brak'], ['Cena startowa', formatNumber(detail.starting_price)], ['Aktualna cena', formatNumber(detail.current_price)], ['Kup teraz', detail.buy_now ? formatNumber(detail.buy_now) : '—'], ['Cena minimalna', detail.min_price ? formatNumber(detail.min_price) : '—'], ['Oferty', formatNumber(detail.bid_count)], ['Koniec', formatDate(detail.ends_at, 'long')], ['Przedłużenie', `${detail.extended_seconds} s`]].map(([label, value]) => <div key={label} className="panel-subtle p-2.5"><div className="text-base-content/45">{label}</div><div className="font-medium mt-0.5">{value}</div></div>)}
            </div>
            <div><div className="text-xs font-semibold mb-1.5">Historia ofert</div><DataTable tableId="auction-bids" rows={detail.bids || []} rowKey={(row: any, index: number) => `${row.createdAt}-${row.userId}-${index}`} columns={[{ key: 'userId', header: 'Użytkownik', render: (row: any) => <button type="button" className="link link-hover" onClick={() => inspectUser(String(row.userId))}>ID {row.userId}</button> }, { key: 'amount', header: 'Kwota', align: 'right', render: (row: any) => formatNumber(row.amount) }, { key: 'maxAuto', header: 'Auto max', align: 'right', render: (row: any) => formatNumber(row.maxAuto) }, { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) }]} emptyTitle="Brak ofert" /></div>
            <div><div className="text-xs font-semibold mb-1.5">Historia statusów</div><ActivityTimeline items={(detail.statusHistory || []).map((item: any, index: number) => ({ id: String(index), timestamp: item.createdAt, title: `${item.from || '—'} → ${item.to}`, detail: item.reason, category: 'auction' }))} emptyText="Brak historii" /></div>
            <div><div className="text-xs font-semibold mb-1.5">Rezerwacje</div><DataTable tableId="auction-reservations" rows={detail.reservations || []} rowKey={(row: any, index: number) => `${row.userId}-${row.definitionId}-${index}`} columns={[{ key: 'userId', header: 'Użytkownik' }, { key: 'definitionId', header: 'Przedmiot' }, { key: 'quantity', header: 'Ilość', align: 'right' }, { key: 'kind', header: 'Rodzaj' }, { key: 'status', header: 'Status' }, { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) }]} emptyTitle="Brak rezerwacji" /></div>
            {detail.settlement && <div><div className="text-xs font-semibold mb-1.5">Rozliczenie</div><div className="panel-subtle p-3 text-xs">Status: <b>{detail.settlement.status}</b> • cena: <b>{formatNumber(detail.settlement.finalPrice)}</b> • prowizja: <b>{formatNumber(detail.settlement.fee)}</b> • dla sprzedającego: <b>{formatNumber(detail.settlement.sellerAmount)}</b> • zwycięzca: {detail.settlement.winnerId || '—'}</div></div>}
            {detail.status === 'ACTIVE' && (
              <div className="panel-subtle p-3">
                <div className="text-xs font-semibold mb-1.5">Anulowanie administracyjne</div>
                <textarea className="textarea textarea-bordered textarea-sm w-full" placeholder="Powód anulowania (wymagany, zapisany w audycie)" value={cancelReason} onChange={event => setCancelReason(event.target.value)} />
                <button type="button" className="btn btn-error btn-sm mt-2" onClick={() => { if (!cancelReason.trim()) { pushToast('Podaj powód anulowania.', 'error'); return; } setConfirmCancel(true); }}>Anuluj aukcję</button>
              </div>
            )}
            <JsonBlock value={detail} maxHeight={220} />
          </>
        )}
      </DetailDrawer>
      <ConfirmDialog open={confirmCancel} title="Anuluj aukcję administracyjnie" description="Wszystkie rezerwacje środków i przedmiotów zostaną zwolnione, a operacja trafi do audytu." confirmLabel="Anuluj aukcję" onConfirm={() => void cancelAuction()} onCancel={() => setConfirmCancel(false)} />
    </div>
  );
}

export function ProgressionQuestsPage() {
  const { selectedGuildId, hasPermission } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: true });
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const quests = apiState.data?.quests || {};
  const stats = quests.stats || {};
  const analytics = quests.analytics || {};
  const assignments = quests.assignments || [];
  return (
    <div>
      <PageHeader title="Daily Quests" description="Przegląd silnika zadań: uczestnicy, ukończenia, nagrody, serie, aktywność według trudności i rzeczywiste statystyki."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button><Link to="/progression/quest-library" className="btn btn-sm btn-outline">Biblioteka</Link><Link to="/progression/quest-builder" className="btn btn-sm btn-primary"><Plus size={14} /> Nowe zadanie</Link></>} />
      <div className="grid grid-cols-2 md:grid-cols-5 gap-2.5 mb-3">
        <StatCard label="Aktywne definicje" value={formatNumber(stats.activeDefinitions)} />
        <StatCard label="Uczestnicy" value={formatNumber(analytics.participants)} />
        <StatCard label="Przypisania" value={formatNumber(stats.assignments)} hint={`Ukończone: ${formatNumber(stats.completed)}`} />
        <StatCard label="Procent ukończenia" value={`${Math.round(Number(analytics.completionRate || 0) * 100)}%`} />
        <StatCard label="Wartość nagród" value={formatNumber(analytics.rewardValue)} hint={`Średni czas: ${Math.round(Number(analytics.avgCompletionSeconds || 0) / 60)} min`} />
        <StatCard label="Odebrane bonusy" value={formatNumber(stats.bonuses)} />
        <StatCard label="Wymiany zadań" value={formatNumber(analytics.rerolls)} />
        <StatCard label="Aktywne serie" value={formatNumber(analytics.activeStreaks)} hint={`Maks. ${analytics.maxStreak || 0} dni`} />
      </div>
      <div className="grid lg:grid-cols-2 gap-3 mb-3">
        <ChartContainer title="Ukończenia w czasie" subtitle="Dzienne ukończenia zadań" empty={!(analytics.completionsByDay || []).length}>
          <BarChart data={(analytics.completionsByDay || []).slice().reverse().map((item: any) => ({ label: item.day || '—', value: Number(item.completed || 0) }))} />
        </ChartContainer>
        <ChartContainer title="Rozkład trudności" subtitle="Ukończone według trudności" empty={!(analytics.byDifficulty || []).length}>
          <BarChart data={(analytics.byDifficulty || []).map((item: any) => ({ label: item.difficulty, value: Number(item.completed || 0) }))} color="var(--app-secondary)" />
        </ChartContainer>
      </div>
      <div className="panel p-4 mb-3">
        <h3 className="font-semibold text-sm mb-2">Popularność zadań</h3>
        <DataTable tableId="quest-analytics-definitions" rows={analytics.byDefinition || []} rowKey={(row: any) => String(row.definitionId)} columns={[
          { key: 'name', header: 'Zadanie' }, { key: 'definitionId', header: 'ID' }, { key: 'assigned', header: 'Przypisania', align: 'right' }, { key: 'completed', header: 'Ukończenia', align: 'right' },
          { key: 'rate', header: 'Skuteczność', align: 'right', render: (row: any) => row.assigned ? `${Math.round(Number(row.completed || 0) / Number(row.assigned) * 100)}%` : '—' },
        ]} emptyTitle="Brak danych o zadaniach" />
      </div>
      <div className="panel p-4">
        <h3 className="font-semibold text-sm mb-2">Ostatnie przypisania użytkowników</h3>
        <DataTable tableId="quest-assignments" rows={assignments} rowKey={(row: any, index: number) => `${row.userId}-${row.periodKey}-${row.definitionId}-${index}`} onRowClick={(row: any) => inspectUser(row.userId)} columns={[
          { key: 'userId', header: 'Użytkownik', render: (row: any) => `ID ${row.userId}` }, { key: 'periodKey', header: 'Okres' }, { key: 'definitionId', header: 'Zadanie' },
          { key: 'difficulty', header: 'Trudność' }, { key: 'status', header: 'Status' }, { key: 'mandatory', header: 'Obowiązkowe', render: (row: any) => row.mandatory ? 'tak' : 'opcjonalne' },
        ]} emptyTitle="Brak przypisań" emptyHint="Zadania są przypisywane przy pierwszej aktywności w danym okresie." />
      </div>
    </div>
  );
}

export function ProgressionQuestLibraryPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const navigate = useNavigate();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: true });
  const [search, setSearch] = useState('');
  const [difficulty, setDifficulty] = useState('');
  const [status, setStatus] = useState('');
  const [archiveTarget, setArchiveTarget] = useState<any>(null);
  const [importText, setImportText] = useState('');
  const [importOpen, setImportOpen] = useState(false);
  useEffect(() => {}, []);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const definitions: any[] = apiState.data?.quests?.definitions || [];
  const filtered = definitions.filter(def => (!search || def.name.toLowerCase().includes(search.toLowerCase()) || def.id.toLowerCase().includes(search.toLowerCase())) && (!difficulty || def.difficulty === difficulty) && (!status || (status === 'active' ? def.active : !def.active)));
  const saveDefinition = async (def: any) => {
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/definitions`, { definition: def });
      pushToast(`Zapisano zadanie ${def.id}.`, 'success'); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać zadania.', 'error'); }
  };
  const duplicate = async (def: any) => {
    const newId = window.prompt('Nowe ID zadania:', `${def.id}_copy`);
    if (!newId) return;
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/definitions/${encodeURIComponent(def.id)}/duplicate`, { newId });
      pushToast('Zadanie zduplikowane.', 'success'); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zduplikować zadania.', 'error'); }
  };
  const archive = async () => {
    if (!archiveTarget) return;
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/definitions/${encodeURIComponent(archiveTarget.id)}/archive`, {});
      pushToast('Zadanie zarchiwizowane.', 'success'); setArchiveTarget(null); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zarchiwizować zadania.', 'error'); }
  };
  const importDefinitions = async () => {
    try {
      const parsed = JSON.parse(importText);
      const list = Array.isArray(parsed) ? parsed : [parsed];
      for (const def of list) await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/definitions`, { definition: def });
      pushToast(`Zaimportowano ${list.length} zadań.`, 'success'); setImportOpen(false); setImportText(''); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Błąd importu JSON.', 'error'); }
  };
  return (
    <div>
      <PageHeader title="Quest Library" description="Biblioteka definicji zadań: wyszukiwanie, filtrowanie, edycja, duplikacja, włączanie, archiwizacja, import i eksport."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={() => downloadFile('quest-definitions.json', JSON.stringify(definitions, null, 2))}><Download size={14} /> Eksport</button><button type="button" className="btn btn-sm btn-outline" onClick={() => setImportOpen(true)}><Upload size={14} /> Import</button><button type="button" className="btn btn-sm btn-primary" onClick={() => navigate('/progression/quest-builder')}><Plus size={14} /> Nowe zadanie</button></>} />
      <FilterBar onReset={() => { setSearch(''); setDifficulty(''); setStatus(''); }}>
        <div className="grow min-w-52"><SearchInput value={search} onChange={setSearch} placeholder="Nazwa lub ID zadania…" /></div>
        <select className="select select-bordered select-sm" value={difficulty} onChange={event => setDifficulty(event.target.value)}><option value="">Wszystkie poziomy</option><option value="easy">Łatwe</option><option value="medium">Średnie</option><option value="hard">Trudne</option><option value="optional">Opcjonalne</option></select>
        <select className="select select-bordered select-sm" value={status} onChange={event => setStatus(event.target.value)}><option value="">Wszystkie statusy</option><option value="active">Aktywne</option><option value="inactive">Wyłączone</option></select>
      </FilterBar>
      <div className="panel p-4">
        <DataTable tableId="quest-library" rows={filtered} rowKey={(row: any) => String(row.id)} columns={[
          { key: 'icon', header: 'Ikona', width: 55 }, { key: 'name', header: 'Nazwa' }, { key: 'id', header: 'ID', render: (row: any) => <code className="app-code">{row.id}</code> },
          { key: 'difficulty', header: 'Trudność' }, { key: 'category', header: 'Kategoria' }, { key: 'weight', header: 'Waga', align: 'right' },
          { key: 'objectives', header: 'Cele', render: (row: any) => `${(row.objectives || []).length}` },
          { key: 'rewards', header: 'Nagrody', render: (row: any) => (row.rewards || []).map((reward: any) => `${reward.type}:${reward.amount ?? reward.item ?? ''}`).join(', ') || 'brak' },
          { key: 'version', header: 'Wersja', align: 'right', render: (row: any) => `v${row.version}` },
          { key: 'active', header: 'Status', render: (row: any) => row.active ? <span className="badge badge-success badge-xs">aktywne</span> : <span className="badge badge-ghost badge-xs">wyłączone</span> },
        ]} rowActions={(row: any) => (
          <div className="flex flex-wrap gap-1">
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => navigate(`/progression/quest-builder?quest=${encodeURIComponent(row.id)}`)}>Edytuj</button>
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => void saveDefinition({ ...row, active: !row.active })}>{row.active ? 'Wyłącz' : 'Włącz'}</button>
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => void duplicate(row)}><Copy size={11} /></button>
            <button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => setArchiveTarget(row)}><Trash2 size={11} /></button>
          </div>
        )} exportName="quest-definitions.json" emptyTitle="Brak zadań" emptyHint="Zaimportuj szablony lub utwórz nowe zadanie." />
      </div>
      <ConfirmDialog open={Boolean(archiveTarget)} title="Archiwizuj zadanie" description="Definicja zostanie wyłączona z aktywnej puli. Już przypisane instancje użytkowników zachowają swoją wersję." confirmLabel="Archiwizuj" onConfirm={() => void archive()} onCancel={() => setArchiveTarget(null)} />
      <ConfirmDialog open={importOpen} tone="primary" title="Import definicji zadań (JSON)" confirmLabel="Importuj" onConfirm={() => void importDefinitions()} onCancel={() => setImportOpen(false)}>
        <textarea className="textarea textarea-bordered textarea-sm w-full min-h-48 mt-2 font-mono" placeholder="Wklej JSON definicji lub listę definicji" value={importText} onChange={event => setImportText(event.target.value)} />
      </ConfirmDialog>
    </div>
  );
}

function questPreview(def: any): PreviewMessage {
  const objectives = Array.isArray(def.objectives) ? def.objectives : [];
  const rewards = Array.isArray(def.rewards) ? def.rewards : [];
  return {
    containers: [{
      accentColor: '#EE266F',
      components: [
        { type: 'section', text: `## ${def.icon || '📜'} ${def.name || 'Nazwa zadania'}\n${def.description || 'Opis zadania pojawi się tutaj.'}` },
        { type: 'separator' },
        { type: 'text', content: `**Trudność:** ${def.difficulty || 'easy'} • **Kategoria:** ${def.category || 'general'} • **Okres:** ${def.periodType || def.period_type || 'DAILY'} • **Logika:** ${def.logic || 'ALL'}` },
        { type: 'text', content: objectives.length ? objectives.map((objective: any) => `• \`${objective.type}\` — cel **${objective.target}**`).join('\n') : 'Brak zdefiniowanych celów.' },
        { type: 'text', content: `**Nagrody:** ${rewards.map((reward: any) => `${reward.type} ${reward.amount ?? reward.item ?? ''}${reward.quantity ? ` ×${reward.quantity}` : ''}`).join(', ') || 'brak'}` },
        { type: 'actionRow', components: [{ type: 'button', label: 'Odbierz nagrodę', style: 'success', disabled: true }, { type: 'button', label: 'Wymień zadanie', style: 'secondary' }] },
      ],
    }],
  };
}

export function ProgressionQuestBuilderPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: false });
  const editingId = searchParams.get('quest');
  const [def, setDef] = useState<any>({ id: '', name: '', description: '', icon: '📜', category: 'general', difficulty: 'easy', periodType: 'DAILY', logic: 'ALL', weight: 1, objectives: [], rewards: [], requirements: { minLevel: 0 }, requiredModules: [], allowedChannels: [], excludedChannels: [], allowedRoles: [], excludedRoles: [], maxCompletions: 1, rerollable: true, active: false, optional: false, startsAt: 0, endsAt: 0, version: 1 });
  const [loadedId, setLoadedId] = useState<string | null>(null);
  const [simEvents, setSimEvents] = useState('[{"type":"MESSAGE_COUNT","amount":10}]');
  const [simResult, setSimResult] = useState<any>(null);
  const [saving, setSaving] = useState(false);
  const [showPreview, setShowPreview] = useState(true);
  const registry: any[] = apiState.data?.quests?.objectiveRegistry || [];
  useEffect(() => {
    if (!editingId || loadedId === editingId || !apiState.data) return;
    const found = (apiState.data.quests?.definitions || []).find((item: any) => item.id === editingId);
    if (found) { setDef({ ...found }); setLoadedId(editingId); }
  }, [editingId, apiState.data, loadedId]);
  useEffect(() => { if (!editingId) { setLoadedId(null); } }, [editingId]);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const update = (patch: any) => setDef((prev: any) => ({ ...prev, ...patch }));
  const addObjective = (type = 'MESSAGE_COUNT') => update({ objectives: [...(def.objectives || []), { type, target: type === 'VOICE_DURATION' ? 15 : 1 }] });
  const updateObjective = (index: number, patch: any) => update({ objectives: def.objectives.map((objective: any, idx: number) => idx === index ? { ...objective, ...patch } : objective) });
  const addReward = () => update({ rewards: [...(def.rewards || []), { type: 'coins', amount: 100 }] });
  const updateReward = (index: number, patch: any) => update({ rewards: def.rewards.map((reward: any, idx: number) => idx === index ? { ...reward, ...patch } : reward) });
  const save = async (activeOverride?: boolean) => {
    if (!def.id.trim() || !def.name.trim()) { pushToast('Podaj ID i nazwę zadania.', 'error'); return; }
    if (!(def.objectives || []).length) { pushToast('Dodaj co najmniej jeden cel zadania.', 'error'); return; }
    setSaving(true);
    try {
      const payload = { ...def, active: activeOverride !== undefined ? activeOverride : def.active, objectives: def.objectives.map((objective: any) => ({ ...objective, target: Number(objective.target) })), rewards: def.rewards.map((reward: any) => ({ ...reward, amount: Number(reward.amount || 0), quantity: Number(reward.quantity || 1) })) };
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/definitions`, { definition: payload });
      setDef(payload); setLoadedId(payload.id); pushToast(`Zapisano zadanie ${payload.id}.`, 'success'); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać zadania.', 'error'); }
    finally { setSaving(false); }
  };
  const duplicate = async () => {
    if (!def.id) return;
    const newId = window.prompt('Nowe ID kopii:', `${def.id}_copy`);
    if (!newId) return;
    try { await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/definitions/${encodeURIComponent(def.id)}/duplicate`, { newId }); pushToast('Utworzono kopię.', 'success'); navigate(`/progression/quest-builder?quest=${encodeURIComponent(newId)}`); apiState.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zduplikować.', 'error'); }
  };
  const simulate = async () => {
    try {
      const events = JSON.parse(simEvents);
      const response = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/progression/quests/simulate`, { definitionId: def.id, events });
      setSimResult(response); pushToast('Symulacja zakończona — nie przyznano prawdziwych nagród.', 'info');
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Błąd symulacji. Sprawdź JSON zdarzeń.', 'error'); }
  };
  const preview = questPreview(def);
  return (
    <div>
      <PageHeader title="Quest Builder" description="Wizualny kreator zadań: biblioteka celów, konfiguracja, podgląd Components V2 i symulator bez wpływu na prawdziwe dane."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={() => { setDef({ id: '', name: '', description: '', icon: '📜', category: 'general', difficulty: 'easy', periodType: 'DAILY', logic: 'ALL', weight: 1, objectives: [], rewards: [], requirements: { minLevel: 0 }, requiredModules: [], allowedChannels: [], excludedChannels: [], allowedRoles: [], excludedRoles: [], maxCompletions: 1, rerollable: true, active: false, optional: false, startsAt: 0, endsAt: 0, version: 1 }); navigate('/progression/quest-builder'); }}><Plus size={14} /> Nowe</button><Link to="/progression/quest-library" className="btn btn-sm btn-outline">Biblioteka</Link></>} />
      <div className="grid xl:grid-cols-[230px_minmax(0,1fr)_minmax(300px,0.85fr)] gap-3">
        <aside className="panel p-3 h-max xl:sticky xl:top-16">
          <div className="text-xs font-semibold mb-1">Biblioteka celów</div>
          <div className="text-[10px] text-base-content/45 mb-2">Kliknij, aby dodać cel do zadania.</div>
          <div className="space-y-1.5 max-h-[65vh] overflow-auto">
            {registry.map((objective: any) => (
              <button key={objective.id} type="button" className="w-full text-left rounded-md border border-base-300 bg-base-300/30 px-2 py-1.5 hover:border-primary" onClick={() => addObjective(objective.id)}>
                <div className="text-[11px] font-medium">{objective.name}</div>
                <div className="text-[10px] text-base-content/45">{objective.id} • {objective.unit} • {objective.module}</div>
              </button>
            ))}
          </div>
        </aside>
        <div className="space-y-3">
          <SettingsSection title="Podstawowe informacje">
            <div className="grid sm:grid-cols-2 gap-3">
              <FormField label="ID zadania" required><input className="input input-bordered input-sm" value={def.id} onChange={event => update({ id: event.target.value })} /></FormField>
              <FormField label="Nazwa" required><input className="input input-bordered input-sm" value={def.name} onChange={event => update({ name: event.target.value })} /></FormField>
              <FormField label="Ikona"><input className="input input-bordered input-sm" value={def.icon} onChange={event => update({ icon: event.target.value })} /></FormField>
              <FormField label="Kategoria"><input className="input input-bordered input-sm" value={def.category} onChange={event => update({ category: event.target.value })} /></FormField>
              <FormField label="Trudność"><select className="select select-bordered select-sm" value={def.difficulty} onChange={event => update({ difficulty: event.target.value })}><option value="easy">Łatwe</option><option value="medium">Średnie</option><option value="hard">Trudne</option><option value="optional">Opcjonalne</option></select></FormField>
              <FormField label="Waga losowania"><input type="number" min={1} className="input input-bordered input-sm" value={def.weight} onChange={event => update({ weight: Number(event.target.value) })} /></FormField>
              <FormField label="Typ okresu"><select className="select select-bordered select-sm" value={def.periodType || def.period_type || 'DAILY'} onChange={event => update({ periodType: event.target.value, period_type: event.target.value })}>{['DAILY', 'WEEKLY', 'SEASONAL', 'EVENT', 'ONE_TIME'].map(value => <option key={value} value={value}>{value}</option>)}</select></FormField>
              <FormField label="Logika celów"><select className="select select-bordered select-sm" value={def.logic} onChange={event => update({ logic: event.target.value })}><option value="ALL">ALL — wszystkie warunki</option><option value="ANY">ANY — którykolwiek</option></select></FormField>
              <FormField label="Status"><select className="select select-bordered select-sm" value={def.active ? 'true' : 'false'} onChange={event => update({ active: event.target.value === 'true' })}><option value="false">Szkic / wyłączone</option><option value="true">Opublikowane</option></select></FormField>
              <FormField label="Typ zadania"><select className="select select-bordered select-sm" value={def.optional ? 'optional' : 'mandatory'} onChange={event => update({ optional: event.target.value === 'optional' })}><option value="mandatory">Obowiązkowe</option><option value="optional">Opcjonalne</option></select></FormField>
              <FormField label="Opis" className="sm:col-span-2"><textarea className="textarea textarea-bordered textarea-sm min-h-16" value={def.description} onChange={event => update({ description: event.target.value })} /></FormField>
            </div>
          </SettingsSection>
          <SettingsSection title="Warunki" description="Cele z rejestru typów; wartość docelowa jest walidowana po stronie backendu." actions={<button type="button" className="btn btn-xs btn-outline" onClick={() => addObjective()}><Plus size={12} /> Dodaj warunek</button>}>
            {(def.objectives || []).length === 0 && <Notice kind="warning">Dodaj co najmniej jeden cel.</Notice>}
            <div className="space-y-2">
              {(def.objectives || []).map((objective: any, index: number) => (
                <div key={index} className="grid sm:grid-cols-[1.5fr_0.6fr_auto] gap-1.5 items-center">
                  <select className="select select-bordered select-sm" value={objective.type} onChange={event => updateObjective(index, { type: event.target.value })}>{registry.map((item: any) => <option key={item.id} value={item.id}>{item.name} ({item.id})</option>)}</select>
                  <input type="number" min={0} step="any" className="input input-bordered input-sm" placeholder="Wartość docelowa" value={objective.target} onChange={event => updateObjective(index, { target: Number(event.target.value) })} />
                  <button type="button" className="btn btn-ghost btn-sm btn-square text-error" onClick={() => update({ objectives: def.objectives.filter((_: any, idx: number) => idx !== index) })} aria-label="Usuń cel"><Trash2 size={13} /></button>
                </div>
              ))}
            </div>
          </SettingsSection>
          <SettingsSection title="Nagrody" actions={<button type="button" className="btn btn-xs btn-outline" onClick={addReward}><Plus size={12} /> Dodaj nagrodę</button>}>
            <div className="space-y-2">
              {(def.rewards || []).map((reward: any, index: number) => (
                <div key={index} className="grid sm:grid-cols-[1fr_0.7fr_1fr_0.6fr_auto] gap-1.5 items-center">
                  <select className="select select-bordered select-sm" value={reward.type} onChange={event => updateReward(index, { type: event.target.value })}>{['coins', 'xp', 'item', 'rolls', 'title', 'badge'].map(type => <option key={type} value={type}>{type}</option>)}</select>
                  <input type="number" className="input input-bordered input-sm" placeholder="Wartość" value={reward.amount ?? 0} onChange={event => updateReward(index, { amount: Number(event.target.value) })} />
                  <input className="input input-bordered input-sm" placeholder="ID przedmiotu / nazwa tytułu" value={reward.item || reward.name || ''} onChange={event => updateReward(index, { item: event.target.value, name: event.target.value })} />
                  <input type="number" min={1} className="input input-bordered input-sm" value={reward.quantity ?? 1} onChange={event => updateReward(index, { quantity: Number(event.target.value) })} />
                  <button type="button" className="btn btn-ghost btn-sm btn-square text-error" onClick={() => update({ rewards: def.rewards.filter((_: any, idx: number) => idx !== index) })} aria-label="Usuń nagrodę"><Trash2 size={13} /></button>
                </div>
              ))}
              {(def.rewards || []).length === 0 && <Notice kind="info">Brak nagród — zadanie nie przyzna nagrody po ukończeniu.</Notice>}
            </div>
          </SettingsSection>
          <SettingsSection title="Dostępność i wymagania" defaultOpen={false}>
            <div className="grid sm:grid-cols-2 gap-3">
              <FormField label="Wymagany poziom"><input type="number" min={0} className="input input-bordered input-sm" value={def.requirements?.minLevel || 0} onChange={event => update({ requirements: { ...(def.requirements || {}), minLevel: Number(event.target.value) } })} /></FormField>
              <FormField label="Wymagane moduły (przecinek)"><input className="input input-bordered input-sm" value={(def.requiredModules || []).join(', ')} onChange={event => update({ requiredModules: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
              <FormField label="Dozwolone role (ID, przecinek)"><input className="input input-bordered input-sm" value={(def.allowedRoles || []).join(', ')} onChange={event => update({ allowedRoles: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
              <FormField label="Wykluczone role (ID, przecinek)"><input className="input input-bordered input-sm" value={(def.excludedRoles || []).join(', ')} onChange={event => update({ excludedRoles: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
              <FormField label="Dozwolone kanały (ID, przecinek)"><input className="input input-bordered input-sm" value={(def.allowedChannels || []).join(', ')} onChange={event => update({ allowedChannels: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
              <FormField label="Wykluczone kanały (ID, przecinek)"><input className="input input-bordered input-sm" value={(def.excludedChannels || []).join(', ')} onChange={event => update({ excludedChannels: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
              <FormField label="Możliwość wymiany"><select className="select select-bordered select-sm" value={String(def.rerollable !== false)} onChange={event => update({ rerollable: event.target.value === 'true' })}><option value="true">Tak</option><option value="false">Nie</option></select></FormField>
              <FormField label="Maksymalna liczba powtórzeń"><input type="number" min={1} className="input input-bordered input-sm" value={def.maxCompletions || 1} onChange={event => update({ maxCompletions: Number(event.target.value) })} /></FormField>
            </div>
          </SettingsSection>
          <div className="app-sticky-save flex flex-wrap items-center gap-2">
            <button type="button" className="btn btn-sm btn-outline" disabled={saving} onClick={() => void save(false)}><Save size={14} /> Zapisz szkic</button>
            <button type="button" className="btn btn-sm btn-success" disabled={saving} onClick={() => void save(true)}><Save size={14} /> Opublikuj</button>
            <button type="button" className="btn btn-sm btn-ghost" onClick={() => void duplicate()} disabled={!def.id}><Copy size={14} /> Duplikuj</button>
            <button type="button" className="btn btn-sm btn-primary ml-auto" onClick={() => void simulate()}><FlaskConical size={14} /> Testuj / symuluj</button>
          </div>
        </div>
        <aside className="space-y-3">
          <div className="flex items-center justify-between gap-2"><div className="text-xs text-base-content/55">Podgląd Components V2 / Discord</div><button type="button" className="btn btn-ghost btn-xs" onClick={() => setShowPreview(value => !value)}>{showPreview ? 'Ukryj' : 'Pokaż'}</button></div>
          {showPreview && <DiscordComponentPreview message={preview} title="Podgląd zadania" />}
          <div className="panel p-4">
            <div className="text-xs font-semibold mb-1.5">Symulator zadania</div>
            <p className="text-[11px] text-base-content/50 mb-2">Zdarzenia domenowe w JSON. Symulacja korzysta z backendowego `simulation_preview` i nie przyznaje prawdziwych nagród, monet, XP ani przedmiotów.</p>
            <textarea className="textarea textarea-bordered textarea-sm w-full font-mono min-h-24" value={simEvents} onChange={event => setSimEvents(event.target.value)} aria-label="Zdarzenia symulacji JSON" />
            <button type="button" className="btn btn-sm btn-outline mt-2" onClick={() => void simulate()}><FlaskConical size={14} /> Uruchom symulację</button>
            {simResult && (
              <div className="mt-3 space-y-2 text-xs">
                <div className={`badge ${simResult.completed ? 'badge-success' : 'badge-warning'}`}>{simResult.completed ? 'Zadanie ukończone' : 'Zadanie w trakcie'}</div>
                {(simResult.progress || []).map((item: any, index: number) => <div key={index} className="flex justify-between gap-2 border-b border-base-300/50 pb-1"><code className="app-code">{item.type}</code><span>{item.current} / {item.target}</span></div>)}
                <div className="text-base-content/55">Nagrody: {JSON.stringify(simResult.rewards || [])}</div>
              </div>
            )}
          </div>
          <details className="panel p-4 text-xs"><summary className="cursor-pointer font-semibold">Model JSON zadania</summary><div className="mt-2"><JsonBlock value={def} maxHeight={300} /></div></details>
        </aside>
      </div>
    </div>
  );
}

export function ProgressionSchedulePage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: true });
  const [settings, setSettings] = useState<any>(null);
  const [bonusText, setBonusText] = useState('');
  const [milestonesText, setMilestonesText] = useState('');
  const [day, setDay] = useState({ dayKey: '', mode: 'manual', set: '' });
  useEffect(() => {
    const qs = apiState.data?.quests?.settings;
    if (qs && !settings) {
      setSettings({ ...qs });
      setBonusText(JSON.stringify(qs.completionBonus || [], null, 2));
      setMilestonesText(JSON.stringify(qs.streakMilestones || [], null, 2));
    }
  }, [apiState.data, settings]);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const quests = apiState.data?.quests || {};
  const schedules: any[] = quests.schedules || [];
  const nextReset = quests.nextReset;
  const saveSettings = async () => {
    try {
      const completionBonus = JSON.parse(bonusText);
      const streakMilestones = JSON.parse(milestonesText);
      const response = await apiJson.patch<any>(`/api/v1/guilds/${selectedGuildId}/progression/quests/settings`, { settings: { ...settings, completionBonus, streakMilestones } });
      setSettings({ ...response.settings }); pushToast('Zapisano ustawienia harmonogramu zadań.', 'success'); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nieprawidłowe dane JSON lub błąd zapisu.', 'error'); }
  };
  const saveDay = async () => {
    if (!day.dayKey) { pushToast('Wybierz dzień.', 'error'); return; }
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/schedule`, { dayKey: day.dayKey, mode: day.mode, set: day.set.split(',').map(item => item.trim()).filter(Boolean) });
      pushToast('Zapisano zestaw dzienny.', 'success'); setDay({ dayKey: '', mode: 'manual', set: '' }); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać harmonogramu.', 'error'); }
  };
  const deleteDay = async (dayKey: string) => {
    try { await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/quests/schedule`, { dayKey, delete: true }); pushToast('Usunięto harmonogram dnia.', 'success'); apiState.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się usunąć harmonogramu.', 'error'); }
  };
  return (
    <div>
      <PageHeader title="Quest Schedule" description="Harmonogram resetu zadań, strefa czasowa z obsługą DST, liczba zadań, tryb przypisywania, zestawy dzienne, bonusy i kamienie milowe serii."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>} />
      {settings && (
        <div className="grid lg:grid-cols-[1.2fr_0.8fr] gap-3">
          <div className="panel p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2"><h3 className="font-semibold text-sm">Ustawienia resetu i przydziału</h3><span className="text-xs text-base-content/50">Następny reset: <b>{nextReset ? formatDate(nextReset, 'long') : '—'}</b></span></div>
            <div className="grid sm:grid-cols-2 gap-3">
              <FormField label="Moduł zadań"><select className="select select-bordered select-sm" value={String(settings.enabled)} onChange={event => setSettings({ ...settings, enabled: event.target.value === 'true' })}><option value="true">Włączony</option><option value="false">Wyłączony</option></select></FormField>
              <FormField label="Strefa czasowa" description="IANA, np. Europe/Warsaw"><input className="input input-bordered input-sm" value={settings.timezone || ''} onChange={event => setSettings({ ...settings, timezone: event.target.value })} /></FormField>
              <FormField label="Godzina resetu"><input type="number" min={0} max={23} className="input input-bordered input-sm" value={settings.resetHour ?? 0} onChange={event => setSettings({ ...settings, resetHour: Number(event.target.value) })} /></FormField>
              <FormField label="Minuta resetu"><input type="number" min={0} max={59} className="input input-bordered input-sm" value={settings.resetMinute ?? 0} onChange={event => setSettings({ ...settings, resetMinute: Number(event.target.value) })} /></FormField>
              <FormField label="Tryb przypisywania"><select className="select select-bordered select-sm" value={settings.mode || 'individual'} onChange={event => setSettings({ ...settings, mode: event.target.value })}><option value="individual">Indywidualne</option><option value="same_all">Te same dla wszystkich</option><option value="manual">Ręczny zestaw</option><option value="role_group">Grupy ról (fallback indywidualny)</option></select></FormField>
              <FormField label="Okno odbioru nagród (h po okresie)"><input type="number" min={1} max={720} className="input input-bordered input-sm" value={settings.claimWindowHours ?? 24} onChange={event => setSettings({ ...settings, claimWindowHours: Number(event.target.value) })} /></FormField>
              <FormField label="Łatwe dziennie"><input type="number" min={0} max={20} className="input input-bordered input-sm" value={settings.easyCount ?? 2} onChange={event => setSettings({ ...settings, easyCount: Number(event.target.value) })} /></FormField>
              <FormField label="Średnie dziennie"><input type="number" min={0} max={20} className="input input-bordered input-sm" value={settings.mediumCount ?? 2} onChange={event => setSettings({ ...settings, mediumCount: Number(event.target.value) })} /></FormField>
              <FormField label="Trudne dziennie"><input type="number" min={0} max={20} className="input input-bordered input-sm" value={settings.hardCount ?? 1} onChange={event => setSettings({ ...settings, hardCount: Number(event.target.value) })} /></FormField>
              <FormField label="Darmowe wymiany dziennie"><input type="number" min={0} max={20} className="input input-bordered input-sm" value={settings.freeRerollsPerDay ?? 1} onChange={event => setSettings({ ...settings, freeRerollsPerDay: Number(event.target.value) })} /></FormField>
            </div>
            <div className="grid sm:grid-cols-2 gap-3">
              <FormField label="Bonus za komplet (JSON nagród)"><textarea className="textarea textarea-bordered textarea-sm font-mono min-h-28" value={bonusText} onChange={event => setBonusText(event.target.value)} /></FormField>
              <FormField label="Kamienie milowe serii (JSON: [[dni,[nagrody]],...])"><textarea className="textarea textarea-bordered textarea-sm font-mono min-h-28" value={milestonesText} onChange={event => setMilestonesText(event.target.value)} /></FormField>
            </div>
            <button type="button" className="btn btn-primary btn-sm" onClick={() => void saveSettings()}><Save size={14} /> Zapisz ustawienia</button>
          </div>
          <div className="space-y-3">
            <div className="panel p-4">
              <h3 className="font-semibold text-sm mb-2 flex items-center gap-1.5"><CalendarClock size={14} /> Zaplanowane zestawy dzienne</h3>
              <div className="grid sm:grid-cols-2 gap-2">
                <FormField label="Dzień"><input type="date" className="input input-bordered input-sm" value={day.dayKey} onChange={event => setDay({ ...day, dayKey: event.target.value })} /></FormField>
                <FormField label="Tryb"><select className="select select-bordered select-sm" value={day.mode} onChange={event => setDay({ ...day, mode: event.target.value })}><option value="manual">Ręczny zestaw</option><option value="same_all">Te same dla wszystkich</option><option value="individual">Indywidualne</option></select></FormField>
              </div>
              <FormField label="ID zadań (przecinek)" className="mt-2"><input className="input input-bordered input-sm" placeholder="q_chat_15, q_voice_15" value={day.set} onChange={event => setDay({ ...day, set: event.target.value })} /></FormField>
              <button type="button" className="btn btn-sm btn-outline mt-2" onClick={() => void saveDay()}><Plus size={13} /> Zapisz dzień</button>
              <div className="mt-3 space-y-1.5">
                {schedules.length === 0 ? <div className="text-xs text-base-content/45 text-center py-3">Brak ręcznych zestawów dziennych.</div> : schedules.map(item => (
                  <div key={item.dayKey} className="flex items-start justify-between gap-2 border border-base-300 rounded-md px-2.5 py-2 text-xs">
                    <div className="min-w-0"><div className="font-medium">{item.dayKey} <span className="badge badge-ghost badge-xs">{item.mode}</span></div><div className="text-base-content/50 break-words">{(item.set || []).join(', ') || 'pusty'}</div></div>
                    <button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => void deleteDay(item.dayKey)}><Trash2 size={12} /></button>
                  </div>
                ))}
              </div>
            </div>
            <div className="panel p-4 text-xs text-base-content/60">
              <b className="text-base-content">Zasady okresów:</b> okresy są liczone na podstawie skonfigurowanej strefy i godziny resetu, dzięki czemu restart bota lub niedostępność w momencie resetu nie zmienia identyfikatora okresu. Zmiana definicji zadania nie modyfikuje już przypisanych instancji.
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export function ProgressionRewardsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression/bundles` : null, { live: true });
  const [id, setId] = useState('');
  const [name, setName] = useState('');
  const [rewards, setRewards] = useState<any[]>([{ type: 'coins', amount: 100 }]);
  const [deleteTarget, setDeleteTarget] = useState<any>(null);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  const bundles: any[] = apiState.data?.items || [];
  const save = async () => {
    if (!id.trim() || !name.trim()) { pushToast('Podaj ID i nazwę zestawu.', 'error'); return; }
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/bundles`, { id: id.trim(), name: name.trim(), rewards });
      pushToast('Zapisano zestaw nagród.', 'success'); apiState.reload(); setId(''); setName(''); setRewards([{ type: 'coins', amount: 100 }]);
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać zestawu.', 'error'); }
  };
  const remove = async () => {
    if (!deleteTarget) return;
    try { await apiJson.delete(`/api/v1/guilds/${selectedGuildId}/progression/bundles/${encodeURIComponent(deleteTarget.id)}`); pushToast('Usunięto zestaw.', 'success'); setDeleteTarget(null); apiState.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się usunąć zestawu.', 'error'); }
  };
  const load = (bundle: any) => { setId(bundle.id); setName(bundle.name); setRewards(JSON.parse(JSON.stringify(bundle.rewards || []))); };
  return (
    <div>
      <PageHeader title="Reward Editor" description="Wspólny edytor zestawów nagród dla zadań, osiągnięć i przyszłych modułów. Zestawy są zapisywane w `reward_bundles` i mogą być wielokrotnie wykorzystywane."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>} />
      <div className="grid lg:grid-cols-[0.9fr_1.1fr] gap-3">
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Zapisane zestawy</h3>
          <DataTable tableId="reward-bundles" rows={bundles} rowKey={(row: any) => String(row.id)} columns={[
            { key: 'id', header: 'ID', render: (row: any) => <code className="app-code">{row.id}</code> }, { key: 'name', header: 'Nazwa' },
            { key: 'rewards', header: 'Nagrody', render: (row: any) => (row.rewards || []).map((reward: any) => `${reward.type} ${reward.amount ?? reward.item ?? ''}`).join(', ') },
          ]} rowActions={(row: any) => <div className="flex gap-0.5"><button type="button" className="btn btn-ghost btn-xs" onClick={() => load(row)}>Wczytaj</button><button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => setDeleteTarget(row)}><Trash2 size={12} /></button></div>} emptyTitle="Brak zestawów nagród" emptyHint="Utwórz pierwszy zestaw po prawej stronie." />
        </div>
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Edytor zestawu</h3>
          <div className="grid sm:grid-cols-2 gap-3">
            <FormField label="ID zestawu" required><input className="input input-bordered input-sm" placeholder="np. daily_pack" value={id} onChange={event => setId(event.target.value)} /></FormField>
            <FormField label="Nazwa" required><input className="input input-bordered input-sm" value={name} onChange={event => setName(event.target.value)} /></FormField>
          </div>
          <div className="flex items-center justify-between mt-3 mb-2"><div className="text-xs font-semibold">Nagrody</div><button type="button" className="btn btn-xs btn-outline" onClick={() => setRewards([...rewards, { type: 'coins', amount: 50 }])}><Plus size={12} /> Dodaj nagrodę</button></div>
          <div className="space-y-2">
            {rewards.map((reward, index) => (
              <div key={index} className="grid sm:grid-cols-[1fr_0.7fr_1fr_0.6fr_auto] gap-1.5 items-center">
                <select className="select select-bordered select-sm" value={reward.type} onChange={event => setRewards(rewards.map((item, idx) => idx === index ? { ...item, type: event.target.value } : item))}>{['coins', 'xp', 'item', 'rolls', 'title', 'badge'].map(type => <option key={type} value={type}>{type}</option>)}</select>
                <input type="number" className="input input-bordered input-sm" value={reward.amount ?? 0} onChange={event => setRewards(rewards.map((item, idx) => idx === index ? { ...item, amount: Number(event.target.value) } : item))} />
                <input className="input input-bordered input-sm" placeholder="ID przedmiotu / nazwa" value={reward.item || reward.name || ''} onChange={event => setRewards(rewards.map((item, idx) => idx === index ? { ...item, item: event.target.value, name: event.target.value } : item))} />
                <input type="number" min={1} className="input input-bordered input-sm" value={reward.quantity ?? 1} onChange={event => setRewards(rewards.map((item, idx) => idx === index ? { ...item, quantity: Number(event.target.value) } : item))} />
                <button type="button" className="btn btn-ghost btn-sm btn-square text-error" onClick={() => setRewards(rewards.filter((_, idx) => idx !== index))}><Trash2 size={13} /></button>
              </div>
            ))}
          </div>
          <button type="button" className="btn btn-primary btn-sm mt-3" onClick={() => void save()}><Save size={14} /> Zapisz zestaw</button>
        </div>
      </div>
      <ConfirmDialog open={Boolean(deleteTarget)} title="Usuń zestaw nagród" confirmLabel="Usuń" onConfirm={() => void remove()} onCancel={() => setDeleteTarget(null)} />
    </div>
  );
}

export function ProgressionUsersPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [userId, setUserId] = useState('');
  const [loadedUser, setLoadedUser] = useState('');
  const [reason, setReason] = useState('');
  const [itemForm, setItemForm] = useState({ userId: '', itemId: '', quantity: 1, action: 'grant' });
  const [questForm, setQuestForm] = useState({ userId: '', definitionId: '', assignmentId: '', action: 'assign', progress: '{}' });
  const [effectTarget, setEffectTarget] = useState<{ userId: string; effectId: string } | null>(null);
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') && loadedUser ? `/api/v1/guilds/${selectedGuildId}/progression/users/${encodeURIComponent(loadedUser)}` : null, { live: true });
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  const data = apiState.data || {};
  const loadUser = () => { if (!userId.trim()) { pushToast('Podaj ID użytkownika.', 'error'); return; } setLoadedUser(userId.trim()); setItemForm(prev => ({ ...prev, userId: userId.trim() })); setQuestForm(prev => ({ ...prev, userId: userId.trim() })); };
  const perform = async (path: string, body: any, okMessage: string) => {
    try { await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/${path}`, body); pushToast(okMessage, 'success'); setReason(''); apiState.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Operacja nie powiodła się.', 'error'); }
  };
  return (
    <div>
      <PageHeader title="Progression Users" description="Administracja ekwipunkiem, efektami i zadaniami użytkownika. Każda operacja wymaga powodu i jest zapisywana w audycie."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>} />
      <div className="panel p-4 mb-3 flex flex-wrap items-end gap-2">
        <div className="grow min-w-64"><FormField label="ID użytkownika Discord"><input className="input input-bordered input-sm" value={userId} onChange={event => setUserId(event.target.value)} placeholder="np. 123456789012345678" /></FormField></div>
        <button type="button" className="btn btn-primary btn-sm" onClick={loadUser}>Wczytaj profil</button>
        {loadedUser && <button type="button" className="btn btn-outline btn-sm" onClick={() => inspectUser(loadedUser)}>Otwórz inspektora</button>}
      </div>
      {apiState.error && <ErrorState error={apiState.error} onRetry={apiState.reload} />}
      {!loadedUser ? <EmptyState title="Wybierz użytkownika" description="Podaj ID użytkownika, aby zarządzać jego ekwipunkiem, aktywnymi efektami i zadaniami." /> : apiState.loading && !apiState.data ? <LoadingState /> : (
        <>
          <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
            <StatCard label="Przedmioty" value={formatNumber((data.inventory || []).length)} />
            <StatCard label="Aktywne efekty" value={formatNumber((data.effects || []).length)} />
            <StatCard label="Zadania dziś" value={formatNumber((data.assignments || []).length)} hint={`Seria: ${data.streak?.current ?? 0} dni`} />
            <StatCard label="Wymiany" value={formatNumber((data.rerolls?.freeLeft ?? 0))} hint={`Bilety: ${data.rerolls?.extraTickets ?? 0}`} />
          </div>
          <div className="grid lg:grid-cols-2 gap-3 mb-3">
            <div className="panel p-4">
              <h3 className="font-semibold text-sm mb-2">Ekwipunek</h3>
              <DataTable tableId="prog-user-inventory" rows={data.inventory || []} rowKey={(row: any) => row.id} columns={[{ key: 'name', header: 'Przedmiot' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'quantity', header: 'Ilość', align: 'right' }, { key: 'reserved', header: 'Zarezerwowane', align: 'right' }, { key: 'available', header: 'Dostępne', align: 'right' }]} emptyTitle="Pusty ekwipunek" />
            </div>
            <div className="panel p-4">
              <h3 className="font-semibold text-sm mb-2">Aktywne efekty</h3>
              <DataTable tableId="prog-user-effects" rows={(data.effects || []).map((item: any[]) => ({ id: item[0], effectType: item[1], value: item[2], source: item[3], startedAt: item[4], expiresAt: item[5] }))} rowKey={(row: any) => row.id} columns={[{ key: 'effectType', header: 'Efekt' }, { key: 'value', header: 'Wartość', align: 'right' }, { key: 'source', header: 'Źródło' }, { key: 'expiresAt', header: 'Wygasa', render: (row: any) => row.expiresAt ? formatDate(row.expiresAt) : 'bezterminowo' }]} rowActions={(row: any) => <button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => setEffectTarget({ userId: loadedUser, effectId: row.id })}>Anuluj</button>} emptyTitle="Brak efektów" />
            </div>
          </div>
          <div className="grid lg:grid-cols-2 gap-3 mb-3">
            <div className="panel p-4 space-y-2">
              <h3 className="font-semibold text-sm">Przyznaj / odbierz przedmiot</h3>
              <div className="grid sm:grid-cols-3 gap-2">
                <input className="input input-bordered input-sm" placeholder="ID przedmiotu" value={itemForm.itemId} onChange={event => setItemForm({ ...itemForm, itemId: event.target.value })} />
                <input type="number" min={1} className="input input-bordered input-sm" value={itemForm.quantity} onChange={event => setItemForm({ ...itemForm, quantity: Number(event.target.value) })} />
                <select className="select select-bordered select-sm" value={itemForm.action} onChange={event => setItemForm({ ...itemForm, action: event.target.value })}><option value="grant">Przyznaj</option><option value="remove">Odbierz</option></select>
              </div>
              <textarea className="textarea textarea-bordered textarea-sm" placeholder="Powód (wymagany)" value={reason} onChange={event => setReason(event.target.value)} />
              <div className="flex gap-2"><button type="button" className="btn btn-sm btn-success" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform('inventory/grant', { userId: loadedUser, itemId: itemForm.itemId, quantity: itemForm.quantity, reason: reason.trim() }, 'Przyznano przedmiot.'); }}>Przyznaj</button><button type="button" className="btn btn-sm btn-error btn-outline" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform('inventory/remove', { userId: loadedUser, itemId: itemForm.itemId, quantity: itemForm.quantity, reason: reason.trim() }, 'Odebrano przedmiot.'); }}>Odbierz</button></div>
            </div>
            <div className="panel p-4 space-y-2">
              <h3 className="font-semibold text-sm">Zadania administracyjnie</h3>
              <div className="grid sm:grid-cols-2 gap-2">
                <input className="input input-bordered input-sm" placeholder="ID definicji (assign)" value={questForm.definitionId} onChange={event => setQuestForm({ ...questForm, definitionId: event.target.value })} />
                <input className="input input-bordered input-sm" placeholder="ID przypisania" value={questForm.assignmentId} onChange={event => setQuestForm({ ...questForm, assignmentId: event.target.value })} />
              </div>
              <input className="input input-bordered input-sm w-full" placeholder='Postęp JSON, np. {"0:MESSAGE_COUNT":5}' value={questForm.progress} onChange={event => setQuestForm({ ...questForm, progress: event.target.value })} />
              <div className="flex flex-wrap gap-2">
                <button type="button" className="btn btn-xs btn-primary" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform(`quests/users/${encodeURIComponent(loadedUser)}/assign`, { definitionId: questForm.definitionId, reason: reason.trim() }, 'Przypisano zadanie.'); }}>Przypisz</button>
                <button type="button" className="btn btn-xs btn-outline" onClick={() => { try { const progress = JSON.parse(questForm.progress || '{}'); if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform(`quests/users/${encodeURIComponent(loadedUser)}/progress`, { assignmentId: questForm.assignmentId, progress, reason: reason.trim() }, 'Zapisano postęp.'); } catch { pushToast('Nieprawidłowy JSON postępu.', 'error'); } }}>Zmień postęp</button>
                <button type="button" className="btn btn-xs btn-outline" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform(`quests/users/${encodeURIComponent(loadedUser)}/complete`, { assignmentId: questForm.assignmentId, reason: reason.trim() }, 'Ukończono zadanie.'); }}>Ukończ</button>
                <button type="button" className="btn btn-xs btn-outline" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform(`quests/users/${encodeURIComponent(loadedUser)}/reset`, { assignmentId: questForm.assignmentId, reason: reason.trim() }, 'Zresetowano postęp.'); }}>Resetuj</button>
                <button type="button" className="btn btn-xs btn-outline" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform(`quests/users/${encodeURIComponent(loadedUser)}/reroll`, { reason: reason.trim() }, 'Przyznano wymianę.'); }}>Przyznaj wymianę</button>
                <button type="button" className="btn btn-xs btn-error btn-outline" onClick={() => { if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform(`quests/users/${encodeURIComponent(loadedUser)}/cancel`, { assignmentId: questForm.assignmentId, reason: reason.trim() }, 'Anulowano przypisanie.'); }}>Anuluj zadanie</button>
              </div>
            </div>
          </div>
          <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Zadania i historia</h3>
            <DataTable tableId="prog-user-quests" rows={[...(data.assignments || []), ...(data.history || [])]} rowKey={(row: any, index: number) => `${row.id}-${index}`} columns={[{ key: 'name', header: 'Zadanie' }, { key: 'periodKey', header: 'Okres' }, { key: 'difficulty', header: 'Trudność' }, { key: 'status', header: 'Status' }, { key: 'completedAt', header: 'Ukończono', render: (row: any) => row.completedAt ? formatDate(row.completedAt) : '—' }, { key: 'claimedAt', header: 'Odebrano', render: (row: any) => row.claimedAt ? formatDate(row.claimedAt) : '—' }]} emptyTitle="Brak zadań" />
          </div>
          <div className="panel p-4 mt-3"><h3 className="font-semibold text-sm mb-2">Historia operacji na przedmiotach i zdarzenia</h3>
            <DataTable tableId="prog-user-tx" rows={data.transactions || []} rowKey={(row: any, index: number) => `${row.createdAt}-${row.definitionId}-${index}`} columns={[{ key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) }, { key: 'definitionId', header: 'Przedmiot' }, { key: 'amount', header: 'Zmiana', align: 'right' }, { key: 'kind', header: 'Typ' }, { key: 'reason', header: 'Powód' }]} emptyTitle="Brak historii" />
          </div>
        </>
      )}
      <ConfirmDialog open={Boolean(effectTarget)} title="Anuluj efekt użytkownika" confirmLabel="Anuluj efekt" onConfirm={() => { if (!effectTarget) return; if (!reason.trim()) { pushToast('Podaj powód.', 'error'); return; } void perform('inventory/effects/cancel', { userId: effectTarget.userId, effectId: effectTarget.effectId, reason: reason.trim() }, 'Anulowano efekt.'); setEffectTarget(null); }} onCancel={() => setEffectTarget(null)}>
        <textarea className="textarea textarea-bordered textarea-sm w-full mt-2" placeholder="Powód (wymagany)" value={reason} onChange={event => setReason(event.target.value)} />
      </ConfirmDialog>
    </div>
  );
}
