use std::collections::{BTreeMap, HashMap};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use futures::FutureExt;
use serde::Serialize;
use serenity::all::Permissions;

use crate::core::{BotModule, ModuleRegistration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ModuleState {
    Healthy,
    Degraded,
    Failed,
    Error,
    Stoppable,
    Stopped,
    Disabled,
    Misconfigured,
    MissingPermissions,
    DependencyUnavailable,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleHealth {
    pub name: String,
    pub state: ModuleState,
    pub started_at: i64,
    pub stopped_at: i64,
    pub last_error: String,
    pub error_count: i64,
    pub startup_millis: u64,
    pub dependencies: Vec<String>,
    pub dependency_states: BTreeMap<String, ModuleState>,
    pub restartable: bool,
    pub enabled: bool,
    pub description: String,
    pub category: String,
    pub config_issues: Vec<String>,
    pub missing_permissions: Vec<String>,
    pub last_health_check_at: i64,
}

struct Entry {
    module: Arc<dyn BotModule>,
    name: String,
    dependencies: Vec<String>,
    state: ModuleState,
    started_at: i64,
    stopped_at: i64,
    last_error: String,
    error_count: i64,
    startup_millis: u64,
    restartable: bool,
    description: String,
    category: String,
}

pub struct ModuleManager {
    entries: Mutex<Vec<Entry>>,
}

fn epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

struct ModuleMeta {
    description: &'static str,
    category: &'static str,
}

fn module_meta(name: &str) -> ModuleMeta {
    match name {
        "sugestie" => ModuleMeta {
            description: "System sugestii społeczności.",
            category: "Społeczność",
        },
        "giveawaye" => ModuleMeta {
            description: "Konkursy i losowania nagród.",
            category: "Społeczność",
        },
        "ankiety" => ModuleMeta {
            description: "Ankiety i głosowania.",
            category: "Społeczność",
        },
        "ogloszenia" => ModuleMeta {
            description: "Ogłoszenia i panele wiadomości.",
            category: "Społeczność",
        },
        "kanaly tymczasowe" => ModuleMeta {
            description: "Kanały głosowe tworzone na żądanie (join to create).",
            category: "Voice",
        },
        "ranking tygodniowy" => ModuleMeta {
            description: "Tygodniowy ranking XP i jego reset.",
            category: "Poziomy",
        },
        "quiz anime" => ModuleMeta {
            description: "Quizy z wiedzy o anime.",
            category: "Rozrywka",
        },
        "role" => ModuleMeta {
            description: "Panele wyboru ról i weryfikacja regulaminu.",
            category: "Społeczność",
        },
        "moderacja" => ModuleMeta {
            description: "Akcje moderacyjne, ostrzeżenia i logi.",
            category: "Moderacja",
        },
        "zaproszenia" => ModuleMeta {
            description: "Śledzenie zaproszeń i nagrody.",
            category: "Społeczność",
        },
        "moneta" => ModuleMeta {
            description: "Rzut monetą i statystyki.",
            category: "Rozrywka",
        },
        "pytanie dnia" => ModuleMeta {
            description: "Codzienne pytanie publikowane w kanale.",
            category: "Społeczność",
        },
        "harmonogram anime" => ModuleMeta {
            description: "Harmonogram premier anime i powiadomienia.",
            category: "Anime",
        },
        "message logs" => ModuleMeta {
            description: "Archiwum usuniętych i edytowanych wiadomości.",
            category: "Moderacja",
        },
        "workflows" => ModuleMeta {
            description: "Silnik automatyzacji (wyzwalacze, warunki, akcje).",
            category: "Automatyzacja",
        },
        "custom commands" => ModuleMeta {
            description: "Własne komendy slash z odpowiedziami.",
            category: "Automatyzacja",
        },
        "server backups" => ModuleMeta {
            description: "Kopie zapasowe struktury serwera.",
            category: "System",
        },
        "automod" => ModuleMeta {
            description: "Automatyczna moderacja wiadomości.",
            category: "Moderacja",
        },
        "poziomy" => ModuleMeta {
            description: "System poziomów XP (czat i voice).",
            category: "Poziomy",
        },
        "analityka" => ModuleMeta {
            description: "Zbieranie statystyk i analityki.",
            category: "System",
        },
        "kolekcja" => ModuleMeta {
            description: "Kolekcja postaci anime, losowania, wymiany i aukcje.",
            category: "Anime",
        },
        "wrapped scheduler" => ModuleMeta {
            description: "Automatyczne podsumowania Silly Wrapped.",
            category: "Analityka",
        },
        "progression scheduler" => ModuleMeta {
            description: "Tick progresji: aukcje, efekty, powiadomienia.",
            category: "Progresja",
        },
        "workflows scheduler" => ModuleMeta {
            description: "Harmonogram automatyzacji.",
            category: "Automatyzacja",
        },
        "server backups scheduler" => ModuleMeta {
            description: "Harmonogram automatycznych backupów.",
            category: "System",
        },
        "panel www" => ModuleMeta {
            description: "Dashboard WWW i API.",
            category: "System",
        },
        _ => ModuleMeta {
            description: "Moduł bota.",
            category: "Inne",
        },
    }
}

fn primary_guild_id(settings: &crate::config::Settings) -> String {
    crate::runtime::context()
        .and_then(|ctx| ctx.cache.guilds().first().map(|id| id.get().to_string()))
        .or_else(|| settings.web_allowed_guilds.first().cloned())
        .unwrap_or_else(|| "default".to_string())
}

/// Sprawdza konfigurację wymaganą przez moduł (bez zależności sieciowych).
pub fn config_issues(name: &str, settings: &crate::config::Settings) -> Vec<String> {
    let guild_id = primary_guild_id(settings);
    let mut issues = Vec::new();
    match name {
        "pytanie dnia" => {
            if settings.question_channel.is_empty() {
                issues.push("Brak kanału pytania dnia (discord.questions.channel).".into());
            }
            if let Some(state) = crate::state::try_state() {
                let active = state.questions.read(|data| {
                    data.questions
                        .iter()
                        .filter(|item| item.active && !item.text.trim().is_empty())
                        .count()
                });
                if active == 0 {
                    issues
                        .push("Brak aktywnych pytań w puli (dodaj pytania w module pytań).".into());
                }
            }
        }
        "harmonogram anime" => {
            let stored_channel = crate::state::try_state()
                .map(|state| state.anime.settings().channel_id)
                .unwrap_or_default();
            if settings.anime_channel.is_empty() && stored_channel.trim().is_empty() {
                issues.push("Brak kanału harmonogramu anime (discord.anime.channel).".into());
            }
        }
        "kanaly tymczasowe" => {
            if settings.voice_hub.is_empty() {
                issues.push(
                    "Brak kanału-hub dla kanałów tymczasowych (discord.voice.hub-channel).".into(),
                );
            }
        }
        "role" => {
            if settings.verify_role.is_empty() {
                issues.push("Brak roli weryfikacji (bot.verify-role).".into());
            }
        }
        "panel www" => {
            issues.extend(settings.validate().into_iter().filter(|issue| {
                issue.starts_with("web.")
                    || issue.starts_with("logging.")
                    || issue.starts_with("branding.")
            }));
        }
        "kolekcja" => {
            issues.extend(crate::storage::collection::get_settings(&guild_id).validate());
        }
        "moneta" => {
            issues.extend(crate::storage::economy::get_settings(&guild_id).validate());
        }
        "wrapped scheduler" => {
            issues.extend(
                settings
                    .validate()
                    .into_iter()
                    .filter(|issue| issue.starts_with("wrapped.")),
            );
        }
        _ => {}
    }
    issues
}

fn required_permissions(name: &str) -> Permissions {
    match name {
        "pytanie dnia" | "harmonogram anime" | "kolekcja" | "poziomy" | "wrapped scheduler" => {
            Permissions::SEND_MESSAGES | Permissions::ATTACH_FILES
        }
        "kanaly tymczasowe" => Permissions::MANAGE_CHANNELS | Permissions::MOVE_MEMBERS,
        "moderacja" => Permissions::MODERATE_MEMBERS | Permissions::MANAGE_MESSAGES,
        "role" => Permissions::MANAGE_ROLES,
        "sugestie" | "ankiety" | "ogloszenia" | "giveawaye" => Permissions::SEND_MESSAGES,
        _ => Permissions::empty(),
    }
}

fn settings_or_default() -> crate::config::Settings {
    crate::state::try_state()
        .map(|state| state.settings())
        .unwrap_or_default()
}

fn missing_permissions(name: &str) -> Vec<String> {
    let required = required_permissions(name);
    if required.is_empty() {
        return Vec::new();
    }
    let Some(ctx) = crate::runtime::context() else {
        return Vec::new();
    };
    let bot_id = ctx.cache.current_user().id;
    let mut checked = 0usize;
    let mut missing_any = Permissions::empty();
    for guild_id in ctx.cache.guilds() {
        let Some(guild) = ctx.cache.guild(guild_id) else {
            continue;
        };
        let Some(member) = guild.members.get(&bot_id) else {
            continue;
        };
        let granted = guild.member_permissions(member);
        if granted.contains(Permissions::ADMINISTRATOR) {
            return Vec::new();
        }
        checked += 1;
        missing_any |= required & !granted;
    }
    if checked == 0 || missing_any.is_empty() {
        return Vec::new();
    }
    let flags: &[(&str, Permissions)] = &[
        ("SEND_MESSAGES", Permissions::SEND_MESSAGES),
        ("ATTACH_FILES", Permissions::ATTACH_FILES),
        ("MANAGE_CHANNELS", Permissions::MANAGE_CHANNELS),
        ("MOVE_MEMBERS", Permissions::MOVE_MEMBERS),
        ("MODERATE_MEMBERS", Permissions::MODERATE_MEMBERS),
        ("MANAGE_MESSAGES", Permissions::MANAGE_MESSAGES),
        ("MANAGE_ROLES", Permissions::MANAGE_ROLES),
    ];
    flags
        .iter()
        .filter(|(_, flag)| missing_any.contains(*flag))
        .map(|(label, _)| (*label).to_string())
        .collect()
}

struct HealthSnapshot {
    config: HashMap<String, Vec<String>>,
    permissions: HashMap<String, Vec<String>>,
    enabled: HashMap<String, bool>,
}

impl HealthSnapshot {
    fn build(names: &[String]) -> Self {
        let settings = settings_or_default();
        let mut config = HashMap::new();
        let mut permissions = HashMap::new();
        let mut enabled = HashMap::new();
        for name in names {
            enabled.insert(
                name.clone(),
                crate::storage::module_config::is_enabled(name),
            );
            config.insert(name.clone(), config_issues(name, &settings));
            permissions.insert(name.clone(), missing_permissions(name));
        }
        Self {
            config,
            permissions,
            enabled,
        }
    }
}

impl ModuleManager {
    pub fn new() -> Self {
        let entries = inventory::iter::<ModuleRegistration>
            .into_iter()
            .map(|registration| {
                let module: Arc<dyn BotModule> = Arc::from((registration.create)());
                let name = module.name().to_string();
                let meta = module_meta(&name);
                Entry {
                    name,
                    dependencies: module
                        .dependencies()
                        .iter()
                        .map(|d| d.to_string())
                        .collect(),
                    state: ModuleState::Stopped,
                    started_at: 0,
                    stopped_at: 0,
                    last_error: String::new(),
                    error_count: 0,
                    startup_millis: 0,
                    restartable: module.restartable(),
                    description: meta.description.to_string(),
                    category: meta.category.to_string(),
                    module,
                }
            })
            .collect();
        Self {
            entries: Mutex::new(entries),
        }
    }

    fn ordered_indices(entries: &[Entry]) -> Vec<usize> {
        let by_name: HashMap<&str, usize> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.as_str(), i))
            .collect();
        let mut indegree = vec![0usize; entries.len()];
        let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
        let mut available = vec![false; entries.len()];
        for (i, entry) in entries.iter().enumerate() {
            if entry
                .dependencies
                .iter()
                .any(|d| !by_name.contains_key(d.as_str()))
            {
                continue;
            }
            available[i] = true;
            for dep in &entry.dependencies {
                if let Some(&dep_index) = by_name.get(dep.as_str()) {
                    dependents[dep_index].push(i);
                    indegree[i] += 1;
                }
            }
        }
        let mut queue: Vec<usize> = (0..entries.len())
            .filter(|&i| available[i] && indegree[i] == 0)
            .collect();
        let mut result = Vec::new();
        let mut head = 0;
        while head < queue.len() {
            let index = queue[head];
            head += 1;
            result.push(index);
            for &dependent in &dependents[index] {
                indegree[dependent] -= 1;
                if indegree[dependent] == 0 {
                    queue.push(dependent);
                }
            }
        }
        result
    }

    fn ordered_names(&self, reverse: bool) -> Vec<String> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut names: Vec<String> = Self::ordered_indices(&entries)
            .into_iter()
            .map(|i| entries[i].name.clone())
            .collect();
        if reverse {
            names.reverse();
        }
        names
    }

    pub async fn start_all(&self) {
        for name in self.ordered_names(false) {
            self.start_one(&name).await;
        }
    }

    fn dependency_unavailable(entries: &[Entry], name: &str) -> Option<String> {
        let entry = entries.iter().find(|e| e.name == name)?;
        for dep in &entry.dependencies {
            let Some(dep_entry) = entries.iter().find(|e| e.name == *dep) else {
                return Some(format!("Zależność niedostępna: {dep} (brak modułu)."));
            };
            if !crate::storage::module_config::is_enabled(dep) {
                return Some(format!("Zależność niedostępna: {dep} (wyłączony)."));
            }
            if !matches!(
                dep_entry.state,
                ModuleState::Healthy | ModuleState::Degraded
            ) {
                return Some(format!("Zależność niedostępna: {dep}."));
            }
        }
        None
    }

    async fn start_one(&self, name: &str) {
        let settings = settings_or_default();
        let module = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if !entries.iter().any(|e| e.name == name) {
                return;
            }
            if entries
                .iter()
                .find(|e| e.name == name)
                .is_some_and(|entry| {
                    matches!(entry.state, ModuleState::Healthy | ModuleState::Degraded)
                })
            {
                return;
            }
            let enabled = crate::storage::module_config::is_enabled(name);
            let issues = config_issues(name, &settings);
            let perms = missing_permissions(name);
            let dependency_issue = Self::dependency_unavailable(&entries, name);
            let Some(entry) = entries.iter_mut().find(|e| e.name == name) else {
                return;
            };
            if !enabled {
                entry.state = ModuleState::Disabled;
                entry.last_error.clear();
                return;
            }
            if !issues.is_empty() {
                entry.state = ModuleState::Misconfigured;
                entry.last_error = issues.join(" ");
                return;
            }
            if !perms.is_empty() {
                entry.state = ModuleState::MissingPermissions;
                entry.last_error = format!("Brak uprawnień Discord: {}", perms.join(", "));
                return;
            }
            if let Some(reason) = dependency_issue {
                entry.state = ModuleState::DependencyUnavailable;
                entry.last_error = reason;
                return;
            }
            entry.module.clone()
        };
        let started = Instant::now();
        let result = match AssertUnwindSafe(module.start()).catch_unwind().await {
            Ok(result) => result,
            Err(_) => Err("modul zakonczyl start panika".to_string()),
        };
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries.iter_mut().find(|e| e.name == name) {
            entry.startup_millis = started.elapsed().as_millis() as u64;
            entry.started_at = epoch();
            match result {
                Ok(()) => {
                    entry.state = ModuleState::Healthy;
                    entry.last_error.clear();
                }
                Err(err) => {
                    entry.state = ModuleState::Error;
                    entry.error_count += 1;
                    entry.last_error = err.clone();
                    tracing::error!("[Modules] Modul '{name}' nie wystartowal: {err}");
                }
            }
        }
    }

    async fn stop_one(&self, name: &str) {
        let module = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = entries.iter_mut().find(|e| e.name == name) else {
                return;
            };
            if matches!(
                entry.state,
                ModuleState::Stopped | ModuleState::Disabled | ModuleState::Stoppable
            ) {
                return;
            }
            entry.state = ModuleState::Stoppable;
            entry.module.clone()
        };
        if AssertUnwindSafe(module.stop())
            .catch_unwind()
            .await
            .is_err()
        {
            tracing::error!("[Modules] Modul '{name}' zakonczyl zatrzymywanie panika.");
        }
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries.iter_mut().find(|e| e.name == name) {
            entry.state = ModuleState::Stopped;
            entry.stopped_at = epoch();
        }
    }

    pub async fn stop_all(&self) {
        for name in self.ordered_names(true) {
            self.stop_one(&name).await;
        }
    }

    pub async fn save_all(&self) {
        let modules: Vec<(String, Arc<dyn BotModule>)> = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries
                .iter()
                .map(|e| (e.name.clone(), e.module.clone()))
                .collect()
        };
        for (_name, module) in modules {
            module.save().await;
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| e.name.clone())
            .collect()
    }

    fn compute_health(&self) -> Vec<ModuleHealth> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        let snapshot = HealthSnapshot::build(&names);
        let now = epoch();
        // Krok 1: stan bazowy (bez zależności).
        let mut base_states: HashMap<String, ModuleState> = HashMap::new();
        for entry in entries.iter() {
            let enabled = snapshot.enabled.get(&entry.name).copied().unwrap_or(true);
            let issues = snapshot
                .config
                .get(&entry.name)
                .cloned()
                .unwrap_or_default();
            let perms = snapshot
                .permissions
                .get(&entry.name)
                .cloned()
                .unwrap_or_default();
            let state = if !enabled {
                ModuleState::Disabled
            } else if matches!(entry.state, ModuleState::Healthy | ModuleState::Degraded) {
                if !issues.is_empty() {
                    ModuleState::Misconfigured
                } else if !perms.is_empty() {
                    ModuleState::MissingPermissions
                } else {
                    entry.state
                }
            } else {
                entry.state
            };
            base_states.insert(entry.name.clone(), state);
        }
        entries
            .iter()
            .map(|entry| {
                let enabled = snapshot.enabled.get(&entry.name).copied().unwrap_or(true);
                let issues = snapshot
                    .config
                    .get(&entry.name)
                    .cloned()
                    .unwrap_or_default();
                let perms = snapshot
                    .permissions
                    .get(&entry.name)
                    .cloned()
                    .unwrap_or_default();
                let mut dependency_states = BTreeMap::new();
                for dep in &entry.dependencies {
                    dependency_states.insert(
                        dep.clone(),
                        base_states
                            .get(dep)
                            .copied()
                            .unwrap_or(ModuleState::DependencyUnavailable),
                    );
                }
                let mut state = base_states.get(&entry.name).copied().unwrap_or(entry.state);
                if matches!(state, ModuleState::Healthy | ModuleState::Degraded)
                    && dependency_states.values().any(|dep_state| {
                        !matches!(dep_state, ModuleState::Healthy | ModuleState::Degraded)
                    })
                {
                    let unavailable: Vec<&str> = dependency_states
                        .iter()
                        .filter(|(_, dep_state)| {
                            !matches!(dep_state, ModuleState::Healthy | ModuleState::Degraded)
                        })
                        .map(|(name, _)| name.as_str())
                        .collect();
                    state = ModuleState::DependencyUnavailable;
                    let reason = format!("Zależność niedostępna: {}.", unavailable.join(", "));
                    return build_health(
                        entry,
                        state,
                        enabled,
                        &issues,
                        &perms,
                        dependency_states,
                        if entry.last_error.is_empty() {
                            reason
                        } else {
                            entry.last_error.clone()
                        },
                        now,
                    );
                }
                let last_error = match state {
                    ModuleState::Misconfigured => issues.join(" "),
                    ModuleState::MissingPermissions => {
                        format!("Brak uprawnień Discord: {}", perms.join(", "))
                    }
                    _ => entry.last_error.clone(),
                };
                build_health(
                    entry,
                    state,
                    enabled,
                    &issues,
                    &perms,
                    dependency_states,
                    last_error,
                    now,
                )
            })
            .collect()
    }

    pub fn status(&self) -> HashMap<String, bool> {
        self.compute_health()
            .into_iter()
            .map(|module| {
                (
                    module.name,
                    matches!(module.state, ModuleState::Healthy | ModuleState::Degraded),
                )
            })
            .collect()
    }

    pub fn health(&self) -> Vec<ModuleHealth> {
        self.compute_health()
    }

    pub fn degrade(&self, name: &str, error: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            && !matches!(
                entry.state,
                ModuleState::Error | ModuleState::Failed | ModuleState::Disabled
            )
        {
            if entry.state != ModuleState::Degraded {
                entry.error_count += 1;
            }
            entry.state = ModuleState::Degraded;
            entry.last_error = error.to_string();
        }
    }

    pub fn recover(&self, name: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            && entry.state == ModuleState::Degraded
        {
            entry.state = ModuleState::Healthy;
            entry.last_error.clear();
        }
    }

    pub async fn restart(&self, name: &str) -> bool {
        let (restartable, actual_name, enabled) = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = entries.iter().find(|e| e.name.eq_ignore_ascii_case(name)) else {
                return false;
            };
            (
                entry.restartable,
                entry.name.clone(),
                crate::storage::module_config::is_enabled(&entry.name),
            )
        };
        if !restartable || !enabled {
            return false;
        }
        self.stop_one(&actual_name).await;
        self.start_one(&actual_name).await;
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .iter()
            .find(|e| e.name == actual_name)
            .is_some_and(|e| e.state == ModuleState::Healthy)
    }

    /// Włącza lub wyłącza moduł (stan zapisywany w `module-config.json`).
    pub async fn set_enabled(
        &self,
        name: &str,
        enabled: bool,
        actor: &str,
    ) -> Result<(bool, ModuleState), String> {
        let actual_name = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name))
                .map(|e| e.name.clone())
        };
        let Some(actual_name) = actual_name else {
            return Err(format!("Nie znaleziono modułu: {name}"));
        };
        if !enabled {
            crate::storage::module_config::set_enabled(&actual_name, false, actor);
            self.stop_one(&actual_name).await;
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = entries.iter_mut().find(|e| e.name == actual_name) {
                entry.state = ModuleState::Disabled;
                entry.last_error.clear();
            }
        } else {
            crate::storage::module_config::set_enabled(&actual_name, true, actor);
            {
                let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = entries.iter_mut().find(|e| e.name == actual_name)
                    && matches!(entry.state, ModuleState::Disabled | ModuleState::Stopped)
                {
                    entry.state = ModuleState::Stopped;
                }
            }
            self.start_one(&actual_name).await;
        }
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let state = entries
            .iter()
            .find(|e| e.name == actual_name)
            .map(|e| e.state)
            .unwrap_or(ModuleState::Stopped);
        Ok((true, state))
    }
}

#[allow(clippy::too_many_arguments)]
fn build_health(
    entry: &Entry,
    state: ModuleState,
    enabled: bool,
    config_issues: &[String],
    missing_permissions: &[String],
    dependency_states: BTreeMap<String, ModuleState>,
    last_error: String,
    now: i64,
) -> ModuleHealth {
    ModuleHealth {
        name: entry.name.clone(),
        state,
        started_at: entry.started_at,
        stopped_at: entry.stopped_at,
        last_error,
        error_count: entry.error_count,
        startup_millis: entry.startup_millis,
        dependencies: entry.dependencies.clone(),
        dependency_states,
        restartable: entry.restartable,
        enabled,
        description: entry.description.clone(),
        category: entry.category.clone(),
        config_issues: config_issues.to_vec(),
        missing_permissions: missing_permissions.to_vec(),
        last_health_check_at: now,
    }
}

impl Default for ModuleManager {
    fn default() -> Self {
        Self::new()
    }
}
