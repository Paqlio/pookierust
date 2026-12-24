import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import {
  AlertTriangle, Bug, CheckCircle2, Cpu, Database, Download, HardDrive, MemoryStick, RefreshCw, RotateCw,
  Search, ServerCog, ShieldCheck, Wifi, XCircle,
} from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatBytes, formatDate, formatMs, formatNumber } from '../lib/format';
import { ChannelPicker, UserPicker } from '../components/ResourcePickers';
import {
  BarChart, ChartContainer, DataTable, EmptyState, ErrorState, FilterBar, FormField, JsonBlock, LineChart,
  LoadingState, Notice, PageHeader, SearchInput, StatCard, StatusIndicator,
} from '../components/ui';

export function ModulesPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('diagnostics.view') ? `/api/v1/guilds/${selectedGuildId}/admin-suite` : null, { live: true, refreshMs: 15000 });
  const [busy, setBusy] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState('');
  const modules: any[] = useMemo(() => apiState.data?.modules || [], [apiState.data]);
  const filtered = useMemo(() => modules.filter(module => {
    const status = String(module.status || '').toUpperCase();
    if (statusFilter && status !== statusFilter) return false;
    if (!query.trim()) return true;
    const haystack = `${module.name} ${module.category} ${module.description} ${module.lastError || ''} ${(module.configIssues || []).join(' ')}`.toLowerCase();
    return haystack.includes(query.trim().toLowerCase());
  }), [modules, query, statusFilter]);
  if (!hasPermission('diagnostics.view')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const data = apiState.data || {};
  const canManage = hasPermission('diagnostics.manage');
  const restart = async (name: string) => {
    setBusy(name);
    try {
      const response = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/admin-suite/modules/${encodeURIComponent(name)}/restart`, {});
      pushToast(response.ok ? `Moduł ${name} zrestartowany.` : `Nie udało się zrestartować ${name}.`, response.ok ? 'success' : 'error');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Błąd restartu modułu.', 'error'); }
    finally { setBusy(null); }
  };
  const toggle = async (name: string, enable: boolean) => {
    setBusy(name);
    try {
      const response = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/admin-suite/modules/${encodeURIComponent(name)}/${enable ? 'enable' : 'disable'}`, {});
      pushToast(enable ? `Moduł ${name} włączony (${String(response.state || '').toLowerCase()}).` : `Moduł ${name} wyłączony.`, 'success');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zmienić stanu modułu.', 'error'); }
    finally { setBusy(null); }
  };
  const healthy = modules.filter(module => ['HEALTHY', 'DEGRADED'].includes(String(module.status))).length;
  const attention = modules.filter(module => ['MISCONFIGURED', 'MISSING_PERMISSIONS', 'DEPENDENCY_UNAVAILABLE', 'ERROR'].includes(String(module.status))).length;
  const disabled = modules.filter(module => String(module.status) === 'DISABLED').length;
  const issueSummary = (row: any) => {
    const issues: string[] = [...(row.configIssues || []), ...(row.missingPermissions || []).map((perm: string) => `Brak uprawnień: ${perm}`)];
    const depStates = row.dependencyStates || {};
    Object.entries(depStates).forEach(([dep, state]) => {
      if (!['HEALTHY', 'DEGRADED'].includes(String(state))) issues.push(`Zależność ${dep}: ${String(state).toLowerCase()}`);
    });
    return issues;
  };
  return (
    <div>
      <PageHeader title="Modules" description="Module Health Center: statusy HEALTHY / DEGRADED / DISABLED / MISCONFIGURED / MISSING_PERMISSIONS / DEPENDENCY_UNAVAILABLE / ERROR, konfiguracja, uprawnienia Discord, zależności, restart i włączanie/wyłączanie modułów."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>} />
      <div className="grid grid-cols-2 md:grid-cols-5 gap-2.5 mb-3">
        <StatCard label="Moduły" value={modules.length} hint={`Sprawne: ${healthy}`} />
        <StatCard label="Wymagają uwagi" value={attention} tone={attention > 0 ? 'warning' : 'success'} hint="błędna konfiguracja / uprawnienia / zależności / błąd" />
        <StatCard label="Wyłączone" value={disabled} tone={disabled > 0 ? 'warning' : 'default'} />
        <StatCard label="Otwarte błędy" value={formatNumber(data.openErrors)} tone={Number(data.openErrors) > 0 ? 'warning' : 'success'} />
        <StatCard label="Status runtime" value={<StatusIndicator status={data.runtimeStatus === 'CONNECTED' ? 'healthy' : 'offline'} label={data.runtimeStatus === 'CONNECTED' ? 'Connected' : 'Offline'} />} hint={`Gateway: ${data.gatewayPing >= 0 ? `${data.gatewayPing} ms` : 'niedostępne'}`} icon={<Wifi size={16} />} />
      </div>
      <FilterBar onReset={() => { setQuery(''); setStatusFilter(''); }}>
        <div className="grow min-w-64"><span className="label-text text-[11px] mb-1 block">Szukaj modułu (nazwa, kategoria, opis, błąd)</span><SearchInput value={query} onChange={setQuery} placeholder="np. kolekcja, wrapped, panel www" /></div>
        <FormField label="Status"><select className="select select-bordered select-sm" value={statusFilter} onChange={event => setStatusFilter(event.target.value)}>
          <option value="">Wszystkie statusy</option>
          {['HEALTHY', 'DEGRADED', 'DISABLED', 'MISCONFIGURED', 'MISSING_PERMISSIONS', 'DEPENDENCY_UNAVAILABLE', 'ERROR', 'STOPPED'].map(status => <option key={status} value={status}>{status}</option>)}
        </select></FormField>
      </FilterBar>
      <div className="panel p-4">
        <DataTable tableId="modules" rows={filtered} rowKey={(row: any) => String(row.name)} exportName="modules.json" columns={[
          { key: 'name', header: 'Moduł', render: (row: any) => <div><div className="font-medium">{row.name} {row.category && <span className="badge badge-outline badge-xs ml-1">{row.category}</span>}</div><div className="text-[11px] text-base-content/50">{row.description}</div></div> },
          { key: 'status', header: 'Status', render: (row: any) => <StatusIndicator status={String(row.status || 'unknown')} /> },
          { key: 'config', header: 'Konfiguracja / uprawnienia / zależności', render: (row: any) => { const issues = issueSummary(row); return issues.length ? <ul className="text-[11px] text-warning space-y-0.5 max-w-72">{issues.slice(0, 4).map((issue: string) => <li key={issue}>• {issue}</li>)}{issues.length > 4 && <li>… +{issues.length - 4}</li>}</ul> : <span className="text-[11px] text-success">OK</span>; } },
          { key: 'dependencies', header: 'Zależności', render: (row: any) => (row.dependencies || []).length ? (row.dependencies as string[]).map(dep => { const state = row.dependencyStates?.[dep]; return <span key={dep} className={cx('badge badge-outline badge-xs mr-1 mb-0.5', state && !['HEALTHY', 'DEGRADED'].includes(String(state)) && 'badge-error')}>{dep}{state ? `: ${String(state).toLowerCase()}` : ''}</span>; }) : <span className="text-base-content/40">brak</span> },
          { key: 'startedAt', header: 'Start modułu', render: (row: any) => row.startedAt ? formatDate(row.startedAt, 'long') : '—' },
          { key: 'startupMillis', header: 'Start (ms)', align: 'right', render: (row: any) => formatNumber(row.startupMillis) },
          { key: 'errorCount', header: 'Błędy', align: 'right' },
          { key: 'lastError', header: 'Ostatni komunikat', render: (row: any) => row.lastError ? <span className={cx('text-xs break-words', ['MISCONFIGURED', 'DISABLED'].includes(String(row.status)) ? 'text-warning' : 'text-error')}>{row.lastError}</span> : '—' },
        ]} rowActions={(row: any) => (
          <div className="flex flex-wrap gap-1">
            {canManage && row.restartable && row.enabled !== false && <button type="button" className="btn btn-ghost btn-xs" disabled={busy === row.name} onClick={() => void restart(row.name)}><RotateCw size={12} className={busy === row.name ? 'animate-spin' : ''} /> Restart</button>}
            {canManage && <button type="button" className={cx('btn btn-xs', row.enabled === false ? 'btn-outline' : 'btn-ghost text-error')} disabled={busy === row.name} onClick={() => void toggle(row.name, row.enabled === false)}>{row.enabled === false ? 'Włącz' : 'Wyłącz'}</button>}
            {!canManage && <span className="text-[10px] text-base-content/40">read-only</span>}
          </div>
        )} emptyTitle="Brak modułów" emptyHint="Zmień filtry lub odśwież listę." />
      </div>
      {!canManage && <div className="mt-2 text-xs text-base-content/50">Restart i włączanie/wyłączanie modułów wymaga uprawnienia <code className="app-code">diagnostics.manage</code>. Stan wyłączenia jest zapisywany w <code className="app-code">module-config.json</code>.</div>}
    </div>
  );
}

interface MetricSample { t: number; cpu: number; ramPercent: number; ping: number; renderPending: number; memory: number; }

export function DiagnosticsPage() {
  const { selectedGuildId, hasPermission, status, liveStatus, connection, refreshStatus, preferences, updatePreferences, pushToast } = useApp();
  const healthApi = useApi<any>(selectedGuildId && hasPermission('system.view') ? `/api/v1/guilds/${selectedGuildId}/system/health` : null, { live: false });
  const taskApi = useApi<any>(selectedGuildId && hasPermission('diagnostics.view') ? `/api/v1/guilds/${selectedGuildId}/admin-suite/tasks` : null, { live: true, refreshMs: 10000 });
  const databaseApi = useApi<any>(selectedGuildId && hasPermission('diagnostics.view') ? `/api/v1/guilds/${selectedGuildId}/admin-suite/database` : null, { live: false });
  const [taskBusy, setTaskBusy] = useState<string | null>(null);
  const runTask = async (id: string, name: string) => {
    setTaskBusy(id);
    try {
      const result = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/admin-suite/tasks/${encodeURIComponent(id)}/run`, {});
      pushToast(`Uruchomiono zadanie „${result.name || name}” (${formatMs(result.durationMs)}).`, 'success');
      taskApi.reload();
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się uruchomić zadania.', 'error');
      taskApi.reload();
    } finally { setTaskBusy(null); }
  };
  const [samples, setSamples] = useState<MetricSample[]>([]);
  const [period, setPeriod] = useState<number>(Number((preferences.tablePreferences as any)?.diagnostics?.period || 60));
  const [intervalSeconds, setIntervalSeconds] = useState<number>(5);
  const [cpuWarn, setCpuWarn] = useState<number>(Number((preferences.tablePreferences as any)?.diagnostics?.cpuWarn || 75));
  const [ramWarn, setRamWarn] = useState<number>(Number((preferences.tablePreferences as any)?.diagnostics?.ramWarn || 80));
  const [pingWarn, setPingWarn] = useState<number>(Number((preferences.tablePreferences as any)?.diagnostics?.pingWarn || 300));
  const samplesRef = useRef<MetricSample[]>([]);
  const saveThresholds = () => {
    void updatePreferences({ tablePreferences: { ...(preferences.tablePreferences || {}), diagnostics: { period, cpuWarn, ramWarn, pingWarn } } });
  };
  useEffect(() => {
    refreshStatus();
    const timer = window.setInterval(refreshStatus, intervalSeconds * 1000);
    return () => window.clearInterval(timer);
  }, [intervalSeconds, refreshStatus]);
  useEffect(() => {
    if (!status) return;
    const process = status.metrics?.process || {};
    const sample: MetricSample = {
      t: Date.now(),
      cpu: Number(process.cpuPercent ?? status.cpuPercent ?? 0),
      ramPercent: Number(process.memoryPercent ?? 0),
      ping: Number(status.gatewayPing ?? -1),
      renderPending: Number(status.renderPending ?? 0),
      memory: Number(process.memoryUsed ?? status.memoryUsed ?? 0),
    };
    const next = [...samplesRef.current.filter(item => Date.now() - item.t <= period * 1000), sample].slice(-period);
    samplesRef.current = next;
    setSamples(next);
  }, [status, period]);
  if (!hasPermission('system.view')) return <ErrorState permission />;
  const metrics = status?.metrics || {};
  const process = metrics.process || {};
  const runtime = metrics.runtime || {};
  const latency = metrics.latency || {};
  const health = healthApi.data || {};
  const tasks: any[] = taskApi.data?.items || [];
  const taskSummary = taskApi.data?.summary || {};
  const database = databaseApi.data || null;
  const canManageDiagnostics = hasPermission('diagnostics.manage');
  const processCpu = Number(process.cpuPercent ?? status?.cpuPercent ?? 0);
  const processRam = Number(process.memoryUsed ?? status?.memoryUsed ?? 0);
  const processMax = Number(process.memoryTotal ?? status?.memoryMax ?? 0);
  const ping = liveStatus?.gatewayPing ?? status?.gatewayPing ?? -1;
  const memPercent = Number(process.memoryPercent ?? (processMax > 0 ? processRam / processMax * 100 : 0));
  const formatBytesSample = formatBytes;
  const warnings: string[] = [];
  if (processCpu > cpuWarn) warnings.push(`CPU procesu ${processCpu.toFixed(1)}% przekracza próg ${cpuWarn}%.`);
  if (memPercent > ramWarn) warnings.push(`Pamięć procesu ${memPercent.toFixed(1)}% przekracza próg ${ramWarn}%.`);
  if (ping > pingWarn) warnings.push(`Gateway latency ${ping} ms przekracza próg ${pingWarn} ms.`);
  return (
    <div>
      <PageHeader title="Diagnostics" description="Rzeczywiste metryki procesu bota i hosta, historii próbek, opóźnień, pamięci, bazy danych i kolejek. Wartości niedostępne są oznaczone jako „niedostępne”, nie zero."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={() => { refreshStatus(); healthApi.reload(); taskApi.reload(); }}><RefreshCw size={14} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={() => downloadFile('diagnostics.json', JSON.stringify({ generatedAt: new Date().toISOString(), status, health, samples }, null, 2))}><Download size={14} /> Raport JSON</button></>} />
      {warnings.length > 0 && <div className="space-y-1.5 mb-3">{warnings.map(warning => <Notice key={warning} kind="warning">{warning}</Notice>)}</div>}
      <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2.5 mb-3">
        <StatCard label="CPU procesu" value={`${processCpu.toFixed(1)}%`} tone={processCpu > cpuWarn ? 'warning' : 'default'} icon={<Cpu size={16} />} hint="sysinfo (proces bota)" />
        <StatCard label="RAM procesu" value={formatBytes(processRam)} hint={`${memPercent.toFixed(1)}% z ${formatBytes(processMax)}`} tone={memPercent > ramWarn ? 'warning' : 'default'} icon={<MemoryStick size={16} />} />
        <StatCard label="Uptime" value={formatMs(status?.uptimeMs)} icon={<ServerCog size={16} />} />
        <StatCard label="Gateway Latency" value={ping >= 0 ? `${ping} ms` : 'niedostępne'} tone={ping > pingWarn ? 'warning' : 'default'} icon={<Wifi size={16} />} />
        <StatCard label="API Latency" value={latency.commands?.avgMs !== undefined ? `${latency.commands.avgMs} ms` : 'brak danych'} hint={`p95: ${latency.commands?.p95Ms ?? '—'} ms`} />
        <StatCard label="Wątki runtime" value={formatNumber(runtime.workers ?? status?.threads)} hint={`Zadania aktywne: ${runtime.aliveTasks ?? '—'}`} />
        <StatCard label="Kolejka renderów" value={formatNumber(status?.renderPending)} hint={`Aktywne: ${status?.renderActive ?? 0} • max: ${metrics.renderPendingMax ?? '—'}`} />
        <StatCard label="Interakcje" value={formatNumber(metrics.commandsTotal)} hint={`Zdarzenia: ${formatNumber(metrics.eventsTotal)} • błędy: ${formatNumber(metrics.commandErrors || 0)}`} />
      </div>
      <div className="grid lg:grid-cols-2 gap-3 mb-3">
        <ChartContainer title="Historia CPU procesu" subtitle={`Próbki co ${intervalSeconds} s • okno ${period} s`} empty={samples.length < 2} actions={<select className="select select-bordered select-xs" value={intervalSeconds} onChange={event => setIntervalSeconds(Number(event.target.value))}><option value={5}>5 s</option><option value={15}>15 s</option><option value={30}>30 s</option></select>}>
          <LineChart points={samples.map(sample => ({ label: new Date(sample.t).toLocaleTimeString('pl-PL', { hour: '2-digit', minute: '2-digit', second: '2-digit' }), value: Math.round(sample.cpu * 10) / 10 }))} valueFormatter={value => `${value}%`} />
        </ChartContainer>
        <ChartContainer title="Historia RAM procesu" subtitle="Rzeczywiste próbki z procesu bota" empty={samples.length < 2}>
          <LineChart points={samples.map(sample => ({ label: new Date(sample.t).toLocaleTimeString('pl-PL', { hour: '2-digit', minute: '2-digit', second: '2-digit' }), value: Math.round(sample.memory / 1024 / 1024) }))} valueFormatter={value => `${value} MB`} />
        </ChartContainer>
      </div>
      <div className="grid lg:grid-cols-[1.2fr_0.8fr] gap-3 mb-3">
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Szczegóły metryk</h3>
          <div className="grid sm:grid-cols-2 gap-2 text-xs">
            {[
              ['Proces: CPU', `${processCpu.toFixed(1)}%`], ['Proces: RAM', `${formatBytes(processRam)} / ${formatBytes(processMax)}`],
              ['Proces: wątki', formatNumber(process.threads ?? status?.threads)],
              ['Host: procesory logiczne', formatNumber(health.processors)], ['Host: load average', health.loadAverage !== undefined ? `${health.loadAverage}` : 'niedostępne'],
              ['Runtime: workers', formatNumber(runtime.workers)], ['Runtime: global queue depth', formatNumber(runtime.queueDepth)],
              ['Runtime: workers busy', runtime.workersBusyMs !== undefined ? formatMs(runtime.workersBusyMs) : 'niedostępne'],
              ['Ostatni zapis danych', metrics.lastSaveMs !== undefined ? `${metrics.lastSaveMs} ms` : 'niedostępne'],
              ['Błędy zapisu dysku', formatNumber(metrics.diskErrors)], ['Odrzucone renderowania', formatNumber(metrics.renderRejected)],
              ['Utracone logi/workflow', `${formatNumber(metrics.logDropped)} / ${formatNumber(metrics.workflowDropped)}`],
            ].map(([label, value]) => <div key={label} className="flex items-center justify-between gap-2 border-b border-base-300/50 pb-1.5"><span className="text-base-content/55">{label}</span><span className="font-medium tabular-nums">{value}</span></div>)}
          </div>
          <div className="text-[10px] text-base-content/40 mt-2">Metryki procesu pochodzą z `sysinfo`. Metryki hosta są dostępne tylko jeśli backend je udostępnia — brak danych nie jest zastępowany zerem.</div>
        </div>
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Progi ostrzeżeń i okres historii</h3>
          <div className="grid grid-cols-2 gap-2">
            <FormField label="CPU warning (%)"><input type="number" className="input input-bordered input-sm" value={cpuWarn} onChange={event => setCpuWarn(Number(event.target.value))} /></FormField>
            <FormField label="RAM warning (%)"><input type="number" className="input input-bordered input-sm" value={ramWarn} onChange={event => setRamWarn(Number(event.target.value))} /></FormField>
            <FormField label="Ping warning (ms)"><input type="number" className="input input-bordered input-sm" value={pingWarn} onChange={event => setPingWarn(Number(event.target.value))} /></FormField>
            <FormField label="Okno historii (s)"><input type="number" min={10} max={300} className="input input-bordered input-sm" value={period} onChange={event => setPeriod(Number(event.target.value))} /></FormField>
          </div>
          <button type="button" className="btn btn-sm btn-outline mt-3" onClick={saveThresholds}>Zapisz progi</button>
        </div>
      </div>
      <div className="grid lg:grid-cols-2 gap-3">
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Stan komponentów (health)</h3>
          <div className="grid grid-cols-2 gap-2 text-xs">
            {['discordStatus', 'storageStatus', 'memoryStatus', 'schedulerStatus', 'schemaStatus', 'apiStatus'].map(key => <div key={key} className="flex items-center justify-between border border-base-300 rounded-md px-2.5 py-2"><span className="text-base-content/60">{key}</span><StatusIndicator status={String(health[key] || 'health')} /></div>)}
          </div>
          <div className="mt-2 text-xs text-base-content/55">Schema: <b>{health.schema?.currentVersion ?? status?.schemaVersion ?? '—'}</b> • Katalog danych: <code className="app-code">{health.dataFolder || '—'}</code></div>
        </div>
        <div className="panel p-4">
          <div className="flex flex-wrap items-center justify-between gap-2 mb-2">
            <h3 className="font-semibold text-sm">Scheduler zadań ({formatNumber(taskSummary.total ?? tasks.length)})</h3>
            <span className="text-[11px] text-base-content/50">Uruchomione: {formatNumber(taskSummary.running ?? 0)} • błędy: {formatNumber(taskSummary.lastError ?? 0)} • ręczne: {formatNumber(taskSummary.manual ?? 0)}</span>
          </div>
          <DataTable tableId="diagnostics-tasks" rows={tasks} rowKey={(row: any) => String(row.id)} exportName="scheduler.json" columns={[
            { key: 'name', header: 'Zadanie', render: (row: any) => <div><div className="font-medium">{row.name}</div><div className="text-[11px] text-base-content/50"><code className="app-code">{row.id}</code> • {row.module}</div></div> },
            { key: 'description', header: 'Opis' },
            { key: 'intervalSeconds', header: 'Interwał', align: 'right', render: (row: any) => row.intervalSeconds ? formatMs(Number(row.intervalSeconds) * 1000) : '—' },
            { key: 'lastStatus', header: 'Ostatni przebieg', render: (row: any) => <StatusIndicator status={row.running ? 'running' : String(row.lastStatus || 'idle')} /> },
            { key: 'lastRunAt', header: 'Ostatnio / czas', render: (row: any) => row.lastRunAt ? <div className="text-[11px]"><div>{formatDate(row.lastRunAt, 'long')}</div><div className="text-base-content/50">{row.lastDurationMs !== null && row.lastDurationMs !== undefined ? formatMs(row.lastDurationMs) : '—'} • {row.lastTrigger}</div></div> : '—' },
            { key: 'nextRunAt', header: 'Następny plan', render: (row: any) => row.intervalSeconds ? (row.running ? 'w trakcie…' : `~${formatMs(Number(row.intervalSeconds) * 1000)} po ostatnim` ) : '—' },
            { key: 'runCount', header: 'Przebiegi / błędy', align: 'right', render: (row: any) => `${formatNumber(row.runCount)} / ${formatNumber(row.errorCount)}` },
            { key: 'lastError', header: 'Ostatni błąd', render: (row: any) => row.lastError ? <span className="text-error text-xs break-words">{row.lastError}</span> : '—' },
          ]} rowActions={(row: any) => row.manual ? <button type="button" className="btn btn-ghost btn-xs" disabled={!canManageDiagnostics || taskBusy === row.id} onClick={() => void runTask(row.id, row.name)}><RefreshCw size={11} className={taskBusy === row.id ? 'animate-spin' : ''} /> Uruchom</button> : <span className="text-[10px] text-base-content/40">auto</span>} emptyTitle="Brak zadań" emptyHint="Rejestr scheduler jest pusty." />
          <div className="mt-2 text-[11px] text-base-content/50">Połączenie SSE: <StatusIndicator status={connection === 'connected' ? 'healthy' : connection === 'offline' ? 'offline' : 'degraded'} label={connection} /></div>
        </div>
      </div>
      <div className="panel p-4 mt-3">
        <div className="flex flex-wrap items-center justify-between gap-2 mb-2">
          <h3 className="font-semibold text-sm">Integralność danych (SQLite + JSON)</h3>
          <div className="flex items-center gap-2">
            {database && <StatusIndicator status={database.ok ? 'healthy' : 'unhealthy'} label={database.ok ? 'OK' : 'Problemy'} />}
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => databaseApi.reload()}><RefreshCw size={12} className={databaseApi.refreshing ? 'animate-spin' : ''} /> Sprawdź ponownie</button>
          </div>
        </div>
        {!database && <div className="text-xs text-base-content/50">Brak danych integralności.</div>}
        {database && (
          <>
            <div className="grid sm:grid-cols-2 lg:grid-cols-4 gap-2 text-xs">
              <div className="rounded border border-base-300 p-2.5"><div className="text-base-content/50 text-[11px]">PRAGMA integrity_check</div><div className="font-medium mt-0.5 break-words">{database.sqlite?.available ? (database.sqlite.integrityCheck || []).join(', ') : 'niedostępne'}</div></div>
              <div className="rounded border border-base-300 p-2.5"><div className="text-base-content/50 text-[11px]">foreign_key_check</div><div className="font-medium mt-0.5">{database.sqlite?.foreignKeyViolations ?? '—'} naruszeń</div></div>
              <div className="rounded border border-base-300 p-2.5"><div className="text-base-content/50 text-[11px]">Baza SQLite</div><div className="font-medium mt-0.5">{formatBytes(database.sqlite?.sizeBytes)} {database.sqlite?.journalMode ? `• ${database.sqlite.journalMode}` : ''}</div><div className="text-[11px] text-base-content/50">{formatNumber((database.sqlite?.tables || []).length)} tabel • WAL {formatBytes(database.sqlite?.walSizeBytes)}</div></div>
              <div className="rounded border border-base-300 p-2.5"><div className="text-base-content/50 text-[11px]">Pliki JSON</div><div className="font-medium mt-0.5">{formatNumber(database.jsonFiles?.count)} plików • {formatBytes(database.jsonFiles?.totalBytes)}</div><div className={cx('text-[11px]', (database.jsonFiles?.invalid || []).length ? 'text-error' : 'text-base-content/50')}>{(database.jsonFiles?.invalid || []).length ? `Niepoprawne: ${(database.jsonFiles?.invalid || []).join(', ')}` : 'Wszystkie poprawne'}</div></div>
            </div>
            <div className="text-[11px] text-base-content/50 mt-2">Ostatnie sprawdzenie: {database.checkedAt ? formatDate(database.checkedAt, 'long') : '—'} • Czas: {database.sqlite?.durationMs ?? 0} ms • Odzyskiwanie po starcie: {database.startupRecovery ? `wygaszone karty: ${database.startupRecovery.expiredRolls ?? 0}, czas ${database.startupRecovery.durationMs ?? 0} ms` : 'brak danych'} • Katalog: <code className="app-code">{database.jsonFiles?.dataDir || health.dataFolder || '—'}</code></div>
          </>
        )}
      </div>
    </div>
  );
}

export function DeveloperPage() {
  const { selectedGuildId, hasPermission, connection, liveStatus, status, pushToast } = useApp();
  const [tab, setTab] = useState<'logs' | 'groups' | 'errors'>('logs');
  const [level, setLevel] = useState('');
  const [module, setModule] = useState('');
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  useEffect(() => {
    const timer = window.setTimeout(() => setQuery(search), 300);
    return () => window.clearTimeout(timer);
  }, [search]);
  const q = new URLSearchParams({ limit: tab === 'groups' ? '60' : '200' });
  if (level) q.set('level', level);
  if (module) q.set('module', module);
  if (query) q.set('q', query);
  const logsApi = useApi<any>(selectedGuildId && hasPermission('system.view') && tab !== 'errors' ? `/api/v1/guilds/${selectedGuildId}/system/logs${tab === 'groups' ? '/groups' : ''}?${q.toString()}` : null, { live: true, refreshMs: 5000 });
  const errorsApi = useApi<any>(selectedGuildId && hasPermission('diagnostics.view') && tab === 'errors' ? `/api/v1/guilds/${selectedGuildId}/admin-suite/errors` : null, { live: true });
  const [selectedLog, setSelectedLog] = useState<any>(null);
  if (!hasPermission('system.view')) return <ErrorState permission />;
  const logs: any[] = logsApi.data?.items || [];
  const errors: any[] = errorsApi.data?.items || [];
  const exportReport = () => {
    const report = { generatedAt: new Date().toISOString(), guildId: selectedGuildId, connection, liveStatus, status: status ? { metrics: status.metrics, uptimeMs: status.uptimeMs, gatewayPing: status.gatewayPing } : null, logs: tab === 'errors' ? [] : logs, errors };
    downloadFile(`diagnostic-report-${Date.now()}.json`, JSON.stringify(report, null, 2));
    pushToast('Wyeksportowano raport diagnostyczny (bez sekretów).', 'success');
  };
  const resolveError = async (id: string) => {
    try { await apiJson.post(`/api/v1/guilds/${selectedGuildId}/admin-suite/errors/${encodeURIComponent(id)}`); pushToast('Błąd oznaczony jako rozwiązany.', 'success'); errorsApi.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się oznaczyć błędu.', 'error'); }
  };
  return (
    <div>
      <PageHeader title="Developer Console" description="Bezpieczne centrum diagnostyczne: logi aplikacji, grupowanie błędów, stack trace, liczniki wystąpień, monitorowanie SSE i eksport raportu. Bez terminala, SQL i sekretów."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={() => { logsApi.reload(); errorsApi.reload(); }}><RefreshCw size={14} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={exportReport}><Download size={14} /> Raport diagnostyczny</button></>} />
      <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
        <StatCard label="SSE" value={<StatusIndicator status={connection === 'connected' ? 'healthy' : connection === 'offline' ? 'offline' : 'degraded'} label={connection} />} hint={`Bot: ${liveStatus?.bot ? 'online' : 'offline'}`} />
        <StatCard label="Otwarte błędy" value={formatNumber(errors.filter(error => error.status !== 'resolved').length)} tone={errors.some(error => error.status !== 'resolved') ? 'warning' : 'success'} />
        <StatCard label="Historia błędów" value={formatNumber(errors.length)} icon={<Bug size={16} />} />
        <StatCard label="Ostatnie zdarzenie" value={liveStatus?.timestamp ? formatDate(liveStatus.timestamp) : '—'} hint={`Gateway: ${liveStatus?.gatewayPing >= 0 ? `${liveStatus.gatewayPing} ms` : 'niedostępne'}`} />
      </div>
      <div className="tabs tabs-boxed bg-base-200 p-1 mb-3 w-fit">
        <button type="button" className={cx('tab tab-sm', tab === 'logs' && 'tab-active')} onClick={() => setTab('logs')}>Logi aplikacji</button>
        <button type="button" className={cx('tab tab-sm', tab === 'groups' && 'tab-active')} onClick={() => setTab('groups')}>Grupowanie błędów</button>
        <button type="button" className={cx('tab tab-sm', tab === 'errors' && 'tab-active')} onClick={() => setTab('errors')}>Błędy modułów</button>
      </div>
      {tab !== 'errors' && (
        <FilterBar onReset={() => { setLevel(''); setModule(''); setSearch(''); }}>
          <select className="select select-bordered select-sm" value={level} onChange={event => setLevel(event.target.value)}><option value="">Każdy poziom</option><option value="ERROR">ERROR i wyżej</option><option value="WARN">WARN i wyżej</option><option value="INFO">INFO i wyżej</option><option value="DEBUG">DEBUG</option></select>
          <FormField label="Moduł / target"><input className="input input-bordered input-sm w-52" value={module} onChange={event => setModule(event.target.value)} placeholder="np. web::server" /></FormField>
          <div className="grow min-w-48"><span className="label-text text-[11px] mb-1 block">Szukaj w logach</span><SearchInput value={search} onChange={setSearch} placeholder="Treść błędu lub moduł…" /></div>
        </FilterBar>
      )}
      {tab === 'logs' && (
        <div className="panel p-4">
          {logsApi.error ? <ErrorState error={logsApi.error} onRetry={logsApi.reload} /> : logsApi.loading && !logsApi.data ? <LoadingState /> : logs.length === 0 ? <EmptyState title="Brak logów" description="Bufor logów jest pusty lub filtry nie zwracają wyników. Logi są przechwytywane w ograniczonym buforze in-memory i czyszczone po restarcie." /> : (
            <div className="space-y-1 font-mono text-[11px]">
              {logs.map((entry, index) => (
                <button key={index} type="button" className={cx('w-full text-left rounded-md px-2.5 py-1.5 flex items-start gap-2 hover:bg-base-300/60', entry.level === 'ERROR' ? 'bg-error/10 text-error' : entry.level === 'WARN' ? 'bg-warning/10 text-warning' : '')} onClick={() => setSelectedLog(selectedLog === entry ? null : entry)}>
                  <span className="shrink-0 text-base-content/40">{formatDate(entry.timestamp, 'time')}</span>
                  <span className={cx('badge badge-xs shrink-0', entry.level === 'ERROR' ? 'badge-error' : entry.level === 'WARN' ? 'badge-warning' : 'badge-ghost')}>{entry.level}</span>
                  <span className="shrink-0 text-base-content/50 max-w-48 truncate">{entry.module}</span>
                  <span className="grow break-words">{entry.message}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
      {tab === 'groups' && (
        <div className="panel p-4">
          {logsApi.error ? <ErrorState error={logsApi.error} onRetry={logsApi.reload} /> : logsApi.loading && !logsApi.data ? <LoadingState /> : logs.length === 0 ? <EmptyState title="Brak zgrupowanych logów" /> : (
            <DataTable tableId="log-groups" rows={logs} rowKey={(row: any, index: number) => `${row.module}-${index}`} onRowClick={(row: any) => setSelectedLog(row.sample)} columns={[
              { key: 'level', header: 'Poziom', render: (row: any) => <span className={cx('badge badge-xs', row.level === 'ERROR' ? 'badge-error' : row.level === 'WARN' ? 'badge-warning' : 'badge-ghost')}>{row.level}</span> },
              { key: 'module', header: 'Moduł' }, { key: 'message', header: 'Wiadomość' },
              { key: 'count', header: 'Wystąpienia', align: 'right' }, { key: 'first', header: 'Pierwsze', render: (row: any) => formatDate(row.first) }, { key: 'last', header: 'Ostatnie', render: (row: any) => formatDate(row.last) },
            ]} emptyTitle="Brak wyników" />
          )}
        </div>
      )}
      {tab === 'errors' && (
        <div className="panel p-4">
          {errorsApi.error ? <ErrorState error={errorsApi.error} onRetry={errorsApi.reload} /> : errorsApi.loading && !errorsApi.data ? <LoadingState /> : errors.length === 0 ? <EmptyState title="Brak błędów modułów" description="Moduły nie zgłosiły żadnych błędów." /> : (
            <div className="space-y-2">
              {errors.map(error => (
                <div key={error.id} className={cx('panel-subtle p-3 text-xs', error.status !== 'resolved' && 'border-error/40')}>
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-center gap-2"><span className="badge badge-error badge-xs">{error.severity || 'error'}</span><span className="badge badge-outline badge-xs">{error.module}</span><span className="font-medium">{error.message}</span></div>
                    <div className="flex items-center gap-2 text-base-content/45"><span>Wystąpienia: {error.count}</span><span>pierwsze: {formatDate(error.firstSeen)}</span><span>ostatnie: {formatDate(error.lastSeen)}</span>{error.status !== 'resolved' && <button type="button" className="btn btn-ghost btn-xs" onClick={() => void resolveError(error.id)}><CheckCircle2 size={12} /> Rozwiąż</button>}</div>
                  </div>
                  {error.stack && <details className="mt-2"><summary className="cursor-pointer text-base-content/55">Stack trace</summary><pre className="app-pre mt-1 max-h-60">{error.stack}</pre></details>}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
      {selectedLog && (
        <div className="panel p-4 mt-3">
          <div className="flex items-center justify-between gap-2 mb-2"><h3 className="font-semibold text-sm">Szczegóły logu</h3><button type="button" className="btn btn-ghost btn-xs" onClick={() => setSelectedLog(null)}>Zamknij</button></div>
          <JsonBlock value={selectedLog} maxHeight={360} />
        </div>
      )}
    </div>
  );
}

export function PermissionsPage() {
  const { selectedGuildId, hasPermission, user, guild } = useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [userId, setUserId] = useState(searchParams.get('user') || '');
  const [channelId, setChannelId] = useState(searchParams.get('channel') || '');
  const effectiveApi = useApi<any>(selectedGuildId && hasPermission('permissions.view') && userId && channelId ? `/api/v1/guilds/${selectedGuildId}/permissions/effective?userId=${encodeURIComponent(userId)}&channelId=${encodeURIComponent(channelId)}` : null, { live: false });
  useEffect(() => {
    const next = new URLSearchParams(searchParams);
    if (userId) next.set('user', userId); else next.delete('user');
    if (channelId) next.set('channel', channelId); else next.delete('channel');
    setSearchParams(next, { replace: true });
  }, [userId, channelId]);
  if (!hasPermission('permissions.view')) return <ErrorState permission />;
  const effective = effectiveApi.data;
  return (
    <div>
      <PageHeader title="Permissions" description="Efektywne uprawnienia Discord oraz uprawnienia dashboardu. Wszystkie operacje są weryfikowane po stronie backendu; ukrycie przycisku nie jest zabezpieczeniem."
        actions={<span className="badge badge-outline badge-sm">Twoja rola: {guild?.level || user?.level || '—'}</span>} />
      <div className="grid lg:grid-cols-[0.9fr_1.1fr] gap-3">
        <div className="panel p-4 space-y-3">
          <h3 className="font-semibold text-sm">Sprawdź efektywne uprawnienia</h3>
          <UserPicker label="Użytkownik" value={userId} onChange={setUserId} />
          <ChannelPicker label="Kanał" value={channelId} onChange={setChannelId} />
          {!userId || !channelId ? <Notice kind="info">Wybierz użytkownika i kanał, aby wyliczyć efektywne uprawnienia Discord na kanale.</Notice> : effectiveApi.loading ? <LoadingState label="Liczenie uprawnień…" /> : effectiveApi.error ? <ErrorState error={effectiveApi.error} onRetry={effectiveApi.reload} /> : effective && (
            <div>
              <div className="text-xs text-base-content/60 mb-2">{effective.userName} • #{effective.channelName}</div>
              <div className="flex flex-wrap gap-1.5">{(effective.permissions || []).map((permission: string) => <span key={permission} className="badge badge-primary badge-outline badge-sm">{permission}</span>)}</div>
              {(effective.permissions || []).length === 0 && <div className="text-xs text-base-content/50">Brak efektywnych uprawnień na tym kanale.</div>}
            </div>
          )}
          <div className="text-[11px] text-base-content/45">Backend: `GET /permissions/effective?userId=&channelId=`. Resource pickery korzystają z listy członków, kanałów i ról serwera — nie trzeba kopiować ID ręcznie.</div>
        </div>
        <div className="panel p-4">
          <h3 className="font-semibold text-sm mb-2">Twoje uprawnienia dashboardu</h3>
          <div className="flex flex-wrap gap-1.5">
            {(guild?.permissions || user?.permissions || []).map(permission => <span key={permission} className="badge badge-ghost badge-sm">{permission}</span>)}
          </div>
          <div className="mt-4 text-xs text-base-content/55 space-y-1.5">
            <div><b>View</b> — dostęp do podstron i danych modułów.</div>
            <div><b>Create / Edit / Delete</b> — operacje na rekordach modułów, wymagają odpowiednich uprawnień manage.</div>
            <div><b>Publish / Manage</b> — publikacja wiadomości, restart modułów, zmiana konfiguracji.</div>
            <div><b>Export / Sensitive</b> — eksport danych, operacje administracyjne wrażliwe (np. ekonomia, moderacja).</div>
          </div>
          <div className="mt-4"><Link to="/audit" className="btn btn-sm btn-outline">Zobacz Audit Logs</Link></div>
        </div>
      </div>
    </div>
  );
}
