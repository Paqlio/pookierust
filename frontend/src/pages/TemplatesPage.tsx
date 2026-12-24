import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Clock, MessageSquareText, RefreshCw, RotateCcw, Save } from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, formatDate } from '../lib/format';
import { DetailDrawer, ErrorState, LoadingState, Notice, PageHeader, StatCard } from '../components/ui';

export function TemplatesPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const canView = hasPermission('config.view');
  const canManage = hasPermission('config.manage');
  const base = selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/templates` : null;
  const apiState = useApi<any>(canView ? base : null, { live: true });
  const [selectedId, setSelectedId] = useState('');
  const [draft, setDraft] = useState('');
  const [reason, setReason] = useState('');
  const [preview, setPreview] = useState<any>(null);
  const [previewError, setPreviewError] = useState('');
  const [historyOpen, setHistoryOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  const items: any[] = useMemo(() => apiState.data?.items || [], [apiState.data]);
  const selected = useMemo(() => items.find(item => item.id === selectedId) || null, [items, selectedId]);
  const historyApi = useApi<any>(canView && base && selectedId && historyOpen ? `${base}/${encodeURIComponent(selectedId)}/history?limit=25` : null, { live: false });

  useEffect(() => {
    if (items.length > 0 && !items.some(item => item.id === selectedId)) {
      setSelectedId(items[0].id);
    }
  }, [items, selectedId]);

  useEffect(() => {
    setDraft(selected?.content || '');
  }, [selectedId, selected?.content]);

  useEffect(() => {
    if (!base || !selected?.id) return;
    const timer = window.setTimeout(() => {
      apiJson.post<any>(`${base}/${encodeURIComponent(selected.id)}/preview`, { content: draft })
        .then(result => { setPreview(result); setPreviewError(''); })
        .catch(error => { setPreviewError(error instanceof Error ? error.message : 'Nie udało się wyrenderować podglądu.'); });
    }, 280);
    return () => window.clearTimeout(timer);
  }, [base, selected?.id, draft]);

  if (!canView) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;

  const dirty = Boolean(selected && draft !== (selected.content || ''));
  const overriddenCount = Number(apiState.data?.overridden || 0);
  const tooLong = Boolean(selected && draft.length > Number(selected.maxLength || 0));

  const insertPlaceholder = (key: string) => {
    const token = `{${key}}`;
    const element = textareaRef.current;
    if (!element) { setDraft(value => value + token); return; }
    const start = element.selectionStart ?? draft.length;
    const end = element.selectionEnd ?? draft.length;
    const next = draft.slice(0, start) + token + draft.slice(end);
    setDraft(next);
    window.requestAnimationFrame(() => {
      element.focus();
      const caret = start + token.length;
      element.setSelectionRange(caret, caret);
    });
  };

  const save = async () => {
    if (!selected || !base) return;
    setBusy(true);
    try {
      await apiJson.patch(`${base}/${encodeURIComponent(selected.id)}`, { content: draft, reason: reason.trim() || undefined });
      pushToast(`Zapisano szablon „${selected.name}”. Zmiana działa od razu.`, 'success');
      setReason('');
      apiState.reload();
      if (historyOpen) historyApi.reload();
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać szablonu.', 'error');
    } finally { setBusy(false); }
  };

  const reset = async () => {
    if (!selected || !base) return;
    setBusy(true);
    try {
      await apiJson.post(`${base}/${encodeURIComponent(selected.id)}/reset`, { reason: reason.trim() || undefined });
      pushToast(`Przywrócono domyślną treść szablonu „${selected.name}”.`, 'success');
      apiState.reload();
      historyApi.reload();
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się zresetować szablonu.', 'error');
    } finally { setBusy(false); }
  };

  const restore = async (version: number) => {
    if (!selected || !base) return;
    setBusy(true);
    try {
      await apiJson.post(`${base}/${encodeURIComponent(selected.id)}/restore`, { version, reason: `Przywrócenie wersji v${version}` });
      pushToast(`Przywrócono wersję v${version} szablonu „${selected.name}”.`, 'success');
      apiState.reload();
      historyApi.reload();
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się przywrócić wersji.', 'error');
    } finally { setBusy(false); }
  };

  return (
    <div>
      <PageHeader
        title="Message Template Studio"
        description="Centralny rejestr szablonów wiadomości bota: treści, placeholdery z opisem, podgląd na żywo, nadpisania per serwer i historia wersji. Zmiany działają natychmiast w module, który wysyła wiadomość."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={() => { apiState.reload(); historyApi.reload(); }}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>}
      />
      <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
        <StatCard label="Szablony" value={items.length} icon={<MessageSquareText size={16} />} />
        <StatCard label="Nadpisane" value={overriddenCount} tone={overriddenCount > 0 ? 'warning' : 'default'} />
        <StatCard label="Moduły" value={new Set(items.map(item => item.module)).size} />
        <StatCard label="Wersje (wybrany)" value={selected?.versionCount ?? 0} icon={<Clock size={16} />} />
      </div>
      {!canManage && <Notice kind="info">Podgląd jest dostępny dla każdego z uprawnieniem <code className="app-code">config.view</code>. Zapis, reset i przywracanie wersji wymagają <code className="app-code">config.manage</code>.</Notice>}
      <div className="grid lg:grid-cols-[290px_1fr] gap-3 mt-3">
        <div className="panel p-3">
          <div className="text-xs font-semibold uppercase tracking-wide text-base-content/50 px-1 mb-2">Rejestr szablonów</div>
          <div className="space-y-1.5">
            {items.map(item => (
              <button
                key={item.id}
                type="button"
                onClick={() => setSelectedId(item.id)}
                className={cx('w-full text-left rounded-lg border px-2.5 py-2 transition', selectedId === item.id ? 'border-primary bg-primary/10' : 'border-base-300 hover:border-primary/40')}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium text-xs">{item.name}</span>
                  {item.overridden && <span className="badge badge-warning badge-xs">nadpisany</span>}
                </div>
                <div className="text-[11px] text-base-content/50 mt-0.5"><code className="app-code">{item.id}</code> • {item.module}</div>
              </button>
            ))}
            {items.length === 0 && <div className="text-xs text-base-content/50 p-2">Brak zarejestrowanych szablonów.</div>}
          </div>
        </div>

        <div className="panel p-4 space-y-3">
          {!selected && <div className="text-sm text-base-content/55">Wybierz szablon z rejestru.</div>}
          {selected && (
            <>
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div>
                  <h2 className="font-semibold text-base">{selected.name}</h2>
                  <p className="text-xs text-base-content/60 mt-0.5">{selected.description}</p>
                  <div className="text-[11px] text-base-content/45 mt-1"><code className="app-code">{selected.id}</code> • moduł: <b>{selected.module}</b>{selected.updatedAt ? ` • ostatnia zmiana: ${formatDate(selected.updatedAt, 'long')}` : ''}</div>
                </div>
                <div className="flex items-center gap-1.5">
                  <button type="button" className="btn btn-ghost btn-xs" onClick={() => setHistoryOpen(true)}><Clock size={12} /> Historia ({selected.versionCount ?? 0})</button>
                  {selected.overridden && <span className="badge badge-warning badge-sm">nadpisany</span>}
                </div>
              </div>

              <div>
                <div className="flex items-center justify-between mb-1">
                  <span className="text-[11px] text-base-content/60">Treść szablonu (Markdown Discord)</span>
                  <span className={cx('text-[11px] tabular-nums', tooLong ? 'text-error' : 'text-base-content/45')}>{draft.length} / {selected.maxLength}</span>
                </div>
                <textarea
                  ref={textareaRef}
                  className="textarea textarea-bordered w-full font-mono text-xs leading-relaxed min-h-44"
                  rows={10}
                  value={draft}
                  spellCheck={false}
                  onChange={event => setDraft(event.target.value)}
                />
              </div>

              <div>
                <div className="text-[11px] text-base-content/60 mb-1.5">Placeholdery (kliknij, aby wstawić w miejscu kursora)</div>
                <div className="flex flex-wrap gap-1.5">
                  {(selected.placeholders || []).map((placeholder: any) => (
                    <button
                      key={placeholder.key}
                      type="button"
                      title={placeholder.description}
                      className="btn btn-outline btn-xs font-mono"
                      onClick={() => insertPlaceholder(placeholder.key)}
                    >
                      {`{${placeholder.key}}`}
                    </button>
                  ))}
                </div>
                <div className="grid sm:grid-cols-2 gap-1.5 mt-2 text-[11px]">
                  {(selected.placeholders || []).map((placeholder: any) => (
                    <div key={placeholder.key} className="rounded border border-base-300/70 px-2 py-1.5">
                      <code className="app-code">{`{${placeholder.key}}`}</code> <span className="text-base-content/55">{placeholder.description}</span>
                    </div>
                  ))}
                </div>
              </div>

              <div className="grid md:grid-cols-2 gap-3">
                <div className="rounded-lg border border-base-300 p-3">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-base-content/50 mb-1.5">Podgląd (przykładowe dane)</div>
                  {previewError && <div className="text-xs text-error">{previewError}</div>}
                  {!previewError && preview && (
                    <>
                      <div className="text-xs whitespace-pre-wrap break-words leading-relaxed min-h-20">{preview.rendered}</div>
                      <div className="text-[10px] text-base-content/40 mt-2">{preview.sourceCharacters} znaków źródła → {preview.characters} znaków po podstawieniu</div>
                    </>
                  )}
                  {preview && preview.unknownPlaceholders?.length > 0 && <div className="text-[11px] text-warning mt-1.5">Nieznane placeholdery: {preview.unknownPlaceholders.map((key: string) => `{${key}}`).join(', ')}</div>}
                  {preview && preview.tooLong && <div className="text-[11px] text-error mt-1.5">Treść przekracza limit {selected.maxLength} znaków.</div>}
                </div>
                <div className="rounded-lg border border-base-300 p-3">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-base-content/50 mb-1.5">Domyślna treść (fallback / config.toml)</div>
                  <div className="text-xs whitespace-pre-wrap break-words text-base-content/65 leading-relaxed max-h-36 overflow-auto">{selected.defaultContent}</div>
                </div>
              </div>

              <div className="flex flex-wrap items-end gap-2 pt-1">
                <label className="grow min-w-52">
                  <span className="text-[11px] text-base-content/60 block mb-1">Powód zmiany (opcjonalny, trafia do historii i audytu)</span>
                  <input className="input input-bordered input-sm w-full" value={reason} onChange={event => setReason(event.target.value)} placeholder="np. zmiana tonu powitania" />
                </label>
                <button type="button" className="btn btn-primary btn-sm" disabled={!canManage || busy || !dirty || tooLong} onClick={() => void save()}><Save size={14} /> {busy ? 'Zapisywanie…' : 'Zapisz szablon'}</button>
                <button type="button" className="btn btn-ghost btn-sm" disabled={!canManage || busy || !selected.overridden} onClick={() => void reset()}><RotateCcw size={14} /> Przywróć domyślny</button>
              </div>
              {dirty && !tooLong && <div className="text-[11px] text-warning">Masz niezapisane zmiany. Podgląd pokazuje aktualną treść edytora.</div>}
            </>
          )}
        </div>
      </div>

      <DetailDrawer open={historyOpen} onClose={() => setHistoryOpen(false)} title={selected ? `Historia: ${selected.name}` : 'Historia wersji'} subtitle="Każdy zapis, reset i przywrócenie tworzy nową wersję szablonu.">
        <div className="space-y-2 text-xs">
          {historyApi.loading && !historyApi.data && <LoadingState label="Ładowanie historii…" />}
          {historyApi.error && <ErrorState error={historyApi.error} onRetry={historyApi.reload} />}
          {(historyApi.data?.items || []).map((entry: any) => (
            <div key={entry.version} className="rounded border border-base-300 p-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="font-semibold">v{entry.version}</span>
                <span className="text-[11px] text-base-content/50">{formatDate(entry.createdAt, 'long')} • {entry.actorId || 'system'}</span>
              </div>
              {entry.reason && <div className="text-[11px] text-base-content/60 mt-0.5">{entry.reason}</div>}
              <pre className="mt-1.5 text-[11px] whitespace-pre-wrap break-words font-mono bg-base-200/40 rounded p-2 max-h-32 overflow-auto">{entry.content}</pre>
              <button type="button" className="btn btn-ghost btn-xs mt-1.5" disabled={!canManage || busy} onClick={() => void restore(Number(entry.version))}><RotateCcw size={11} /> Przywróć tę wersję</button>
            </div>
          ))}
          {!historyApi.loading && !historyApi.error && (historyApi.data?.items || []).length === 0 && <div className="text-base-content/50">Brak historii — szablon używa domyślnej treści.</div>}
        </div>
      </DetailDrawer>
    </div>
  );
}
