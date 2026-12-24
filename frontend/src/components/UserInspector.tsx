import React, { useEffect, useMemo, useState } from 'react';
import { Link, useLocation, useSearchParams } from 'react-router-dom';
import {
  Activity, BadgeCheck, BarChart3, BookOpen, ClipboardList, Coins, ExternalLink, Gavel, History,
  Layers, Package, Receipt, Shield, Sparkles, Trophy, User, Users, Wallet, X,
} from 'lucide-react';
import { useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, formatDate, formatMoney, formatMs, formatNumber, relativeTime } from '../lib/format';
import { ActivityTimeline, DataTable, DetailDrawer, EmptyState, JsonBlock, LoadingState, Notice, StatCard } from './ui';

export function inspectUser(userId: string) {
  window.dispatchEvent(new CustomEvent('pookie:inspect-user', { detail: userId }));
}

const TABS = [
  ['overview', 'Overview', User], ['activity', 'Activity', Activity], ['leveling', 'Leveling', Trophy],
  ['economy', 'Economy', Wallet], ['transactions', 'Transactions', Receipt], ['inventory', 'Inventory', Package],
  ['anime', 'Anime Collection', Sparkles], ['auctions', 'Auctions', Gavel], ['quests', 'Quests', ClipboardList],
  ['achievements', 'Achievements', BadgeCheck], ['moderation', 'Moderation', Shield], ['roles', 'Roles', Layers],
  ['permissions', 'Permissions', BadgeCheck], ['history', 'History', History],
] as const;

type TabId = typeof TABS[number][0];

export function UserInspectorHost() {
  const [params, setParams] = useSearchParams();
  const location = useLocation();
  const { selectedGuildId, hasPermission } = useApp();
  const userId = params.get('user') || '';
  const [tab, setTab] = useState<TabId>('overview');

  useEffect(() => {
    const handler = (event: Event) => {
      const id = (event as CustomEvent<string>).detail;
      if (!id) return;
      const next = new URLSearchParams(params);
      next.set('user', id);
      setParams(next, { replace: false });
    };
    window.addEventListener('pookie:inspect-user', handler);
    return () => window.removeEventListener('pookie:inspect-user', handler);
  }, [params, setParams]);

  useEffect(() => { if (userId) setTab('overview'); }, [userId]);

  const close = () => {
    const next = new URLSearchParams(params);
    next.delete('user');
    setParams(next, { replace: false });
  };

  const canProgression = hasPermission('commands.manage');
  const canModeration = hasPermission('moderation.view');
  const canActivity = hasPermission('dashboard.view') || hasPermission('audit.view');
  const userApi = useApi<any>(userId && selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/users/${userId}` : null, { live: false });
  const progressionApi = useApi<any>(userId && selectedGuildId && canProgression ? `/api/v1/guilds/${selectedGuildId}/progression/users/${userId}` : null, { live: false });
  const economyApi = useApi<any>(selectedGuildId && canProgression && (tab === 'economy' || tab === 'transactions') ? `/api/v1/guilds/${selectedGuildId}/economy` : null, { live: false });
  const collectionApi = useApi<any>(selectedGuildId && canProgression && tab === 'anime' ? `/api/v1/guilds/${selectedGuildId}/collection` : null, { live: false });
  const activityApi = useApi<any>(userId && selectedGuildId && canActivity ? `/api/v1/guilds/${selectedGuildId}/activity?userId=${userId}&limit=60` : null, { live: false });
  const moderationApi = useApi<any>(userId && selectedGuildId && canModeration && tab === 'moderation' ? `/api/v1/guilds/${selectedGuildId}/moderation/${userId}` : null, { live: false });

  const detail = userApi.data || {};
  const progression = progressionApi.data || {};
  const account = useMemo(() => (economyApi.data?.accounts || []).find((item: any) => item.userId === userId), [economyApi.data, userId]);
  const userTransactions = useMemo(() => {
    const tx = economyApi.data?.transactions || [];
    return tx.filter((item: any) => item.userId === userId || item.counterpartyId === userId).slice(0, 100);
  }, [economyApi.data, userId]);
  const ownedCharacters = useMemo(() => (collectionApi.data?.ownerships || []).filter((item: any) => item.userId === userId), [collectionApi.data, userId]);

  const title = detail.displayName || detail.username || userId || 'Użytkownik';
  const roleList = Array.isArray(detail.roles) ? detail.roles : [];
  const permissionList: string[] = Array.isArray(detail.permissions) ? detail.permissions : [];

  return (
    <DetailDrawer open={Boolean(userId)} onClose={close} title={title} subtitle={userId ? `Uniwersalny inspektor użytkownika • ID ${userId}` : ''} width={760}
      footer={
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
          <span className="text-base-content/50">Dane pochodzą z istniejących modułów i są filtrowane przez uprawnienia.</span>
          <div className="flex gap-2">
            {detail.profileUrl && <a href={detail.profileUrl} target="_blank" rel="noreferrer" className="btn btn-ghost btn-xs"><ExternalLink size={12} /> Discord</a>}
            <button type="button" className="btn btn-ghost btn-xs" onClick={close}>Zamknij</button>
          </div>
        </div>
      }>
      {userApi.loading && !userApi.data ? <LoadingState label="Wczytywanie profilu użytkownika…" /> : userApi.error ? (
        <Notice kind="error">{userApi.error.message}</Notice>
      ) : (
        <>
          <div className="flex flex-wrap items-center gap-2">
            {detail.avatar && <img src={detail.avatar} alt="" className="w-12 h-12 rounded-full object-cover border border-base-300" />}
            <div className="min-w-0">
              <div className="font-semibold">{title} {detail.isBot && <span className="badge badge-ghost badge-xs">bot</span>}</div>
              <div className="text-xs text-base-content/55">{detail.tag || detail.username || userId} • {detail.level || 'brak poziomu dashboardu'}</div>
            </div>
            <div className="ml-auto flex flex-wrap gap-1.5">
              {detail.timedOut && <span className="badge badge-warning badge-sm">Timeout do {formatDate(detail.timeoutEnd)}</span>}
              {detail.isBot && <span className="badge badge-ghost badge-sm">Bot</span>}
            </div>
          </div>
          <div className="flex gap-1 overflow-x-auto pb-1 border-b border-base-300">
            {TABS.map(([id, label, Icon]) => (
              <button key={id} type="button" className={cx('btn btn-ghost btn-xs shrink-0', tab === id && 'btn-primary')} onClick={() => setTab(id)}>
                <Icon size={12} /> {label}
              </button>
            ))}
          </div>

          {tab === 'overview' && (
            <div className="space-y-4">
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                <StatCard label="Poziom tekstowy" value={detail.levels?.textLevel ?? '—'} hint={`XP: ${formatNumber(detail.levels?.textXp)}`} />
                <StatCard label="Poziom voice" value={detail.levels?.voiceLevel ?? '—'} hint={`XP: ${formatNumber(detail.levels?.voiceXp)}`} />
                <StatCard label="Zaproszenia" value={detail.invites?.total ?? '—'} hint={`Ranking #${detail.invites?.rank ?? '—'}`} />
                <StatCard label="Ostrzeżenia" value={Array.isArray(detail.warnings) ? detail.warnings.length : 0} tone={Array.isArray(detail.warnings) && detail.warnings.length > 0 ? 'warning' : 'default'} />
              </div>
              <div className="grid md:grid-cols-2 gap-3 text-xs">
                <div className="panel p-3 space-y-1.5">
                  <div className="font-semibold mb-1">Tożsamość i konto</div>
                  <div><span className="text-base-content/50">Username:</span> {detail.username || '—'}</div>
                  <div><span className="text-base-content/50">Global name:</span> {detail.globalName || '—'}</div>
                  <div><span className="text-base-content/50">Nick:</span> {detail.nickname || '—'}</div>
                  <div><span className="text-base-content/50">Konto utworzone:</span> {formatDate(detail.createdAt, 'long')}</div>
                  <div><span className="text-base-content/50">Dołączenie:</span> {formatDate(detail.joinedAt, 'long')}</div>
                  <div><span className="text-base-content/50">Role:</span> {roleList.length}</div>
                </div>
                <div className="panel p-3 space-y-1.5">
                  <div className="font-semibold mb-1">Aktywność i statystyki</div>
                  <div>Wiadomości: <b>{formatNumber(detail.analytics?.messages)}</b> • Voice: <b>{formatMs(Number(detail.analytics?.voiceSeconds || 0) * 1000)}</b></div>
                  <div>XP łącznie: <b>{formatNumber(detail.levelTotals?.xp)}</b> • Rankingi: #{detail.ranks?.[0] ?? '—'} / TC #{detail.ranks?.[1] ?? '—'} / VC #{detail.ranks?.[2] ?? '—'}</div>
                  <div>Moneta: {detail.coinflip?.flips ?? 0} rzutów • quiz: {detail.quiz?.points ?? 0} pkt</div>
                  <div>Tickety: {detail.tickets?.length ?? 0} • propozycje: {detail.suggestions?.length ?? 0} • ankiety: {detail.polls?.length ?? 0}</div>
                  <div>Tygodniowy XP: {formatNumber(detail.weekly?.xp)} (rank #{detail.weekly?.rank ?? '—'})</div>
                </div>
              </div>
              {permissionList.length > 0 && (
                <div>
                  <div className="text-xs font-semibold mb-1.5">Uprawnienia dashboardu</div>
                  <div className="flex flex-wrap gap-1">{permissionList.map(permission => <span key={permission} className="badge badge-outline badge-xs">{permission}</span>)}</div>
                </div>
              )}
            </div>
          )}

          {tab === 'activity' && (
            activityApi.loading ? <LoadingState /> : activityApi.error ? <Notice kind="error">{activityApi.error.message}</Notice> : (
              <ActivityTimeline items={(activityApi.data?.items || []).map((item: any) => ({ ...item, title: item.title || item.type, detail: item.detail || `${item.module} ${item.userId || ''}` }))} />
            )
          )}

          {tab === 'leveling' && (
            <div className="space-y-3">
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                <StatCard label="Poziom tekstowy" value={detail.levels?.textLevel ?? '—'} hint={`XP ${formatNumber(detail.levels?.textXp)}`} />
                <StatCard label="Poziom voice" value={detail.levels?.voiceLevel ?? '—'} hint={`XP ${formatNumber(detail.levels?.voiceXp)}`} />
                <StatCard label="Ranking łączny" value={detail.ranks?.[0] ? `#${detail.ranks[0]}` : '—'} />
                <StatCard label="Tygodniowy ranking" value={detail.weekly?.rank ? `#${detail.weekly.rank}` : '—'} hint={`XP ${formatNumber(detail.weekly?.xp)}`} />
              </div>
              <JsonBlock value={{ levels: detail.levels, levelTotals: detail.levelTotals, weekly: detail.weekly }} maxHeight={260} />
            </div>
          )}

          {tab === 'economy' && (
            economyApi.loading ? <LoadingState /> : economyApi.error ? <Notice kind="error">{economyApi.error.message}</Notice> : account ? (
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                <StatCard label="Gotówka" value={formatMoney(account.cash)} />
                <StatCard label="Bank" value={formatMoney(account.bank)} />
                <StatCard label="Zarezerwowane" value={formatMoney(account.reserved)} />
                <StatCard label="Majątek" value={formatMoney(account.netWorth)} hint={`Zarobione ${formatNumber(account.totalEarned)} • wydane ${formatNumber(account.totalSpent)}`} />
              </div>
            ) : <EmptyState title="Brak konta ekonomii" description="Ten użytkownik nie ma jeszcze konta w module ekonomii." />
          )}

          {tab === 'transactions' && (
            economyApi.loading ? <LoadingState /> : (
              <DataTable tableId="user-transactions" rows={userTransactions} rowKey={(row: any) => String(row.id || `${row.createdAt}-${row.amount}`)} columns={[
                { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) },
                { key: 'kind', header: 'Typ' },
                { key: 'amount', header: 'Kwota', align: 'right', render: (row: any) => formatMoney(row.amount) },
                { key: 'reason', header: 'Powód' },
                { key: 'module', header: 'Moduł' },
              ]} emptyTitle="Brak transakcji" emptyHint="Użytkownik nie ma transakcji w bieżącym zestawieniu ekonomii." />
            )
          )}

          {tab === 'inventory' && (
            progressionApi.loading ? <LoadingState /> : progressionApi.error ? <Notice kind="error">{progressionApi.error.message}</Notice> : (
              <div className="space-y-4">
                <DataTable tableId="user-inventory" rows={progression.inventory || []} rowKey={(row: any) => row.id} columns={[
                  { key: 'name', header: 'Przedmiot', render: (row: any) => <Link className="link link-hover" to={`/progression/items?item=${encodeURIComponent(row.id)}`}>{row.emoji} {row.name}</Link> },
                  { key: 'rarity', header: 'Rzadkość' },
                  { key: 'quantity', header: 'Ilość', align: 'right' },
                  { key: 'reserved', header: 'Zarezerwowane', align: 'right' },
                  { key: 'available', header: 'Dostępne', align: 'right' },
                ]} emptyTitle="Pusty ekwipunek" />
                <div>
                  <div className="text-xs font-semibold mb-1.5">Rezerwacje przedmiotów</div>
                  <DataTable tableId="user-reservations" rows={progression.reservations || []} rowKey={(row: any) => row.id} columns={[
                    { key: 'definitionId', header: 'Przedmiot' }, { key: 'quantity', header: 'Ilość', align: 'right' },
                    { key: 'kind', header: 'Rodzaj' }, { key: 'status', header: 'Status' }, { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) },
                  ]} emptyTitle="Brak rezerwacji" />
                </div>
                <div>
                  <div className="text-xs font-semibold mb-1.5">Historia operacji na przedmiotach</div>
                  <DataTable tableId="user-inventory-tx" rows={progression.transactions || []} rowKey={(row: any, index: number) => `${row.createdAt}-${row.definitionId}-${index}`} columns={[
                    { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) },
                    { key: 'definitionId', header: 'Przedmiot', render: (row: any) => <Link className="link link-hover" to={`/progression/items?item=${encodeURIComponent(row.definitionId)}`}>{row.definitionId}</Link> },
                    { key: 'amount', header: 'Zmiana', align: 'right' }, { key: 'kind', header: 'Typ' }, { key: 'reason', header: 'Powód' },
                  ]} emptyTitle="Brak historii" />
                </div>
                <div>
                  <div className="text-xs font-semibold mb-1.5">Aktywne efekty</div>
                  <DataTable tableId="user-effects" rows={(progression.effects || []).map((item: any[]) => ({ id: item[0], effectType: item[1], value: item[2], source: item[3], startedAt: item[4], expiresAt: item[5] }))} rowKey={(row: any) => row.id} columns={[
                    { key: 'effectType', header: 'Efekt' }, { key: 'value', header: 'Wartość' }, { key: 'source', header: 'Źródło' },
                    { key: 'startedAt', header: 'Start', render: (row: any) => formatDate(row.startedAt) }, { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) },
                  ]} emptyTitle="Brak aktywnych efektów" />
                </div>
              </div>
            )
          )}

          {tab === 'anime' && (
            collectionApi.loading ? <LoadingState /> : collectionApi.error ? <Notice kind="error">{collectionApi.error.message}</Notice> : ownedCharacters.length ? (
              <DataTable tableId="user-collection" rows={ownedCharacters} rowKey={(row: any) => String(row.characterId)} columns={[
                { key: 'name', header: 'Postać', render: (row: any) => <Link className="link link-hover" to={`/anime?character=${row.characterId}`}>{row.name}</Link> },
                { key: 'series', header: 'Seria' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'value', header: 'Wartość', align: 'right' },
                { key: 'bondLevel', header: 'Więź' }, { key: 'claimedAt', header: 'Zdobyta', render: (row: any) => formatDate(row.claimedAt) },
              ]} emptyTitle="Brak postaci" />
            ) : <EmptyState title="Brak postaci w kolekcji" description="Użytkownik nie posiada jeszcze postaci anime." />
          )}

          {tab === 'auctions' && (
            <div className="space-y-2">
              <Notice kind="info">Aukcje powiązane z użytkownikiem są dostępne w module Auction House oraz w osi czasu. Kliknij pozycję, aby przejść do szczegółów.</Notice>
              <div className="flex flex-wrap gap-2">
                <Link to={`/activity?userId=${userId}&category=auction`} className="btn btn-sm btn-outline"><Gavel size={14} /> Zdarzenia aukcyjne użytkownika</Link>
                <Link to="/progression/auctions" className="btn btn-sm btn-outline">Otwórz Auction House</Link>
              </div>
            </div>
          )}

          {tab === 'quests' && (
            progressionApi.loading ? <LoadingState /> : progressionApi.error ? <Notice kind="error">{progressionApi.error.message}</Notice> : (
              <div className="space-y-4">
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  <StatCard label="Aktualna seria" value={progression.streak?.current ?? 0} hint="dni" />
                  <StatCard label="Najdłuższa seria" value={progression.streak?.longest ?? 0} hint="dni" />
                  <StatCard label="Darmowe wymiany" value={progression.rerolls?.freeLeft ?? 0} />
                  <StatCard label="Bilety wymiany" value={progression.rerolls?.extraTickets ?? 0} />
                </div>
                <DataTable tableId="user-quests" rows={progression.assignments || []} rowKey={(row: any) => row.id} columns={[
                  { key: 'name', header: 'Zadanie', render: (row: any) => `${row.icon || '📜'} ${row.name}` },
                  { key: 'difficulty', header: 'Trudność' }, { key: 'status', header: 'Status' },
                  { key: 'assignedAt', header: 'Przypisano', render: (row: any) => formatDate(row.assignedAt) },
                  { key: 'claimedAt', header: 'Odebrano', render: (row: any) => row.claimedAt ? formatDate(row.claimedAt) : '—' },
                ]} emptyTitle="Brak zadań na dziś" />
                <div>
                  <div className="text-xs font-semibold mb-1.5">Historia zadań</div>
                  <DataTable tableId="user-quest-history" rows={progression.history || []} rowKey={(row: any) => row.id} columns={[
                    { key: 'periodKey', header: 'Okres' }, { key: 'name', header: 'Zadanie' }, { key: 'status', header: 'Status' },
                    { key: 'claimedAt', header: 'Odebrano', render: (row: any) => row.claimedAt ? formatDate(row.claimedAt) : '—' },
                  ]} emptyTitle="Brak historii zadań" />
                </div>
              </div>
            )
          )}

          {tab === 'achievements' && (
            <EmptyState title="Brak dedykowanego widoku osiągnięć użytkownika" description="Moduł Anime Collection przechowuje osiągnięcia w swoim dashboardzie; ten inspektor nie duplikuje tej tabeli. Przejdź do Anime Collection, aby zobaczyć pełną listę." action={<Link to="/anime" className="btn btn-sm btn-outline">Otwórz Anime Collection</Link>} />
          )}

          {tab === 'moderation' && (
            moderationApi.loading ? <LoadingState /> : moderationApi.error ? <Notice kind="error">{moderationApi.error.message}</Notice> : (
              <DataTable tableId="user-warnings" rows={(moderationApi.data?.warnings || detail.warnings || []).map((item: any, index: number) => ({ ...item, id: `${index}-${item.at}` }))} rowKey={(row: any) => row.id} columns={[
                { key: 'at', header: 'Data', render: (row: any) => formatDate(row.at, 'long') },
                { key: 'moderator', header: 'Moderator' }, { key: 'reason', header: 'Powód' },
              ]} emptyTitle="Brak ostrzeżeń" emptyHint="Użytkownik nie ma ostrzeżeń moderacyjnych." />
            )
          )}

          {tab === 'roles' && (
            roleList.length ? <div className="grid sm:grid-cols-2 gap-2">{roleList.map((role: any) => (
              <div key={role.id || role.name} className="panel-subtle p-3 flex items-center gap-2 text-xs">
                <span className="w-3 h-3 rounded-full" style={{ background: role.color || 'var(--app-muted)' }} />
                <div className="min-w-0">
                  <div className="font-medium truncate">{role.name}</div>
                  <div className="text-[10px] text-base-content/45 truncate">ID {role.id} {role.position !== undefined ? `• pozycja ${role.position}` : ''}</div>
                </div>
              </div>
            ))}</div> : <EmptyState title="Brak ról" />
          )}

          {tab === 'permissions' && (
            <div className="space-y-3">
              <Notice kind="info">To uprawnienia dashboardu wyliczone przez backend na podstawie roli Discord, właściciela serwera i konfiguracji.</Notice>
              {permissionList.length ? <div className="flex flex-wrap gap-1.5">{permissionList.map(permission => <span key={permission} className="badge badge-primary badge-outline badge-sm">{permission}</span>)}</div> : <EmptyState title="Brak uprawnień dashboardu" />}
              <Link to={`/permissions?user=${userId}`} className="btn btn-sm btn-outline">Sprawdź efektywne uprawnienia na kanale</Link>
            </div>
          )}

          {tab === 'history' && (
            detail.audit?.length ? <ActivityTimeline items={detail.audit.map((entry: any, index: number) => ({ id: entry.id || String(index), timestamp: entry.timestamp, title: entry.action, detail: `${entry.module || ''} ${entry.target || ''}`, category: 'audit' }))} />
              : <EmptyState title="Brak historii administracyjnej" description="Brak operacji audytowych powiązanych z tym użytkownikiem." />
          )}
        </>
      )}
    </DetailDrawer>
  );
}
