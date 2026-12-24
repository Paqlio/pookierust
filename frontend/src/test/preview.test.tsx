import React from 'react';
import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { DiscordComponentPreview, countPreviewComponents, itemPreviewMessage, validatePreviewMessage } from '../components/ComponentPreview';
import { Pagination, StatCard, StatusIndicator } from '../components/ui';

describe('Discord Components V2 preview', () => {
  it('liczy komponenty zagnieżdżone i waliduje limity', () => {
    const message = itemPreviewMessage({ name: 'Test', rarity: 'rare', effects: [{ type: 'GRANT_XP_BOOST', value: 0.5 }], usable: true });
    expect(countPreviewComponents(message)).toBeGreaterThan(3);
    expect(validatePreviewMessage(message)).toEqual([]);
    const tooMany = { containers: [{ components: Array.from({ length: 41 }, () => ({ type: 'text' as const, content: 'x' })) }] };
    expect(validatePreviewMessage(tooMany).some(error => error.includes('40'))).toBe(true);
    const badRow = { containers: [{ components: [{ type: 'actionRow' as const, components: Array.from({ length: 6 }, () => ({ type: 'button' as const, label: 'x' })) }] }] };
    expect(validatePreviewMessage(badRow).some(error => error.includes('ActionRow'))).toBe(true);
    const badSelect = { containers: [{ components: [{ type: 'select' as const, options: [] }] }] };
    expect(validatePreviewMessage(badSelect).some(error => error.includes('Select menu'))).toBe(true);
  });

  it('renderuje podgląd wiadomości i tryby urządzenia', () => {
    const message = itemPreviewMessage({ name: 'Booster XP', rarity: 'epic', effects: [{ type: 'GRANT_XP_BOOST', value: 0.5, duration: 3600 }], usable: true });
    render(<DiscordComponentPreview message={message} />);
    expect(screen.getByText(/Booster XP/)).toBeInTheDocument();
    expect(screen.getByText(/40 komponentów/)).toBeInTheDocument();
  });
});

describe('współdzielone komponenty UI', () => {
  it('renderuje StatCard, StatusIndicator i Pagination', () => {
    render(<div><StatCard label="Test" value="42" hint="opis" /><StatusIndicator status="healthy" /><Pagination page={2} pageSize={10} total={35} onPageChange={() => {}} /></div>);
    expect(screen.getByText('Test')).toBeInTheDocument();
    expect(screen.getByText('42')).toBeInTheDocument();
    expect(screen.getByText('Healthy')).toBeInTheDocument();
    expect(screen.getByText('Strona 2 / 4')).toBeInTheDocument();
  });
});
