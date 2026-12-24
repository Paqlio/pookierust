import React, { useState } from 'react';
import { Link } from 'react-router-dom';
import { Coins, Download, Gavel, RefreshCw, Store, TrendingDown, TrendingUp, Wallet } from 'lucide-react';
import { useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatNumber, toCsv } from '../lib/format';
import { BarChart, ChartContainer, DataTable, EmptyState, ErrorState, LoadingState, Notice, PageHeader, StatCard } from '../components/ui';
import { inspectUser } from '../components/UserInspector';

export function EconomyPage({ mode = 'overview' }: { mode?: 'overview' | 'transactions' | 'shop' | 'marketplace' }) {
  const { selectedGuildId, hasPermission, pushToast, preferences, updatePreferences } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/economy` : null, { live: true });
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const data = apiState.data || {};
  const settings = data.settings || {};
  const stats = data.stats || {};
  const accounts: any[] = data.accounts || [];
  const transactions: any[] = data.transactions || [];
  const marketplace: any[] = data.marketplace || [];
  const products: any[] = data.products || [];
  const audit: any[] = data.audit || [];
  const [filterUser, setFilterUser] = useState('');
  const [filterKind, setFilterKind] = useState('');
  const filteredTransactions = transactions.filter(item => (!filterUser || String(item.userId).includes(filterUser)) && (!filterKind || item.kind === filterKind));
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  const currency = `${settings.currencyNamePlural || 'monety'}`;
  const exportJson = (name: string, payload: unknown) => downloadFile(`${name}.json`, JSON.stringify(payload, null, 2));
  const exportTransactions = () => downloadFile(`transactions-${new Date().toISOString().slice(0, 10)}.csv`, toCsv(filteredTransactions.map(item => ({ createdAt: item.createdAt, userId: item.userId, amount: item.amount, kind: item.kind, module: item.module, reason: item.reason, before: item.before, after: item.after })), ['createdAt', 'userId', 'amount', 'kind', 'module', 'reason', 'before', 'after']), 'text/csv');
  const title = mode === 'transactions' ? 'Transactions' : mode === 'shop' ? 'Shop' : mode === 'marketplace' ? 'Marketplace' : 'Economy Overview';
  const description = mode === 'transactions' ? 'Pełna historia transakcji ekonomii z filtrowaniem, eksportem i przejściem do inspektora użytkownika.'
    : mode === 'shop' ? 'Produkty sklepu ekonomii skonfigurowane w module Economy Core.'
    : mode === 'marketplace' ? 'Rynek postaci anime: aktywne oferty, ceny, sprzedający i prowizje.'
    : 'Centralny przegląd podaży pieniądza, kont, transakcji, sklepu i rynku. Dane pochodzą z Economy Core.';
  return (
    <div>
      <PageHeader title={title} description={description} actions={<>
        <button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>
        {mode === 'overview' && <button type="button" className="btn btn-sm btn-outline" onClick={() => exportJson('economy-overview', { stats, settings })}><Download size={14} /> Eksport</button>}
        {mode === 'transactions' && <button type="button" className="btn btn-sm btn-outline" onClick={exportTransactions}><Download size={14} /> CSV</button>}
        <Link to="/progression/inventory" className="btn btn-sm btn-outline">Ekwipunek</Link>
        <Link to="/progression/auctions" className="btn btn-sm btn-outline">Aukcje</Link>
      </>} />
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : apiState.loading && !apiState.data ? <LoadingState /> : (
        <>
          {mode === 'overview' && (
            <>
              <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2.5 mb-3">
                <StatCard label="Podaż pieniądza" value={formatNumber(stats.totalSupply)} hint={currency} icon={<Coins size={16} />} />
                <StatCard label="Wygenerowano dziś" value={formatNumber(stats.generatedToday)} tone="success" icon={<TrendingUp size={16} />} />
                <StatCard label="Usunięto dziś" value={formatNumber(stats.removedToday)} tone="warning" icon={<TrendingDown size={16} />} />
                <StatCard label="Średnie saldo" value={formatNumber(Math.round(stats.averageBalance || 0))} />
                <StatCard label="Mediana salda" value={formatNumber(stats.medianBalance)} />
                <StatCard label="Aktywne konta" value={formatNumber(stats.activeAccounts)} icon={<Wallet size={16} />} />
                <StatCard label="Transakcje" value={formatNumber(stats.transactionCount)} />
                <StatCard label="Wartość rynku" value={formatNumber(stats.marketValue)} />
              </div>
              <div className="grid lg:grid-cols-2 gap-3 mb-3">
                <ChartContainer title="Największe źródła pieniędzy" subtitle="Rzeczywiste sumy według typu transakcji" empty={!(data.topSources || []).length}>
                  <BarChart data={(data.topSources || []).map((item: any) => ({ label: item.kind, value: Number(item.amount || 0) }))} color="var(--app-success)" />
                </ChartContainer>
                <ChartContainer title="Największe wydatki" subtitle="Rzeczywiste sumy według typu transakcji" empty={!(data.topSpending || []).length}>
                  <BarChart data={(data.topSpending || []).map((item: any) => ({ label: item.kind, value: Math.abs(Number(item.amount || 0)) }))} color="var(--app-warning)" />
                </ChartContainer>
              </div>
              <div className="panel p-4 mb-3">
                <div className="flex flex-wrap items-center justify-between gap-2 mb-2"><h3 className="font-semibold text-sm">Konta ekonomii</h3><div className="flex gap-2"><Link to="/progression/users" className="btn btn-xs btn-ghost">Administracja użytkownikami</Link><button type="button" className="btn btn-xs btn-outline" onClick={() => exportJson('economy-accounts', accounts)}><Download size={12} /> JSON</button></div></div>
                <DataTable tableId="economy-accounts" rows={accounts} rowKey={(row: any) => String(row.userId)} onRowClick={(row: any) => inspectUser(String(row.userId))} columns={[
                  { key: 'userId', header: 'Użytkownik', render: (row: any) => `ID ${row.userId}` },
                  { key: 'cash', header: 'Gotówka', align: 'right', render: (row: any) => formatNumber(row.cash) },
                  { key: 'bank', header: 'Bank', align: 'right', render: (row: any) => formatNumber(row.bank) },
                  { key: 'reserved', header: 'Zarezerwowane', align: 'right', render: (row: any) => formatNumber(row.reserved) },
                  { key: 'netWorth', header: 'Majątek', align: 'right', render: (row: any) => formatNumber(row.netWorth) },
                  { key: 'totalEarned', header: 'Zarobione', align: 'right', render: (row: any) => formatNumber(row.totalEarned) },
                  { key: 'totalSpent', header: 'Wydane', align: 'right', render: (row: any) => formatNumber(row.totalSpent) },
                  { key: 'frozen', header: 'Zamrożone', render: (row: any) => row.frozen ? <span className="badge badge-error badge-xs">tak</span> : 'nie' },
                ]} emptyTitle="Brak kont ekonomii" emptyHint="Konta tworzą się przy pierwszej aktywności lub operacji ekonomii." />
              </div>
              <div className="panel p-4">
                <h3 className="font-semibold text-sm mb-2">Ostatni audyt ekonomii</h3>
                <DataTable tableId="economy-audit" rows={audit} rowKey={(row: any) => `${row.createdAt}-${row.actorId}-${row.action}`} columns={[
                  { key: 'createdAt', header: 'Data', render: (row: any) => formatDate(row.createdAt) }, { key: 'actorId', header: 'Wykonawca' },
                  { key: 'action', header: 'Akcja' }, { key: 'target', header: 'Cel' }, { key: 'reason', header: 'Powód' }, { key: 'detail', header: 'Szczegóły' },
                ]} emptyTitle="Brak wpisów audytu" />
              </div>
            </>
          )}

          {mode === 'transactions' && (
            <div className="panel p-4">
              <div className="flex flex-wrap items-end gap-2 mb-3">
                <label className="form-control"><span className="label-text text-[11px] mb-1">Użytkownik (ID)</span><input className="input input-bordered input-sm w-48" value={filterUser} onChange={event => setFilterUser(event.target.value)} placeholder="ID Discord" /></label>
                <label className="form-control"><span className="label-text text-[11px] mb-1">Typ transakcji</span><select className="select select-bordered select-sm w-48" value={filterKind} onChange={event => setFilterKind(event.target.value)}><option value="">Wszystkie</option>{Array.from(new Set(transactions.map(item => item.kind))).map(kind => <option key={kind} value={kind}>{kind}</option>)}</select></label>
                <div className="ml-auto text-xs text-base-content/50">Widocznych: {filteredTransactions.length} z {transactions.length}</div>
              </div>
              <DataTable tableId="economy-transactions" rows={filteredTransactions} rowKey={(row: any) => String(row.id || `${row.createdAt}-${row.userId}-${row.amount}`)} onRowClick={(row: any) => inspectUser(String(row.userId))} columns={[
                { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt), sortable: true },
                { key: 'userId', header: 'Użytkownik', render: (row: any) => `ID ${row.userId}` },
                { key: 'amount', header: 'Kwota', align: 'right', render: (row: any) => <span className={row.amount >= 0 ? 'text-success' : 'text-error'}>{row.amount >= 0 ? '+' : ''}{formatNumber(row.amount)}</span>, sortable: true },
                { key: 'kind', header: 'Typ' }, { key: 'before', header: 'Przed', align: 'right' }, { key: 'after', header: 'Po', align: 'right' },
                { key: 'module', header: 'Moduł' }, { key: 'reason', header: 'Powód' },
              ]} emptyTitle="Brak transakcji" emptyHint="Dla wybranych filtrów nie znaleziono transakcji." />
            </div>
          )}

          {mode === 'shop' && (
            <div className="panel p-4">
              <Notice kind="info">Sklep pokazuje wyłącznie produkty skonfigurowane w backendzie. Zakup postaci odbywa się przez ofertę losowania lub rynek, a przedmioty przez system nagród i aukcji.</Notice>
              <div className="mt-3">
                <DataTable tableId="economy-shop" rows={products} rowKey={(row: any) => String(row.id)} columns={[
                  { key: 'id', header: 'ID' }, { key: 'type', header: 'Typ' }, { key: 'name', header: 'Nazwa' },
                  { key: 'price', header: 'Cena', align: 'right', render: (row: any) => formatNumber(row.price) },
                  { key: 'rarity', header: 'Rzadkość' }, { key: 'available', header: 'Dostępny', render: (row: any) => row.available ? <span className="badge badge-success badge-xs">tak</span> : <span className="badge badge-ghost badge-xs">nie</span> },
                ]} emptyTitle="Brak produktów w sklepie" emptyHint="Dodaj produkty w module Economy Core lub korzystaj z rynku i aukcji." />
              </div>
            </div>
          )}

          {mode === 'marketplace' && (
            <div className="panel p-4">
              <Notice kind="info">Rynek postaci anime jest częścią Economy Core. Prowizja rynku: {settings.marketplaceFeePercent ?? '—'}%.</Notice>
              <div className="mt-3">
                <DataTable tableId="economy-marketplace" rows={marketplace} rowKey={(row: any) => String(row.id)} columns={[
                  { key: 'id', header: 'ID oferty' }, { key: 'sellerId', header: 'Sprzedawca', render: (row: any) => <button type="button" className="link link-hover" onClick={() => inspectUser(String(row.sellerId))}>ID {row.sellerId}</button> },
                  { key: 'name', header: 'Postać' }, { key: 'rarity', header: 'Rzadkość' },
                  { key: 'price', header: 'Cena', align: 'right', render: (row: any) => formatNumber(row.price) },
                  { key: 'fee', header: 'Prowizja', align: 'right', render: (row: any) => formatNumber(row.fee) },
                ]} emptyTitle="Brak aktywnych ofert rynku" emptyHint="Oferty pojawią się, gdy użytkownicy wystawią postacie na rynku." />
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}
