import { describe, expect, it } from 'vitest';
import { NAV_GROUPS, breadcrumbsFor, canAccess, findNavItem } from '../lib/nav';

describe('nawigacja dashboardu', () => {
  it('każda podstrona ma unikalną ścieżkę i identyfikator', () => {
    const items = NAV_GROUPS.flatMap(group => group.items);
    const ids = new Set(items.map(item => item.id));
    const paths = new Set(items.map(item => item.path));
    expect(ids.size).toBe(items.length);
    expect(paths.size).toBe(items.length);
  });

  it('respektuje uprawnienia przy dostępie do podstron', () => {
    const economy = findNavItem('/economy');
    expect(economy).toBeDefined();
    expect(canAccess(economy!, ['commands.manage'])).toBe(true);
    expect(canAccess(economy!, ['dashboard.view'])).toBe(false);
    const overview = findNavItem('/');
    expect(canAccess(overview!, ['dashboard.view'])).toBe(true);
  });

  it('zawiera Command Management i Message Template Studio', () => {
    expect(findNavItem('/commands')?.permission).toBe('commands.manage');
    expect(findNavItem('/templates')?.permission).toBe('config.view');
    const system = breadcrumbsFor('/templates', 'Pookie');
    expect(system.map(crumb => crumb.label)).toEqual(['Pookie', 'System', 'Message Templates']);
  });

  it('znajduje podstronę po ścieżce i buduje breadcrumbs', () => {
    expect(findNavItem('/progression/auctions')?.label).toBe('Auction House');
    expect(findNavItem('/unknown')?.id).toBeUndefined();
    const crumbs = breadcrumbsFor('/progression/quest-builder', 'Pookie');
    expect(crumbs.map(crumb => crumb.label)).toEqual(['Pookie', 'Economy', 'Quest Builder']);
  });
});
