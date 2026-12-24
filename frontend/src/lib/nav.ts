import type { LucideIcon } from 'lucide-react';
import {
  Activity, BarChart3, Bell, Bot, BookOpen, Boxes, Bug, CalendarClock, ClipboardList, Coins,
  Cpu, ExternalLink, FlaskConical, Gavel, Gift, History, LayoutDashboard, ListChecks, Lock,
  MessageSquare, Package, Palette, Pencil, Receipt, ScrollText, Settings, Shield, ShieldCheck,
  Sparkles, Stethoscope, Store, Terminal, Trophy, UserCog, Users, Wallet, Workflow, Wrench,
} from 'lucide-react';

export interface NavItem {
  id: string;
  label: string;
  path: string;
  icon: LucideIcon;
  permission?: string;
  description: string;
  keywords?: string[];
  external?: boolean;
}

export interface NavGroup {
  id: string;
  label: string;
  items: NavItem[];
}

export const NAV_GROUPS: NavGroup[] = [
  {
    id: 'workspace', label: 'Workspace',
    items: [
      { id: 'overview', label: 'Overview', path: '/', icon: LayoutDashboard, permission: 'dashboard.view', description: 'Personalizowany przegląd serwera i bota.' },
      { id: 'activity', label: 'Activity', path: '/activity', icon: Activity, permission: 'dashboard.view', description: 'Globalna oś czasu zdarzeń: audyt, ekonomia, aukcje, zadania i moderacja.' },
      { id: 'analytics', label: 'Analytics', path: '/analytics', icon: BarChart3, permission: 'analytics.view', description: 'Analityka aktywności, członków, wiadomości, voice i retencji.' },
      { id: 'notifications', label: 'Notifications', path: '/notifications', icon: Bell, permission: 'dashboard.view', description: 'Centrum powiadomień dashboardu i bota.' },
    ],
  },
  {
    id: 'community', label: 'Community',
    items: [
      { id: 'members', label: 'Members', path: '/members', icon: Users, permission: 'users.view', description: 'Członkowie serwera z uniwersalnym inspektorem użytkownika.', keywords: ['users', 'uzytkownicy'] },
      { id: 'leveling', label: 'Leveling', path: '/leveling', icon: Trophy, permission: 'leveling.view', description: 'Poziomy, XP tekstowe i voice, rankingi.' },
      { id: 'collection', label: 'Anime Collection', path: '/anime', icon: Sparkles, permission: 'commands.manage', description: 'Kolekcja postaci anime, losowania, wymiany i ustawienia.', keywords: ['anime', 'postacie', 'kolekcja'] },
    ],
  },
  {
    id: 'economy', label: 'Economy',
    items: [
      { id: 'economy', label: 'Economy Overview', path: '/economy', icon: Wallet, permission: 'commands.manage', description: 'Podaż pieniądza, konta, transakcje, sklep i rynek.' },
      { id: 'transactions', label: 'Transactions', path: '/economy/transactions', icon: Receipt, permission: 'commands.manage', description: 'Historia transakcji ekonomii i eksport danych.' },
      { id: 'shop', label: 'Shop', path: '/economy/shop', icon: Store, permission: 'commands.manage', description: 'Produkty sklepu ekonomii, ceny i dostępność.' },
      { id: 'marketplace', label: 'Marketplace', path: '/economy/marketplace', icon: Gavel, permission: 'commands.manage', description: 'Rynek postaci anime: oferty, ceny i prowizje.' },
      { id: 'auctions', label: 'Auction House', path: '/progression/auctions', icon: Gavel, permission: 'commands.manage', description: 'Aukcje postaci i przedmiotów, oferty, rozliczenia i konfiguracja.' },
      { id: 'inventory', label: 'Inventory', path: '/progression/inventory', icon: Package, permission: 'commands.manage', description: 'Ekwipunki użytkowników, rezerwacje, historia i statystyki.' },
      { id: 'items', label: 'Item Editor', path: '/progression/items', icon: Wrench, permission: 'commands.manage', description: 'Kreator definicji przedmiotów, efekty i podgląd Components V2.' },
      { id: 'effects', label: 'Active Effects', path: '/progression/effects', icon: Sparkles, permission: 'commands.manage', description: 'Aktywne boostery, efekty kosmetyczne i zasady łączenia.' },
      { id: 'quests', label: 'Daily Quests', path: '/progression/quests', icon: ClipboardList, permission: 'commands.manage', description: 'Zadania dzienne, postęp, serie i statystyki.' },
      { id: 'questLibrary', label: 'Quest Library', path: '/progression/quest-library', icon: BookOpen, permission: 'commands.manage', description: 'Biblioteka definicji zadań, import/eksport i wersje.' },
      { id: 'questBuilder', label: 'Quest Builder', path: '/progression/quest-builder', icon: FlaskConical, permission: 'commands.manage', description: 'Wizualny kreator zadań z podglądem Discord i symulatorem.' },
      { id: 'schedule', label: 'Quest Schedule', path: '/progression/schedule', icon: CalendarClock, permission: 'commands.manage', description: 'Harmonogram resetu, tryby przypisywania i zestawy dzienne.' },
      { id: 'rewards', label: 'Reward Editor', path: '/progression/rewards', icon: Gift, permission: 'commands.manage', description: 'Zestawy nagród wielokrotnego użytku.' },
      { id: 'progressionUsers', label: 'Progression Users', path: '/progression/users', icon: UserCog, permission: 'commands.manage', description: 'Administracja ekwipunkiem i zadaniami użytkownika.' },
    ],
  },
  {
    id: 'moderation', label: 'Moderation',
    items: [
      { id: 'moderation', label: 'Moderation', path: '/moderation', icon: Shield, permission: 'moderation.view', description: 'Zdarzenia moderacyjne, ostrzeżenia i przypadki.' },
      { id: 'automod', label: 'AutoMod', path: '/automod', icon: Bot, permission: 'system.view', description: 'Reguły automatycznej moderacji.' },
      { id: 'audit', label: 'Audit Logs', path: '/audit', icon: ScrollText, permission: 'audit.view', description: 'Dziennik operacji administracyjnych dashboardu.' },
    ],
  },
  {
    id: 'automation', label: 'Automation',
    items: [
      { id: 'workflows', label: 'Automations', path: '/workflows', icon: Workflow, permission: 'workflows.view', description: 'Automatyzacje, wyzwalacze, warunki i akcje.' },
      { id: 'customCommands', label: 'Custom Commands', path: '/custom-commands', icon: Terminal, permission: 'commands.manage', description: 'Własne komendy slash i odpowiedzi.' },
    ],
  },
  {
    id: 'system', label: 'System',
    items: [
      { id: 'commands', label: 'Commands', path: '/commands', icon: Terminal, permission: 'commands.manage', description: 'Rejestr komend: dostepnosc, cooldowny, role, kanaly, statystyki i synchronizacja.' },
      { id: 'modules', label: 'Modules', path: '/modules', icon: Boxes, permission: 'diagnostics.view', description: 'Menedżer modułów, statusy i zależności.' },
      { id: 'config', label: 'Configuration', path: '/config', icon: Settings, permission: 'config.view', description: 'Konfiguracja modułów, wyszukiwarka ustawień i historia wersji.' },
      { id: 'templates', label: 'Message Templates', path: '/templates', icon: MessageSquare, permission: 'config.view', description: 'Szablony wiadomości bota: placeholdery, podgląd na żywo i historia wersji.', keywords: ['szablony', 'templates', 'wiadomosci', 'powitania'] },
      { id: 'diagnostics', label: 'Diagnostics', path: '/diagnostics', icon: Stethoscope, permission: 'system.view', description: 'Rzeczywiste metryki procesu, hosta, bazy i połączeń.' },
      { id: 'developer', label: 'Developer Console', path: '/developer', icon: Bug, permission: 'system.view', description: 'Logi aplikacji, grupowanie błędów i diagnostyka.' },
      { id: 'permissions', label: 'Permissions', path: '/permissions', icon: ShieldCheck, permission: 'permissions.view', description: 'Efektywne uprawnienia i dostęp do dashboardu.' },
      { id: 'appearance', label: 'Personalization Studio', path: '/appearance', icon: Palette, description: 'Motywy, kolory, typografia, układ i dostępność.' },
      { id: 'legacy', label: 'Legacy Dashboard', path: '/legacy.html', icon: ExternalLink, description: 'Poprzedni panel WWW z pełnym zestawem widoków modułów.', external: true },
    ],
  },
];

export const ALL_NAV_ITEMS: NavItem[] = NAV_GROUPS.flatMap(group => group.items);

export function canAccess(item: NavItem, permissions: string[] | undefined): boolean {
  if (!item.permission) return true;
  if (!permissions) return false;
  if (permissions.includes('*') || permissions.includes('administrator')) return true;
  // Administrators receive full permission list from backend; keep a fallback for local UI tests.
  return permissions.includes(item.permission);
}

export function findNavItem(pathname: string): NavItem | undefined {
  const clean = pathname.replace(/\/+$/, '') || '/';
  return ALL_NAV_ITEMS.find(item => item.path === clean) || ALL_NAV_ITEMS.find(item => item.path !== '/' && clean.startsWith(item.path));
}

export function breadcrumbsFor(pathname: string, guildName?: string): Array<{ label: string; path?: string }> {
  const item = findNavItem(pathname);
  const group = NAV_GROUPS.find(g => g.items.some(i => i.id === item?.id));
  const crumbs: Array<{ label: string; path?: string }> = [];
  if (guildName) crumbs.push({ label: guildName });
  if (group) crumbs.push({ label: group.label });
  if (item) crumbs.push({ label: item.label, path: item.path });
  return crumbs;
}

export const QUICK_ACTIONS: Array<{ id: string; label: string; path: string; icon: LucideIcon; keywords: string[] }> = [
  { id: 'qa-config', label: 'Otwórz konfigurację i wyszukiwarkę ustawień', path: '/config', icon: Settings, keywords: ['config', 'ustawienia', 'cooldown'] },
  { id: 'qa-diagnostics', label: 'Sprawdź diagnostykę i metryki', path: '/diagnostics', icon: Stethoscope, keywords: ['diagnostyka', 'metryki', 'cpu', 'ram'] },
  { id: 'qa-logs', label: 'Otwórz Developer Console', path: '/developer', icon: Bug, keywords: ['logi', 'błędy', 'developer'] },
  { id: 'qa-appearance', label: 'Personalizuj motyw i układ', path: '/appearance', icon: Palette, keywords: ['motyw', 'theme', 'kolory'] },
  { id: 'qa-members', label: 'Wyszukaj członków serwera', path: '/members', icon: Users, keywords: ['użytkownicy', 'members'] },
  { id: 'qa-auctions', label: 'Centrum aukcyjne', path: '/progression/auctions', icon: Gavel, keywords: ['aukcje', 'auction'] },
  { id: 'qa-quests', label: 'Zadania dzienne', path: '/progression/quests', icon: ClipboardList, keywords: ['zadania', 'quests'] },
  { id: 'qa-activity', label: 'Globalna oś czasu', path: '/activity', icon: Activity, keywords: ['activity', 'aktywność'] },
];
