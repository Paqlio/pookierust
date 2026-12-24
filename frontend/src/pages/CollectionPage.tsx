import React, { useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import {
  AlertTriangle, Bug, Clock, Eye, Image as ImageIcon, Play, RefreshCw, RotateCcw, Save, Sparkles,
  Timer, Trash2, Trophy, Wand2, XCircle,
} from 'lucide-react';
import { apiBlob, apiJson, useApi } from '../lib/api';
import { useApp } from '../lib/store';
import { cx, formatDate, formatMs, formatNumber, humanizeKey } from '../lib/format';
import { inspectUser } from '../components/UserInspector';
import {
  DataTable, EmptyState, ErrorState, FormField, LoadingState, Notice, PageHeader, SettingsSection,
  StatCard,
} from '../components/ui';

interface SettingMeta {
  label: string; description?: string; type?: 'number' | 'boolean' | 'select' | 'text' | 'list';
  options?: Array<[string, string]>; min?: number; max?: number; step?: number;
}

const SETTING_META: Record<string, SettingMeta> = {
  rollsPerHour: { label: 'Limit losowań', description: 'Maksymalna liczba losowań w jednym okresie (bonusowe losowania administracyjne zwiększają limit).', type: 'number', min: 1, max: 1000 },
  rollLimitPeriodMinutes: { label: 'Okres odnawiania limitu (minuty)', description: 'Co ile minut odnawia się limit losowań (60 = co godzinę).', type: 'number', min: 1, max: 10080 },
  rollResetTimezone: { label: 'Strefa wyrównania okresu', description: 'Strefa używana wyłącznie do wyrównania granic okresu (timestampy w UTC).', type: 'text' },
  rollCooldownSeconds: { label: 'Cooldown losowania (sekundy)', description: '0 = brak cooldownu. Blokada trwa wyłącznie do next_available_at.', type: 'number', min: 0, max: 3600 },
  cardTtlSeconds: { label: 'Czas ważności karty (sekundy)', description: 'Każda karta ma niezależny czas wygaśnięcia.', type: 'number', min: 5, max: 86400 },
  maxActiveRollsEnabled: { label: 'Limit aktywnych kart', description: 'Włącz lub wyłącz maksymalny limit jednocześnie aktywnych losowań.', type: 'boolean' },
  maxActiveRolls: { label: 'Maksymalna liczba aktywnych kart', description: 'Domyślnie 10. Nowe losowanie nie unieważnia poprzednich kart.', type: 'number', min: 1, max: 100 },
  rerollBehavior: { label: 'Zachowanie przycisku „Losuj ponownie”', description: 'Nowa karta jako nowa wiadomość na kanale albo karta w odpowiedzi ephemeral. Poprzednia karta zawsze zostaje.', type: 'select', options: [['new_card', 'Nowa wiadomość na kanale (karta publiczna)'], ['ephemeral_card', 'Karta w odpowiedzi ephemeral']] },
  ephemeralErrors: { label: 'Odpowiedzi błędów/ograniczeń jako ephemeral', description: 'Cooldowny, limity i błędy wysyłane prywatnie do użytkownika.', type: 'boolean' },
  claimLimitHours: { label: 'Limit zakupów (godziny)', description: 'Co ile godzin można kupić kolejną postać. 0 = bez limitu.', type: 'number', min: 0, max: 720 },
  claimMode: { label: 'Tryb przejmowania karty', type: 'select', options: [['priority', 'Priorytet autora losowania'], ['roller_only', 'Tylko autor losowania'], ['anyone', 'Każdy może kupić']] },
  claimPrioritySeconds: { label: 'Priorytet autora (sekundy)', type: 'number', min: 0, max: 300 },
  chanceCommon: { label: 'Szansa: zwykła (%)', type: 'number', step: 0.1 }, chanceUncommon: { label: 'Szansa: niepospolita (%)', type: 'number', step: 0.1 },
  chanceRare: { label: 'Szansa: rzadka (%)', type: 'number', step: 0.1 }, chanceEpic: { label: 'Szansa: epicka (%)', type: 'number', step: 0.1 },
  chanceLegendary: { label: 'Szansa: legendarna (%)', type: 'number', step: 0.1 },
  pityEpic: { label: 'Pity: Epic+', type: 'number', min: 1 }, pityLegendary: { label: 'Pity: Legendarna', type: 'number', min: 1 },
  wishlistLimit: { label: 'Limit listy życzeń', type: 'number', min: 0, max: 100 },
  tradeEnabled: { label: 'Wymiany włączone', type: 'boolean' }, releaseEnabled: { label: 'Wypuszczanie postaci', type: 'boolean' },
  releaseCrystals: { label: 'Nagroda za wypuszczenie', type: 'number' }, dailyCrystals: { label: 'Dzienna nagroda', type: 'number' },
  notificationsEnabled: { label: 'Powiadomienia', type: 'boolean' },
  allowedChannels: { label: 'Dozwolone kanały (ID)', description: 'Puste = wszystkie kanały. Lista oddzielona przecinkami.', type: 'list' },
  excludedChannels: { label: 'Wykluczone kanały (ID)', type: 'list' }, excludedCharacters: { label: 'Wykluczone postacie (ID)', type: 'list' },
  excludedSeries: { label: 'Wykluczone serie', type: 'list' },
  commonMaxFavourites: { label: 'Max ulubionych: zwykła', type: 'number' }, uncommonMaxFavourites: { label: 'Max ulubionych: niepospolita', type: 'number' },
  rareMaxFavourites: { label: 'Max ulubionych: rzadka', type: 'number' }, epicMaxFavourites: { label: 'Max ulubionych: epicka', type: 'number' },
  poolRefreshHours: { label: 'Odświeżanie puli AniList (godziny)', description: 'Co ile godzin synchronizacja w tle odświeża pulę (1-168).', type: 'number', min: 1, max: 168 },
  poolTargetSize: { label: 'Wielkość puli postaci', description: 'Ile postaci (50 na stronę AniList) ma docelowo obejmować lokalna pula (100-2000). Synchronizacja działa w tle, nigdy podczas każdego losowania.', type: 'number', min: 100, max: 2000 },
  poolMinCandidates: { label: 'Minimalna liczba kandydatów', description: 'Próg zdrowia puli: poniżej tej liczby diagnostyka zgłasza lowPool i wymusza synchronizację w tle.', type: 'number', min: 1, max: 2000 },
  antiRepeatEnabled: { label: 'Ochrona przed powtórzeniami', description: 'Główny włącznik ochrony przed powtarzaniem ostatnio wylosowanych postaci.', type: 'boolean' },
  antiRepeatHistorySize: { label: 'Historia ostatnich losowań (rozmiar)', description: 'Ile ostatnich postaci użytkownika jest wykluczanych z kolejnych losowań (0-100).', type: 'number', min: 0, max: 100 },
  antiRepeatExcludeHistory: { label: 'Wykluczaj postacie z historii', description: 'Postacie z historii ostatnich losowań użytkownika nie pojawiają się ponownie w oknie historii.', type: 'boolean' },
  antiRepeatExcludeActiveRolls: { label: 'Wykluczaj postacie z aktywnych ofert', description: 'Postacie, które użytkownik ma obecnie na aktywnych kartach losowania, nie są losowane ponownie.', type: 'boolean' },
  antiRepeatExcludeOwnCharacters: { label: 'Wykluczaj własne postacie', description: 'Postacie posiadane przez losującego nie pojawiają się w puli (domyślnie wyłączone).', type: 'boolean' },
  antiRepeatExcludeOwnedByOthers: { label: 'Wykluczaj postacie innych właścicieli (zajęte)', description: 'Postacie przypisane do kolekcji innych użytkowników są pomijane (domyślnie wyłączone; zajęte postacie mogą nadal być losowane i pokazują właściciela na karcie).', type: 'boolean' },
  antiRepeatFallback: { label: 'Strategia fallback ochrony przed powtórzeniami', description: 'Co zrobić, gdy pula po wykluczeniach jest pusta: strict (błąd), gradual_history (stopniowo skracaj historię, potem zdejmuj opcjonalne wykluczenia), relax_optional (od razu zdejmij opcjonalne wykluczenia). Twarde filtry nigdy nie są omijane.', type: 'select', options: [['gradual_history', 'Stopniowe skracanie historii (domyślne)'], ['strict', 'Brak fallbacku — zgłoś brak kandydatów'], ['relax_optional', 'Zdejmij opcjonalne wykluczenia']] },
  rarityFallback: { label: 'Strategia pustej puli rzadkości', description: 'Co zrobić, gdy wylosowana rzadkość nie ma już kandydatów po filtrach: error (błąd), weighted_other (wg wag z pozostałych rzadkości, domyślne), any (deterministycznie z największej pozostałej puli).', type: 'select', options: [['weighted_other', 'Wg wag z innych rzadkości (domyślne)'], ['error', 'Zgłoś błąd'], ['any', 'Dowolna inna rzadkość']] },
  allowedCategories: { label: 'Dozwolone kategorie', description: 'Lista kategorii oddzielona przecinkami: waifu, husbando, anime, manga. Puste = wszystkie.', type: 'list' },
};

const HIDDEN_SETTINGS = new Set(['cardStyle']);
const RARITIES: Array<[string, string]> = [['common', 'Zwykła'], ['uncommon', 'Niepospolita'], ['rare', 'Rzadka'], ['epic', 'Epicka'], ['legendary', 'Legendarna']];
const VISIBILITY_FIELDS: Array<[string, string]> = [
  ['showRarity', 'Plakietka rzadkości'], ['showStars', 'Gwiazdki'], ['showSeries', 'Seria'], ['showNativeName', 'Nazwa rodzima'],
  ['showFavourites', 'Polubienia AniList'], ['showValue', 'Wartość kolekcjonerska'], ['showId', 'ID postaci'], ['showStatus', 'Status własności'],
  ['showOwner', 'Właściciel / dostępność'], ['showBranding', 'Branding Pookie-chan'],
];

function ColorField({ label, value, fallback, onChange }: { label: string; value: string; fallback: string; onChange: (value: string) => void }) {
  const safe = /^#[0-9a-fA-F]{6}$/.test(value || '') ? value : (/^#[0-9a-fA-F]{6}$/.test(fallback || '') ? fallback : '#000000');
  return (
    <FormField label={label}>
      <div className="flex items-center gap-1.5">
        <input type="color" aria-label={label} className="w-9 h-8 rounded border border-base-300 cursor-pointer" value={safe} onChange={event => onChange(event.target.value.toUpperCase())} />
        <input className="input input-bordered input-xs font-mono w-24" value={value || ''} placeholder="auto" maxLength={7} onChange={event => onChange(event.target.value.toUpperCase())} />
        {fallback && <button type="button" className="btn btn-ghost btn-xs" onClick={() => onChange(fallback)}>Domyślny</button>}
      </div>
    </FormField>
  );
}

export function CollectionPage() {
  const { selectedGuildId, hasPermission, pushToast } = useApp();
  const [searchParams] = useSearchParams();
  const [tab, setTab] = useState<'overview' | 'characters' | 'ownerships' | 'rolls' | 'trades' | 'settings' | 'diagnostics' | 'card' | 'pool' | 'simulator'>('overview');
  const [settingsDraft, setSettingsDraft] = useState<any>(null);
  const [styleDraft, setStyleDraft] = useState<any>(null);
  const [previewRarity, setPreviewRarity] = useState('legendary');
  const [previewOwned, setPreviewOwned] = useState(false);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [savingStyle, setSavingStyle] = useState(false);
  const [poolBusy, setPoolBusy] = useState<string | null>(null);
  const [simCount, setSimCount] = useState('1000');
  const [simCustom, setSimCustom] = useState(500);
  const [simFilter, setSimFilter] = useState('all');
  const [simUser, setSimUser] = useState('');
  const [simSeed, setSimSeed] = useState('');
  const [simBusy, setSimBusy] = useState(false);
  const [simResult, setSimResult] = useState<any>(null);
  const previewUrlRef = useRef<string | null>(null);
  const base = selectedGuildId ? `/api/v1/guilds/${selectedGuildId}/collection` : null;
  const apiState = useApi<any>(selectedGuildId && hasPermission('commands.manage') ? base : null, { live: true, refreshMs: 10000 });
  const poolApi = useApi<any>(selectedGuildId && hasPermission('commands.manage') && tab === 'pool' ? `${base}/pool` : null, { live: true, refreshMs: 10000 });
  const data = apiState.data || {};
  const canManage = hasPermission('commands.manage');
  const diagnostics = data.diagnostics || {};
  const interaction = diagnostics.interaction || {};
  const autocomplete = diagnostics.autocomplete || diagnostics.interaction?.autocomplete || {};
  const nowSeconds = Number(diagnostics.now || data.now || Math.floor(Date.now() / 1000));

  useEffect(() => {
    if (data.settings && !settingsDraft) setSettingsDraft({ ...data.settings });
    if (data.settings?.cardStyle && !styleDraft) setStyleDraft(JSON.parse(JSON.stringify(data.settings.cardStyle)));
  }, [data.settings]);
  useEffect(() => () => { if (previewUrlRef.current) URL.revokeObjectURL(previewUrlRef.current); }, []);
  const focusCharacter = Number(searchParams.get('character') || 0);
  useEffect(() => { if (focusCharacter) setTab('characters'); }, [focusCharacter]);
  if (!hasPermission('commands.manage')) return <ErrorState permission />;

  const characters: any[] = data.characters || [];
  const ownerships: any[] = data.ownerships || [];
  const rolls: any[] = data.rolls || [];
  const trades: any[] = data.trades || [];
  const stats = data.stats || {};
  const activeRolls = rolls.filter((roll: any) => roll.status === 'ACTIVE' && Number(roll.expiresAt) > nowSeconds);
  const expiredRolls = rolls.filter((roll: any) => roll.status === 'EXPIRED' || (roll.status === 'ACTIVE' && Number(roll.expiresAt) <= nowSeconds));
  const userLimits: any[] = diagnostics.userLimits || [];
  const cooldowns: any[] = diagnostics.cooldowns || [];
  const rollErrors: any[] = diagnostics.recentRollErrors || [];
  const interactionErrors: any[] = interaction.recentErrors || [];
  const defaults = data.cardStyleDefaults || {};
  const defaultRarityStyles = defaults.rarityStyles || {};
  const pool = poolApi.data || {};
  const poolStats = pool.rollStats || {};
  const poolTimings: any[] = pool.timings || [];

  const saveSettings = async () => {
    try {
      const payload = { ...settingsDraft };
      delete payload.cardStyle;
      await apiJson.patch(`${base}`, { settings: payload });
      pushToast('Zapisano ustawienia Anime Collection.', 'success');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać ustawień.', 'error'); }
  };

  const postAdmin = async (path: string, body: Record<string, unknown>, successMessage: string) => {
    try {
      await apiJson.post(`${base}/admin/${path}`, body);
      pushToast(successMessage, 'success');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Operacja administracyjna nie powiodła się.', 'error'); }
  };

  const syncPoolNow = async () => {
    setPoolBusy('sync');
    try {
      const result = await apiJson.post<any>(`${base}/pool/sync`, {});
      pushToast(`Zsynchronizowano pulę postaci: ${formatNumber(result.synced)} postaci z AniList (${formatMs(result.durationMs)}).`, 'success');
      poolApi.reload();
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zsynchronizować puli postaci.', 'error'); }
    finally { setPoolBusy(null); }
  };

  const clearCollectionCache = async (scope: 'cards' | 'anilist' | 'all') => {
    setPoolBusy(scope);
    try {
      const result = await apiJson.post<any>(`${base}/cache/clear`, { scope });
      const label = scope === 'cards' ? 'cache wygenerowanych kart' : scope === 'anilist' ? 'cache AniList' : 'cały cache (karty + AniList)';
      pushToast(`Wyczyszczono ${label}: karty=${formatNumber(result.clearedCards)} • AniList=${formatNumber(result.clearedAniList)}.`, 'success');
      poolApi.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się wyczyścić cache.', 'error'); }
    finally { setPoolBusy(null); }
  };

  const runSimulation = async (countOverride?: number) => {
    const parsedCustom = Math.max(1, Math.min(100000, Math.round(Number(simCustom) || 1000)));
    const requested = countOverride ?? (simCount === 'custom' ? parsedCustom : Number(simCount));
    const count = Math.max(1, Math.min(100000, requested));
    setSimBusy(true);
    try {
      const result = await apiJson.post<any>(`${base}/simulate`, {
        count,
        filterType: simFilter,
        userId: simUser.trim() || undefined,
        seed: simSeed.trim() && Number.isFinite(Number(simSeed)) ? Number(simSeed) : undefined,
      });
      setSimResult(result);
      pushToast(`Symulacja ${formatNumber(count)} losowań zakończona: ${formatNumber(result.uniqueCharacters)} unikalnych postaci, powtórzenia ${result.repeatRatePercent}%.`, 'success');
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Symulacja losowań nie powiodła się.', 'error'); }
    finally { setSimBusy(false); }
  };

  const updateStyle = (patch: Record<string, any>) => setStyleDraft((prev: any) => ({ ...(prev || {}), ...patch }));
  const updateRarityStyle = (rarity: string, key: string, value: string) => {
    setStyleDraft((prev: any) => {
      const current = prev || {};
      const rarityStyles = { ...(current.rarityStyles || {}) };
      const existing = rarityStyles[rarity] || defaultRarityStyles[rarity] || { accent: '#94A3B8', border: '', backgroundTop: '', backgroundBottom: '' };
      rarityStyles[rarity] = { ...existing, [key]: value };
      return { ...current, rarityStyles };
    });
  };

  const generatePreview = async (styleOverride?: any) => {
    setPreviewLoading(true);
    try {
      const blob = await apiBlob(`${base}/card-style/preview`, {
        method: 'POST',
        body: JSON.stringify({
          style: styleOverride || styleDraft,
          rarity: previewRarity,
          status: previewOwned ? 'ZAJĘTA' : 'DOSTĘPNA',
          ownerName: previewOwned ? 'Przykładowy Gracz' : undefined,
        }),
      });
      if (previewUrlRef.current) URL.revokeObjectURL(previewUrlRef.current);
      const url = URL.createObjectURL(blob);
      previewUrlRef.current = url;
      setPreviewUrl(url);
    } catch (error) {
      pushToast(error instanceof Error ? error.message : 'Nie udało się wygenerować podglądu karty.', 'error');
    } finally { setPreviewLoading(false); }
  };

  const saveCardStyle = async () => {
    setSavingStyle(true);
    try {
      await apiJson.patch(`${base}/card-style`, { style: styleDraft });
      pushToast('Zapisano wygląd karty postaci (Character Card Editor).', 'success');
      apiState.reload();
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nie udało się zapisać stylu karty.', 'error'); }
    finally { setSavingStyle(false); }
  };

  const settingEntries = Object.entries(settingsDraft || {}).filter(([key]) => !HIDDEN_SETTINGS.has(key));
  const metaEntries: Array<[string, any]> = [];
  const otherEntries: Array<[string, any]> = [];
  for (const [key, value] of settingEntries) {
    if (SETTING_META[key]) metaEntries.push([key, value]); else otherEntries.push([key, value]);
  }
  const tabs: Array<[string, string, number?]> = [
    ['overview', 'Przegląd'], ['characters', 'Postacie', characters.length], ['ownerships', 'Kolekcje', ownerships.length],
    ['rolls', 'Losowania', rolls.length], ['trades', 'Wymiany', trades.length], ['diagnostics', 'Diagnostyka', activeRolls.length],
    ['pool', 'Pula postaci'], ['simulator', 'Symulator losowań'],
    ['card', 'Karta postaci'], ['settings', 'Ustawienia'],
  ];

  return (
    <div>
      <PageHeader title="Anime Collection" description="Kolekcja postaci, wielokrotne aktywne losowania, bezpieczne zakupy, diagnostyka interakcji i Character Card Editor. Kliknięcie użytkownika otwiera wspólny inspektor."
        actions={<><button type="button" className="btn btn-sm btn-ghost" onClick={apiState.reload}><RefreshCw size={14} className={apiState.refreshing ? 'animate-spin' : ''} /> Odśwież</button><button type="button" className="btn btn-sm btn-outline" onClick={() => window.open('/anime-collection.html', '_blank')}>Widok legacy</button></>} />
      {apiState.error ? <ErrorState error={apiState.error} onRetry={apiState.reload} /> : apiState.loading && !apiState.data ? <LoadingState /> : (
        <>
          <div className="grid grid-cols-2 md:grid-cols-5 gap-2.5 mb-3">
            <StatCard label="Postacie w rejestrze" value={formatNumber(characters.length)} icon={<Sparkles size={16} />} />
            <StatCard label="Posiadane postacie" value={formatNumber(ownerships.length)} icon={<Trophy size={16} />} />
            <StatCard label="Aktywne losowania" value={formatNumber(diagnostics.activeRolls ?? activeRolls.length)} icon={<Wand2 size={16} />} />
            <StatCard label="Wygasłe losowania" value={formatNumber(diagnostics.expiredRolls ?? expiredRolls.length)} tone={Number(diagnostics.expiredRolls || 0) > 0 ? 'warning' : 'default'} />
            <StatCard label="Błędy API 40060" value={formatNumber(interaction.discord40060Total ?? diagnostics.discord40060Total ?? 0)} tone={Number(interaction.discord40060Total || 0) > 0 ? 'warning' : 'success'} />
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
          {tab === 'characters' && <div className="panel p-4"><DataTable tableId="collection-all-characters" rows={characters} rowKey={(row: any) => String(row.id || row.characterId)} exportName="characters.json" columns={[{ key: 'id', header: 'ID' }, { key: 'name', header: 'Postać' }, { key: 'series', header: 'Seria' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'value', header: 'Wartość', align: 'right' }, { key: 'favourites', header: 'Ulubione', align: 'right' }]} rowActions={(row: any) => { const owner = ownerships.find((item: any) => item.characterId === (row.id || row.characterId)); return owner ? <button type="button" className="btn btn-ghost btn-xs" onClick={() => inspectUser(owner.userId)}>Właściciel</button> : <span className="text-[10px] text-base-content/40">wolna</span>; }} emptyTitle="Brak postaci w rejestrze" /></div>}
          {tab === 'ownerships' && <div className="panel p-4"><DataTable tableId="collection-ownerships" rows={ownerships} rowKey={(row: any) => `${row.characterId}-${row.userId}`} onRowClick={(row: any) => inspectUser(row.userId)} columns={[{ key: 'name', header: 'Postać' }, { key: 'userId', header: 'Właściciel' }, { key: 'rarity', header: 'Rzadkość' }, { key: 'bondLevel', header: 'Więź' }, { key: 'claimedAt', header: 'Zdobyta', render: (row: any) => formatDate(row.claimedAt) }]} emptyTitle="Brak posiadanych postaci" /></div>}
          {tab === 'rolls' && <div className="panel p-4"><DataTable tableId="collection-rolls" rows={rolls} rowKey={(row: any) => String(row.rollId)} columns={[
            { key: 'rollId', header: 'Roll ID', render: (row: any) => <code className="app-code">{String(row.rollId).slice(0, 10)}</code> },
            { key: 'userId', header: 'Użytkownik' }, { key: 'characterId', header: 'Postać' }, { key: 'channelId', header: 'Kanał' }, { key: 'messageId', header: 'Wiadomość', render: (row: any) => row.messageId || '—' },
            { key: 'price', header: 'Cena', align: 'right', render: (row: any) => formatNumber(row.price) },
            { key: 'status', header: 'Status', render: (row: any) => <span className={cx('badge badge-xs', row.status === 'ACTIVE' ? 'badge-success' : row.status === 'PURCHASED' ? 'badge-primary' : row.status === 'CANCELLED' ? 'badge-ghost' : 'badge-warning')}>{row.status}</span> },
            { key: 'createdAt', header: 'Utworzono', render: (row: any) => formatDate(row.createdAt) }, { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) },
          ]} rowActions={(row: any) => row.status === 'ACTIVE' && Number(row.expiresAt) > nowSeconds && canManage ? <button type="button" className="btn btn-ghost btn-xs text-warning" onClick={() => void postAdmin(`rolls/${encodeURIComponent(row.rollId)}/cancel`, { reason: 'Anulowanie z dashboardu' }, 'Anulowano aktywne losowanie.')}><XCircle size={12} /> Anuluj</button> : <span className="text-[10px] text-base-content/40">—</span>} emptyTitle="Brak losowań" /></div>}
          {tab === 'trades' && <div className="panel p-4"><DataTable tableId="collection-trades" rows={trades} rowKey={(row: any) => String(row.id)} columns={[{ key: 'id', header: 'ID' }, { key: 'from', header: 'Od' }, { key: 'to', header: 'Do' }, { key: 'status', header: 'Status' }, { key: 'offeredCrystals', header: 'Monety oferowane', align: 'right' }, { key: 'requestedCrystals', header: 'Monety żądane', align: 'right' }, { key: 'createdAt', header: 'Utworzono', render: (row: any) => formatDate(row.createdAt) }]} emptyTitle="Brak wymian" /></div>}

          {tab === 'diagnostics' && (
            <div className="space-y-3">
              <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2.5">
                <StatCard label="Aktywne losowania" value={formatNumber(diagnostics.activeRolls)} tone="success" icon={<Wand2 size={16} />} />
                <StatCard label="Wygasłe losowania" value={formatNumber(diagnostics.expiredRolls)} tone={Number(diagnostics.expiredRolls) > 0 ? 'warning' : 'default'} icon={<Clock size={16} />} />
                <StatCard label="Licznik 40060" value={formatNumber(interaction.discord40060Total ?? diagnostics.discord40060Total)} tone={Number(interaction.discord40060Total || 0) > 0 ? 'warning' : 'success'} icon={<Bug size={16} />} />
                <StatCard label="Autocomplete (średnio)" value={formatMs(autocomplete.avgMs)} hint={`p95: ${formatMs(autocomplete.p95Ms)} • max: ${formatMs(autocomplete.maxMs)} • ${formatNumber(autocomplete.count)} odp.`} icon={<Timer size={16} />} />
                <StatCard label="Okres limitu" value={`${formatNumber(diagnostics.rollLimitPeriodMinutes)} min`} hint={`Cooldown: ${formatNumber(diagnostics.rollCooldownSeconds)} s`} />
                <StatCard label="Ważność karty" value={`${formatNumber(diagnostics.cardTtlSeconds)} s`} hint={`Limit zakupów: ${diagnostics.claimLimitHours ? `${diagnostics.claimLimitHours} h` : 'bez limitu'}`} />
                <StatCard label="Limit aktywnych kart" value={diagnostics.maxActiveRollsEnabled ? formatNumber(diagnostics.maxActiveRolls) : 'wyłączony'} />
                <StatCard label="Śledzone interakcje" value={formatNumber(interaction.trackedInteractions)} hint={`Błędy interakcji: ${formatNumber(interactionErrors.length)}`} />
              </div>
              {(interactionErrors.length > 0 || rollErrors.length > 0) && <Notice kind="warning">Wykryto błędy losowań lub interakcji — sprawdź tabele poniżej. Normalne ograniczenia gry (cooldown, limit, brak środków) nie są liczone jako błędy techniczne.</Notice>}

              <div className="grid xl:grid-cols-2 gap-3">
                <div className="panel p-4">
                  <h3 className="font-semibold text-sm mb-2 flex items-center gap-1.5"><Wand2 size={14} /> Aktywne losowania ({activeRolls.length})</h3>
                  <DataTable tableId="collection-diag-active" rows={activeRolls} rowKey={(row: any) => String(row.rollId)} columns={[
                    { key: 'rollId', header: 'Roll ID', render: (row: any) => <code className="app-code">{String(row.rollId).slice(0, 8)}</code> },
                    { key: 'userId', header: 'Użytkownik' }, { key: 'characterId', header: 'Postać' }, { key: 'price', header: 'Cena', align: 'right' },
                    { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) },
                    { key: 'remaining', header: 'Pozostało', render: (row: any) => formatMs(Math.max(0, Number(row.expiresAt) - nowSeconds) * 1000) },
                  ]} rowActions={(row: any) => canManage ? <button type="button" className="btn btn-ghost btn-xs text-warning" onClick={() => void postAdmin(`rolls/${encodeURIComponent(row.rollId)}/cancel`, { reason: 'Anulowanie aktywnego losowania z diagnostyki' }, 'Anulowano aktywne losowanie.')}><XCircle size={12} /> Anuluj</button> : null} emptyTitle="Brak aktywnych losowań" />
                </div>
                <div className="panel p-4">
                  <h3 className="font-semibold text-sm mb-2">Wygasłe i anulowane losowania ({expiredRolls.length + rolls.filter((r: any) => r.status === 'CANCELLED').length})</h3>
                  <DataTable tableId="collection-diag-expired" rows={rolls.filter((r: any) => r.status === 'EXPIRED' || r.status === 'CANCELLED')} rowKey={(row: any) => String(row.rollId)} columns={[
                    { key: 'rollId', header: 'Roll ID', render: (row: any) => <code className="app-code">{String(row.rollId).slice(0, 8)}</code> },
                    { key: 'userId', header: 'Użytkownik' }, { key: 'characterId', header: 'Postać' },
                    { key: 'status', header: 'Status', render: (row: any) => <span className={cx('badge badge-xs', row.status === 'CANCELLED' ? 'badge-ghost' : 'badge-warning')}>{row.status}</span> },
                    { key: 'expiresAt', header: 'Wygasa', render: (row: any) => formatDate(row.expiresAt) },
                  ]} emptyTitle="Brak wygasłych losowań" />
                </div>
              </div>

              <div className="grid xl:grid-cols-2 gap-3">
                <div className="panel p-4">
                  <h3 className="font-semibold text-sm mb-2">Pozostałe limity użytkowników ({userLimits.length})</h3>
                  <DataTable tableId="collection-diag-limits" rows={userLimits} rowKey={(row: any) => String(row.userId)} columns={[
                    { key: 'userId', header: 'Użytkownik', render: (row: any) => <button type="button" className="link link-hover text-xs" onClick={() => inspectUser(String(row.userId))}>{row.userId}</button> },
                    { key: 'remaining', header: 'Pozostało', align: 'right', render: (row: any) => `${row.remaining}/${row.max}` },
                    { key: 'activeRolls', header: 'Aktywne karty', align: 'right' },
                    { key: 'resetAt', header: 'Odnowienie', render: (row: any) => formatDate(row.resetAt) },
                    { key: 'cooldownRemaining', header: 'Cooldown', render: (row: any) => row.cooldownRemaining > 0 ? `${row.cooldownRemaining} s` : '—' },
                    { key: 'claimNextAt', header: 'Limit zakupów', render: (row: any) => row.claimNextAt > 0 ? formatDate(row.claimNextAt) : '—' },
                  ]} rowActions={(row: any) => canManage ? <div className="flex flex-wrap gap-1">
                    <button type="button" className="btn btn-ghost btn-xs" onClick={() => void postAdmin(`users/${encodeURIComponent(row.userId)}/reset-cooldown`, { reason: 'Reset cooldownu z dashboardu' }, 'Zresetowano cooldown użytkownika.')}><RotateCcw size={11} /> Cooldown</button>
                    <button type="button" className="btn btn-ghost btn-xs" onClick={() => void postAdmin(`users/${encodeURIComponent(row.userId)}/reset-limits`, { reason: 'Reset limitów z dashboardu' }, 'Zresetowano limity użytkownika.')}><RotateCcw size={11} /> Limity</button>
                  </div> : null} emptyTitle="Brak zapisanych limitów" />
                </div>
                <div className="panel p-4">
                  <h3 className="font-semibold text-sm mb-2">Aktualne cooldowny ({cooldowns.length})</h3>
                  <DataTable tableId="collection-diag-cooldowns" rows={cooldowns} rowKey={(row: any) => String(row.userId)} columns={[
                    { key: 'userId', header: 'Użytkownik' }, { key: 'cooldownUntil', header: 'Blokuje do', render: (row: any) => formatDate(row.cooldownUntil) },
                    { key: 'cooldownRemaining', header: 'Pozostało', render: (row: any) => `${row.cooldownRemaining} s` },
                    { key: 'lastRollAt', header: 'Ostatnie losowanie', render: (row: any) => formatDate(row.lastRollAt) },
                  ]} rowActions={(row: any) => canManage ? <button type="button" className="btn btn-ghost btn-xs" onClick={() => void postAdmin(`users/${encodeURIComponent(row.userId)}/reset-cooldown`, { reason: 'Reset aktywnego cooldownu' }, 'Zresetowano cooldown użytkownika.')}><RotateCcw size={11} /> Reset</button> : null} emptyTitle="Brak aktywnych cooldownów" />
                </div>
              </div>

              <div className="grid xl:grid-cols-2 gap-3">
                <div className="panel p-4">
                  <h3 className="font-semibold text-sm mb-2 flex items-center gap-1.5"><AlertTriangle size={14} /> Ostatnie błędy losowania ({rollErrors.length})</h3>
                  <DataTable tableId="collection-diag-roll-errors" rows={rollErrors} rowKey={(row: any, index: number) => `${row.timestamp}-${index}`} columns={[
                    { key: 'timestamp', header: 'Czas', render: (row: any) => formatDate(row.timestamp, 'long') },
                    { key: 'userId', header: 'Użytkownik' }, { key: 'kind', header: 'Rodzaj', render: (row: any) => <span className="badge badge-outline badge-xs">{row.kind}</span> },
                    { key: 'message', header: 'Szczegóły' },
                  ]} emptyTitle="Brak błędów losowania" />
                </div>
                <div className="panel p-4">
                  <h3 className="font-semibold text-sm mb-2 flex items-center gap-1.5"><Bug size={14} /> Ostatnie błędy interakcji ({interactionErrors.length})</h3>
                  <DataTable tableId="collection-diag-interaction-errors" rows={interactionErrors} rowKey={(row: any, index: number) => `${row.timestamp}-${row.interactionId}-${index}`} columns={[
                    { key: 'timestamp', header: 'Czas', render: (row: any) => formatDate(row.timestamp, 'long') },
                    { key: 'interactionType', header: 'Typ' }, { key: 'command', header: 'Komenda / ID' }, { key: 'handler', header: 'Handler' },
                    { key: 'action', header: 'Akcja', render: (row: any) => <span className={cx('badge badge-xs', row.discordErrorCode === 40060 ? 'badge-error' : 'badge-warning')}>{row.action}{row.discordErrorCode ? ` • ${row.discordErrorCode}` : ''}</span> },
                    { key: 'state', header: 'Stan' }, { key: 'elapsedMs', header: 'Czas', align: 'right', render: (row: any) => `${formatNumber(row.elapsedMs)} ms` },
                    { key: 'message', header: 'Komunikat' },
                  ]} emptyTitle="Brak błędów interakcji" />
                  <div className="mt-2 text-[11px] text-base-content/50">Stan interakcji: {Object.entries(interaction.states || {}).map(([key, value]) => `${key}: ${value}`).join(' • ') || '—'}. Błędy 40060 są liczone osobno i logowane ze strukturą interaction_id / handler / correlation_id.</div>
                </div>
              </div>
            </div>
          )}

          {tab === 'pool' && (
            <div className="space-y-3">
              {poolApi.error && <ErrorState error={poolApi.error} onRetry={poolApi.reload} />}
              {poolApi.loading && !poolApi.data && <LoadingState label="Ładowanie inspektora puli postaci…" />}
              {poolApi.data && (
                <>
                  <div className="panel p-4 flex flex-wrap items-center gap-2">
                    <button type="button" className="btn btn-primary btn-sm" disabled={Boolean(poolBusy) || !canManage} onClick={() => void syncPoolNow()}><RefreshCw size={14} className={poolBusy === 'sync' ? 'animate-spin' : ''} /> {poolBusy === 'sync' ? 'Synchronizacja…' : 'Synchronizuj pulę (AniList)'}</button>
                    <button type="button" className="btn btn-outline btn-sm" disabled={Boolean(poolBusy) || !canManage} onClick={() => void clearCollectionCache('cards')}><Trash2 size={14} /> Wyczyść cache kart</button>
                    <button type="button" className="btn btn-outline btn-sm" disabled={Boolean(poolBusy) || !canManage} onClick={() => void clearCollectionCache('anilist')}><Trash2 size={14} /> Wyczyść cache AniList</button>
                    <button type="button" className="btn btn-outline btn-sm" disabled={Boolean(poolBusy) || !canManage} onClick={() => void clearCollectionCache('all')}><Trash2 size={14} /> Odśwież cały cache</button>
                    <button type="button" className="btn btn-ghost btn-sm ml-auto" onClick={() => { poolApi.reload(); apiState.reload(); }}><RefreshCw size={14} className={poolApi.refreshing ? 'animate-spin' : ''} /> Odśwież dane</button>
                    <div className="w-full text-[11px] text-base-content/55">Ostatnia synchronizacja: <b>{pool.lastSyncAt ? formatDate(pool.lastSyncAt, 'long') : 'nigdy'}</b> • status: <b>{pool.sync?.running ? 'trwa…' : (pool.sync?.lastSyncStatus || 'never')}</b> • cel puli: {formatNumber(pool.poolTargetSize)} • odświeżanie co {formatNumber(pool.poolRefreshHours)} h{pool.sync?.lastSyncError ? ` • błąd: ${pool.sync.lastSyncError}` : ''}</div>
                  </div>
                  {pool.lowPool && <Notice kind="warning">Pula ma {formatNumber(pool.availableToRoll)} dostępnych postaci — poniżej progu minimalnej liczby kandydatów ({formatNumber(pool.poolMinCandidates)}). Zwiększ „Wielkość puli postaci” lub uruchom synchronizację.</Notice>}
                  <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2.5">
                    <StatCard label="Postacie w bazie" value={formatNumber(pool.totalCharacters)} hint={`Unikalne ID: ${formatNumber(pool.uniqueCharacterIds)}`} icon={<Sparkles size={16} />} />
                    <StatCard label="Dostępne do losowania" value={formatNumber(pool.availableToRoll)} tone={pool.lowPool ? 'warning' : 'success'} hint={`Min. kandydatów: ${formatNumber(pool.poolMinCandidates)}`} />
                    <StatCard label="Zajęte / posiadane" value={formatNumber(pool.ownedCharacters)} hint={`Dostępne zajęte: ${formatNumber(pool.ownedAvailable)} • wolne: ${formatNumber(pool.unownedAvailable)}`} icon={<Trophy size={16} />} />
                    <StatCard label="Wykluczone" value={formatNumber(pool.hardExcludedCharacters)} hint={`Skonfigurowane: ${formatNumber(pool.configuredExcludedCharacters)} • zablokowane: ${formatNumber(pool.blockedCharacters)}`} tone={Number(pool.hardExcludedCharacters) > 0 ? 'warning' : 'default'} />
                    <StatCard label="Bez grafiki" value={formatNumber(pool.missingImage)} tone={Number(pool.missingImage) > 0 ? 'warning' : 'success'} />
                    <StatCard label="Puste rzadkości" value={formatNumber(pool.emptyRarityCount)} hint={(pool.emptyRarities || []).join(', ') || 'brak'} tone={Number(pool.emptyRarityCount) > 0 ? 'warning' : 'success'} />
                    <StatCard label="Współczynnik powtórzeń" value={`${Number(poolStats.repeatRatePercent || 0).toFixed(1)}%`} hint={`${formatNumber(poolStats.repeatCount)} / ${formatNumber(poolStats.totalRolls)} losowań`} />
                    <StatCard label="Fallbacki / puste pule" value={`${formatNumber(poolStats.fallbacksApplied)} / ${formatNumber(poolStats.emptyPoolErrors)}`} hint={`Fallback rzadkości: ${formatNumber(poolStats.rarityFallbacksApplied)}`} tone={Number(poolStats.emptyPoolErrors) > 0 ? 'warning' : 'default'} />
                  </div>
                  <div className="grid xl:grid-cols-2 gap-3">
                    <div className="panel p-4">
                      <h3 className="font-semibold text-sm mb-2">Rozkład puli wg rzadkości</h3>
                      <DataTable tableId="collection-pool-rarity" rows={RARITIES.map(([rarity, label]) => ({ rarity, label, available: Number((pool.availableByRarity || {})[rarity] || 0), total: Number((pool.allByRarity || {})[rarity] || 0), rolled: Number((poolStats.rarityDistribution || {})[rarity] || 0) }))} rowKey={(row: any) => row.rarity} columns={[
                        { key: 'label', header: 'Rzadkość', render: (row: any) => <span>{row.label} <code className="app-code">{row.rarity}</code></span> },
                        { key: 'available', header: 'Dostępne w puli', align: 'right', render: (row: any) => formatNumber(row.available) },
                        { key: 'total', header: 'Wszystkie w bazie', align: 'right', render: (row: any) => formatNumber(row.total) },
                        { key: 'rolled', header: 'Wylosowane (łącznie)', align: 'right', render: (row: any) => formatNumber(row.rolled) },
                      ]} emptyTitle="Brak danych" />
                    </div>
                    <div className="panel p-4">
                      <h3 className="font-semibold text-sm mb-2">Cache i synchronizacja</h3>
                      <div className="grid sm:grid-cols-2 gap-2 text-xs">
                        {[
                          ['Cache kart PNG', `${formatNumber(pool.cardPngCache?.entries)} / ${formatNumber(pool.cardPngCache?.maxEntries)} wpisów`],
                          ['Trafienia / chybienia kart', `${formatNumber(pool.cardPngCache?.hits)} / ${formatNumber(pool.cardPngCache?.misses)}`],
                          ['Ewiksje kart', formatNumber(pool.cardPngCache?.evictions)],
                          ['Wersja szablonu karty', String(pool.cardPngCache?.templateVersion || '—')],
                          ['TTL cache kart', `${formatNumber(pool.cardPngCache?.ttlSeconds)} s`],
                          ['Cache AniList', `${formatNumber(pool.cache?.anilist?.cacheSize)} / ${formatNumber(pool.cache?.anilist?.maxCache)} wpisów`],
                          ['AniList hit rate', `${Number(pool.cache?.anilist?.hitRate || 0).toFixed(1)}%`],
                          ['AniList ostatni błąd', String(pool.cache?.anilist?.lastError || '—')],
                          ['Ostatnia synchronizacja', pool.sync?.lastSyncAt ? formatDate(pool.sync.lastSyncAt, 'long') : '—'],
                          ['Czas synchronizacji', `${formatNumber(pool.sync?.lastSyncDurationMs)} ms`],
                          ['Ostatnio pobrane postacie', formatNumber(pool.sync?.lastSyncCount)],
                          ['Powód synchronizacji', String(pool.sync?.lastSyncReason || pool.sync?.lastSyncStatus || '—')],
                        ].map(([label, value]) => <div key={String(label)} className="flex items-center justify-between gap-2 border-b border-base-300/50 pb-1.5"><span className="text-base-content/55">{label}</span><span className="font-medium tabular-nums text-right break-all">{value}</span></div>)}
                      </div>
                    </div>
                  </div>
                  <div className="grid xl:grid-cols-2 gap-3">
                    <div className="panel p-4">
                      <h3 className="font-semibold text-sm mb-2">Najczęściej losowane postacie</h3>
                      <DataTable tableId="collection-pool-top" rows={poolStats.topCharacters || []} rowKey={(row: any) => String(row.characterId)} columns={[
                        { key: 'characterId', header: 'ID' },
                        { key: 'name', header: 'Postać' },
                        { key: 'count', header: 'Losowania', align: 'right', render: (row: any) => formatNumber(row.count) },
                      ]} emptyTitle="Brak historii losowań" emptyHint="Statystyki pochodzą z tabeli roll_history (odporna na restart)." />
                    </div>
                    <div className="panel p-4">
                      <h3 className="font-semibold text-sm mb-2">Czasy ostatnich losowań (ms)</h3>
                      <DataTable tableId="collection-pool-timings" rows={poolTimings} rowKey={(row: any, index: number) => `${row.rollId}-${index}`} columns={[
                        { key: 'rollId', header: 'Roll ID', render: (row: any) => <code className="app-code">{String(row.rollId).slice(0, 8)}</code> },
                        { key: 'characterId', header: 'Postać', render: (row: any) => `${row.characterId} • ${row.rarity}` },
                        { key: 'ackMs', header: 'Ack', align: 'right' }, { key: 'eligibilityMs', header: 'Eligibility', align: 'right' },
                        { key: 'dbReadMs', header: 'DB', align: 'right' }, { key: 'selectionMs', header: 'Wybór', align: 'right' },
                        { key: 'imageMs', header: 'Grafika', align: 'right' }, { key: 'renderMs', header: 'Render', align: 'right' },
                        { key: 'responseMs', header: 'Odpowiedź', align: 'right' }, { key: 'totalMs', header: 'Łącznie', align: 'right' },
                        { key: 'cacheHit', header: 'Cache', render: (row: any) => row.cacheHit ? <span className="badge badge-success badge-xs">hit</span> : <span className="badge badge-ghost badge-xs">miss</span> },
                        { key: 'fallback', header: 'Fallback / kontekst', render: (row: any) => <span className="text-[11px]">{row.fallback || row.rarityFallback || '—'} • pula {row.poolInitial}→{row.poolFiltered} • hist. {row.excludedHistory}, oferty {row.excludedActive}, własne {row.excludedOwn}, inni {row.excludedOthers}</span> },
                      ]} emptyTitle="Brak pomiarów" emptyHint="Pomiary pojawiają się po kolejnych losowaniach /losuj i „Losuj ponownie”." />
                    </div>
                  </div>
                </>
              )}
            </div>
          )}

          {tab === 'simulator' && (
            <div className="space-y-3">
              <div className="panel p-4 space-y-3">
                <h3 className="font-semibold text-sm flex items-center gap-1.5"><Play size={14} /> Symulator losowań (ten sam algorytm co produkcja)</h3>
                <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
                  <FormField label="Liczba losowań" description="Szybki wybór lub własna liczba w zakresie 1-100000.">
                    <div className="flex flex-wrap gap-1">
                      {[['100', '100'], ['1000', '1 000'], ['10000', '10 000'], ['custom', 'Własna']].map(([value, label]) => <button key={value} type="button" className={cx('btn btn-xs', simCount === value ? 'btn-primary' : 'btn-outline')} onClick={() => setSimCount(value)}>{label}</button>)}
                    </div>
                  </FormField>
                  {simCount === 'custom' && <FormField label="Własna liczba losowań (1-100000)"><input type="number" min={1} max={100000} className="input input-bordered input-sm" value={simCustom} onChange={event => setSimCustom(Math.max(1, Math.min(100000, Number(event.target.value) || 1)))} /></FormField>}
                  <FormField label="Typ puli (filtr)"><select className="select select-bordered select-sm" value={simFilter} onChange={event => setSimFilter(event.target.value)}><option value="all">Wszystkie</option><option value="waifu">Waifu</option><option value="husbando">Husbando</option><option value="anime">Anime</option><option value="manga">Manga</option></select></FormField>
                  <FormField label="Użytkownik (opcjonalnie)" description="ID użytkownika — symulator użyje jego historii, aktywnych ofert i własności tylko do odczytu (nic nie zapisze)."><input className="input input-bordered input-sm" value={simUser} onChange={event => setSimUser(event.target.value)} placeholder="np. 123456789012345678" /></FormField>
                  <FormField label="Seed (opcjonalnie)" description="Puste = prawdziwy generator losowy. Seed służy do powtarzalnych symulacji."><input className="input input-bordered input-sm" value={simSeed} onChange={event => setSimSeed(event.target.value.replace(/[^0-9]/g, ''))} placeholder="np. 42" /></FormField>
                  <div className="flex items-end"><button type="button" className="btn btn-primary btn-sm w-full" disabled={simBusy || !canManage} onClick={() => void runSimulation()}><Play size={14} /> {simBusy ? 'Symulacja…' : `Symuluj ${simCount === 'custom' ? formatNumber(simCustom) : formatNumber(Number(simCount))} losowań`}</button></div>
                </div>
                <Notice kind="info">Symulacja nie pobiera monet, nie zużywa limitów, nie tworzy ofert, nie zmienia własności ani historii użytkowników, nie generuje grafik i nie wysyła nic na Discord. Porównuje oczekiwane prawdopodobieństwa rzadkości (wagi) z rzeczywistym rozkładem.</Notice>
              </div>
              {simResult && (
                <>
                  <div className="grid grid-cols-2 md:grid-cols-3 xl:grid-cols-6 gap-2.5">
                    <StatCard label="Wylosowane" value={formatNumber(simResult.completed)} hint={`Żądano: ${formatNumber(simResult.rollCount)} • pula: ${formatNumber(simResult.poolSize)}`} />
                    <StatCard label="Unikalne postacie" value={formatNumber(simResult.uniqueCharacters)} tone="success" />
                    <StatCard label="Współczynnik powtórzeń" value={`${Number(simResult.repeatRatePercent || 0).toFixed(1)}%`} hint={`Powtórzenia: ${formatNumber(simResult.repeatCount)}`} tone={Number(simResult.repeatRatePercent || 0) > 50 ? 'warning' : 'default'} />
                    <StatCard label="Fallbacki" value={formatNumber(simResult.fallbacksApplied)} hint={`Rzadkości: ${formatNumber(simResult.rarityFallbacksApplied)}`} />
                    <StatCard label="Puste pule" value={formatNumber(simResult.emptyPoolFailures)} tone={Number(simResult.emptyPoolFailures) > 0 ? 'warning' : 'success'} />
                    <StatCard label="Czas symulacji" value={formatMs(simResult.durationMs)} hint={simResult.seed !== null && simResult.seed !== undefined ? `Seed: ${simResult.seed}` : 'Losowy seed'} />
                  </div>
                  <div className="grid xl:grid-cols-2 gap-3">
                    <div className="panel p-4">
                      <h3 className="font-semibold text-sm mb-2">Oczekiwane vs rzeczywiste prawdopodobieństwa rzadkości</h3>
                      <DataTable tableId="collection-simulator-rarity" rows={RARITIES.map(([rarity, label]) => { const entry = simResult.rarity?.[rarity] || {}; return { rarity, label, poolSize: entry.poolSize ?? 0, count: entry.count ?? 0, expected: Number(entry.expectedPercent ?? 0), actual: Number(entry.actualPercent ?? 0), diff: Math.round((Number(entry.actualPercent ?? 0) - Number(entry.expectedPercent ?? 0)) * 10) / 10 }; })} rowKey={(row: any) => row.rarity} columns={[
                        { key: 'label', header: 'Rzadkość', render: (row: any) => <span>{row.label} <code className="app-code">{row.rarity}</code></span> },
                        { key: 'poolSize', header: 'Pula', align: 'right', render: (row: any) => formatNumber(row.poolSize) },
                        { key: 'count', header: 'Trafienia', align: 'right', render: (row: any) => formatNumber(row.count) },
                        { key: 'expected', header: 'Oczekiwane %', align: 'right', render: (row: any) => `${row.expected.toFixed(1)}%` },
                        { key: 'actual', header: 'Rzeczywiste %', align: 'right', render: (row: any) => `${row.actual.toFixed(1)}%` },
                        { key: 'diff', header: 'Różnica', align: 'right', render: (row: any) => <span className={cx(Math.abs(row.diff) > 3 ? 'text-warning' : '')}>{row.diff > 0 ? '+' : ''}{row.diff.toFixed(1)} pp</span> },
                      ]} emptyTitle="Brak wyników" />
                    </div>
                    <div className="panel p-4">
                      <h3 className="font-semibold text-sm mb-2">Najczęściej wybierane postacie</h3>
                      <DataTable tableId="collection-simulator-top" rows={simResult.topCharacters || []} rowKey={(row: any) => String(row.characterId)} columns={[
                        { key: 'characterId', header: 'ID' },
                        { key: 'name', header: 'Postać' },
                        { key: 'count', header: 'Trafienia', align: 'right', render: (row: any) => formatNumber(row.count) },
                        { key: 'percent', header: 'Udział', align: 'right', render: (row: any) => `${Number(row.percent || 0).toFixed(2)}%` },
                      ]} emptyTitle="Brak wyników" />
                    </div>
                  </div>
                </>
              )}
            </div>
          )}

          {tab === 'card' && styleDraft && (
            <div className="grid xl:grid-cols-[minmax(0,1.1fr)_minmax(0,0.9fr)] gap-3">
              <div className="space-y-3">
                <SettingsSection title="Wymiary, układ i typografia" description="Karta jest generowana w pełnej rozdzielczości przez istniejący renderer PNG. Podgląd pochodzi z backendu i używa ograniczonej kolejki renderów.">
                  <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
                    <FormField label="Szerokość (px)"><input type="number" min={640} max={2000} className="input input-bordered input-sm" value={styleDraft.width ?? 1000} onChange={event => updateStyle({ width: Number(event.target.value) })} /></FormField>
                    <FormField label="Wysokość (px)"><input type="number" min={360} max={1400} className="input input-bordered input-sm" value={styleDraft.height ?? 600} onChange={event => updateStyle({ height: Number(event.target.value) })} /></FormField>
                    <FormField label="Układ portretu"><select className="select select-bordered select-sm" value={styleDraft.layout || 'portrait_left'} onChange={event => updateStyle({ layout: event.target.value })}><option value="portrait_left">Portret po lewej</option><option value="portrait_right">Portret po prawej</option></select></FormField>
                    <FormField label="Proporcja portretu" hint={`${Math.round(Number(styleDraft.portraitRatio ?? 0.336) * 100)}% szerokości`}><input type="range" min={0.2} max={0.48} step={0.005} className="range range-xs range-primary" value={styleDraft.portraitRatio ?? 0.336} onChange={event => updateStyle({ portraitRatio: Number(event.target.value) })} /></FormField>
                    <FormField label="Promień karty (px)"><input type="number" min={0} max={64} className="input input-bordered input-sm" value={styleDraft.cornerRadius ?? 22} onChange={event => updateStyle({ cornerRadius: Number(event.target.value) })} /></FormField>
                    <FormField label="Skala fontu" hint={`${Math.round(Number(styleDraft.fontScale ?? 1) * 100)}%`}><input type="range" min={0.7} max={1.5} step={0.01} className="range range-xs range-primary" value={styleDraft.fontScale ?? 1} onChange={event => updateStyle({ fontScale: Number(event.target.value) })} /></FormField>
                    <FormField label="Skala nagłówków" hint={`${Math.round(Number(styleDraft.titleScale ?? 1) * 100)}%`}><input type="range" min={0.7} max={1.5} step={0.01} className="range range-xs range-primary" value={styleDraft.titleScale ?? 1} onChange={event => updateStyle({ titleScale: Number(event.target.value) })} /></FormField>
                    <FormField label="Skala tekstu" hint={`${Math.round(Number(styleDraft.bodyScale ?? 1) * 100)}%`}><input type="range" min={0.7} max={1.5} step={0.01} className="range range-xs range-primary" value={styleDraft.bodyScale ?? 1} onChange={event => updateStyle({ bodyScale: Number(event.target.value) })} /></FormField>
                  </div>
                </SettingsSection>
                <SettingsSection title="Kolory karty" description="Kolory HEX #RRGGBB. Puste pole koloru akcentu/obramowania oznacza automatyczny kolor rzadkości.">
                  <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
                    <ColorField label="Tło: góra" value={styleDraft.backgroundTop || ''} fallback="#241A2B" onChange={value => updateStyle({ backgroundTop: value })} />
                    <ColorField label="Tło: dół" value={styleDraft.backgroundBottom || ''} fallback="#16141D" onChange={value => updateStyle({ backgroundBottom: value })} />
                    <ColorField label="Powierzchnia portretu" value={styleDraft.surfaceColor || ''} fallback="#1E1F22" onChange={value => updateStyle({ surfaceColor: value })} />
                    <ColorField label="Tekst główny" value={styleDraft.textColor || ''} fallback="#FFFFFF" onChange={value => updateStyle({ textColor: value })} />
                    <ColorField label="Tekst pomocniczy" value={styleDraft.mutedColor || ''} fallback="#C9CCD3" onChange={value => updateStyle({ mutedColor: value })} />
                    <ColorField label="Akcent (puste = rzadkość)" value={styleDraft.accentColor || ''} fallback="" onChange={value => updateStyle({ accentColor: value })} />
                    <ColorField label="Obramowanie (puste = rzadkość)" value={styleDraft.borderColor || ''} fallback="" onChange={value => updateStyle({ borderColor: value })} />
                  </div>
                </SettingsSection>
                <SettingsSection title="Style poszczególnych rzadkości" description="Akcent, obramowanie i opcjonalne nadpisanie tła karty dla każdej rzadkości.">
                  <div className="space-y-3">
                    {RARITIES.map(([rarity, label]) => {
                      const entry = { ...(defaultRarityStyles[rarity] || {}), ...((styleDraft.rarityStyles || {})[rarity] || {}) };
                      return (
                        <div key={rarity} className="rounded-lg border border-base-300 p-3">
                          <div className="text-xs font-semibold mb-2">{label} <span className="text-base-content/40 font-mono">({rarity})</span></div>
                          <div className="grid sm:grid-cols-2 lg:grid-cols-4 gap-2">
                            <ColorField label="Akcent" value={entry.accent || ''} fallback="#94A3B8" onChange={value => updateRarityStyle(rarity, 'accent', value)} />
                            <ColorField label="Obramowanie" value={entry.border || ''} fallback="" onChange={value => updateRarityStyle(rarity, 'border', value)} />
                            <ColorField label="Tło góra" value={entry.backgroundTop || ''} fallback="" onChange={value => updateRarityStyle(rarity, 'backgroundTop', value)} />
                            <ColorField label="Tło dół" value={entry.backgroundBottom || ''} fallback="" onChange={value => updateRarityStyle(rarity, 'backgroundBottom', value)} />
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </SettingsSection>
                <SettingsSection title="Widoczność informacji" description="Zaznacz, które elementy karty mają być renderowane.">
                  <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-2 text-xs">
                    {VISIBILITY_FIELDS.map(([key, label]) => (
                      <label key={key} className="flex items-center gap-2 cursor-pointer rounded border border-base-300 px-2.5 py-2">
                        <input type="checkbox" className="toggle toggle-sm toggle-primary" checked={styleDraft[key] !== false} onChange={event => updateStyle({ [key]: event.target.checked })} />
                        {label}
                      </label>
                    ))}
                  </div>
                </SettingsSection>
                <div className="flex flex-wrap items-center gap-2">
                  <button type="button" className="btn btn-primary btn-sm" disabled={savingStyle} onClick={() => void saveCardStyle()}><Save size={14} /> {savingStyle ? 'Zapisywanie…' : 'Zapisz styl karty'}</button>
                  <button type="button" className="btn btn-ghost btn-sm" onClick={() => { const reset = JSON.parse(JSON.stringify(defaults || {})); setStyleDraft(reset); pushToast('Wczytano domyślny styl karty — zapisz, aby utrwalić.', 'info'); void generatePreview(reset); }}><RotateCcw size={14} /> Domyślny styl</button>
                  <span className="text-[11px] text-base-content/45">Zmienia wyłącznie wygląd kart; dane kolekcji, salda i historia transakcji pozostają bez zmian.</span>
                </div>
              </div>
              <aside className="space-y-3 xl:sticky xl:top-16 h-max">
                <div className="panel p-4">
                  <div className="flex flex-wrap items-center justify-between gap-2 mb-2">
                    <h3 className="font-semibold text-sm flex items-center gap-1.5"><ImageIcon size={14} /> Podgląd wygenerowanej karty (backend)</h3>
                    <span className="badge badge-outline badge-xs">PNG • pełna rozdzielczość</span>
                  </div>
                  <div className="grid grid-cols-2 gap-2 mb-2">
                    <FormField label="Rzadkość podglądu"><select className="select select-bordered select-sm" value={previewRarity} onChange={event => setPreviewRarity(event.target.value)}>{RARITIES.map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select></FormField>
                    <FormField label="Status własności"><select className="select select-bordered select-sm" value={previewOwned ? 'owned' : 'free'} onChange={event => setPreviewOwned(event.target.value === 'owned')}><option value="free">Dostępna</option><option value="owned">Zajęta (z właścicielem)</option></select></FormField>
                  </div>
                  <div className="flex gap-2 mb-3">
                    <button type="button" className="btn btn-sm btn-outline grow" disabled={previewLoading} onClick={() => void generatePreview()}><Eye size={14} /> {previewLoading ? 'Generowanie…' : 'Generuj podgląd'}</button>
                  </div>
                  {previewUrl ? (
                    <div className="rounded-lg overflow-hidden border border-base-300 bg-base-300/30">
                      <img src={previewUrl} alt={`Podgląd karty postaci (${previewRarity})`} className="w-full h-auto block" />
                    </div>
                  ) : (
                    <EmptyState title="Brak podglądu" description="Kliknij „Generuj podgląd”, aby wyrenderować kartę po stronie backendu z bieżącymi ustawieniami (jeszcze niezapisanymi)." icon={<ImageIcon size={26} />} />
                  )}
                  <div className="text-[11px] text-base-content/50 mt-2">Podgląd korzysta z tego samego renderera co `/losuj` i przycisk „Losuj ponownie”. Grafiki są cache'owane, a liczba równoległych renderów jest ograniczona przez Runtime.</div>
                </div>
                <div className="panel p-4 text-xs space-y-1.5">
                  <div className="font-semibold text-sm mb-1">Aktywne ustawienia podglądu</div>
                  <div className="flex justify-between"><span>Wymiary</span><b>{styleDraft.width ?? 1000} × {styleDraft.height ?? 600} px</b></div>
                  <div className="flex justify-between"><span>Układ</span><b>{styleDraft.layout === 'portrait_right' ? 'Portret po prawej' : 'Portret po lewej'}</b></div>
                  <div className="flex justify-between"><span>Skala fontu</span><b>{Math.round(Number(styleDraft.fontScale ?? 1) * 100)}%</b></div>
                  <div className="flex justify-between"><span>Branding</span><b>{styleDraft.showBranding === false ? 'wyłączony' : 'Pookie-chan'}</b></div>
                </div>
              </aside>
            </div>
          )}

          {tab === 'settings' && settingsDraft && (
            <div className="space-y-3">
              <SettingsSection title="Losowania, cooldowny, limity i karty" description="Wszystkie timestampy są przechowywane w UTC; strefa czasowa służy wyłącznie do wyrównania okresu odnowienia limitu i prezentacji. Zapis przez PATCH /collection z wersjonowaniem konfiguracji i audytem." actions={<button type="button" className="btn btn-primary btn-sm" onClick={() => void saveSettings()}><Save size={14} /> Zapisz</button>}>
                <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
                  {metaEntries.map(([key, value]) => {
                    const meta = SETTING_META[key];
                    if (meta.type === 'boolean') return <label key={key} className="flex items-start gap-2 text-xs cursor-pointer rounded border border-base-300 px-2.5 py-2"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={Boolean(value)} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.checked })} /><span><b>{meta.label}</b>{meta.description && <span className="block text-base-content/50 mt-0.5">{meta.description}</span>}</span></label>;
                    if (meta.type === 'select') return <FormField key={key} label={meta.label} description={meta.description}><select className="select select-bordered select-sm" value={String(value ?? '')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value })}>{(meta.options || []).map(([optionValue, optionLabel]) => <option key={optionValue} value={optionValue}>{optionLabel}</option>)}</select></FormField>;
                    if (meta.type === 'list') return <FormField key={key} label={meta.label} description={meta.description}><input className="input input-bordered input-sm" value={Array.isArray(value) ? value.join(', ') : String(value ?? '')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>;
                    if (meta.type === 'number') return <FormField key={key} label={meta.label} description={meta.description}><input type="number" step={meta.step ?? 1} min={meta.min} max={meta.max} className="input input-bordered input-sm" value={Number(value ?? 0)} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: Number(event.target.value) })} /></FormField>;
                    return <FormField key={key} label={meta.label} description={meta.description}><input className="input input-bordered input-sm" value={String(value ?? '')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value })} /></FormField>;
                  })}
                </div>
              </SettingsSection>
              {otherEntries.length > 0 && (
                <SettingsSection title="Pozostałe ustawienia modułu" description="Zaawansowane pola konfiguracji Anime Collection.">
                  <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
                    {otherEntries.map(([key, value]) => {
                      if (Array.isArray(value)) return <FormField key={key} label={humanizeKey(key)}><input className="input input-bordered input-sm" value={value.join(', ')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value.split(',').map(item => item.trim()).filter(Boolean) })} /></FormField>;
                      if (typeof value === 'boolean') return <label key={key} className="flex items-center gap-2 text-xs pt-5 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={value} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.checked })} /> {humanizeKey(key)}</label>;
                      if (typeof value === 'number') return <FormField key={key} label={humanizeKey(key)}><input type="number" step="any" className="input input-bordered input-sm" value={value} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: Number(event.target.value) })} /></FormField>;
                      if (value && typeof value === 'object') return null;
                      return <FormField key={key} label={humanizeKey(key)}><input className="input input-bordered input-sm" value={String(value ?? '')} onChange={event => setSettingsDraft({ ...settingsDraft, [key]: event.target.value })} /></FormField>;
                    })}
                  </div>
                </SettingsSection>
              )}
            </div>
          )}
        </>
      )}
    </div>
  );
}
