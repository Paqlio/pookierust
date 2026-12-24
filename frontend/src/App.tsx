import React, { lazy, Suspense } from 'react';
import { BrowserRouter, Route, Routes } from 'react-router-dom';
import { AppProvider, useApp } from './lib/store';
import { Shell } from './components/Shell';
import { ErrorState, LoadingState } from './components/ui';
import { LoginPage } from './pages/Login';

const OverviewPage = lazy(() => import('./pages/Overview').then(module => ({ default: module.OverviewPage })));
const ActivityPage = lazy(() => import('./pages/WorkspacePages').then(module => ({ default: module.ActivityPage })));
const AnalyticsPage = lazy(() => import('./pages/WorkspacePages').then(module => ({ default: module.AnalyticsPage })));
const NotificationsPage = lazy(() => import('./pages/WorkspacePages').then(module => ({ default: module.NotificationsPage })));
const MembersPage = lazy(() => import('./pages/CommunityPages').then(module => ({ default: module.MembersPage })));
const LevelingPage = lazy(() => import('./pages/CommunityPages').then(module => ({ default: module.LevelingPage })));
const CollectionPage = lazy(() => import('./pages/CollectionPage').then(module => ({ default: module.CollectionPage })));
const EconomyPage = lazy(() => import('./pages/EconomyPage').then(module => ({ default: module.EconomyPage })));
const ProgressionInventoryPage = lazy(() => import('./pages/ProgressionCorePages').then(module => ({ default: module.ProgressionInventoryPage })));
const ProgressionItemsPage = lazy(() => import('./pages/ProgressionCorePages').then(module => ({ default: module.ProgressionItemsPage })));
const ProgressionEffectsPage = lazy(() => import('./pages/ProgressionCorePages').then(module => ({ default: module.ProgressionEffectsPage })));
const ProgressionAuctionsPage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionAuctionsPage })));
const ProgressionQuestsPage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionQuestsPage })));
const ProgressionQuestLibraryPage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionQuestLibraryPage })));
const ProgressionQuestBuilderPage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionQuestBuilderPage })));
const ProgressionSchedulePage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionSchedulePage })));
const ProgressionRewardsPage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionRewardsPage })));
const ProgressionUsersPage = lazy(() => import('./pages/ProgressionQuestPages').then(module => ({ default: module.ProgressionUsersPage })));
const ModerationPage = lazy(() => import('./pages/ModerationPages').then(module => ({ default: module.ModerationPage })));
const AutoModPage = lazy(() => import('./pages/ModerationPages').then(module => ({ default: module.AutoModPage })));
const AuditPage = lazy(() => import('./pages/ModerationPages').then(module => ({ default: module.AuditPage })));
const WorkflowsPage = lazy(() => import('./pages/AutomationPages').then(module => ({ default: module.WorkflowsPage })));
const CustomCommandsPage = lazy(() => import('./pages/AutomationPages').then(module => ({ default: module.CustomCommandsPage })));
const CommandsPage = lazy(() => import('./pages/CommandsPage').then(module => ({ default: module.CommandsPage })));
const ModulesPage = lazy(() => import('./pages/SystemPages').then(module => ({ default: module.ModulesPage })));
const DiagnosticsPage = lazy(() => import('./pages/SystemPages').then(module => ({ default: module.DiagnosticsPage })));
const DeveloperPage = lazy(() => import('./pages/SystemPages').then(module => ({ default: module.DeveloperPage })));
const PermissionsPage = lazy(() => import('./pages/SystemPages').then(module => ({ default: module.PermissionsPage })));
const ConfigPage = lazy(() => import('./pages/ConfigPage').then(module => ({ default: module.ConfigPage })));
const TemplatesPage = lazy(() => import('./pages/TemplatesPage').then(module => ({ default: module.TemplatesPage })));
const AppearancePage = lazy(() => import('./pages/AppearancePage').then(module => ({ default: module.AppearancePage })));

function NotFoundPage() {
  return <ErrorState title="Nie znaleziono podstrony" error="Adres nie odpowiada żadnemu widokowi dashboardu. Użyj sidebara lub Ctrl+K, aby przejść do istniejącej sekcji." />;
}

function ProtectedRoutes() {
  const { user, authLoading, loginRequired, selectedGuildId } = useApp();
  if (authLoading) {
    return <div className="min-h-screen flex items-center justify-center"><LoadingState label="Sprawdzanie sesji…" /></div>;
  }
  if (loginRequired || !user) return <LoginPage />;
  if (!selectedGuildId) {
    return (
      <div className="min-h-screen flex items-center justify-center p-6">
        <div className="panel p-6 max-w-md text-center">
          <h1 className="font-semibold text-lg">Brak dostępnego serwera</h1>
          <p className="text-sm text-base-content/60 mt-1">Twoje konto nie ma dostępu do żadnego serwera dozwolonego w konfiguracji panelu.</p>
        </div>
      </div>
    );
  }
  return (
    <Suspense fallback={<LoadingState label="Ładowanie widoku…" />}>
      <Routes>
        <Route element={<Shell />}>
          <Route index element={<OverviewPage />} />
          <Route path="activity" element={<ActivityPage />} />
          <Route path="analytics" element={<AnalyticsPage />} />
          <Route path="notifications" element={<NotificationsPage />} />
          <Route path="members" element={<MembersPage />} />
          <Route path="leveling" element={<LevelingPage />} />
          <Route path="anime" element={<CollectionPage />} />
          <Route path="economy" element={<EconomyPage mode="overview" />} />
          <Route path="economy/transactions" element={<EconomyPage mode="transactions" />} />
          <Route path="economy/shop" element={<EconomyPage mode="shop" />} />
          <Route path="economy/marketplace" element={<EconomyPage mode="marketplace" />} />
          <Route path="progression/inventory" element={<ProgressionInventoryPage />} />
          <Route path="progression/items" element={<ProgressionItemsPage />} />
          <Route path="progression/effects" element={<ProgressionEffectsPage />} />
          <Route path="progression/auctions" element={<ProgressionAuctionsPage />} />
          <Route path="progression/quests" element={<ProgressionQuestsPage />} />
          <Route path="progression/quest-library" element={<ProgressionQuestLibraryPage />} />
          <Route path="progression/quest-builder" element={<ProgressionQuestBuilderPage />} />
          <Route path="progression/schedule" element={<ProgressionSchedulePage />} />
          <Route path="progression/rewards" element={<ProgressionRewardsPage />} />
          <Route path="progression/users" element={<ProgressionUsersPage />} />
          <Route path="moderation" element={<ModerationPage />} />
          <Route path="automod" element={<AutoModPage />} />
          <Route path="audit" element={<AuditPage />} />
          <Route path="workflows" element={<WorkflowsPage />} />
          <Route path="custom-commands" element={<CustomCommandsPage />} />
          <Route path="commands" element={<CommandsPage />} />
          <Route path="modules" element={<ModulesPage />} />
          <Route path="config" element={<ConfigPage />} />
          <Route path="templates" element={<TemplatesPage />} />
          <Route path="diagnostics" element={<DiagnosticsPage />} />
          <Route path="developer" element={<DeveloperPage />} />
          <Route path="permissions" element={<PermissionsPage />} />
          <Route path="appearance" element={<AppearancePage />} />
          <Route path="*" element={<NotFoundPage />} />
        </Route>
      </Routes>
    </Suspense>
  );
}

export default function App() {
  return (
    <AppProvider>
      <BrowserRouter future={{ v7_startTransition: true, v7_relativeSplatPath: true }}>
        <ProtectedRoutes />
      </BrowserRouter>
    </AppProvider>
  );
}
