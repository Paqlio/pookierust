import React, { useEffect, useState } from 'react';
import { Copy, Play, Plus, RefreshCw, Save, Trash2 } from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { formatDate, formatNumber } from '../lib/format';
import { ConfirmDialog, DataTable, DetailDrawer, EmptyState, ErrorState, FormField, JsonBlock, LoadingState, Notice, PageHeader } from '../components/ui';
import { inspectUser } from '../components/UserInspector';

export function WorkflowsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('workflows.view') ? `/api/v1/guilds/${selectedGuildId}/workflows` : null, { live: false });
  const execApi = useApi<any>(selectedGuildId && hasPermission('workflows.view') ? `/api/v1/guilds/${selectedGuildId}/workflows/executions` : null, { live: false });
  const [editing, setEditing] = useState<any>(null);
  const [conditions, setConditions] = useState('[]');
  const [actions, setActions] = useState('[]');
  const [deleteTarget, setDeleteTarget] = useState<any>(null);
  const [saving, setSaving] = useState(false);
  const [dirty, setDirty] = useState(false);
  if (!hasPermission('workflows.view')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const items: any[] = apiState.data?.items || [];
  const executions: any[] = execApi.data?.items || [];
  const canManage = hasPermission('workflows.manage');
  const open = (workflow?: any) => {
    const base = workflow || { id: '', name: '', enabled: true, trigger: 'message', logic: 'all', cooldownSeconds: 0, maxSteps: 10, schedule: '', scheduleTime: '', scheduleDays: '', conditions: [], actions: [] };
    setEditing({ ...base }); setConditions(JSON.stringify(base.conditions || [], null, 2)); setActions(JSON.stringify(base.actions || [], null, 2)); setDirty(false);
  };
  const update = (patch: any) => { setEditing((prev: any) => ({ ...prev, ...patch })); setDirty(true); };
  const save = async () => {
    if (!editing.name?.trim()) { pushToast('Podaj nazwę automatyzacji.', 'error'); return; }
    try {
      const payload = { ...editing, conditions: JSON.parse(conditions || '[]'), actions: JSON.parse(actions || '[]') };
      const saved = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/workflows`, payload);
      pushToast('Zapisano automatyzację.', 'success'); setEditing(saved); setDirty(false); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Błąd walidacji lub zapisu.', 'error'); }
  };
  const remove = async () => {
    if (!deleteTarget) return;
    try { await apiJson.delete(`/api/v1/guilds/${selectedGuildId}/workflows/${encodeURIComponent(deleteTarget.id)}`); pushToast('Usunięto automatyzację.', 'success'); setDeleteTarget(null); apiState.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się usunąć.', 'error'); }
  };
  const run = async (workflow: any, test = false) => {
    try {
      if (test) {
        const result = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/workflows/${encodeURIComponent(workflow.id)}/test`, { userId: '', channelId: '', content: 'Test z dashboardu' });
        pushToast(`Wynik testu: ${JSON.stringify(result).slice(0, 220)}`, 'info');
      } else {
        await apiJson.post(`/api/v1/guilds/${selectedGuildId}/workflows/${encodeURIComponent(workflow.id)}/run`, {});
        pushToast('Uruchomiono automatyzację.', 'success');
      }
      execApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się uruchomić automatyzacji.', 'error'); }
  };
  return (
    <div>
      <PageHeader title="Automations" description="Automatyzacje serwera: wyzwalacze, warunki, akcje, harmonogram, testowanie i historia wykonań. Zapis przez istniejący moduł workflows z audytem."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={() => { apiState.reload(); execApi.reload(); }}><RefreshCw size={14} /> Odśwież</button>{canManage && <button type="button" className="btn btn-sm btn-primary" onClick={() => open()}><Plus size={14} /> Nowa automatyzacja</button>}</>} />
      <div className="panel p-4 mb-3">
        <DataTable tableId="workflows" rows={items} rowKey={(row: any) => String(row.id)} onRowClick={(row: any) => canManage && open(row)} columns={[
          { key: 'name', header: 'Nazwa' }, { key: 'trigger', header: 'Wyzwalacz' }, { key: 'logic', header: 'Logika' },
          { key: 'enabled', header: 'Status', render: (row: any) => row.enabled ? <span className="badge badge-success badge-xs">aktywna</span> : <span className="badge badge-ghost badge-xs">wyłączona</span> },
          { key: 'cooldownSeconds', header: 'Cooldown', align: 'right', render: (row: any) => `${row.cooldownSeconds}s` },
          { key: 'actions', header: 'Akcje', align: 'right', render: (row: any) => formatNumber((row.actions || []).length) },
          { key: 'updatedAt', header: 'Aktualizacja', render: (row: any) => formatDate(row.updatedAt) },
        ]} rowActions={(row: any) => <div className="flex gap-0.5"><button type="button" className="btn btn-ghost btn-xs" title="Uruchom" onClick={() => void run(row)}><Play size={12} /></button><button type="button" className="btn btn-ghost btn-xs" title="Testuj" onClick={() => void run(row, true)}>Test</button>{canManage && <button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => setDeleteTarget(row)}><Trash2 size={12} /></button>}</div>} emptyTitle="Brak automatyzacji" emptyHint="Utwórz automatyzację reagującą na zdarzenia serwera." />
      </div>
      <div className="grid lg:grid-cols-2 gap-3">
        <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Historia wykonań</h3>
          <DataTable tableId="workflow-executions" rows={executions} rowKey={(row: any) => String(row.id || row.createdAt)} onRowClick={(row: any) => row.actorId && inspectUser(String(row.actorId))} columns={[
            { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) }, { key: 'workflowId', header: 'Workflow' },
            { key: 'status', header: 'Status', render: (row: any) => <span className={`badge badge-xs ${row.status === 'success' ? 'badge-success' : row.status === 'error' || row.status === 'failed' ? 'badge-error' : 'badge-ghost'}`}>{row.status}</span> },
            { key: 'actorId', header: 'Aktor' }, { key: 'detail', header: 'Szczegóły' },
          ]} emptyTitle="Brak wykonań" />
        </div>
        <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Konfiguracja wybranej automatyzacji</h3>
          {!editing ? <EmptyState title="Wybierz automatyzację" description="Kliknij wiersz w tabeli, aby edytować lub utworzyć nową." /> : (
            <div className="space-y-3">
              <div className="grid sm:grid-cols-2 gap-3">
                <FormField label="Nazwa" required><input className="input input-bordered input-sm" value={editing.name} disabled={!canManage} onChange={event => update({ name: event.target.value })} /></FormField>
                <FormField label="Wyzwalacz" description="np. message, member_join, reaction_add, scheduled"><input className="input input-bordered input-sm" value={editing.trigger} disabled={!canManage} onChange={event => update({ trigger: event.target.value })} /></FormField>
                <FormField label="Logika warunków"><select className="select select-bordered select-sm" value={editing.logic} disabled={!canManage} onChange={event => update({ logic: event.target.value })}><option value="all">Wszystkie (ALL)</option><option value="any">Którykolwiek (ANY)</option></select></FormField>
                <FormField label="Włączona"><select className="select select-bordered select-sm" value={String(editing.enabled)} disabled={!canManage} onChange={event => update({ enabled: event.target.value === 'true' })}><option value="true">Tak</option><option value="false">Nie</option></select></FormField>
                <FormField label="Cooldown (s)"><input type="number" className="input input-bordered input-sm" value={editing.cooldownSeconds} disabled={!canManage} onChange={event => update({ cooldownSeconds: Number(event.target.value) })} /></FormField>
                <FormField label="Maks. kroki"><input type="number" className="input input-bordered input-sm" value={editing.maxSteps} disabled={!canManage} onChange={event => update({ maxSteps: Number(event.target.value) })} /></FormField>
                <FormField label="Harmonogram"><input className="input input-bordered input-sm" placeholder="np. daily / weekly" value={editing.schedule || ''} disabled={!canManage} onChange={event => update({ schedule: event.target.value })} /></FormField>
                <FormField label="Godzina harmonogramu"><input className="input input-bordered input-sm" placeholder="HH:MM" value={editing.scheduleTime || ''} disabled={!canManage} onChange={event => update({ scheduleTime: event.target.value })} /></FormField>
              </div>
              <div className="grid sm:grid-cols-2 gap-3">
                <FormField label="Warunki (JSON)" description="Lista warunków zgodna z Workflow.conditions"><textarea className="textarea textarea-bordered textarea-sm font-mono min-h-32" value={conditions} disabled={!canManage} onChange={event => { setConditions(event.target.value); setDirty(true); }} /></FormField>
                <FormField label="Akcje (JSON)" description="Lista akcji zgodna z Workflow.actions"><textarea className="textarea textarea-bordered textarea-sm font-mono min-h-32" value={actions} disabled={!canManage} onChange={event => { setActions(event.target.value); setDirty(true); }} /></FormField>
              </div>
              <div className="flex flex-wrap gap-2">{canManage && <button type="button" className="btn btn-sm btn-primary" onClick={() => void save()}><Save size={14} /> Zapisz</button>}{dirty && <span className="badge badge-warning badge-sm">Niezapisane zmiany</span>}<button type="button" className="btn btn-sm btn-ghost" onClick={() => setEditing(null)}>Zamknij</button><details className="w-full text-xs"><summary className="cursor-pointer">Podgląd modelu JSON</summary><div className="mt-2"><JsonBlock value={editing} maxHeight={220} /></div></details></div>
            </div>
          )}
        </div>
      </div>
      <ConfirmDialog open={Boolean(deleteTarget)} title="Usuń automatyzację" confirmLabel="Usuń" onConfirm={() => void remove()} onCancel={() => setDeleteTarget(null)} />
    </div>
  );
}

export function CustomCommandsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/custom-commands` : null, { live: false });
  const [editing, setEditing] = useState<any>(null);
  const [deleteTarget, setDeleteTarget] = useState<any>(null);
  const [argumentsText, setArgumentsText] = useState('[]');
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const items: any[] = apiState.data?.items || [];
  const open = (command?: any) => {
    const base = command || { id: '', name: '', description: '', response: '', ephemeral: false, enabled: true, useComponents: false, requiredRole: '', allowedChannel: '', cooldownSeconds: 0, arguments: [] };
    setEditing({ ...base }); setArgumentsText(JSON.stringify(base.arguments || [], null, 2));
  };
  const update = (patch: any) => setEditing((prev: any) => ({ ...prev, ...patch }));
  const save = async () => {
    if (!editing.name?.trim() || !editing.response?.trim()) { pushToast('Podaj nazwę i odpowiedź komendy.', 'error'); return; }
    try {
      const payload = { ...editing, arguments: JSON.parse(argumentsText || '[]') };
      const saved = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/custom-commands`, payload);
      pushToast('Zapisano komendę własną.', 'success'); setEditing(saved); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Błąd walidacji lub zapisu.', 'error'); }
  };
  const remove = async () => {
    if (!deleteTarget) return;
    try { await apiJson.delete(`/api/v1/guilds/${selectedGuildId}/custom-commands/${encodeURIComponent(deleteTarget.id)}`); pushToast('Usunięto komendę.', 'success'); setDeleteTarget(null); apiState.reload(); }
    catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się usunąć.', 'error'); }
  };
  const duplicate = (command: any) => { const copy = { ...command, id: '', name: `${command.name}_copy`, enabled: false }; open(copy); };
  return (
    <div>
      <PageHeader title="Custom Commands" description="Własne komendy slash z odpowiedzią, argumentami, uprawnieniami roli/kanału, cooldownem i podglądem Components V2."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} /> Odśwież</button><button type="button" className="btn btn-sm btn-primary" onClick={() => open()}><Plus size={14} /> Nowa komenda</button></>} />
      <div className="grid lg:grid-cols-[1fr_1fr] gap-3">
        <div className="panel p-4">
          <DataTable tableId="custom-commands" rows={items} rowKey={(row: any) => String(row.id)} onRowClick={open} columns={[
            { key: 'name', header: 'Komenda', render: (row: any) => `/${row.name}` }, { key: 'description', header: 'Opis' },
            { key: 'enabled', header: 'Status', render: (row: any) => row.enabled ? <span className="badge badge-success badge-xs">aktywna</span> : <span className="badge badge-ghost badge-xs">wyłączona</span> },
            { key: 'cooldownSeconds', header: 'Cooldown', align: 'right', render: (row: any) => `${row.cooldownSeconds || 0}s` },
            { key: 'updatedAt', header: 'Aktualizacja', render: (row: any) => formatDate(row.updatedAt) },
          ]} rowActions={(row: any) => <div className="flex gap-0.5"><button type="button" className="btn btn-ghost btn-xs" title="Duplikuj" onClick={() => duplicate(row)}><Copy size={12} /></button><button type="button" className="btn btn-ghost btn-xs text-error" onClick={() => setDeleteTarget(row)}><Trash2 size={12} /></button></div>} emptyTitle="Brak własnych komend" emptyHint="Utwórz komendę, aby odpowiedzieć automatycznie na wywołanie slash." />
        </div>
        <div className="panel p-4">
          {!editing ? <EmptyState title="Wybierz komendę" description="Kliknij wiersz tabeli lub utwórz nową komendę." /> : (
            <div className="space-y-3">
              <div className="grid sm:grid-cols-2 gap-3">
                <FormField label="Nazwa komendy" required><input className="input input-bordered input-sm" placeholder="np. regulamin" value={editing.name} onChange={event => update({ name: event.target.value })} /></FormField>
                <FormField label="Opis"><input className="input input-bordered input-sm" value={editing.description || ''} onChange={event => update({ description: event.target.value })} /></FormField>
                <FormField label="Wymagana rola (ID)"><input className="input input-bordered input-sm" value={editing.requiredRole || ''} onChange={event => update({ requiredRole: event.target.value })} /></FormField>
                <FormField label="Dozwolony kanał (ID)"><input className="input input-bordered input-sm" value={editing.allowedChannel || ''} onChange={event => update({ allowedChannel: event.target.value })} /></FormField>
                <FormField label="Cooldown (s)"><input type="number" min={0} className="input input-bordered input-sm" value={editing.cooldownSeconds || 0} onChange={event => update({ cooldownSeconds: Number(event.target.value) })} /></FormField>
                <div className="flex flex-wrap gap-3 pt-5 text-xs">
                  <label className="flex items-center gap-1.5 cursor-pointer"><input type="checkbox" className="toggle toggle-xs toggle-primary" checked={!!editing.enabled} onChange={event => update({ enabled: event.target.checked })} /> aktywna</label>
                  <label className="flex items-center gap-1.5 cursor-pointer"><input type="checkbox" className="toggle toggle-xs toggle-primary" checked={!!editing.ephemeral} onChange={event => update({ ephemeral: event.target.checked })} /> ephemeral</label>
                  <label className="flex items-center gap-1.5 cursor-pointer"><input type="checkbox" className="toggle toggle-xs toggle-primary" checked={!!editing.useComponents} onChange={event => update({ useComponents: event.target.checked })} /> Components V2</label>
                </div>
              </div>
              <FormField label="Odpowiedź" required><textarea className="textarea textarea-bordered textarea-sm font-mono min-h-28" value={editing.response || ''} onChange={event => update({ response: event.target.value })} /></FormField>
              <FormField label="Argumenty (JSON)" description="Lista argumentów CustomCommandArgument; backend waliduje strukturę."><textarea className="textarea textarea-bordered textarea-sm font-mono min-h-24" value={argumentsText} onChange={event => setArgumentsText(event.target.value)} /></FormField>
              <div className="flex flex-wrap gap-2">
                <button type="button" className="btn btn-sm btn-primary" onClick={() => void save()}><Save size={14} /> Zapisz komendę</button>
                <button type="button" className="btn btn-sm btn-ghost" onClick={() => setEditing(null)}>Zamknij</button>
              </div>
            </div>
          )}
        </div>
      </div>
      <ConfirmDialog open={Boolean(deleteTarget)} title="Usuń komendę własną" confirmLabel="Usuń" onConfirm={() => void remove()} onCancel={() => setDeleteTarget(null)} />
    </div>
  );
}
