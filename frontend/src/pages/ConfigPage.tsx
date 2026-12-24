import React, { useEffect, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import {
  AlertTriangle, CheckCircle2, Clock, Download, History, RefreshCw, RotateCcw, Save, Search,
  Settings, Upload,
} from 'lucide-react';
import { apiJson, ApiError, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatNumber } from '../lib/format';
import { ChannelPicker, RolePicker, UserPicker } from '../components/ResourcePickers';
import {
  ConfirmDialog, DataTable, DetailDrawer, EmptyState, ErrorState, FilterBar, FormField, JsonBlock,
  LoadingState, Notice, PageHeader, SearchInput, StatCard,
} from '../components/ui';

interface SchemaEntry {
  id: string; key: string; module: string; target: string; label: string; description: string; type: string;
  current: any; default: any; changed: boolean; editable: boolean; immutable: boolean; options?: string[]; requires?: string[];
}

const TARGET_ENDPOINT: Record<string, string> = {
  config: 'config',
  economy: 'economy',
  collection: 'collection',
  auctions: 'progression/auctions/settings',
  quests: 'progression/quests/settings',
  effects: 'progression/effects/settings',
};

function validateEntry(entry: SchemaEntry, value: any): string | null {
  if (!entry.editable) return 'To ustawienie jest tylko do odczytu.';
  if (entry.type === 'boolean' && typeof value !== 'boolean') return 'Oczekiwano wartości logicznej.';
  if ((entry.type === 'number' || entry.type === 'duration' || entry.type === 'percentage') && (typeof value !== 'number' || !Number.isFinite(value))) return 'Oczekiwano poprawnej liczby.';
  if (entry.type === 'color' && !/^#[0-9a-fA-F]{6}$/.test(String(value))) return 'Kolor musi mieć format HEX #RRGGBB.';
  if ((entry.type === 'discord_channel' || entry.type === 'discord_role' || entry.type === 'discord_user') && String(value || '').trim() !== '' && !/^\d{5,25}$/.test(String(value).trim())) return 'ID Discord musi być liczbą.';
  if (entry.options && entry.options.length > 0 && value !== '' && !entry.options.includes(String(value))) return `Dozwolone wartości: ${entry.options.join(', ')}.`;
  if (entry.type === 'list' && !Array.isArray(value)) return 'Oczekiwano listy wartości.';
  if (entry.type === 'object') {
    if (typeof value === 'string') { try { const parsed = JSON.parse(value); if (parsed === null || typeof parsed !== 'object') return 'Oczekiwano obiektu JSON.'; } catch { return 'Nieprawidłowy JSON.'; } }
    else if (value === null || typeof value !== 'object' || Array.isArray(value)) return 'Oczekiwano obiektu.';
  }
  return null;
}

function groupLabel(module: string): string {
  const labels: Record<string, string> = { config: 'Konfiguracja ogólna (config.toml)', economy: 'Economy Core', collection: 'Anime Collection', auctions: 'Auction House', quests: 'Quest Engine', effects: 'Active Effects', discord: 'Discord', web: 'Panel WWW', brand: 'Branding', wrapped: 'Wrapped', logging: 'Logowanie' };
  return labels[module] || module;
}

export function ConfigPage() {
  const { selectedGuildId, hasPermission, pushToast, preferences, updatePreferences } = useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [tab, setTab] = useState<'settings' | 'history' | 'transfer' | 'coverage'>('settings');
  const [query, setQuery] = useState(searchParams.get('setting') || '');
  const [moduleFilter, setModuleFilter] = useState(searchParams.get('module') || '');
  const [changedOnly, setChangedOnly] = useState(false);
  const [draft, setDraft] = useState<Record<string, any>>({});
  const [editingModule, setEditingModule] = useState<string | null>(null);
  const [pendingDiff, setPendingDiff] = useState<Array<{ entry: SchemaEntry; value: any }>>([]);
  const [showPreview, setShowPreview] = useState(false);
  const [saving, setSaving] = useState(false);
  const [conflict, setConflict] = useState<string | null>(null);
  const [reason, setReason] = useState('');
  const [historyModule, setHistoryModule] = useState('');
  const [selectedVersion, setSelectedVersion] = useState<any>(null);
  const [compareA, setCompareA] = useState('');
  const [compareB, setCompareB] = useState('');
  const [compareResult, setCompareResult] = useState<any>(null);
  const [restoreVersion, setRestoreVersion] = useState<any>(null);
  const [restoreReason, setRestoreReason] = useState('');
  const [importText, setImportText] = useState('');
  const [importDiff, setImportDiff] = useState<any[] | null>(null);
  const [importReason, setImportReason] = useState('');

  const configApi = useApi<any>(selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/config` : null, { live: false });
  const schemaQuery = new URLSearchParams();
  if (query.trim()) schemaQuery.set('q', query.trim());
  if (moduleFilter) schemaQuery.set('module', moduleFilter);
  if (changedOnly) schemaQuery.set('changed', 'true');
  const schemaApi = useApi<any>(selectedGuildId && hasPermission('config.view') ? `/api/v1/guilds/${selectedGuildId}/config/search?${schemaQuery.toString()}` : null, { live: false });
  const historyQuery = new URLSearchParams({ limit: '50' });
  if (historyModule) historyQuery.set('module', historyModule);
  const historyApi = useApi<any>(selectedGuildId && hasPermission('config.view') && tab === 'history' ? `/api/v1/guilds/${selectedGuildId}/config/history?${historyQuery.toString()}` : null, { live: false });
  const coverageApi = useApi<any>(selectedGuildId && hasPermission('config.view') && tab === 'coverage' ? `/api/v1/guilds/${selectedGuildId}/config/coverage` : null, { live: false });
  const coverage = coverageApi.data || {};
  const coverageSummary = coverage.summary || {};
  const coverageModules: any[] = coverage.modules || [];
  const coverageExcluded: any[] = coverage.excluded || [];
  const coverageIssues: any[] = coverage.validationIssues || [];

  useEffect(() => {
    const next = new URLSearchParams(searchParams);
    if (query) next.set('setting', query); else next.delete('setting');
    if (moduleFilter) next.set('module', moduleFilter); else next.delete('module');
    setSearchParams(next, { replace: true });
  }, [query, moduleFilter]);

  const schema: SchemaEntry[] = useMemo(() => schemaApi.data?.items || [], [schemaApi.data]);
  const modules = useMemo(() => {
    const unique = new Map<string, string>();
    for (const entry of schema) unique.set(entry.target, entry.target);
    return Array.from(unique.entries());
  }, [schema]);
  const filtered = useMemo(() => schema.filter(entry => (!moduleFilter || entry.module.toLowerCase().includes(moduleFilter.toLowerCase()) || entry.target === moduleFilter) && (!query.trim() || `${entry.label} ${entry.key} ${entry.description} ${entry.module}`.toLowerCase().includes(query.trim().toLowerCase()))), [schema, moduleFilter, query]);
  const grouped = useMemo(() => {
    const map = new Map<string, SchemaEntry[]>();
    for (const entry of filtered) {
      if (!map.has(entry.target)) map.set(entry.target, []);
      map.get(entry.target)!.push(entry);
    }
    return Array.from(map.entries());
  }, [filtered]);


  if (!hasPermission('config.view')) return <ErrorState permission />;
  const canManage = hasPermission('config.manage');

  const startEditing = (target: string) => {
    const entries = schema.filter(entry => entry.target === target);
    const values: Record<string, any> = {};
    for (const entry of entries) values[entry.key] = entry.current;
    setEditingModule(target);
    setDraft(values);
    setPendingDiff([]);
    setConflict(null);
    setReason('');
  };
  const cancelEditing = () => { setEditingModule(null); setDraft({}); setPendingDiff([]); setShowPreview(false); setConflict(null); };
  const computeDiff = (target: string): Array<{ entry: SchemaEntry; value: any }> => {
    const entries = schema.filter(entry => entry.target === target);
    return entries.filter(entry => JSON.stringify(draft[entry.key]) !== JSON.stringify(entry.current)).map(entry => ({ entry, value: draft[entry.key] }));
  };
  const validateDiff = (diff: Array<{ entry: SchemaEntry; value: any }>): boolean => {
    for (const item of diff) {
      const error = validateEntry(item.entry, item.value);
      if (error) { pushToast(`${item.entry.label}: ${error}`, 'error'); return false; }
    }
    return true;
  };
  const previewSave = () => {
    if (!editingModule) return;
    const diff = computeDiff(editingModule);
    if (diff.length === 0) { pushToast('Brak zmian do zapisania.', 'info'); return; }
    if (!validateDiff(diff)) return;
    setPendingDiff(diff); setShowPreview(true);
  };
  const saveChanges = async () => {
    if (!editingModule) return;
    const diff = computeDiff(editingModule);
    if (diff.length === 0) { setShowPreview(false); return; }
    setSaving(true); setConflict(null);
    try {
      const target = editingModule;
      const endpoint = TARGET_ENDPOINT[target];
      const changedValues: Record<string, any> = {};
      for (const item of diff) {
        let value = item.value;
        if (item.entry.type === 'object' && typeof value === 'string') value = JSON.parse(value);
        if (target === 'config') changedValues[item.entry.key] = value;
        else changedValues[item.entry.key] = value;
      }
      if (target === 'config') {
        const revision = configApi.data?.revision ?? schemaApi.data?.revision ?? 0;
        await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/config`, { settings: changedValues, revision, reason: reason.trim() });
      } else if (target === 'economy') {
        await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/economy`, { settings: changedValues, reason: reason.trim() });
      } else if (target === 'collection') {
        await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/collection`, { settings: changedValues });
      } else {
        await apiJson.patch(`/api/v1/guilds/${selectedGuildId}/${endpoint}`, { settings: changedValues, reason: reason.trim() });
      }
      pushToast(`Zapisano ${diff.length} ${diff.length === 1 ? 'zmianę' : 'zmian'} w module ${groupLabel(target)}.`, 'success');
      setShowPreview(false); setEditingModule(null); setDraft({}); setReason('');
      schemaApi.reload(); configApi.reload(); historyApi.reload();
    } catch (error) {
      if (error instanceof ApiError && error.status === 409) {
        setConflict('Konfiguracja została zmieniona przez innego administratora. Wczytano najnowsze dane — sprawdź różnice i zapisz ponownie.');
        schemaApi.reload(); configApi.reload();
      } else pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać konfiguracji.', 'error');
    } finally { setSaving(false); }
  };
  const restoreDefaults = () => {
    if (!editingModule) return;
    const next: Record<string, any> = {};
    for (const entry of schema.filter(item => item.target === editingModule)) next[entry.key] = entry.default;
    setDraft(next);
  };

  const loadVersion = async (version: number) => {
    try {
      const data = await apiJson.get<any>(`/api/v1/guilds/${selectedGuildId}/config/version/${version}`);
      setSelectedVersion(data);
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się wczytać wersji.', 'error'); }
  };
  const compareVersions = async () => {
    if (!compareA || !compareB) { pushToast('Wybierz dwie wersje do porównania.', 'error'); return; }
    try {
      const data = await apiJson.get<any>(`/api/v1/guilds/${selectedGuildId}/config/compare?a=${compareA}&b=${compareB}`);
      setCompareResult(data);
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się porównać wersji.', 'error'); }
  };
  const restore = async () => {
    if (!restoreVersion) return;
    try {
      const data = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/config/restore`, { version: restoreVersion.version, reason: restoreReason.trim() || 'Przywrócenie konfiguracji z historii' });
      pushToast(`Przywrócono wersję v${restoreVersion.version} jako nową wersję (${data.changes?.length || 0} zmian).`, 'success');
      setRestoreVersion(null); setRestoreReason(''); schemaApi.reload(); historyApi.reload(); configApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się przywrócić wersji.', 'error'); }
  };
  const exportConfig = async () => {
    try {
      const data = await apiJson.get<any>(`/api/v1/guilds/${selectedGuildId}/config/export`);
      downloadFile(`pookie-config-${selectedGuildId}.json`, JSON.stringify(data, null, 2));
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się wyeksportować konfiguracji.', 'error'); }
  };
  const importDryRun = async () => {
    try {
      const parsed = JSON.parse(importText);
      const settings = parsed.settings || parsed;
      const data = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/config/import?dryRun=true`, { settings, reason: importReason.trim() });
      setImportDiff(data.changes || []);
      pushToast(`Walidacja OK: ${data.changes?.length || 0} zmian do zaimportowania.`, 'info');
    } catch (error) { setImportDiff(null); pushToast(error instanceof Error ? error.message : 'Nieprawidłowy plik lub błąd walidacji.', 'error'); }
  };
  const importApply = async () => {
    try {
      const parsed = JSON.parse(importText);
      const settings = parsed.settings || parsed;
      const data = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/config/import`, { settings, reason: importReason.trim() || 'Import konfiguracji' });
      pushToast(`Zaimportowano konfigurację (${data.changed?.length || 0} zmian).`, 'success');
      setImportDiff(null); setImportText(''); schemaApi.reload(); historyApi.reload(); configApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zaimportować konfiguracji.', 'error'); }
  };

  const history: any[] = historyApi.data?.items || [];

  return (
    <div>
      <PageHeader title="Configuration" description="Wspólny rejestr schematów ustawień, wyszukiwarka konfiguracji, edycja tylko zmienionych wartości z podglądem diff, ochrona przed konfliktami i historia wersji z przywracaniem."
        actions={<>
          <button type="button" className="btn btn-sm btn-ghost" onClick={() => { schemaApi.reload(); configApi.reload(); historyApi.reload(); }}><RefreshCw size={14} /> Odśwież</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={() => setTab('transfer')}><Upload size={14} /> Import / Eksport</button>
        </>} />
      <div className="tabs tabs-boxed bg-base-200 p-1 mb-3 w-fit">
        <button type="button" className={cx('tab tab-sm', tab === 'settings' && 'tab-active')} onClick={() => setTab('settings')}><Settings size={13} /> Ustawienia</button>
        <button type="button" className={cx('tab tab-sm', tab === 'history' && 'tab-active')} onClick={() => setTab('history')}><History size={13} /> Historia wersji ({history.length})</button>
        <button type="button" className={cx('tab tab-sm', tab === 'transfer' && 'tab-active')} onClick={() => setTab('transfer')}><Upload size={13} /> Import / Eksport</button>
        <button type="button" className={cx('tab tab-sm', tab === 'coverage' && 'tab-active')} onClick={() => setTab('coverage')}><CheckCircle2 size={13} /> Pokrycie konfiguracji</button>
      </div>

      {tab === 'coverage' && (
        <div className="space-y-3">
          {coverageApi.error ? <ErrorState error={coverageApi.error} onRetry={coverageApi.reload} /> : coverageApi.loading && !coverageApi.data ? <LoadingState /> : (
            <>
              <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2.5">
                <StatCard label="Zarejestrowane ustawienia" value={formatNumber(coverageSummary.registered)} />
                <StatCard label="Dostępne w dashboardzie" value={formatNumber(coverageSummary.availableInDashboard)} tone={Number(coverageSummary.withoutUi) === 0 ? 'success' : 'warning'} />
                <StatCard label="Edytowalne" value={formatNumber(coverageSummary.editable)} />
                <StatCard label="Wyłączone z edycji (z powodem)" value={formatNumber(coverageSummary.excludedWithReason)} />
                <StatCard label="Wymagają restartu" value={formatNumber(coverageSummary.requiresRestart)} tone={Number(coverageSummary.requiresRestart) > 0 ? 'warning' : 'default'} />
                <StatCard label="Bez UI" value={formatNumber(coverageSummary.withoutUi)} tone={Number(coverageSummary.withoutUi) > 0 ? 'error' : 'success'} />
                <StatCard label="Brakujące domyślne" value={formatNumber(coverageSummary.missingDefaults)} tone={Number(coverageSummary.missingDefaults) > 0 ? 'warning' : 'success'} />
                <StatCard label="Pokrycie" value={`${formatNumber(coverageSummary.coveragePercent, 1)}%`} tone={coverageSummary.allSafeSettingsAvailable ? 'success' : 'warning'} />
              </div>
              {coverageSummary.allSafeSettingsAvailable ? <Notice kind="success">Wszystkie zarejestrowane ustawienia funkcjonalne są dostępne w dashboardzie lub mają jawnie określony powód wyłączenia. Ustawienia oznaczone jako wymagające restartu dotyczą infrastruktury (host/port/OAuth) i są opisane w tabeli.</Notice> : <Notice kind="warning">Wykryto ustawienia bez interfejsu lub brakujących wartości domyślnych — sprawdź tabelę poniżej.</Notice>}
              {coverageIssues.length > 0 && <div className="space-y-1.5">{coverageIssues.map((issue: any, index: number) => <Notice key={`${issue.module}-${index}`} kind="warning"><b>{issue.module}</b>: {issue.message}</Notice>)}</div>}
              <div className="panel p-4">
                <div className="flex flex-wrap items-center justify-between gap-2 mb-2">
                  <h3 className="font-semibold text-sm">Raport pokrycia per moduł ({coverageModules.length})</h3>
                  <button type="button" className="btn btn-ghost btn-xs" onClick={() => { coverageApi.reload(); }}><RefreshCw size={12} /> Odśwież raport</button>
                </div>
                <DataTable tableId="config-coverage" rows={coverageModules} rowKey={(row: any) => String(row.module)} exportName="config-coverage.json" columns={[
                  { key: 'module', header: 'Moduł', render: (row: any) => <b>{groupLabel(String(row.module))}</b> },
                  { key: 'registered', header: 'Zarejestrowane', align: 'right' },
                  { key: 'availableInDashboard', header: 'W dashboardzie', align: 'right' },
                  { key: 'editable', header: 'Edytowalne', align: 'right' },
                  { key: 'excluded', header: 'Wyłączone z powodem', align: 'right' },
                  { key: 'requiresRestart', header: 'Wymaga restartu', align: 'right' },
                  { key: 'withoutUi', header: 'Bez UI', align: 'right', render: (row: any) => <span className={cx('badge badge-xs', Number(row.withoutUi) > 0 ? 'badge-error' : 'badge-success')}>{formatNumber(row.withoutUi)}</span> },
                  { key: 'invalid', header: 'Nieprawidłowe', align: 'right', render: (row: any) => <span className={cx('badge badge-xs', Number(row.invalid) > 0 ? 'badge-warning' : 'badge-ghost')}>{formatNumber(row.invalid)}</span> },
                  { key: 'missingDefaults', header: 'Brak domyślnych', align: 'right', render: (row: any) => <span className={cx('badge badge-xs', Number(row.missingDefaults) > 0 ? 'badge-warning' : 'badge-ghost')}>{formatNumber(row.missingDefaults)}</span> },
                  { key: 'changed', header: 'Zmienione', align: 'right' },
                ]} emptyTitle="Brak modułów" />
              </div>
              <div className="panel p-4">
                <h3 className="font-semibold text-sm mb-2">Ustawienia wyłączone z edycji w panelu ({coverageExcluded.length})</h3>
                <DataTable tableId="config-coverage-excluded" rows={coverageExcluded} rowKey={(row: any, index: number) => `${row.target}-${row.key}-${index}`} columns={[
                  { key: 'module', header: 'Moduł' }, { key: 'key', header: 'Klucz', render: (row: any) => <code className="app-code break-all">{row.key}</code> },
                  { key: 'reason', header: 'Powód wyłączenia' },
                  { key: 'requiresRestart', header: 'Wymaga restartu', render: (row: any) => row.requiresRestart ? <span className="badge badge-warning badge-xs">tak</span> : <span className="badge badge-ghost badge-xs">nie</span> },
                ]} emptyTitle="Brak wyłączonych ustawień" emptyHint="Sekrety i konfiguracja OAuth2 są wyłączone z edycji przez panel." />
              </div>
            </>
          )}
        </div>
      )}

      {tab === 'settings' && (
        <>
          <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
            <StatCard label="Wszystkie ustawienia" value={formatNumber(schema.length)} icon={<Settings size={16} />} />
            <StatCard label="Zmienione od domyślnych" value={formatNumber(schema.filter(entry => entry.changed).length)} tone={schema.some(entry => entry.changed) ? 'warning' : 'success'} />
            <StatCard label="Moduły edytowalne" value={formatNumber(modules.length)} />
            <StatCard label="Wersja robocza config" value={String(configApi.data?.revision ?? schemaApi.data?.revision ?? '—')} hint="Rewizja optimistic locking" />
          </div>
          {conflict && <Notice kind="warning">{conflict}</Notice>}
          <FilterBar onReset={() => { setQuery(''); setModuleFilter(''); setChangedOnly(false); }}>
            <div className="grow min-w-64"><span className="label-text text-[11px] mb-1 block">Wyszukiwarka ustawień (nazwa, opis, ID)</span><SearchInput value={query} onChange={setQuery} placeholder="np. cooldown, limit aukcji, prowizja, web.port…" /></div>
            <label className="form-control"><span className="label-text text-[11px] mb-1">Moduł</span><select className="select select-bordered select-sm" value={moduleFilter} onChange={event => { setModuleFilter(event.target.value); }}><option value="">Wszystkie moduły</option>{Array.from(new Set(schema.map(entry => entry.module))).sort().map(module => <option key={module} value={module}>{module}</option>)}</select></label>
            <label className="flex items-center gap-2 text-xs cursor-pointer pb-2"><input type="checkbox" className="checkbox checkbox-xs" checked={changedOnly} onChange={event => setChangedOnly(event.target.checked)} /> Tylko zmienione względem domyślnych</label>
          </FilterBar>
          {schemaApi.error ? <ErrorState error={schemaApi.error} onRetry={schemaApi.reload} /> : schemaApi.loading && !schemaApi.data ? <LoadingState /> : filtered.length === 0 ? <EmptyState title="Brak ustawień" description="Nie znaleziono ustawień spełniających kryteria wyszukiwania." icon={<Search size={28} />} /> : (
            <div className="space-y-3">
              {grouped.map(([target, entries]) => {
                const isEditing = editingModule === target;
                return (
                  <section key={target} className="panel overflow-hidden">
                    <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3 border-b border-base-300">
                      <div>
                        <div className="font-semibold text-sm">{groupLabel(target)}</div>
                        <div className="text-[11px] text-base-content/50">{entries.length} ustawień • {entries.filter(entry => entry.changed).length} zmienionych • endpoint: <code className="app-code">{TARGET_ENDPOINT[target] ? `/api/v1/guilds/{id}/${TARGET_ENDPOINT[target]}` : target}</code></div>
                      </div>
                      <div className="flex items-center gap-2">
                        {entries.some(entry => entry.immutable) && <span className="badge badge-ghost badge-xs">zawiera pola read-only</span>}
                        {!isEditing ? <button type="button" className="btn btn-sm btn-outline" disabled={!canManage} onClick={() => startEditing(target)}>Edytuj moduł</button> : (
                          <div className="flex gap-1"><button type="button" className="btn btn-sm btn-ghost" onClick={cancelEditing}>Anuluj</button><button type="button" className="btn btn-sm btn-ghost" onClick={restoreDefaults}><RotateCcw size={13} /> Domyślne</button><button type="button" className="btn btn-sm btn-primary" onClick={previewSave}><Save size={13} /> Podgląd i zapis</button></div>
                        )}
                      </div>
                    </div>
                    <div className="grid md:grid-cols-2 xl:grid-cols-3 gap-3 p-4">
                      {entries.map(entry => {
                        const value = isEditing ? draft[entry.key] : entry.current;
                        const isModified = isEditing && JSON.stringify(draft[entry.key]) !== JSON.stringify(entry.current);
                        const highlight = query.trim() && (entry.key.toLowerCase().includes(query.trim().toLowerCase()) || entry.label.toLowerCase().includes(query.trim().toLowerCase()));
                        return (
                          <div key={entry.id} id={`setting-${entry.key}`} className={cx('rounded-lg border p-3 space-y-1.5', highlight ? 'border-primary/60 bg-primary/5' : 'border-base-300', isModified && 'border-warning/60')}>
                            <div className="flex items-start justify-between gap-2">
                              <div className="min-w-0">
                                <div className="text-xs font-semibold break-all">{entry.label}</div>
                                <div className="text-[10px] text-base-content/40 font-mono break-all">{entry.key}</div>
                              </div>
                              <div className="flex flex-col items-end gap-1 shrink-0">
                                {entry.changed && <span className="badge badge-warning badge-xs">zmienione</span>}
                                {entry.immutable && <span className="badge badge-ghost badge-xs">read-only</span>}
                                {(entry as any).restartRequired && <span className="badge badge-warning badge-xs">restart</span>}
                                {!(entry as any).editable && (entry as any).excludedReason && <span className="badge badge-ghost badge-xs" title={String((entry as any).excludedReason)}>wyłączone</span>}
                                <span className="badge badge-outline badge-xs">{entry.type}</span>
                              </div>
                            </div>
                            <p className="text-[11px] text-base-content/55 leading-snug">{entry.description}</p>
                            {isEditing ? (
                              entry.type === 'boolean' ? (
                                <label className="flex items-center gap-2 text-xs cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" disabled={!entry.editable} checked={Boolean(value)} onChange={event => setDraft({ ...draft, [entry.key]: event.target.checked })} /> {value ? 'włączone' : 'wyłączone'}</label>
                              ) : entry.type === 'discord_channel' ? (
                                <ChannelPicker value={String(value || '')} onChange={next => setDraft({ ...draft, [entry.key]: next })} />
                              ) : entry.type === 'discord_role' ? (
                                <RolePicker value={String(value || '')} onChange={next => setDraft({ ...draft, [entry.key]: next })} />
                              ) : entry.type === 'discord_user' ? (
                                <UserPicker value={String(value || '')} onChange={next => setDraft({ ...draft, [entry.key]: next })} />
                              ) : entry.type === 'color' ? (
                                <div className="flex gap-1.5"><input type="color" className="w-10 h-8 rounded border border-base-300" value={/^#[0-9a-fA-F]{6}$/.test(String(value || '')) ? value : '#EE266F'} onChange={event => setDraft({ ...draft, [entry.key]: event.target.value.toUpperCase() })} /><input className="input input-bordered input-sm font-mono" value={String(value || '')} onChange={event => setDraft({ ...draft, [entry.key]: event.target.value })} /></div>
                              ) : entry.options && entry.options.length > 0 ? (
                                <select className="select select-bordered select-sm w-full" value={String(value ?? '')} onChange={event => setDraft({ ...draft, [entry.key]: event.target.value })}>{entry.options.map(option => <option key={option} value={option}>{option}</option>)}</select>
                              ) : entry.type === 'number' || entry.type === 'duration' || entry.type === 'percentage' ? (
                                <input type="number" step="any" className="input input-bordered input-sm w-full" value={Number(value ?? 0)} onChange={event => setDraft({ ...draft, [entry.key]: Number(event.target.value) })} />
                              ) : entry.type === 'list' ? (
                                <textarea className="textarea textarea-bordered textarea-sm w-full font-mono" value={Array.isArray(value) ? value.join(', ') : String(value ?? '')} onChange={event => setDraft({ ...draft, [entry.key]: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} placeholder="wartości oddzielone przecinkami" />
                              ) : entry.type === 'object' ? (
                                <textarea className="textarea textarea-bordered textarea-sm w-full font-mono" value={typeof value === 'string' ? value : JSON.stringify(value ?? {}, null, 2)} onChange={event => setDraft({ ...draft, [entry.key]: event.target.value })} />
                              ) : (
                                <input className="input input-bordered input-sm w-full" value={String(value ?? '')} onChange={event => setDraft({ ...draft, [entry.key]: event.target.value })} />
                              )
                            ) : (
                              <div className="text-xs font-mono bg-base-300/40 rounded px-2 py-1.5 break-words">{value === null || value === undefined ? '—' : typeof value === 'object' ? JSON.stringify(value) : String(value)}</div>
                            )}
                            <div className="flex flex-wrap items-center justify-between gap-2 text-[10px] text-base-content/40">
                              <span>Domyślnie: <code>{JSON.stringify(entry.default)}</code></span>
                              {isEditing && entry.editable && <button type="button" className="btn btn-ghost btn-xs" onClick={() => setDraft({ ...draft, [entry.key]: entry.default })}><RotateCcw size={10} /> Domyślna</button>}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </section>
                );
              })}
            </div>
          )}
          {editingModule && (
            <div className="app-sticky-save mt-3 flex flex-wrap items-center gap-2">
              <span className="text-xs text-base-content/65">Edytujesz: <b>{groupLabel(editingModule)}</b> • zmiany: <b>{computeDiff(editingModule).length}</b></span>
              {computeDiff(editingModule).length > 0 && <span className="badge badge-warning badge-sm">Niezapisane zmiany</span>}
              <button type="button" className="btn btn-primary btn-sm" onClick={previewSave}><Save size={14} /> Podgląd zmian i zapis</button>
              <button type="button" className="btn btn-ghost btn-sm" onClick={cancelEditing}>Odrzuć zmiany</button>
              <span className="text-[11px] text-base-content/45">Zapisywane są wyłącznie zmienione wartości, z wersjonowaniem i ochroną konfliktów.</span>
            </div>
          )}
        </>
      )}

      {tab === 'history' && (
        <div className="space-y-3">
          <FilterBar onReset={() => { setHistoryModule(''); setCompareA(''); setCompareB(''); setCompareResult(null); }}>
            <FormField label="Filtr modułu"><input className="input input-bordered input-sm w-52" value={historyModule} onChange={event => setHistoryModule(event.target.value)} placeholder="np. config, economy, auctions" /></FormField>
            <FormField label="Porównaj wersję A"><input className="input input-bordered input-sm w-28" type="number" value={compareA} onChange={event => setCompareA(event.target.value)} /></FormField>
            <FormField label="z wersją B"><input className="input input-bordered input-sm w-28" type="number" value={compareB} onChange={event => setCompareB(event.target.value)} /></FormField>
            <button type="button" className="btn btn-sm btn-outline" onClick={() => void compareVersions()}>Porównaj</button>
            <button type="button" className="btn btn-sm btn-ghost" onClick={historyApi.reload}><RefreshCw size={13} /> Odśwież</button>
          </FilterBar>
          {compareResult && (
            <div className="panel p-4">
              <div className="flex items-center justify-between gap-2 mb-2"><h3 className="font-semibold text-sm">Różnice: v{compareResult.a?.version} → v{compareResult.b?.version}</h3><button type="button" className="btn btn-ghost btn-xs" onClick={() => setCompareResult(null)}>Zamknij</button></div>
              <DataTable tableId="config-compare" rows={compareResult.changes || []} rowKey={(row: any) => String(row.key)} columns={[
                { key: 'key', header: 'Ustawienie', render: (row: any) => <code className="app-code">{row.key}</code> },
                { key: 'before', header: 'Wartość w A', render: (row: any) => <span className="text-error line-through">{JSON.stringify(row.before)}</span> },
                { key: 'after', header: 'Wartość w B', render: (row: any) => <span className="text-success">{JSON.stringify(row.after)}</span> },
              ]} emptyTitle="Brak różnic" />
            </div>
          )}
          {historyApi.error ? <ErrorState error={historyApi.error} onRetry={historyApi.reload} /> : historyApi.loading && !historyApi.data ? <LoadingState /> : (
            <div className="panel p-4">
              <DataTable tableId="config-history" rows={history} rowKey={(row: any) => `${row.version}-${row.module}`} columns={[
                { key: 'version', header: 'Wersja', render: (row: any) => <span className="badge badge-outline badge-sm">v{row.version}</span> },
                { key: 'module', header: 'Moduł' }, { key: 'createdAt', header: 'Data', render: (row: any) => formatDate(row.createdAt, 'long') },
                { key: 'actorId', header: 'Administrator', render: (row: any) => `ID ${row.actorId || '—'}` },
                { key: 'changes', header: 'Liczba zmian', align: 'right', render: (row: any) => (row.changes || []).length },
                { key: 'reason', header: 'Powód', render: (row: any) => row.reason || '—' },
              ]} rowActions={(row: any) => <div className="flex flex-wrap gap-1"><button type="button" className="btn btn-ghost btn-xs" onClick={() => void loadVersion(row.version)}>Podgląd</button>{canManage && <button type="button" className="btn btn-ghost btn-xs" onClick={() => { setRestoreVersion(row); setRestoreReason(''); }}>Przywróć</button>}</div>} emptyTitle="Brak historii konfiguracji" emptyHint="Każda zmiana konfiguracji z dashboardu utworzy tutaj nową wersję." />
              <div className="text-[11px] text-base-content/45 mt-2">Przywracanie wersji tworzy nową wersję konfiguracji i nie usuwa historii. Nie przywraca sald, przedmiotów ani danych transakcyjnych.</div>
            </div>
          )}
        </div>
      )}

      {tab === 'transfer' && (
        <div className="grid lg:grid-cols-2 gap-3">
          <div className="panel p-4 space-y-2">
            <h3 className="font-semibold text-sm">Eksport konfiguracji</h3>
            <p className="text-xs text-base-content/55">Eksport zawiera tylko bezpieczne, edytowalne ustawienia modułów (bez tokenów, haseł, sekretów web).</p>
            <button type="button" className="btn btn-sm btn-primary" onClick={() => void exportConfig()}><Download size={14} /> Pobierz eksport JSON</button>
          </div>
          <div className="panel p-4 space-y-2">
            <h3 className="font-semibold text-sm">Import konfiguracji z walidacją</h3>
            <p className="text-xs text-base-content/55">Wklej wyeksportowany JSON lub plik z sekcją `settings`. Najpierw uruchom walidację (dry-run), która pokaże różnice przed zapisem.</p>
            <textarea className="textarea textarea-bordered textarea-sm font-mono w-full min-h-40" value={importText} onChange={event => { setImportText(event.target.value); setImportDiff(null); }} placeholder='{"settings":{"discord.moderation.warn-limit":5}}' />
            <FormField label="Powód importu"><input className="input input-bordered input-sm w-full" value={importReason} onChange={event => setImportReason(event.target.value)} placeholder="np. migracja konfiguracji" /></FormField>
            <div className="flex flex-wrap gap-2"><button type="button" className="btn btn-sm btn-outline" onClick={() => void importDryRun()}><CheckCircle2 size={14} /> Waliduj (dry-run)</button>{importDiff && <button type="button" className="btn btn-sm btn-primary" onClick={() => void importApply()} disabled={!canManage}><Upload size={14} /> Zastosuj import ({importDiff.length} zmian)</button>}</div>
            {importDiff && <DataTable tableId="config-import-diff" rows={importDiff} rowKey={(row: any) => String(row.key)} columns={[{ key: 'key', header: 'Ustawienie', render: (row: any) => <code className="app-code">{row.key}</code> }, { key: 'before', header: 'Przed', render: (row: any) => JSON.stringify(row.before) }, { key: 'after', header: 'Po', render: (row: any) => JSON.stringify(row.after) }]} emptyTitle="Brak zmian w imporcie" />}
          </div>
        </div>
      )}

      <ConfirmDialog open={showPreview} tone="primary" title="Podgląd zmian konfiguracji" confirmLabel={`Zapisz ${pendingDiff.length} zmian`} busy={saving} onConfirm={() => void saveChanges()} onCancel={() => setShowPreview(false)}>
        <div className="mt-2 max-h-72 overflow-auto space-y-1.5">
          {pendingDiff.map(item => (
            <div key={item.entry.key} className="rounded-md border border-base-300 px-2.5 py-2 text-xs">
              <div className="font-medium">{item.entry.label}</div>
              <div className="font-mono text-[10px] text-base-content/40 break-all">{item.entry.key}</div>
              <div className="mt-1 flex flex-wrap items-center gap-2"><span className="text-error line-through">{JSON.stringify(item.entry.current)}</span><span>→</span><span className="text-success font-medium">{JSON.stringify(item.value)}</span></div>
            </div>
          ))}
        </div>
        <FormField label="Powód zmiany (opcjonalny dla audytu)"><input className="input input-bordered input-sm w-full mt-2" value={reason} onChange={event => setReason(event.target.value)} /></FormField>
      </ConfirmDialog>
      <DetailDrawer open={Boolean(selectedVersion)} onClose={() => setSelectedVersion(null)} title={selectedVersion ? `Wersja v${selectedVersion.version} — ${selectedVersion.module}` : ''} subtitle={selectedVersion ? `${formatDate(selectedVersion.createdAt, 'long')} • administrator ID ${selectedVersion.actorId}` : ''}>
        {selectedVersion && <><div className="text-xs text-base-content/60">Powód: {selectedVersion.reason || '—'}</div><DataTable tableId="config-version-changes" rows={selectedVersion.changes || []} rowKey={(row: any) => String(row.key)} columns={[{ key: 'key', header: 'Klucz' }, { key: 'before', header: 'Przed', render: (row: any) => JSON.stringify(row.before) }, { key: 'after', header: 'Po', render: (row: any) => JSON.stringify(row.after) }]} emptyTitle="Brak zmian" /><JsonBlock value={selectedVersion.snapshot} maxHeight={360} /></>}
      </DetailDrawer>
      <ConfirmDialog open={Boolean(restoreVersion)} title={`Przywróć wersję v${restoreVersion?.version ?? ''}`} description="Przywrócenie utworzy nową wersję konfiguracji z wybranego snapshotu. Historia pozostanie nienaruszona, a dane transakcyjne (salda, ekwipunki, aukcje) nie zostaną zmienione." confirmLabel="Przywróć" onConfirm={() => void restore()} onCancel={() => setRestoreVersion(null)}>
        <input className="input input-bordered input-sm w-full mt-2" placeholder="Powód przywrócenia" value={restoreReason} onChange={event => setRestoreReason(event.target.value)} />
      </ConfirmDialog>
    </div>
  );
}
