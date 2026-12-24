import React, { useEffect, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Download, Filter, RefreshCw, Save, Sparkles, Trophy, UserCog, Users, Wand2 } from 'lucide-react';
import { useApi, apiJson } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatMs, formatNumber, toCsv } from '../lib/format';
import { inspectUser } from '../components/UserInspector';
import {
  DataTable, DetailDrawer, EmptyState, ErrorState, FilterBar, FormField, LoadingState, Notice, PageHeader, SearchInput, SettingsSection, StatCard,
} from '../components/ui';

export function MembersPage() {
  const { selectedGuildId, hasPermission, pushToast, guild } = useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [page, setPage] = useState(Number(searchParams.get('page') || 1));
  const [limit, setLimit] = useState(Number(searchParams.get('limit') || 25));
  const [query, setQuery] = useState(searchParams.get('query') || '');
  const [roleFilter, setRoleFilter] = useState(searchParams.get('roleId') || '');
  const [status, setStatus] = useState(searchParams.get('status') || '');
  const [sort, setSort] = useState(searchParams.get('sort') || 'role');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [roles, setRoles] = useState<any[]>([]);

  useEffect(() => {
    if (!selectedGuildId) return;
    apiJson.get<any>(`/api/v1/guilds/${selectedGuildId}/roles`).then(data => setRoles(Array.isArray(data) ? data : data.items || data.roles || [])).catch(() => {});
  }, [selectedGuildId]);

  const params = new URLSearchParams({ page: String(page), limit: String(limit), query, roleId: roleFilter, status, sort });
  const apiState = useApi<any>(selectedGuildId && hasPermission('users.view') ? `/api/v1/guilds/${selectedGuildId}/users?${params.toString()}` : null, { live: true });
  const items: any[] = apiState.data?.items || [];
  const total = Number(apiState.data?.total || 0);

  useEffect(() => {
    const next = new URLSearchParams(searchParams);
    next.set('page', String(page)); next.set('limit', String(limit));
    if (query) next.set('query', query); else next.delete('query');
    if (roleFilter) next.set('roleId', roleFilter); else next.delete('roleId');
    if (status) next.set('status', status); else next.delete('status');
    next.set('sort', sort);
    setSearchParams(next, { replace: true });
  }, [page, limit, query, roleFilter, status, sort]);

  const queryParam = searchParams.get('user');
  useEffect(() => {
    if (queryParam) inspectUser(queryParam);
  }, [queryParam]);

  if (!hasPermission('users.view')) return <ErrorState permission />;
  const exportSelected = () => {
    const rows = selected.size > 0 ? items.filter(item => selected.has(String(item.id))) : items;
    downloadFile(`members-${new Date().toISOString().slice(0, 10)}.csv`, toCsv(rows.map(item => ({ id: item.id, name: item.displayName || item.name || item.username, username: item.username, status: item.status || '', joinedAt: item.joinedAt || '', highestRole: item.highestRole || '', textLevel: item.levels?.textLevel ?? '', voiceLevel: item.levels?.voiceLevel ?? '', xp: item.xp ?? '' })), ['id', 'name', 'username', 'status', 'joinedAt', 'highestRole', 'textLevel', 'voiceLevel', 'xp']), 'text/csv');
  };
  const bulkAction = async (action: 'warn' | 'reset-levels') => {
    const ids = Array.from(selected);
    if (ids.length === 0) return;
    for (const id of ids) {
      try {
        if (action === 'warn') await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/users/${id}/warnings`, { reason: 'Masowe ostrzeżenie z dashboardu' });
        else await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/leveling/${id}`, { action: 'reset', reason: 'Masowy reset poziomów z dashboardu' });
      } catch { /* raport per user */ }
    }
    pushToast(`Wykonano akcję ${action} dla ${ids.length} użytkowników.`, 'success');
    setSelected(new Set());
    apiState.reload();
  };

  return (
    <div>
      <PageHeader title="Members" description={`Członkowie serwera ${guild?.name || ''} z backendową paginacją, wielokolumnowym sortowaniem i uniwersalnym inspektorem użytkownika.`}
        actions={<>
          <button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={exportSelected}><Download size={14} /> Eksport CSV</button>
        </>} />
      <FilterBar onReset={() => { setQuery(''); setRoleFilter(''); setStatus(''); setSort('role'); setPage(1); }}>
        <div className="grow min-w-52"><span className="label-text text-[11px] mb-1 block">Szukaj</span><SearchInput value={query} onChange={value => { setQuery(value); setPage(1); }} placeholder="Nazwa lub ID użytkownika…" /></div>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Rola</span><select className="select select-bordered select-sm w-48" value={roleFilter} onChange={event => { setRoleFilter(event.target.value); setPage(1); }}><option value="">Wszystkie role</option>{roles.map(role => <option key={role.id} value={role.id}>{role.name}</option>)}</select></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Status</span><select className="select select-bordered select-sm" value={status} onChange={event => { setStatus(event.target.value); setPage(1); }}><option value="">Wszyscy</option><option value="online">Online</option><option value="offline">Offline</option></select></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Sortowanie</span><select className="select select-bordered select-sm" value={sort} onChange={event => { setSort(event.target.value); setPage(1); }}><option value="role">Rola</option><option value="name">Nazwa</option><option value="joined">Dołączenie</option><option value="level">Poziom</option><option value="xp">XP</option></select></label>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Na stronę</span><select className="select select-bordered select-sm" value={limit} onChange={event => { setLimit(Number(event.target.value)); setPage(1); }}>{[10, 25, 50, 100].map(value => <option key={value} value={value}>{value}</option>)}</select></label>
      </FilterBar>
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : (
        <DataTable
          tableId="members" rows={items} rowKey={(row: any) => String(row.id)} loading={apiState.loading} refreshing={apiState.refreshing}
          total={total} page={page} pageSize={limit} onPageChange={setPage} onRowClick={(row: any) => inspectUser(String(row.id))}
          selectable selected={selected} onSelectedChange={setSelected}
          bulkActions={<>
            <button type="button" className="btn btn-xs btn-outline" onClick={() => void bulkAction('warn')}>Masowe ostrzeżenie</button>
            <button type="button" className="btn btn-xs btn-outline" onClick={() => void bulkAction('reset-levels')}>Reset poziomów</button>
          </>}
          exportName="members.json"
          columns={[
            { key: 'name', header: 'Użytkownik', render: (row: any) => <div className="flex items-center gap-2"><span className={cx('w-2 h-2 rounded-full', row.online ? 'bg-success' : 'bg-base-content/25')} />{row.avatar && <img src={row.avatar} alt="" className="w-6 h-6 rounded-full object-cover" />}<div className="min-w-0"><div className="font-medium truncate">{row.displayName || row.name || row.username}</div><div className="text-[10px] text-base-content/45">ID {row.id}</div></div></div> },
            { key: 'highestRole', header: 'Najwyższa rola', render: (row: any) => row.highestRole || '—' },
            { key: 'levels', header: 'Poziomy', render: (row: any) => `TC ${row.levels?.textLevel ?? 0} • VC ${row.levels?.voiceLevel ?? 0}` },
            { key: 'xp', header: 'XP', align: 'right', render: (row: any) => formatNumber(row.xp ?? 0) },
            { key: 'joinedAt', header: 'Dołączył', render: (row: any) => formatDate(row.joinedAt) },
            { key: 'status', header: 'Status', render: (row: any) => <span className={cx('badge badge-xs', row.online ? 'badge-success' : 'badge-ghost')}>{row.online ? 'online' : 'offline'}</span> },
          ]} emptyTitle="Brak członków" emptyHint="Zmień filtry lub sprawdź, czy cache członków jest kompletny."
        />
      )}
    </div>
  );
}

export function LevelingPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('leveling.view') ? `/api/v1/guilds/${selectedGuildId}/leveling` : null, { live: true });
  const [selected, setSelectedDetail] = useState<any>(null);
  const [form, setForm] = useState({ action: 'add', mode: 'both', amount: 100, level: 1, reason: '' });
  const [saving, setSaving] = useState(false);
  const data = apiState.data || {};
  const items: any[] = data.items || [];
  if (!hasPermission('leveling.view')) return <ErrorState permission />;
  const submit = async () => {
    if (!selected) return;
    if (!form.reason.trim()) { pushToast('Podaj powód zmiany poziomów.', 'error'); return; }
    setSaving(true);
    try {
      await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/leveling/${selected.id}`, form);
      pushToast(`Zapisano zmiany poziomów dla ${selected.name}.`, 'success');
      setSelectedDetail(null);
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać.', 'error'); }
    finally { setSaving(false); }
  };
  return (
    <div>
      <PageHeader title="Leveling" description="Ranking poziomów i XP z możliwością zarządzania (dodanie XP, ustawienie poziomu, reset) z wymaganym powodem i audytem."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>} />
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : apiState.loading && !apiState.data ? <LoadingState /> : (
        <>
          <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
            <StatCard label="Śledzeni użytkownicy" value={formatNumber(data.tracked)} icon={<Users size={16} />} />
            <StatCard label="Łączne XP" value={formatNumber(data.totalXp)} icon={<Trophy size={16} />} />
            <StatCard label="Rozmiar magazynu" value={formatNumber(data.size)} hint="Wpisy w levels.dat" />
            <StatCard label="Twój ranking" value={data.me?.rank ? `#${data.me.rank}` : '—'} hint={`TC #${data.me?.textRank ?? '—'} • VC #${data.me?.voiceRank ?? '—'}`} />
          </div>
          <DataTable tableId="leveling" rows={items} rowKey={(row: any) => String(row.id)} loading={apiState.loading} refreshing={apiState.refreshing}
            onRowClick={(row: any) => { setSelectedDetail(row); setForm({ action: 'add', mode: 'both', amount: 100, level: 1, reason: '' }); }}
            exportName="leveling.json"
            columns={[
              { key: 'rank', header: '#', width: 55, sortable: true }, { key: 'name', header: 'Użytkownik', render: (row: any) => <span className="inline-flex items-center gap-2">{row.avatar && <img src={row.avatar} alt="" className="w-6 h-6 rounded-full object-cover" />}{row.name}</span> },
              { key: 'levels', header: 'Poziomy', sortable: true, render: (row: any) => `TC ${row.levels?.textLevel ?? 0} • VC ${row.levels?.voiceLevel ?? 0}` },
              { key: 'totalXp', header: 'XP łącznie', align: 'right', sortable: true, render: (row: any) => formatNumber(row.totalXp) },
              { key: 'textXpTotal', header: 'XP tekst', align: 'right', render: (row: any) => formatNumber(row.textXpTotal) },
              { key: 'voiceXpTotal', header: 'XP voice', align: 'right', render: (row: any) => formatNumber(row.voiceXpTotal) },
            ]} emptyTitle="Brak danych poziomów" emptyHint="Użytkownicy zdobędą XP po aktywności na czacie lub VC." />
        </>
      )}
      <DetailDrawer open={Boolean(selected)} onClose={() => setSelectedDetail(null)} title={selected ? selected.name : ''} subtitle={selected ? `ID ${selected.id} • ranga #${selected.rank}` : ''}>
        {selected && (
          <>
            {hasPermission('leveling.manage') ? (
              <div className="space-y-3">
                <Notice kind="info">Operacja zapisuje się w audycie. Reset usuwa poziomy tekstowe i voice dla użytkownika.</Notice>
                <div className="grid sm:grid-cols-2 gap-3">
                  <FormField label="Akcja"><select className="select select-bordered select-sm" value={form.action} onChange={event => setForm({ ...form, action: event.target.value })}><option value="add">Dodaj / odejmij XP</option><option value="set">Ustaw poziom</option><option value="reset">Resetuj poziomy</option></select></FormField>
                  <FormField label="Tryb"><select className="select select-bordered select-sm" value={form.mode} onChange={event => setForm({ ...form, mode: event.target.value })}><option value="both">Tekst + voice</option><option value="text">Tekst</option><option value="voice">Voice</option></select></FormField>
                  {form.action === 'add' && <FormField label="Ilość XP" description="Może być ujemna, aby odjąć XP."><input type="number" className="input input-bordered input-sm" value={form.amount} onChange={event => setForm({ ...form, amount: Number(event.target.value) })} /></FormField>}
                  {form.action === 'set' && <FormField label="Poziom"><input type="number" min={1} max={500} className="input input-bordered input-sm" value={form.level} onChange={event => setForm({ ...form, level: Number(event.target.value) })} /></FormField>}
                  <FormField label="Powód" required className="sm:col-span-2"><input className="input input-bordered input-sm" placeholder="Wymagany powód operacji" value={form.reason} onChange={event => setForm({ ...form, reason: event.target.value })} /></FormField>
                </div>
                <div className="flex gap-2"><button type="button" className="btn btn-primary btn-sm" disabled={saving} onClick={() => void submit()}><Save size={14} /> Wykonaj</button><button type="button" className="btn btn-ghost btn-sm" onClick={() => inspectUser(selected.id)}><UserCog size={14} /> Inspektor użytkownika</button></div>
              </div>
            ) : <Notice kind="info">Nie masz uprawnienia `leveling.manage` — widok tylko do odczytu.</Notice>}
          </>
        )}
      </DetailDrawer>
    </div>
  );
}

export function CollectionPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [searchParams] = useSearchParams();
  const [tab, setTab] = useState<'overview' | 'characters' | 'ownerships' | 'rolls' | 'trades' | 'settings'>('overview');
  const [settingsDraft, setSettingsDraft] = useState<any>(null);
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/collection` : null, { live: true });
  const data = apiState.data || {};
  useEffect(() => { if (data.settings && !settingsDraft) setSettingsDraft({ ...data.settings }); }, [data.settings]);
  const focusCharacter = Number(searchParams.get('character') || 0);
  useEffect(() => { if (focusCharacter) setTab('characters'); }, [focusCharacter]);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  const characters: any[] = data.characters || [];
  const ownerships: any[] = data.ownerships || [];
  const rolls: any[] = data.rolls || [];
  const trades: any[] = data.trades || [];
  const stats = data.stats || {};
  const saveSettings = async () => {
    try {
      await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/collection`, { settings: settingsDraft });
      pushToast('Zapisano ustawienia Anime Collection.', 'success');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać ustawień.', 'error'); }
  };
  const tabs: Array<[string, string, number?]> = [
    ['overview', 'Przegląd'], ['characters', 'Postacie', characters.length], ['ownerships', 'Kolekcje', ownerships.length],
    ['rolls', 'Losowania', rolls.length], ['trades', 'Wymiany', trades.length], ['settings', 'Ustawienia'],
  ];
  return (
    <div>
      <PageHeader title="Anime Collection" description="Kolekcja postaci, losowania, wymiany i ustawienia modułu Anime Collection 2.0. Kliknięcie użytkownika otwiera wspólny inspektor."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={() => window.open('/anime-collection.html', '_blank')}>Widok legacy</button></>} />
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : apiState.loading && !apiState.data ? <LoadingState /> : (
        <>
          <div className="grid grid-cols-2 md:grid-cols-5 gap-2.5 mb-3">
            <StatCard label="Postacie w rejestrze" value={formatNumber(characters.length)} icon={<Sparkles size={16} />} />
            <StatCard label="Posiadane postacie" value={formatNumber(ownerships.length)} icon={<Trophy size={16} />} />
            <StatCard label="Aktywne losowania" value={formatNumber(rolls.filter((roll: any) => roll.status === 'open').length)} icon={<Wand2 size={16} />} />
            <StatCard label="Wymiany" value={formatNumber(trades.length)} />
            <StatCard label="Ulubione postaci" value={formatNumber(characters.reduce((sum: number, character: any) => sum + Number(character.favourites || 0), 0))} />
          </div>
          <div className="tabs tabs-boxed bg-base-200 p-1 mb-3 w-fit max-w-full overflow-auto">
            {tabs.map(([id, label, count]) => <button key={id} type="button" className={cx('tab tab-sm', tab === id && 'tab-active')} onClick={() => setTab(id as any)}>{label}{count !== undefined ? ` (${count})` : ''}</button>)}
          </div>
          {tab === 'overview' && (
            <div className="grid lg:grid-cols-2 gap-3">
              <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Najpopularniejsze postacie</h3><DataTable tableId="collection-characters" rows={characters.slice(0, 30)} rowKey={(row: any) => String(row.id || row.characterId)} onRowClick={(row: any) => inspectUser(String(ownerships.find((o: any) => o.characterId === (row.id || row.characterId))?.userId || ''))} columns={[{ key: 'name', header: 'Postać' }, { key: 'series', header: 'Seria' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'favourites', header: 'Ulubione', align: 'right' }]} emptyTitle="Brak postaci" /></div>
              <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Ostatnie zdobycia</h3><DataTable tableId="collection-recent" rows={ownerships.slice(0, 20)} rowKey={(row: any) => `${row.characterId}-${row.userId}`} onRowClick={(row: any) => inspectUser(row.userId)} columns={[{ key: 'name', header: 'Postać' }, { key: 'userId', header: 'Właściciel', render: (row: any) => `ID ${row.userId}` }, { key: 'rarity', header: 'Rzadkość' }, { key: 'claimedAt', header: 'Zdobyta', render: (row: any) => formatDate(row.claimedAt) }]} emptyTitle="Brak zdobyć" /></div>
            </div>
          )}
          {tab === 'characters' && <div className="panel p-4"><DataTable tableId="collection-all-characters" rows={characters} rowKey={(row: any) => String(row.id || row.characterId)} exportName="characters.json" filters={undefined} columns={[{ key: 'id', header: 'ID' }, { key: 'name', header: 'Postać' }, { key: 'series', header: 'Seria' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'value', header: 'Wartość', align: 'right' }, { key: 'favourites', header: 'Ulubione', align: 'right' }]} rowActions={(row: any) => { const owner = ownerships.find((item: any) => item.characterId === (row.id || row.characterId)); return owner ? <button type="button" className="btn btn-ghost btn-xs" onClick={() => inspectUser(owner.userId)}>Właściciel</button> : <span className="text-[10px] text-base-content/40">wolna</span>; }} emptyTitle="Brak postaci w rejestrze" /></div>}
          {tab === 'ownerships' && <div className="panel p-4"><DataTable tableId="collection-ownerships" rows={ownerships} rowKey={(row: any) => `${row.characterId}-${row.userId}`} onRowClick={(row: any) => inspectUser(row.userId)} columns={[{ key: 'name', header: 'Postać' }, { key: 'userId', header: 'Właściciel' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'bondLevel', header: 'Więź' }, { key: 'claimedAt', header: 'Zdobyta', render: (row: any) => formatDate(row.claimedAt) }]} emptyTitle="Brak posiadanych postaci" /></div>}
          {tab === 'rolls' && <div className="panel p-4"><DataTable tableId="collection-rolls" rows={rolls} rowKey={(row: any) => String(row.rollId)} columns={[{ key: 'rollId', header: 'ID losowania' }, { key: 'userId', header: 'Użytkownik' }, { key: 'characterId', header: 'Postać' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'status', header: 'Status' }, { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) }]} emptyTitle="Brak losowań" /></div>}
          {tab === 'trades' && <div className="panel p-4"><DataTable tableId="collection-trades" rows={trades} rowKey={(row: any) => String(row.id)} columns={[{ key: 'id', header: 'ID' }, { key: 'from', header: 'Od' }, { key: 'to', header: 'Do' }, { key: 'status', header: 'Status' }, { key: 'offeredCrystals', header: 'Monety oferowane', align: 'right' }, { key: 'requestedCrystals', header: 'Monety żądane', align: 'right' }, { key: 'createdAt', header: 'Utworzono', render: (row: any) => formatDate(row.createdAt) }]} emptyTitle="Brak wymian" /></div>}
          {tab === 'settings' && settingsDraft && (
            <SettingsSection title="Ustawienia Anime Collection" description="Formularz generowany z rzeczywistego obiektu ustawień backendu. Zapis przez PATCH /collection z wersjonowaniem konfiguracji." actions={<button type="button" className="btn btn-primary btn-sm" onClick={() => void saveSettings()}><Save size={14} /> Zapisz</button>}>
              <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
                {Object.entries(settingsDraft).map(([key, value]) => {
                  if (Array.isArray(value)) return <FormField key={key} label={key} description="Lista wartości oddzielonych przecinkami"><input className="input input-bordered input-sm" value={value.join(', ')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>;
                  if (typeof value === 'boolean') return <label key={key} className="flex items-center gap-2 text-xs pt-5 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={value} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.checked })} /> {key}</label>;
                  if (typeof value === 'number') return <FormField key={key} label={key}><input type="number" step="any" className="input input-bordered input-sm" value={value} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: Number(event.target.value) })} /></FormField>;
                  return <FormField key={key} label={key}><input className="input input-bordered input-sm" value={String(value ?? '')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value })} /></FormField>;
                })}
              </div>
            </SettingsSection>
          )}
        </>
      )}
    </div>
  );
}
