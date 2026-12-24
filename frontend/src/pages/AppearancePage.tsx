import React, { useEffect, useMemo, useRef, useState } from 'react';
import { CheckCircle2, Download, Eye, Palette as PaletteIcon, Plus, RefreshCw, RotateCcw, Save, Trash2, Upload, X } from 'lucide-react';
import { useApp } from '../lib/store';
import {
  DEFAULT_DARK, DEFAULT_LIGHT, PALETTE_KEYS, THEME_PRESETS, applyTheme, exportTheme, mergePreferences,
  normalizeHex, parseThemeImport, validatePaletteContrast,
} from '../lib/theme';
import type { DashboardPreferences, Palette, ThemeRecord } from '../lib/types';
import { cx, downloadFile } from '../lib/format';
import { ConfirmDialog, FormField, LoadingState, Notice, PageHeader, SettingsSection } from '../components/ui';

const FONT_OPTIONS = ['Plus Jakarta Sans', 'Inter', 'Manrope', 'DM Sans', 'Geist', 'Lexend Deca', 'System Default'];

export function AppearancePage() {
  const { preferences, themes, preferencesLoading, preferencesSaving, preferencesError, updatePreferences, replacePreferences, saveTheme, deleteTheme, resetPreferences, pushToast } = useApp();
  const [draft, setDraft] = useState<DashboardPreferences>(() => mergePreferences(preferences));
  const [paletteMode, setPaletteMode] = useState<'dark' | 'light'>('dark');
  const [themeName, setThemeName] = useState('');
  const [importOpen, setImportOpen] = useState(false);
  const [importText, setImportText] = useState('');
  const [resetOpen, setResetOpen] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<ThemeRecord | null>(null);
  const preferencesRef = useRef(preferences);
  preferencesRef.current = preferences;
  const dirty = JSON.stringify(draft) !== JSON.stringify(preferences);

  useEffect(() => { setDraft(mergePreferences(preferences)); }, [preferences]);
  useEffect(() => {
    applyTheme(draft);
  }, [draft]);
  useEffect(() => () => { applyTheme(preferencesRef.current); }, []);

  if (preferencesLoading) return <LoadingState label="Wczytywanie preferencji…" />;
  const palette: Palette = paletteMode === 'dark' ? draft.dark : draft.light;
  const fallback = paletteMode === 'dark' ? DEFAULT_DARK : DEFAULT_LIGHT;
  const mergedPalette = { ...fallback, ...palette } as Required<Palette>;
  const warnings = validatePaletteContrast(mergedPalette, paletteMode);
  const update = (patch: Partial<DashboardPreferences>) => setDraft(prev => ({ ...prev, ...patch }));
  const updatePalette = (key: keyof Palette, value: string) => {
    const map = paletteMode === 'dark' ? 'dark' : 'light';
    setDraft(prev => ({ ...prev, [map]: { ...prev[map], [key]: normalizeHex(value, fallback[key] || '#EE266F') } }));
  };
  const applyPreset = (theme: ThemeRecord) => {
    setDraft(prev => ({ ...prev, light: { ...(theme.light || {}) }, dark: { ...(theme.dark || {}) }, activeThemeId: theme.id }));
  };
  const saveAll = async () => {
    const patch: Partial<DashboardPreferences> = { ...draft };
    delete (patch as any).revision;
    delete (patch as any).updatedAt;
    const ok = await replacePreferences(patch);
    if (ok) pushToast('Zapisano ustawienia personalizacji na koncie.', 'success');
  };
  const saveAsTheme = async () => {
    if (!themeName.trim()) { pushToast('Podaj nazwę motywu.', 'error'); return; }
    const saved = await saveTheme({ name: themeName.trim(), light: draft.light, dark: draft.dark });
    if (saved) { setThemeName(''); pushToast(`Zapisano motyw „${saved.name}”.`, 'success'); }
  };
  const applySavedTheme = (theme: ThemeRecord) => {
    setDraft(prev => ({ ...prev, light: { ...theme.light }, dark: { ...theme.dark }, activeThemeId: theme.id }));
  };
  const removeTheme = async () => {
    if (!deleteTarget) return;
    if (await deleteTheme(deleteTarget.id)) pushToast('Usunięto motyw.', 'success');
    setDeleteTarget(null);
  };
  const exportCurrent = () => downloadFile('pookie-theme.json', exportTheme(draft));
  const importTheme = () => {
    try {
      const patch = parseThemeImport(importText);
      setDraft(prev => mergePreferences({ ...prev, ...patch }));
      setImportOpen(false); setImportText(''); pushToast('Zaimportowano motyw — zapisz zmiany, aby utrwalić je na koncie.', 'info');
    } catch (error) { pushToast(error instanceof Error ? error.message : 'Nieprawidłowy plik motywu.', 'error'); }
  };
  const resetAll = async () => { await resetPreferences(); setResetOpen(false); pushToast('Przywrócono domyślne ustawienia wyglądu.', 'success'); };

  return (
    <div>
      <PageHeader title="Personalization Studio" description="Pełna personalizacja kolorów, typografii, zaokrągleń, gęstości, szerokości sidebara, animacji i układu. Preferencje są zapisywane na koncie użytkownika z ochroną przed konfliktem wersji."
        actions={<>
          <button type="button" className="btn btn-sm btn-outline" onClick={exportCurrent}><Download size={14} /> Eksport motywu</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={() => setImportOpen(true)}><Upload size={14} /> Import motywu</button>
          <button type="button" className="btn btn-sm btn-outline" onClick={() => setResetOpen(true)}><RotateCcw size={14} /> Przywróć domyślne</button>
        </>} />
      {preferencesError && <Notice kind="warning">{preferencesError}</Notice>}
      {dirty && <Notice kind="info">Masz niezapisane zmiany wyglądu — podgląd działa na żywo, ale zmiany znikną po odświeżeniu bez zapisu.</Notice>}
      <div className="grid xl:grid-cols-[minmax(0,1.15fr)_minmax(0,0.85fr)] gap-3">
        <div className="space-y-3">
          <SettingsSection title="Kolory i tokeny motywu" description="Każdy kolor można ustawić niezależnie dla trybu jasnego i ciemnego. Wartości są zapisywane jako HEX i konwertowane do OKLCH dla tokenów daisyUI.">
            <div className="flex flex-wrap items-center justify-between gap-2 mb-3">
              <div className="tabs tabs-boxed bg-base-300 p-0.5"><button type="button" className={cx('tab tab-xs', paletteMode === 'dark' && 'tab-active')} onClick={() => setPaletteMode('dark')}>Paleta ciemna</button><button type="button" className={cx('tab tab-xs', paletteMode === 'light' && 'tab-active')} onClick={() => setPaletteMode('light')}>Paleta jasna</button></div>
              <div className="flex gap-1.5"><button type="button" className="btn btn-ghost btn-xs" onClick={() => update({ [paletteMode]: { ...(paletteMode === 'dark' ? DEFAULT_DARK : DEFAULT_LIGHT) } })}><RotateCcw size={11} /> Resetuj tę paletę</button></div>
            </div>
            <div className="grid sm:grid-cols-2 gap-2.5">
              {PALETTE_KEYS.map(([key, label, description]) => {
                const value = mergedPalette[key] || '#EE266F';
                return (
                  <div key={key} className="rounded-lg border border-base-300 p-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <div><div className="text-xs font-medium">{label}</div><div className="text-[10px] text-base-content/45">{description}</div></div>
                      <input type="color" className="w-9 h-8 rounded border border-base-300 cursor-pointer" value={/^#[0-9a-fA-F]{6}$/.test(value) ? value : '#EE266F'} onChange={event => updatePalette(key, event.target.value)} aria-label={`Kolor ${label}`} />
                    </div>
                    <div className="flex items-center gap-1.5 mt-1.5">
                      <input className="input input-bordered input-xs font-mono" value={palette[key] || value} onChange={event => { const raw = event.target.value; const map = paletteMode; setDraft(prev => ({ ...prev, [map]: { ...prev[map], [key]: raw.toUpperCase() } })); }} onBlur={event => updatePalette(key, event.target.value)} aria-label={`HEX ${label}`} maxLength={7} />
                      <button type="button" className="btn btn-ghost btn-xs" onClick={() => updatePalette(key, fallback[key] || '#EE266F')}>Domyślny</button>
                    </div>
                  </div>
                );
              })}
            </div>
            {warnings.length > 0 && <div className="mt-3 space-y-1">{warnings.map(warning => <Notice key={warning} kind="warning">{warning}</Notice>)}</div>}
            {warnings.length === 0 && <div className="mt-3"><Notice kind="success">Kontrast palety spełnia minimalne progi WCAG dla kluczowych par kolorów.</Notice></div>}
          </SettingsSection>

          <SettingsSection title="Presety i zapisane motywy" description="Gotowe presety oraz własne motywy zapisane na koncie (do 20).">
            <div className="text-xs font-semibold mb-1.5">Presety</div>
            <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-2 mb-4">
              {THEME_PRESETS.map(preset => (
                <button key={preset.id} type="button" className={cx('rounded-lg border p-2.5 text-left hover:border-primary', draft.activeThemeId === preset.id ? 'border-primary' : 'border-base-300')} onClick={() => applyPreset(preset)}>
                  <div className="flex items-center gap-1.5 mb-1.5">{(preset.dark ? ['primary', 'secondary', 'accent', 'background'] : []).map(key => <span key={key} className="w-4 h-4 rounded" style={{ background: String((preset.dark as any)?.[key] || '#EE266F') }} />)}</div>
                  <div className="text-xs font-medium">{preset.name}</div>
                  <div className="text-[10px] text-base-content/45">Kliknij, aby zastosować podgląd</div>
                </button>
              ))}
            </div>
            <div className="text-xs font-semibold mb-1.5">Twoje motywy ({themes.length}/20)</div>
            {themes.length === 0 ? <div className="text-xs text-base-content/45 mb-3">Nie masz jeszcze zapisanych motywów. Ustaw kolory i zapisz je poniżej.</div> : (
              <div className="grid sm:grid-cols-2 gap-2 mb-3">
                {themes.map(theme => (
                  <div key={theme.id} className={cx('rounded-lg border p-2.5 flex items-center gap-2', draft.activeThemeId === theme.id ? 'border-primary' : 'border-base-300')}>
                    <button type="button" className="grow text-left min-w-0" onClick={() => applySavedTheme(theme)}>
                      <div className="flex gap-1 mb-1">{(['primary', 'secondary', 'accent', 'background'] as const).map(key => <span key={key} className="w-3.5 h-3.5 rounded" style={{ background: String((theme.dark as any)?.[key] || '#EE266F') }} />)}</div>
                      <div className="text-xs font-medium truncate">{theme.name}</div>
                      <div className="text-[10px] text-base-content/40">Kliknij, aby wczytać do edycji</div>
                    </button>
                    <button type="button" className="btn btn-ghost btn-xs btn-square text-error" onClick={() => setDeleteTarget(theme)} aria-label={`Usuń motyw ${theme.name}`}><Trash2 size={12} /></button>
                  </div>
                ))}
              </div>
            )}
            <div className="flex flex-wrap gap-2">
              <input className="input input-bordered input-sm grow max-w-64" placeholder="Nazwa nowego motywu" value={themeName} onChange={event => setThemeName(event.target.value)} />
              <button type="button" className="btn btn-sm btn-outline" onClick={() => void saveAsTheme()}><Plus size={14} /> Zapisz bieżące kolory jako motyw</button>
            </div>
          </SettingsSection>

          <SettingsSection title="Typografia, układ i interakcje">
            <div className="grid sm:grid-cols-2 lg:grid-cols-3 gap-3">
              <FormField label="Tryb motywu"><select className="select select-bordered select-sm" value={draft.themeMode} onChange={event => update({ themeMode: event.target.value as any })}><option value="system">Systemowy</option><option value="dark">Ciemny</option><option value="light">Jasny</option></select></FormField>
              <FormField label="Font główny"><select className="select select-bordered select-sm" value={draft.fontFamily} onChange={event => update({ fontFamily: event.target.value })}>{FONT_OPTIONS.map(font => <option key={font} value={font}>{font}</option>)}</select></FormField>
              <FormField label="Font mono"><select className="select select-bordered select-sm" value={draft.monoFont} onChange={event => update({ monoFont: event.target.value })}><option value="JetBrains Mono">JetBrains Mono</option><option value="System Mono">System Mono</option></select></FormField>
              <FormField label="Rozmiar tekstu" hint={`${Math.round(draft.fontScale * 100)}%`}><input type="range" min={0.85} max={1.3} step={0.01} className="range range-xs range-primary" value={draft.fontScale} onChange={event => update({ fontScale: Number(event.target.value) })} /></FormField>
              <FormField label="Skala nagłówków" hint={`${Math.round(draft.headingScale * 100)}%`}><input type="range" min={0.85} max={1.3} step={0.01} className="range range-xs range-primary" value={draft.headingScale} onChange={event => update({ headingScale: Number(event.target.value) })} /></FormField>
              <FormField label="Szerokość sidebara" hint={`${draft.sidebarWidth} px`}><input type="range" min={220} max={300} step={2} className="range range-xs range-primary" value={draft.sidebarWidth} onChange={event => update({ sidebarWidth: Number(event.target.value) })} /></FormField>
              <FormField label="Promień kart" hint={`${draft.cardRadius} px`}><input type="range" min={0} max={24} step={1} className="range range-xs range-primary" value={draft.cardRadius} onChange={event => update({ cardRadius: Number(event.target.value) })} /></FormField>
              <FormField label="Promień przycisków" hint={`${draft.buttonRadius} px`}><input type="range" min={0} max={16} step={1} className="range range-xs range-primary" value={draft.buttonRadius} onChange={event => update({ buttonRadius: Number(event.target.value) })} /></FormField>
              <FormField label="Promień pól" hint={`${draft.inputRadius} px`}><input type="range" min={0} max={16} step={1} className="range range-xs range-primary" value={draft.inputRadius} onChange={event => update({ inputRadius: Number(event.target.value) })} /></FormField>
              <FormField label="Gęstość interfejsu"><select className="select select-bordered select-sm" value={draft.density} onChange={event => update({ density: event.target.value as any })}><option value="compact">Kompaktowa</option><option value="default">Standardowa</option><option value="comfortable">Komfortowa</option></select></FormField>
              <FormField label="Styl obramowań"><select className="select select-bordered select-sm" value={draft.borderStyle} onChange={event => update({ borderStyle: event.target.value, borders: event.target.value !== 'none' })}><option value="solid">Ciągłe</option><option value="dashed">Przerywane</option><option value="none">Brak</option></select></FormField>
              <FormField label="Intensywność animacji"><select className="select select-bordered select-sm" value={draft.animations} onChange={event => update({ animations: event.target.value as any })}><option value="full">Pełne</option><option value="limited">Ograniczone</option><option value="off">Wyłączone</option></select></FormField>
              <FormField label="Cień elementów" hint={`${Math.round(draft.shadowIntensity * 100)}%`}><input type="range" min={0} max={2} step={0.05} className="range range-xs range-primary" value={draft.shadowIntensity} onChange={event => update({ shadowIntensity: Number(event.target.value) })} /></FormField>
              <FormField label="Skala ikon" hint={`${Math.round(draft.iconScale * 100)}%`}><input type="range" min={0.85} max={1.25} step={0.01} className="range range-xs range-primary" value={draft.iconScale} onChange={event => update({ iconScale: Number(event.target.value) })} /></FormField>
              <FormField label="Preferowany układ dashboardu"><select className="select select-bordered select-sm" value={draft.dashboardLayout} onChange={event => update({ dashboardLayout: event.target.value as any })}><option value="default">Domyślny</option><option value="compact">Kompaktowy</option><option value="wide">Szeroki</option></select></FormField>
            </div>
            <div className="flex flex-wrap gap-3 mt-3 text-xs">
              <label className="flex items-center gap-2 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={draft.sidebarCompact} onChange={event => update({ sidebarCompact: event.target.checked })} /> Kompaktowy sidebar</label>
              <label className="flex items-center gap-2 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={draft.sidebarCollapsed} onChange={event => update({ sidebarCollapsed: event.target.checked })} /> Zwiń sidebar</label>
              <label className="flex items-center gap-2 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={draft.borders} onChange={event => update({ borders: event.target.checked })} /> Obramowania</label>
              <label className="flex items-center gap-2 cursor-pointer"><input type="checkbox" className="toggle toggle-sm toggle-primary" checked={draft.chartAnimations} onChange={event => update({ chartAnimations: event.target.checked })} /> Animacje wykresów</label>
            </div>
          </SettingsSection>
        </div>
        <aside className="space-y-3 xl:sticky xl:top-16 h-max">
          <div className="panel p-4">
            <div className="flex items-center justify-between gap-2 mb-2"><h3 className="font-semibold text-sm flex items-center gap-1.5"><Eye size={14} /> Podgląd na żywo</h3><span className="badge badge-outline badge-xs">{paletteMode === 'dark' ? 'ciemny' : 'jasny'} podgląd tokenów</span></div>
            <div className="grid grid-cols-2 gap-2 text-xs">
              <button type="button" className="btn btn-primary btn-sm">Primary</button>
              <button type="button" className="btn btn-secondary btn-sm">Secondary</button>
              <button type="button" className="btn btn-accent btn-sm">Accent</button>
              <button type="button" className="btn btn-outline btn-sm">Outline</button>
            </div>
            <div className="mt-3 panel-subtle p-3 text-xs space-y-2">
              <div className="font-semibold">Przykładowa karta</div>
              <div className="text-base-content/60">Tekst pomocniczy w zmienionej typografii i gęstości interfejsu.</div>
              <div className="input input-bordered input-sm flex items-center px-2">Przykładowe pole formularza</div>
              <div className="flex flex-wrap gap-1.5"><span className="badge badge-primary badge-sm">Primary</span><span className="badge badge-success badge-sm">Success</span><span className="badge badge-warning badge-sm">Warning</span><span className="badge badge-error badge-sm">Error</span><span className="badge badge-info badge-sm">Info</span></div>
              <div className="app-progress"><span style={{ width: '64%' }} /></div>
            </div>
          </div>
          <div className="panel p-4 text-xs">
            <div className="font-semibold text-sm mb-2 flex items-center gap-1.5"><PaletteIcon size={14} /> Kontrast aktywnej palety</div>
            {warnings.length === 0 ? <div className="flex items-center gap-1.5 text-success"><CheckCircle2 size={14} /> Brak ostrzeżeń kontrastu.</div> : <ul className="space-y-1 text-warning">{warnings.map(warning => <li key={warning}>• {warning}</li>)}</ul>}
            <div className="text-[10px] text-base-content/45 mt-2">Kontrast liczony wg względnej luminancji WCAG dla par kolorów w wybranej palecie.</div>
          </div>
          <div className="app-sticky-save flex flex-wrap items-center gap-2">
            <button type="button" className="btn btn-primary btn-sm" disabled={!dirty || preferencesSaving} onClick={() => void saveAll()}><Save size={14} /> {preferencesSaving ? 'Zapisywanie…' : 'Zapisz na koncie'}</button>
            <button type="button" className="btn btn-ghost btn-sm" disabled={!dirty} onClick={() => { setDraft(mergePreferences(preferences)); applyTheme(preferences); }}>Odrzuć zmiany</button>
            {dirty && <span className="badge badge-warning badge-sm">Niezapisane</span>}
          </div>
        </aside>
      </div>
      <ConfirmDialog open={resetOpen} title="Przywróć domyślne ustawienia wyglądu" description="Wszystkie kolory, typografia, układ i ulubione ustawienia wyglądu zostaną zresetowane na koncie. Dane modułów nie są zmieniane." confirmLabel="Przywróć domyślne" busy={preferencesSaving} onConfirm={() => void resetAll()} onCancel={() => setResetOpen(false)} />
      <ConfirmDialog open={Boolean(deleteTarget)} title="Usuń zapisany motyw" confirmLabel="Usuń motyw" onConfirm={() => void removeTheme()} onCancel={() => setDeleteTarget(null)} description={deleteTarget ? `Usunąć motyw „${deleteTarget.name}”?` : ''} />
      <ConfirmDialog open={importOpen} tone="primary" title="Import motywu (JSON)" confirmLabel="Importuj" onConfirm={importTheme} onCancel={() => setImportOpen(false)}>
        <textarea className="textarea textarea-bordered textarea-sm font-mono w-full min-h-40 mt-2" value={importText} onChange={event => setImportText(event.target.value)} placeholder="Wklej wyeksportowany motyw JSON" />
      </ConfirmDialog>
    </div>
  );
}
