import React, { useMemo, useState } from 'react';
import { RefreshCw, RotateCcw, Save, Shield, Terminal } from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, formatDate, formatNumber } from '../lib/format';
import { DiscordResourcePicker } from '../components/ResourcePickers';
import {
  DataTable, DetailDrawer, ErrorState, FilterBar, FormField, LoadingState, Notice, PageHeader,
  SearchInput, StatCard,
} from '../components/ui';

interface CommandConfig {
  enabled: boolean;
  cooldownSeconds: number;
  requiredRoles: string[];
  allowedChannels: string[];
}

function toConfig(item: any): CommandConfig {
  return {
    enabled: item?.enabled !== false,
    cooldownSeconds: Number(item?.cooldownSeconds ?? item?.defaultCooldownSeconds ?? 0),
    requiredRoles: Array.isArray(item?.requiredRoles) ? item.requiredRoles : [],
    allowedChannels: Array.isArray(item?.allowedChannels) ? item.allowedChannels : [],
  };
}

export function CommandsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState('');
  const [enabledFilter, setEnabledFilter] = useState('');
  const [editing, setEditing] = useState<any>(null);
  const [draft, setDraft] = useState<CommandConfig | null>(null);
  const [saving, setSaving] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/commands` : null, { live: true });
  const canManage = hasPermission('commands.manage');
  const items: any[] = useMemo(() => apiState.data?.items || [], [apiState.data]);
  const categories: any[] = useMemo(() => apiState.data?.categories || [], [apiState.data]);
  const filtered = useMemo(() => items.filter(item => {
    if (category && item.category !== category) return false;
    if (enabledFilter === 'enabled' && item.enabled === false) return false;
    if (enabledFilter === 'disabled' && item.enabled !== false) return false;
    if (query.trim()) {
      const haystack = `${item.name} ${item.description} ${item.module} ${item.categoryLabel} ${(item.usages || []).join(' ')}`.toLowerCase();
      if (!haystack.includes(query.trim().toLowerCase())) return false;
    }
    return true;
  }), [items, category, enabledFilter, query]);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;

  const openEditor = (item: any) => {
    setEditing(item);
    setDraft(toConfig(item));
  };
  const closeEditor = () => { setEditing(null); setDraft(null); };

  const save = async () => {
    if (!editing || !draft) return;
    setSaving(true);
    try {
      await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/commands/${encodeURIComponent(editing.name)}`, draft);
      pushToast(`Zapisano konfigurację komendy /${editing.name}. Zmiana działa od razu.`, 'success');
      closeEditor();
      apiState.reload();
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać konfiguracji komendy.', 'error');
    } finally { setSaving(false); }
  };

  const reset = async (name: string) => {
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/commands/${encodeURIComponent(name)}/reset`, {});
      pushToast(`Przywrócono domyślną konfigurację komendy /${name}.`, 'success');
      if (editing?.name === name) closeEditor();
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się przywrócić ustawień komendy.', 'error'); }
  };

  const sync = async () => {
    setSyncing(true);
    try {
      const result = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/commands/sync`, {});
      pushToast(`Zsynchronizowano rejestr komend z Discordem (${formatNumber(result.totalBuiltIn)} wbudowanych, ${formatNumber(result.synced)} custom).`, 'success');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zsynchronizować rejestru komend.', 'error'); }
    finally { setSyncing(false); }
  };

  const disabled = items.filter(item => item.enabled === false).length;
  const restricted = items.filter(item => item.overridden).length;
  const deniedTotal = items.reduce((sum, item) => sum + Number(item.deniedCount || 0), 0);
  const errorsTotal = items.reduce((sum, item) => sum + Number(item.errorCount || 0), 0);

  return (
    <div>
      <PageHeader title="Commands" description="Centralny rejestr komend: włączanie/wyłączanie, cooldowny, wymagane role, dozwolone kanały, statystyki użycia, błędy i synchronizacja rejestru z Discordem. Zmiany zasad działają natychmiast w runtime."
        actions={<>
          <button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>
          <button type="button" className="btn btn-sm btn-outline" disabled={syncing || !canManage} onClick={() => void sync()}><Shield size={14} /> {syncing ? 'Synchronizacja…' : 'Synchronizuj z Discordem'}</button>
        </>} />
      <div className="grid grid-cols-2 md:grid-cols-5 gap-2.5 mb-3">
        <StatCard label="Komendy" value={formatNumber(items.length)} icon={<Terminal size={16} />} />
        <StatCard label="Wyłączone" value={formatNumber(disabled)} tone={disabled > 0 ? 'warning' : 'default'} />
        <StatCard label="Z nadpisanymi zasadami" value={formatNumber(restricted)} />
        <StatCard label="Odrzucone użycia" value={formatNumber(deniedTotal)} />
        <StatCard label="Błędy komend" value={formatNumber(errorsTotal)} tone={errorsTotal > 0 ? 'warning' : 'success'} />
      </div>
      <Notice kind="info">Konfiguracja komend jest przechowywana w <code className="app-code">command-config.json</code> i egzekwowana centralnie przez router. Zmiany nie wymagają ponownej rejestracji komend; synchronizacja z Discordem jest potrzebna wyłącznie po zmianie definicji/custom commandów.</Notice>
      <FilterBar onReset={() => { setQuery(''); setCategory(''); setEnabledFilter(''); }}>
        <div className="grow min-w-64"><span className="label-text text-[11px] mb-1 block">Szukaj komendy (nazwa, opis, moduł, użycie)</span><SearchInput value={query} onChange={setQuery} placeholder="np. losuj, ekonomia, panel" /></div>
        <FormField label="Kategoria"><select className="select select-bordered select-sm" value={category} onChange={event => setCategory(event.target.value)}><option value="">Wszystkie kategorie</option>{categories.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}</select></FormField>
        <FormField label="Status"><select className="select select-bordered select-sm" value={enabledFilter} onChange={event => setEnabledFilter(event.target.value)}><option value="">Wszystkie</option><option value="enabled">Włączone</option><option value="disabled">Wyłączone</option></select></FormField>
      </FilterBar>
      <div className="panel p-4">
        <DataTable tableId="commands" rows={filtered} rowKey={(row: any) => row.name} exportName="commands.json" columns={[
          { key: 'name', header: 'Komenda', render: (row: any) => <div><code className="app-code">/{row.name}</code>{row.overridden && <span className="badge badge-primary badge-xs ml-1.5">nadpisana</span>}</div> },
          { key: 'categoryLabel', header: 'Kategoria' }, { key: 'module', header: 'Moduł' },
          { key: 'permissions', header: 'Uprawnienia', render: (row: any) => row.permissions ? <span className="badge badge-outline badge-xs">{row.permissions}</span> : '—' },
          { key: 'enabled', header: 'Status', render: (row: any) => <span className={cx('badge badge-xs', row.enabled === false ? 'badge-error' : 'badge-success')}>{row.enabled === false ? 'wyłączona' : 'włączona'}</span> },
          { key: 'cooldownSeconds', header: 'Cooldown', render: (row: any) => `${formatNumber(row.cooldownSeconds)} s${row.cooldownSeconds !== row.defaultCooldownSeconds ? ` (dom. ${formatNumber(row.defaultCooldownSeconds)} s)` : ''}` },
          { key: 'requiredRoles', header: 'Role / kanały', render: (row: any) => <span className="text-[11px]">{Number((row.requiredRoles || []).length)} ról • {Number((row.allowedChannels || []).length)} kanałów</span> },
          { key: 'usageCount', header: 'Użycia', align: 'right', render: (row: any) => formatNumber(row.usageCount) },
          { key: 'errorCount', header: 'Błędy', align: 'right', render: (row: any) => formatNumber(row.errorCount) },
          { key: 'lastUsed', header: 'Ostatnie użycie', render: (row: any) => row.lastUsed ? formatDate(row.lastUsed) : '—' },
        ]} rowActions={(row: any) => (
          <div className="flex flex-wrap gap-1">
            <button type="button" className="btn btn-ghost btn-xs" disabled={!canManage} onClick={() => openEditor(row)}>Edytuj</button>
            {row.overridden && <button type="button" className="btn btn-ghost btn-xs" disabled={!canManage} onClick={() => void reset(row.name)}><RotateCcw size={11} /> Reset</button>}
          </div>
        )} emptyTitle="Brak komend" emptyHint="Zmień filtry lub sprawdź, czy bot zarejestrował komendy." />
      </div>
      <DetailDrawer open={Boolean(editing && draft)} onClose={closeEditor} title={editing ? `Konfiguracja /${editing.name}` : ''} subtitle={editing ? `${editing.categoryLabel} • ${editing.module}${editing.permissions ? ` • wymaga: ${editing.permissions}` : ''}` : ''}>
        {editing && draft && (
          <div className="space-y-3 text-xs">
            <p className="text-base-content/65">{editing.description}</p>
            <div className="text-[11px] text-base-content/45">Przykład: <code className="app-code">{editing.example}</code></div>
            <label className="flex items-center gap-2 cursor-pointer rounded border border-base-300 px-2.5 py-2">
              <input type="checkbox" className="toggle toggle-sm toggle-primary" checked={draft.enabled} onChange={event => setDraft({ ...draft, enabled: event.target.checked })} />
              <span><b>Komenda włączona</b><span className="block text-base-content/50">Po wyłączeniu użytkownicy otrzymają prywatny komunikat zamiast odpowiedzi komendy.</span></span>
            </label>
            <FormField label="Cooldown (sekundy)" description={`Domyślny cooldown: ${editing.defaultCooldownSeconds} s. 0 = brak cooldownu, maks. 3600 s.`}>
              <input type="number" min={0} max={3600} className="input input-bordered input-sm w-full" value={draft.cooldownSeconds} onChange={event => setDraft({ ...draft, cooldownSeconds: Math.max(0, Math.min(3600, Number(event.target.value) || 0)) })} />
            </FormField>
            <DiscordResourcePicker kind="roles" multiple label="Wymagane role (co najmniej jedna)" value={draft.requiredRoles} onChange={(value: string[]) => setDraft({ ...draft, requiredRoles: value })} placeholder="Brak wymagań ról" />
            <DiscordResourcePicker kind="channels" multiple label="Dozwolone kanały (puste = wszystkie)" value={draft.allowedChannels} onChange={(value: string[]) => setDraft({ ...draft, allowedChannels: value })} placeholder="Wszystkie kanały" />
            <div className="rounded border border-base-300 p-2.5 text-[11px] text-base-content/55 space-y-1">
              <div>Użycia: <b>{formatNumber(editing.usageCount)}</b> • odrzucone: <b>{formatNumber(editing.deniedCount)}</b> • błędy: <b>{formatNumber(editing.errorCount)}</b> • średni czas: <b>{editing.averageMs} ms</b></div>
              <div>Zmiany działają natychmiast (runtime). Nie wymagają restartu ani ponownej rejestracji komendy.</div>
            </div>
            <div className="flex flex-wrap gap-2 pt-1">
              <button type="button" className="btn btn-primary btn-sm" disabled={saving || !canManage} onClick={() => void save()}><Save size={14} /> {saving ? 'Zapisywanie…' : 'Zapisz zasady'}</button>
              {editing.overridden && <button type="button" className="btn btn-ghost btn-sm" disabled={saving || !canManage} onClick={() => void reset(editing.name)}><RotateCcw size={14} /> Przywróć domyślne</button>}
              <button type="button" className="btn btn-ghost btn-sm" onClick={closeEditor}>Anuluj</button>
            </div>
          </div>
        )}
      </DetailDrawer>
    </div>
  );
}
