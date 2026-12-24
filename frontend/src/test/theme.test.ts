import { describe, expect, it } from 'vitest';
import {
  DEFAULT_DARK, DEFAULT_LIGHT, DEFAULT_PREFERENCES, contrastRatio, exportTheme, hexToOklch, mergePreferences,
  normalizeHex, oklchVariable, parseThemeImport, pickContentColor, resolvePalette, validatePaletteContrast,
} from '../lib/theme';

describe('theme engine', () => {
  it('normalizuje HEX i odrzuca nieprawidłowe wartości', () => {
    expect(normalizeHex('#ee266f')).toBe('#EE266F');
    expect(normalizeHex('#abc')).toBe('#AABBCC');
    expect(normalizeHex('invalid', '#123456')).toBe('#123456');
  });

  it('konwertuje HEX do OKLCH w formacie daisyUI', () => {
    const [l, c, h] = hexToOklch('#FFFFFF');
    expect(l).toBeGreaterThan(0.99);
    expect(c).toBeLessThan(0.01);
    expect(oklchVariable('#EE266F')).toMatch(/^\d+\.\d+% \d+\.\d+ \d+\.\d+$/);
    expect(h).toBeGreaterThanOrEqual(0);
  });

  it('wybiera czytelny kolor treści na podstawie kontrastu', () => {
    expect(pickContentColor('#101119')).toBe('#FFFFFF');
    expect(pickContentColor('#FFFFFF')).toBe('#101119');
    expect(contrastRatio('#000000', '#FFFFFF')).toBeCloseTo(21, 0);
  });

  it('łączy preferencje z domyślnymi i paletą trybu', () => {
    const prefs = mergePreferences({ themeMode: 'dark', dark: { primary: '#112233' } });
    const palette = resolvePalette(prefs, 'dark');
    expect(prefs.themeMode).toBe('dark');
    expect(palette.primary).toBe('#112233');
    expect(palette.background).toBe(DEFAULT_DARK.background);
    expect(resolvePalette(prefs, 'light').background).toBe(DEFAULT_LIGHT.background);
  });

  it('wykrywa problemy kontrastu i nie zgłasza ich dla domyślnej palety', () => {
    expect(validatePaletteContrast(DEFAULT_DARK, 'dark')).toEqual([]);
    const bad = validatePaletteContrast({ ...DEFAULT_DARK, primary: '#EE266F', primaryContent: '#EE266F' }, 'dark');
    expect(bad.length).toBeGreaterThan(0);
  });

  it('eksportuje i importuje motyw tylko z bezpiecznych pól', () => {
    const text = exportTheme(DEFAULT_PREFERENCES);
    const parsed = parseThemeImport(text);
    expect(parsed.themeMode).toBe('system');
    expect(parsed.fontFamily).toBe('Plus Jakarta Sans');
    const unsafe = parseThemeImport(JSON.stringify({ preferences: { themeMode: 'dark', token: 'secret', dashboardWidgets: ['x'] } }));
    expect(unsafe.themeMode).toBe('dark');
    expect((unsafe as any).token).toBeUndefined();
    expect((unsafe as any).dashboardWidgets).toBeUndefined();
  });
});
