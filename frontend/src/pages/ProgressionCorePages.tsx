import React, { useEffect, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Copy, Download, Pencil, Plus, RefreshCw, Save, Sparkles, Trash2, Upload, X } from 'lucide-react';
import { apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, downloadFile, formatDate, formatNumber } from '../lib/format';
import { inspectUser } from '../components/UserInspector';
import { DiscordComponentPreview, itemPreviewMessage } from '../components/ComponentPreview';
import {
  BarChart, ChartContainer, ConfirmDialog, DataTable, EmptyState, ErrorState, FilterBar, FormField,
  JsonBlock, LoadingState, Notice, PageHeader, SearchInput, SettingsSection, StatCard,
} from '../components/ui';

const KNOWN_EFFECTS: Array<[string, string]> = [
  ['GRANT_XP_BOOST', 'Bonus XP'], ['GRANT_MONEY_BOOST', 'Bonus monet'], ['GRANT_EXTRA_ROLLS', 'Dodatkowe losowania'],
  ['GRANT_QUEST_REROLL', 'Wymiana zadania'], ['GRANT_AUCTION_SLOT', 'Dodatkowy slot aukcji'], ['EQUIP_PROFILE_FRAME', 'Ramka profilu'],
  ['EQUIP_PROFILE_BACKGROUND', 'Tło profilu'], ['GRANT_CURRENCY', 'Monety'], ['GRANT_XP', 'XP'], ['GRANT_ITEM', 'Przedmiot'],
];

const ITEM_TYPES = ['consumable', 'cosmetic', 'booster', 'material', 'ticket', 'equipment', 'collectible', 'character', 'custom'];
const RARITIES = ['common', 'uncommon', 'rare', 'epic', 'legendary', 'mythic', 'limited'];

function emptyItem(): any {
  return { id: '', name: '', description: '', category: 'general', item_type: 'custom', rarity: 'common', image: '', emoji: '📦', max_stack: 1, base_price: 0, sellable: true, tradeable: true, auctionable: true, usable: false, equippable: false, removable: true, expires_seconds: 0, requirements: {}, effects: [], metadata: {}, active: false, version: 1 };
}

function definitionToItem(def: any): any {
  return {
    ...emptyItem(), ...def,
    item_type: def.itemType || def.item_type || 'custom',
    max_stack: def.maxStack ?? def.max_stack ?? 1,
    base_price: def.basePrice ?? def.base_price ?? 0,
    expires_seconds: def.expiresSeconds ?? def.expires_seconds ?? 0,
    effects: Array.isArray(def.effects) ? def.effects.map((effect: any) => ({ ...effect })) : [],
    requirements: def.requirements || {}, metadata: def.metadata || {},
  };
}

function itemToPayload(item: any): any {
  return {
    id: item.id, name: item.name, description: item.description || '', category: item.category || 'general',
    item_type: item.item_type, rarity: item.rarity, image: item.image || '', emoji: item.emoji || '📦',
    max_stack: Number(item.max_stack || 1), base_price: Number(item.base_price || 0), sellable: !!item.sellable,
    tradeable: !!item.tradeable, auctionable: !!item.auctionable, usable: !!item.usable, equippable: !!item.equippable,
    removable: !!item.removable, expires_seconds: Number(item.expires_seconds || 0), requirements: item.requirements || {},
    effects: (item.effects || []).map((effect: any) => ({
      type: effect.type, value: Number(effect.value || 0), duration: Number(effect.duration || 0),
      ...(effect.type === 'GRANT_ITEM' ? { item: effect.item || '', quantity: Number(effect.quantity || 1) } : {}),
    })),
    metadata: item.metadata || {}, active: !!item.active, version: item.version || 1,
  };
}

export function ProgressionInventoryPage() {
  const { selectedGuildId, hasPermission } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: true });
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const inv = apiState.data?.inventory || {};
  const stats = inv.stats || {};
  const analytics = inv.analytics || {};
  return (
    <div>
      <PageHeader title="Inventory" description="Ekwipunki użytkowników, rezerwacje, aktywne efekty i historia operacji z Universal Inventory."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button><Link to="/progression/items" className="btn btn-sm btn-outline">Item Editor</Link><Link to="/progression/effects" className="btn btn-sm btn-outline">Aktywne efekty</Link></>} />
      <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 mb-3">
        <StatCard label="Definicje przedmiotów" value={formatNumber(stats.definitions)} />
        <StatCard label="Przedmioty w obiegu" value={formatNumber(stats.itemsInCirculation)} />
        <StatCard label="Zarezerwowane" value={formatNumber(stats.reserved)} />
        <StatCard label="Aktywne efekty" value={formatNumber(stats.activeEffects)} />
      </div>
      <div className="grid lg:grid-cols-2 gap-3 mb-3">
        <ChartContainer title="Rozkład rzadkości" subtitle="Rzeczywista liczba egzemplarzy w ekwipunkach" empty={!(analytics.rarityDistribution || []).length}>
          <BarChart data={(analytics.rarityDistribution || []).map((item: any) => ({ label: item.rarity, value: Number(item.quantity || 0) }))} />
        </ChartContainer>
        <div className="panel p-4"><h3 className="font-semibold text-sm mb-2">Najczęściej używane przedmioty</h3><DataTable tableId="inventory-most-used" rows={analytics.mostUsed || []} rowKey={(row: any) => String(row.definitionId)} columns={[{ key: 'name', header: 'Przedmiot' }, { key: 'uses', header: 'Użycia', align: 'right' }, { key: 'quantity', header: 'Ilość', align: 'right' }, { key: 'definitionId', header: 'ID', render: (row: any) => <Link className="link link-hover" to={`/progression/items?item=${encodeURIComponent(row.definitionId)}`}>{row.definitionId}</Link> }]} emptyTitle="Brak użyć przedmiotów" /></div>
      </div>
      <div className="panel p-4 mb-3">
        <div className="flex items-center justify-between gap-2 mb-2"><h3 className="font-semibold text-sm">Ekwipunki użytkowników</h3><Link to="/progression/users" className="btn btn-xs btn-ghost">Administracja ekwipunkiem</Link></div>
        <DataTable tableId="inventory-entries" rows={inv.inventories || []} rowKey={(row: any) => `${row.userId}-${row.definitionId}`} onRowClick={(row: any) => inspectUser(row.userId)} columns={[
          { key: 'userId', header: 'Użytkownik', render: (row: any) => `ID ${row.userId}` },
          { key: 'name', header: 'Przedmiot', render: (row: any) => <Link to={`/progression/items?item=${encodeURIComponent(row.definitionId)}`} className="link link-hover" onClick={event => event.stopPropagation()}>{row.name}</Link> },
          { key: 'rarity', header: 'Rzadkość' }, { key: 'quantity', header: 'Ilość', align: 'right' }, { key: 'reserved', header: 'Zarezerwowane', align: 'right' },
        ]} emptyTitle="Brak przedmiotów w ekwipunkach" emptyHint="Przedmioty pojawią się po nagrodach, zakupach lub przyznaniu administracyjnym." />
      </div>
      <div className="panel p-4">
        <h3 className="font-semibold text-sm mb-2">Historia przyznawania i usuwania</h3>
        <DataTable tableId="inventory-transactions" rows={inv.transactions || []} rowKey={(row: any) => `${row.createdAt}-${row.userId}-${row.definitionId}-${row.amount}`} onRowClick={(row: any) => inspectUser(row.userId)} columns={[
          { key: 'createdAt', header: 'Czas', render: (row: any) => formatDate(row.createdAt) }, { key: 'userId', header: 'Użytkownik' },
          { key: 'name', header: 'Przedmiot' }, { key: 'amount', header: 'Zmiana', align: 'right' }, { key: 'kind', header: 'Typ' }, { key: 'module', header: 'Moduł' }, { key: 'reason', header: 'Powód' },
        ]} emptyTitle="Brak historii operacji" />
      </div>
    </div>
  );
}

export function ProgressionItemsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [search, setSearch] = useState('');
  const [typeFilter, setTypeFilter] = useState('');
  const [rarityFilter, setRarityFilter] = useState('');
  const [statusFilter, setStatusFilter] = useState('');
  const [sort, setSort] = useState('rarity');
  const [page, setPage] = useState(0);
  const [pageSize] = useState(15);
  const [item, setItem] = useState<any>(emptyItem());
  const [showPreview, setShowPreview] = useState(true);
  const [saving, setSaving] = useState(false);
  const [grant, setGrant] = useState({ userId: '', quantity: 1, reason: '' });
  const [duplicateOpen, setDuplicateOpen] = useState(false);
  const [duplicateId, setDuplicateId] = useState('');
  const [archiveConfirm, setArchiveConfirm] = useState(false);

  const q = new URLSearchParams({ page: String(page), pageSize: String(pageSize), search, type: typeFilter, rarity: rarityFilter, status: statusFilter, sort });
  const listApi = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression/inventory?${q.toString()}` : null, { live: true });
  const items: any[] = listApi.data?.items || [];
  const total = Number(listApi.data?.total || 0);

  useEffect(() => {
    const focus = searchParams.get('item');
    if (focus && items.length > 0) {
      const found = items.find(entry => entry.id === focus);
      if (found) setItem(definitionToItem(found));
    }
  }, [searchParams, items]);

  if (!hasPermission('commands.manage')) return <ErrorState permission />;

  const selectItem = (row: any) => {
    setItem(definitionToItem(row));
    const next = new URLSearchParams(searchParams); next.set('item', row.id); setSearchParams(next, { replace: true });
  };
  const updateItem = (patch: any) => setItem((prev: any) => ({ ...prev, ...patch }));
  const updateEffect = (index: number, patch: any) => setItem((prev: any) => ({ ...prev, effects: prev.effects.map((effect: any, idx: number) => idx === index ? { ...effect, ...patch } : effect) }));
  const addEffect = () => setItem((prev: any) => ({ ...prev, effects: [...prev.effects, { type: 'GRANT_XP_BOOST', value: 0.5, duration: 3600 }] }));
  const moveEffect = (index: number, dir: number) => setItem((prev: any) => { const effects = [...prev.effects]; const target = index + dir; if (target < 0 || target >= effects.length) return prev; [effects[index], effects[target]] = [effects[target], effects[index]]; return { ...prev, effects }; });
  const saveItem = async (activeOverride?: boolean) => {
    if (!item.id.trim() || !item.name.trim()) { pushToast('Podaj ID i nazwę przedmiotu.', 'error'); return; }
    setSaving(true);
    try {
      const payload = itemToPayload({ ...item, active: activeOverride !== undefined ? activeOverride : item.active });
      const response = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/progression/items`, payload);
      setItem(definitionToItem(response.item));
      pushToast(`Zapisano ${response.item.id} (wersja ${response.item.version}).`, 'success');
      listApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać przedmiotu.', 'error'); }
    finally { setSaving(false); }
  };
  const duplicate = async () => {
    if (!duplicateId.trim()) return;
    try {
      const response = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/progression/items/${encodeURIComponent(item.id)}/duplicate`, { newId: duplicateId.trim() });
      setItem(definitionToItem(response.item)); setDuplicateOpen(false); setDuplicateId(''); pushToast(`Utworzono kopię ${response.item.id}.`, 'success'); listApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zduplikować.', 'error'); }
  };
  const archive = async () => {
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/items/${encodeURIComponent(item.id)}/archive`, {});
      setItem({ ...item, active: false }); setArchiveConfirm(false); pushToast('Przedmiot zarchiwizowany. Istniejące egzemplarze pozostały w ekwipunkach.', 'success'); listApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zarchiwizować.', 'error'); }
  };
  const grantItem = async () => {
    if (!grant.userId.trim() || !grant.reason.trim() || grant.quantity <= 0) { pushToast('Podaj użytkownika, ilość i powód.', 'error'); return; }
    try {
      const response = await apiJson.post<any>(`/api/v1/guilds/${selectedGuildId}/progression/inventory/grant`, { userId: grant.userId.trim(), itemId: item.id, quantity: grant.quantity, reason: grant.reason.trim() });
      pushToast(response.message || 'Przyznano przedmiot.', 'success'); listApi.reload(); setGrant({ ...grant, reason: '' });
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się przyznać przedmiotu.', 'error'); }
  };
  const preview = itemPreviewMessage(item);

  return (
    <div>
      <PageHeader title="Item Editor" description="Kreator definicji przedmiotów z wersjonowaniem, efektami, podglądem Components V2 i operacjami szkic/publikuj/duplikuj/archiwizuj/przyznaj."
        actions={<><button type="button" className="btn btn-sm btn-outline" onClick={() => { setItem(emptyItem()); }}><Plus size={14} /> Nowy przedmiot</button><button type="button" className="btn btn-sm btn-ghost" onClick={listApi.reload}><RefreshCw size={14} className={listApi.refreshing ? 'animate-spin' : ''} /> Odśwież</button></>} />
      <div className="grid xl:grid-cols-[minmax(0,1.15fr)_minmax(0,0.85fr)] gap-3">
        <div className="space-y-3">
          <div className="panel p-4">
            <FilterBar onReset={() => { setSearch(''); setTypeFilter(''); setRarityFilter(''); setStatusFilter(''); setSort('rarity'); setPage(0); }}>
              <div className="grow min-w-48"><SearchInput value={search} onChange={value => { setSearch(value); setPage(0); }} placeholder="Nazwa lub ID przedmiotu…" /></div>
              <select className="select select-bordered select-sm" value={typeFilter} onChange={event => setTypeFilter(event.target.value)}><option value="">Wszystkie typy</option>{ITEM_TYPES.map(type => <option key={type} value={type}>{type}</option>)}</select>
              <select className="select select-bordered select-sm" value={rarityFilter} onChange={event => setRarityFilter(event.target.value)}><option value="">Wszystkie rzadkości</option>{RARITIES.map(rarity => <option key={rarity} value={rarity}>{rarity}</option>)}</select>
              <select className="select select-bordered select-sm" value={statusFilter} onChange={event => setStatusFilter(event.target.value)}><option value="">Wszystkie statusy</option><option value="active">Aktywne</option><option value="archived">Archiwalne</option></select>
              <select className="select select-bordered select-sm" value={sort} onChange={event => setSort(event.target.value)}><option value="rarity">Rzadkość</option><option value="name">Nazwa</option><option value="price">Cena</option><option value="type">Typ</option></select>
            </FilterBar>
            {listApi.error ? <ErrorState error={listApi.error} onRetry={listApi.reload} /> : (
              <DataTable tableId="item-definitions" rows={items} rowKey={(row: any) => row.id} loading={listApi.loading} refreshing={listApi.refreshing} total={total} page={page + 1} pageSize={pageSize} onPageChange={next => setPage(next - 1)} onRowClick={selectItem} columns={[
                { key: 'emoji', header: 'Grafika', width: 60, render: (row: any) => <span className="text-lg">{row.emoji || '📦'}</span> },
                { key: 'name', header: 'Nazwa', sortable: true }, { key: 'id', header: 'ID', render: (row: any) => <code className="app-code">{row.id}</code> },
                { key: 'itemType', header: 'Typ' }, { key: 'rarity', header: 'Rzadkość' },
                { key: 'basePrice', header: 'Cena', align: 'right', sortable: true, render: (row: any) => formatNumber(row.basePrice) },
                { key: 'version', header: 'Wersja', align: 'right', render: (row: any) => `v${row.version}` },
                { key: 'active', header: 'Status', render: (row: any) => row.active ? <span className="badge badge-success badge-xs">aktywny</span> : <span className="badge badge-ghost badge-xs">szkic</span> },
              ]} emptyTitle="Brak definicji przedmiotów" emptyHint="Utwórz pierwszy przedmiot przyciskiem „Nowy przedmiot”." />
            )}
          </div>
          <SettingsSection title={`Edycja: ${item.name || 'nowy przedmiot'}`} description={`Wersja ${item.version || 1}. Zmiany efektów tworzą nową wersję definicji; istniejące egzemplarze zachowują wcześniej nadane efekty.`}>
            <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
              <FormField label="ID" description="Małe litery, cyfry, _ i -; niezmienne po utworzeniu."><input className="input input-bordered input-sm" value={item.id} readOnly={Boolean(item.id && item.id === searchParams.get('item'))} onChange={event => updateItem({ id: event.target.value })} /></FormField>
              <FormField label="Nazwa"><input className="input input-bordered input-sm" value={item.name} onChange={event => updateItem({ name: event.target.value })} /></FormField>
              <FormField label="Kategoria"><input className="input input-bordered input-sm" value={item.category} onChange={event => updateItem({ category: event.target.value })} /></FormField>
              <FormField label="Typ"><select className="select select-bordered select-sm" value={item.item_type} onChange={event => updateItem({ item_type: event.target.value })}>{ITEM_TYPES.map(type => <option key={type} value={type}>{type}</option>)}</select></FormField>
              <FormField label="Rzadkość"><select className="select select-bordered select-sm" value={item.rarity} onChange={event => updateItem({ rarity: event.target.value })}>{RARITIES.map(rarity => <option key={rarity} value={rarity}>{rarity}</option>)}</select></FormField>
              <FormField label="Emoji"><input className="input input-bordered input-sm" value={item.emoji} onChange={event => updateItem({ emoji: event.target.value })} /></FormField>
              <FormField label="Grafika (URL)" className="sm:col-span-2"><input className="input input-bordered input-sm" value={item.image} onChange={event => updateItem({ image: event.target.value })} /></FormField>
              <FormField label="Maksymalny stack"><input type="number" min={1} className="input input-bordered input-sm" value={item.max_stack} onChange={event => updateItem({ max_stack: Number(event.target.value) })} /></FormField>
              <FormField label="Cena bazowa"><input type="number" min={0} className="input input-bordered input-sm" value={item.base_price} onChange={event => updateItem({ base_price: Number(event.target.value) })} /></FormField>
              <FormField label="Czas ważności (s, 0 = brak)"><input type="number" min={0} className="input input-bordered input-sm" value={item.expires_seconds} onChange={event => updateItem({ expires_seconds: Number(event.target.value) })} /></FormField>
              <FormField label="Opis" className="sm:col-span-2 lg:col-span-3"><textarea className="textarea textarea-bordered textarea-sm min-h-20" value={item.description} onChange={event => updateItem({ description: event.target.value })} /></FormField>
            </div>
            <div className="flex flex-wrap gap-3 mt-3 text-xs">
              {[['sellable', 'Sprzedawalny'], ['tradeable', 'Przekazywalny'], ['auctionable', 'Na aukcję'], ['usable', 'Używalny'], ['equippable', 'Wyposażalny'], ['removable', 'Usuwalny'], ['active', 'Aktywny / opublikowany']].map(([key, label]) => (
                <label key={key} className="flex items-center gap-1.5 cursor-pointer"><input type="checkbox" className="checkbox checkbox-xs" checked={Boolean((item as any)[key])} onChange={event => updateItem({ [key]: event.target.checked })} /> {label}</label>
              ))}
            </div>
            <div className="mt-4">
              <div className="flex items-center justify-between gap-2 mb-2"><div className="text-xs font-semibold">Efekty</div><button type="button" className="btn btn-xs btn-outline" onClick={addEffect}><Plus size={12} /> Dodaj efekt</button></div>
              {item.effects.length === 0 && <Notice kind="info">Brak efektów — przedmiot będzie działał wyłącznie jako materiał/kolekcjonerski.</Notice>}
              <div className="space-y-2">
                {item.effects.map((effect: any, index: number) => (
                  <div key={index} className="grid sm:grid-cols-[1.3fr_0.6fr_0.6fr_1fr_auto] gap-1.5 items-center">
                    <select className="select select-bordered select-xs" value={effect.type} onChange={event => updateEffect(index, { type: event.target.value })}>{KNOWN_EFFECTS.map(([id, label]) => <option key={id} value={id}>{label} ({id})</option>)}</select>
                    <input type="number" step="any" className="input input-bordered input-xs" placeholder="Wartość" value={effect.value ?? 0} onChange={event => updateEffect(index, { value: Number(event.target.value) })} />
                    <input type="number" className="input input-bordered input-xs" placeholder="Czas (s)" value={effect.duration ?? 0} onChange={event => updateEffect(index, { duration: Number(event.target.value) })} />
                    {effect.type === 'GRANT_ITEM' ? <div className="flex gap-1"><input className="input input-bordered input-xs" placeholder="ID przedmiotu" value={effect.item || ''} onChange={event => updateEffect(index, { item: event.target.value })} /><input type="number" className="input input-bordered input-xs w-16" value={effect.quantity || 1} onChange={event => updateEffect(index, { quantity: Number(event.target.value) })} /></div> : <span className="text-[10px] text-base-content/45">Wartość i czas</span>}
                    <div className="flex gap-0.5"><button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => moveEffect(index, -1)} aria-label="W górę">↑</button><button type="button" className="btn btn-ghost btn-xs btn-square" onClick={() => moveEffect(index, 1)} aria-label="W dół">↓</button><button type="button" className="btn btn-ghost btn-xs btn-square text-error" onClick={() => setItem({ ...item, effects: item.effects.filter((_: any, idx: number) => idx !== index) })} aria-label="Usuń efekt"><Trash2 size={12} /></button></div>
                  </div>
                ))}
              </div>
            </div>
            <div className="flex flex-wrap gap-2 mt-4 sticky bottom-0 bg-base-200/90 backdrop-blur py-2 rounded-lg">
              <button type="button" className="btn btn-sm btn-outline" disabled={saving} onClick={() => void saveItem(false)}><Save size={14} /> Zapisz szkic</button>
              <button type="button" className="btn btn-sm btn-success" disabled={saving} onClick={() => void saveItem(true)}><Save size={14} /> Opublikuj</button>
              <button type="button" className="btn btn-sm btn-ghost" onClick={() => { setDuplicateId(''); setDuplicateOpen(true); }} disabled={!item.id}><Copy size={14} /> Duplikuj</button>
              <button type="button" className="btn btn-sm btn-error btn-outline" onClick={() => setArchiveConfirm(true)} disabled={!item.id}><Trash2 size={14} /> Archiwizuj</button>
            </div>
          </SettingsSection>
        </div>
        <div className="space-y-3">
          <div className="panel p-4">
            <div className="font-semibold text-sm mb-2">Przyznaj przedmiot użytkownikowi</div>
            <div className="grid sm:grid-cols-3 gap-2">
              <FormField label="Użytkownik (ID)" className="sm:col-span-1"><input className="input input-bordered input-sm" value={grant.userId} onChange={event => setGrant({ ...grant, userId: event.target.value })} placeholder="ID Discord" /></FormField>
              <FormField label="Ilość"><input type="number" min={1} className="input input-bordered input-sm" value={grant.quantity} onChange={event => setGrant({ ...grant, quantity: Number(event.target.value) })} /></FormField>
              <FormField label="Powód" required><input className="input input-bordered input-sm" value={grant.reason} onChange={event => setGrant({ ...grant, reason: event.target.value })} placeholder="Wymagany" /></FormField>
            </div>
            <button type="button" className="btn btn-sm btn-primary mt-2" onClick={() => void grantItem()} disabled={!item.id}><Sparkles size={14} /> Przyznaj</button>
          </div>
          <div className="flex items-center justify-between gap-2 px-1">
            <div className="text-xs text-base-content/55">Podgląd na żywo Components V2</div>
            <button type="button" className="btn btn-ghost btn-xs" onClick={() => setShowPreview(value => !value)}>{showPreview ? 'Ukryj' : 'Pokaż'}</button>
          </div>
          {showPreview && <DiscordComponentPreview message={preview} title="Podgląd przedmiotu" />}
          <details className="panel p-4 text-xs"><summary className="cursor-pointer font-semibold">Model JSON przedmiotu</summary><div className="mt-2"><JsonBlock value={itemToPayload(item)} maxHeight={360} /></div></details>
        </div>
      </div>
      <ConfirmDialog open={duplicateOpen} tone="primary" title="Duplikuj przedmiot" confirmLabel="Duplikuj" onConfirm={() => void duplicate()} onCancel={() => setDuplicateOpen(false)}>
        <input className="input input-bordered input-sm w-full mt-2" placeholder="Nowe ID kopii" value={duplicateId} onChange={event => setDuplicateId(event.target.value)} />
      </ConfirmDialog>
      <ConfirmDialog open={archiveConfirm} title="Archiwizuj przedmiot" description="Definicja nie zostanie fizycznie usunięta z ekwipunków użytkowników — zostanie oznaczona jako nieaktywna." confirmLabel="Archiwizuj" busy={saving} onConfirm={() => void archive()} onCancel={() => setArchiveConfirm(false)} />
    </div>
  );
}

export function ProgressionEffectsPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? `/api/v1/guilds/${selectedGuildId}/progression` : null, { live: true });
  const [cancelTarget, setCancelTarget] = useState<any>(null);
  const [reason, setReason] = useState('');
  const [rules, setRules] = useState<any>(null);
  const data = apiState.data || {};
  useEffect(() => { if (data.effectSettings && !rules) setRules({ ...data.effectSettings }); }, [data.effectSettings, rules]);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;
  if (apiState.error) return <ErrorState error={apiState.error} onRetry={apiState.reload} />;
  if (apiState.loading && !apiState.data) return <LoadingState />;
  const effects: any[] = data.inventory?.effects || [];
  const cancelEffect = async () => {
    if (!reason.trim()) { pushToast('Podaj powód anulowania efektu.', 'error'); return; }
    try {
      await apiJson.post(`/api/v1/guilds/${selectedGuildId}/progression/inventory/effects/cancel`, { userId: cancelTarget.userId, effectId: cancelTarget.id, reason: reason.trim() });
      pushToast('Efekt anulowany.', 'success'); setCancelTarget(null); setReason(''); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się anulować efektu.', 'error'); }
  };
  const saveRules = async () => {
    try {
      const response = await apiJson.patch<any>(`/api/v1/guilds/${selectedGuildId}/progression/effects/settings`, rules);
      setRules({ ...response.settings }); pushToast('Zapisano zasady łączenia efektów.', 'success'); apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać zasad.', 'error'); }
  };
  return (
    <div>
      <PageHeader title="Active Effects" description="Aktywne efekty użytkowników (osobno dla procesu bota) oraz konfigurowalne zasady łączenia boosterów. Efekty wygasają automatycznie w schedulerze."
        actions={<button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button>} />
      <div className="panel p-4 mb-3">
        <DataTable tableId="active-effects" rows={effects} rowKey={(row: any) => `${row.userId}-${row.effectType}-${row.startedAt}`} columns={[
          { key: 'userId', header: 'Użytkownik', render: (row: any) => <button type="button" className="link link-hover" onClick={() => inspectUser(row.userId)}>ID {row.userId}</button> },
          { key: 'effectType', header: 'Efekt', render: (row: any) => KNOWN_EFFECTS.find(([id]) => id === row.effectType)?.[1] || row.effectType },
          { key: 'value', header: 'Wartość', align: 'right' }, { key: 'source', header: 'Źródło' },
          { key: 'startedAt', header: 'Start', render: (row: any) => formatDate(row.startedAt) },
          { key: 'expiresAt', header: 'Wygasa', render: (row: any) => row.expiresAt ? formatDate(row.expiresAt) : 'bezterminowo' },
        ]} rowActions={(row: any) => <button type="button" className="btn btn-xs btn-outline btn-error" onClick={() => { setCancelTarget(row); setReason(''); }}>Anuluj</button>} emptyTitle="Brak aktywnych efektów" />
      </div>
      {rules && (
        <div className="panel p-4 max-w-3xl">
          <h3 className="font-semibold text-sm mb-3">Zasady łączenia boosterów</h3>
          <div className="grid sm:grid-cols-2 gap-3">
            <FormField label="Tryb łączenia" description="extend = przedłużenie, replace = zastąpienie, max = maksimum, reject = odrzucenie kolejnego efektu."><select className="select select-bordered select-sm" value={rules.mergeMode || 'extend'} onChange={event => setRules({ ...rules, mergeMode: event.target.value })}><option value="extend">Przedłużanie czasu</option><option value="replace">Zastąpienie nowym</option><option value="max">Łączenie do maksimum</option><option value="reject">Odrzucenie kolejnego</option></select></FormField>
            <FormField label="Maksymalny bonus" description="Wartość ułamkowa, np. 5 = 500%."><input type="number" step="0.1" className="input input-bordered input-sm" value={rules.maxBonus ?? 5} onChange={event => setRules({ ...rules, maxBonus: Number(event.target.value) })} /></FormField>
            <FormField label="Maksymalny czas trwania (s)"><input type="number" className="input input-bordered input-sm" value={rules.maxDurationSeconds ?? 86400} onChange={event => setRules({ ...rules, maxDurationSeconds: Number(event.target.value) })} /></FormField>
            <FormField label="Kumulacja biletów wymiany"><select className="select select-bordered select-sm" value={String(rules.allowRerollStacking !== false)} onChange={event => setRules({ ...rules, allowRerollStacking: event.target.value === 'true' })}><option value="true">Tak</option><option value="false">Nie</option></select></FormField>
          </div>
          <button type="button" className="btn btn-sm btn-primary mt-3" onClick={() => void saveRules()}><Save size={14} /> Zapisz zasady</button>
        </div>
      )}
      <ConfirmDialog open={Boolean(cancelTarget)} title="Anuluj aktywny efekt" confirmLabel="Anuluj efekt" busy={false} onConfirm={() => void cancelEffect()} onCancel={() => setCancelTarget(null)}>
        <div className="space-y-2 mt-2"><div className="text-xs text-base-content/60">Użytkownik ID {cancelTarget?.userId} • {cancelTarget?.effectType}</div><textarea className="textarea textarea-bordered textarea-sm w-full" placeholder="Powód anulowania (wymagany)" value={reason} onChange={event => setReason(event.target.value)} /></div>
      </ConfirmDialog>
    </div>
  );
}
