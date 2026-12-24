import React, { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { Bot, Download, Plus, RefreshCw, Save, Shield, Trash2 } from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatNumber, toCsv } from '../lib/format';
import { inspectUser } from '../components/UserInspector';
import { DataTable, EmptyState, ErrorState, FilterBar, FormField, LoadingState, Notice, PageHeader, SearchInput, StatCard } from '../components/ui';

export function ModerationPage() {
  const { selectedGuildId, hasPermission } = useApp();
  const [search, setSearch] = useState('');
  const [userId, setUserId] = useState('');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const apiState = useApi<any>(selectedGuildId && hasPermission('moderation.view') ? `/api/v1/guilds/${selectedGuildId}/activity?category=moderation&limit=200` : null, { live: true });
  if (!hasPermission('moderation.view')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const items: any[] = (apiState.data?.items || []).filter((item: any) => (!search || `${item.detail} ${item.userId} ${item.actorId}`.toLowerCase().includes(search.toLowerCase())) && (!userId || item.userId === userId));
  const uniqueUsers = new Set(items.map((item: any) => item.userId).filter(Boolean)).size;
  const exportCsv = () => downloadFile('moderation-warnings.csv', toCsv(items.map(item => ({ timestamp: item.timestamp, userId: item.userId, moderator: item.actorId, reason: item.detail })), ['timestamp', 'userId', 'moderator', 'reason']), 'text/csv');
  return (
    <div>
      <PageHeader title="Moderation" description="Przypadki moderacyjne i ostrzeżenia z istniejącego modułu moderacji. Kliknięcie użytkownika otwiera jego inspektor z pełną historią."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={exportCsv}><Download size={14} /> CSV</button></>} />
      <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
        <StatCard label="Ostrzeżenia" value={formatNumber(items.length)} icon={<Shield size={16} />} />
        <StatCard label="Ukarani użytkownicy" value={formatNumber(uniqueUsers)} />
        <StatCard label="AutoMod" value="Konfiguracja" hint="Przejdź do reguł" />
        <StatCard label="Audyt moderacji" value="Historia" hint="Pełny dziennik w Audit Logs" />
      </div>
      <FilterBar onReset={() => { setSearch(''); setUserId(''); }}>
        <div className="grow min-w-52"><span className="label-text text-[11px] mb-1 block">Szukaj</span><SearchInput value={search} onChange={setSearch} placeholder="Powód, moderator, ID…" /></div>
        <label className="form-control"><span className="label-text text-[11px] mb-1">Użytkownik (ID)</span><input className="input input-bordered input-sm w-52" value={userId} onChange={event => setUserId(event.target.value.trim())} placeholder="ID Discord" /></label>
        <Link to="/automod" className="btn btn-sm btn-outline"><Bot size={14} /> AutoMod</Link>
        <Link to="/audit" className="btn btn-sm btn-outline">Audit Logs</Link>
      </FilterBar>
      <div className="panel p-4">
        <DataTable tableId="moderation-warnings" rows={items} rowKey={(row: any) => String(row.id)} selectable selected={selected} onSelectedChange={setSelected} exportName="moderation.json" onRowClick={(row: any) => row.userId && inspectUser(String(row.userId))} columns={[
          { key: 'timestamp', header: 'Data', render: (row: any) => formatDate(row.timestamp, 'long'), sortable: true },
          { key: 'userId', header: 'Użytkownik', render: (row: any) => row.userId ? `ID ${row.userId}` : '—' },
          { key: 'actorId', header: 'Moderator', render: (row: any) => row.actorId ? `ID ${row.actorId}` : '—' },
          { key: 'detail', header: 'Powód' }, { key: 'type', header: 'Typ' },
        ]} emptyTitle="Brak ostrzeżeń" emptyHint="Nie znaleziono przypadków moderacyjnych dla wybranych filtrów." />
      </div>
    </div>
  );
}

const RULE_TYPES = ['banned_words', 'invites', 'links', 'mentions', 'caps', 'spam'];

export function AutoModPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('system.view') ? `/api/v1/guilds/${selectedGuildId}/automod` : null, { live: false });
  const [draft, setDraft] = useState<any>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  useEffect(() => { if (apiState.data && !draft) setDraft(JSON.parse(JSON.stringify(apiState.data))); }, [apiState.data, draft]);
  if (!hasPermission('system.view')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  if (!draft) return null;
  const canManage = hasPermission('system.manage');
  const update = (patch: any) => { setDraft({ ...draft, ...patch }); setDirty(true); };
  const updateRule = (index: number, patch: any) => { const rules = draft.rules.map((rule: any, idx: number) => idx === index ? { ...rule, ...patch } : rule); update({ rules }); };
  const addRule = () => update({ rules: [...draft.rules, { type: 'spam', enabled: true, action: 'delete', threshold: 5, durationSeconds: 600 }] });
  const removeRule = (index: number) => update({ rules: draft.rules.filter((_: any, idx: number) => idx !== index) });
  const save = async () => {
    setSaving(true);
    try {
      const response = await apiJson.patch<any>(`/api/v1/guilds/${selectedGuildId}/automod`, draft);
      setDraft(response); setDirty(false); pushToast('Zapisano konfigurację AutoMod.', 'success');
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać AutoMod.', 'error'); }
    finally { setSaving(false); }
  };
  const incidents: any[] = draft.incidents || [];
  return (
    <div>
      <PageHeader title="AutoMod" description="Reguły automatycznej moderacji, progi, akcje, kanały i role wykluczone oraz historia incydentów. Formularz odzwierciedla rzeczywisty model AutoModState."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>{dirty && <span className="badge badge-warning badge-sm">Niezapisane zmiany</span>}</>} />
      {!canManage && <Notice kind="info">Masz podgląd tylko do odczytu. Zapisywanie wymaga uprawnienia `system.manage`.</Notice>}
      <div className="grid lg:grid-cols-[1.2fr_0.8fr] gap-3">
        <div className="panel p-4 space-y-3">
          <div className="flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2 text-xs cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={!!draft.enabled} disabled={!canManage} onChange={event => update({ enabled: event.target.checked })} /> AutoMod włączony</label>
            <div className="grow min-w-48"><FormField label="Kanał logów AutoMod (ID)"><input className="input input-bordered input-sm" value={draft.logChannelId || ''} disabled={!canManage} onChange={event => update({ logChannelId: event.target.value })} /></FormField></div>
          </div>
          <div className="grid sm:grid-cols-3 gap-3">
            <FormField label="Zakazane słowa (przecinek)"><textarea className="textarea textarea-bordered textarea-sm" value={(draft.bannedWords || []).join(', ')} disabled={!canManage} onChange={event => update({ bannedWords: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
            <FormField label="Wykluczone kanały (ID, przecinek)"><textarea className="textarea textarea-bordered textarea-sm" value={(draft.excludedChannels || []).join(', ')} disabled={!canManage} onChange={event => update({ excludedChannels: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
            <FormField label="Wykluczone role (ID, przecinek)"><textarea className="textarea textarea-bordered textarea-sm" value={(draft.excludedRoles || []).join(', ')} disabled={!canManage} onChange={event => update({ excludedRoles: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>
          </div>
          <div>
            <div className="flex items-center justify-between mb-2"><h3 className="font-semibold text-sm">Reguły</h3><button type="button" className="btn btn-xs btn-outline" disabled={!canManage} onClick={addRule}><Plus size={12} /> Dodaj regułę</button></div>
            <div className="space-y-2">
              {(draft.rules || []).map((rule: any, index: number) => (
                <div key={index} className="grid sm:grid-cols-[1fr_auto_1fr_0.7fr_0.8fr_auto] gap-1.5 items-center border border-base-300 rounded-md p-2">
                  <select className="select select-bordered select-xs" value={rule.type} disabled={!canManage} onChange={event => updateRule(index, { type: event.target.value })}>{Array.from(new Set([...RULE_TYPES, rule.type])).map(type => <option key={type} value={type}>{type}</option>)}</select>
                  <label className="flex items-center gap-1 text-[10px]"><input type="checkbox" className="checkbox checkbox-xs" checked={!!rule.enabled} disabled={!canManage} onChange={event => updateRule(index, { enabled: event.target.checked })} /> on</label>
                  <select className="select select-bordered select-xs" value={rule.action} disabled={!canManage} onChange={event => updateRule(index, { action: event.target.value })}>{['delete', 'warn', 'timeout', 'kick', 'ban', 'log'].map(action => <option key={action} value={action}>{action}</option>)}</select>
                  <input type="number" className="input input-bordered input-xs" title="Próg" value={rule.threshold} disabled={!canManage} onChange={event => updateRule(index, { threshold: Number(event.target.value) })} />
                  <input type="number" className="input input-bordered input-xs" title="Czas trwania (s)" value={rule.durationSeconds} disabled={!canManage} onChange={event => updateRule(index, { durationSeconds: Number(event.target.value) })} />
                  <button type="button" className="btn btn-ghost btn-xs text-error" disabled={!canManage} onClick={() => removeRule(index)}><Trash2 size={12} /></button>
                </div>
              ))}
            </div>
          </div>
          <div className="app-sticky-save flex flex-wrap items-center gap-2">
            {dirty && <span className="text-xs text-warning">Masz niezapisane zmiany.</span>}
            <button type="button" className="btn btn-primary btn-sm" disabled={!canManage || saving || !dirty} onClick={() => void save()}><Save size={14} /> Zapisz AutoMod</button>
            <button type="button" className="btn btn-ghost btn-sm" disabled={!dirty} onClick={() => { setDraft(JSON.parse(JSON.stringify(apiState.data))); setDirty(false); }}>Odrzuć zmiany</button>
          </div>
        </div>
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Ostatnie incydenty AutoMod</h3>
          <DataTable tableId="automod-incidents" rows={incidents.slice().reverse().slice(0, 100)} rowKey={(row: any) => String(row.id)} onRowClick={(row: any) => row.userId && inspectUser(String(row.userId))} columns={[
            { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) }, { key: 'rule', header: 'Reguła' }, { key: 'action', header: 'Akcja' }, { key: 'userId', header: 'Użytkownik' }, { key: 'detail', header: 'Szczegóły' },
          ]} emptyTitle="Brak incydentów" emptyHint="AutoMod nie odnotował jeszcze żadnych zdarzeń." />
        </div>
      </div>
    </div>
  );
}

export function AuditPage() {
  const { selectedGuildId, hasPermission } = useApp();
  const [searchParams] = useParamsAudit();
  const [filters, setFilters] = useState({ module: searchParams.get('module') || '', action: '', query: searchParams.get('q') || '', limit: '200' });
  const q = new URLSearchParams();
  if (filters.module) q.set('module', filters.module);
  if (filters.action) q.set('action', filters.action);
  if (filters.query) q.set('query', filters.query);
  q.set('limit', filters.limit);
  const apiState = useApi<any>(selectedGuildId && hasPermission('audit.view') ? `/api/v1/guilds/${selectedGuildId}/audit?${q.toString()}` : null, { live: true });
  if (!hasPermission('audit.view')) return <ErrorState permission />;
  const items: any[] = apiState.data?.items || [];
  const exportCsv = () => downloadFile('audit-logs.csv', toCsv(items.map(item => ({ timestamp: item.timestamp, actorId: item.actorId, action: item.action, module: item.module, target: item.target, result: item.result, reason: item.reason })), ['timestamp', 'actorId', 'action', 'module', 'target', 'result', 'reason']), 'text/csv');
  return (
    <div>
      <PageHeader title="Audit Logs" description="Pełny dziennik operacji administracyjnych dashboardu: kto, kiedy, w jakim module, z jakim wynikiem i powodem."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={exportCsv}><Download size={14} /> CSV</button></>} />
      <FilterBar onReset={() => setFilters({ module: '', action: '', query: '', limit: '200' })}>
        <div className="grow min-w-52"><span className="label-text text-[11px] mb-1 block">Szukaj</span><SearchInput value={filters.query} onChange={value => setFilters({ ...filters, query: value })} placeholder="Akcja, cel, aktor, powód…" /></div>
        <FormField label="Moduł"><input className="input input-bordered input-sm w-36" value={filters.module} onChange={event => setFilters({ ...filters, module: event.target.value })} /></FormField>
        <FormField label="Akcja"><input className="input input-bordered input-sm w-36" value={filters.action} onChange={event => setFilters({ ...filters, action: event.target.value })} /></FormField>
        <FormField label="Limit"><select className="select select-bordered select-sm" value={filters.limit} onChange={event => setFilters({ ...filters, limit: event.target.value })}>{['50', '100', '200', '500'].map(value => <option key={value} value={value}>{value}</option>)}</select></FormField>
      </FilterBar>
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : (
        <div className="panel p-4">
          <DataTable tableId="audit-logs" rows={items} rowKey={(row: any) => String(row.id || `${row.timestamp}-${row.actorId}-${row.action}`)} loading={apiState.loading} refreshing={apiState.refreshing} exportName="audit.json" onRowClick={(row: any) => row.target && /^\d{17,20}$/.test(String(row.target)) && inspectUser(String(row.target))} columns={[
            { key: 'timestamp', header: 'Data', render: (row: any) => formatDate(row.timestamp, 'long'), sortable: true },
            { key: 'actorId', header: 'Wykonawca', render: (row: any) => row.actorName ? `${row.actorName} (${row.actorId})` : row.actorId || '—' },
            { key: 'action', header: 'Akcja' }, { key: 'module', header: 'Moduł' }, { key: 'target', header: 'Cel' },
            { key: 'result', header: 'Wynik', render: (row: any) => <span className={cx('badge badge-xs', row.result === 'success' ? 'badge-success' : row.result === 'error' ? 'badge-error' : 'badge-ghost')}>{row.result || '—'}</span> },
            { key: 'reason', header: 'Powód' },
          ]} emptyTitle="Brak wpisów audytu" emptyHint="Operacje administracyjne z dashboardu pojawią się tutaj." />
        </div>
      )}
    </div>
  );
}

// Local hook to read query params without importing router in multiple spots.
import { useSearchParams } from 'react-router-dom';
function useParamsAudit() { return useSearchParams(); }
