use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::FutureExt;
use serenity::all::{
    CommandInteraction, ComponentInteraction, ComponentInteractionDataKind, Context, CreateCommand,
    Interaction, ModalInteraction,
};

use crate::commands::registry;
use crate::core::{
    AutocompleteHandler, AutocompleteRegistration, BoxFuture, ButtonRegistration,
    CommandRegistration, ModalRegistration, SelectRegistration, SlashCommand,
};

type RouteMap = (HashMap<&'static str, usize>, Vec<(&'static str, usize)>);

fn build_routes(keys: &[&'static str]) -> RouteMap {
    let mut exact = HashMap::new();
    let mut prefixes: Vec<(&'static str, usize)> = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        exact.insert(*key, index);
        if key.ends_with(':') || key.ends_with('_') {
            prefixes.push((*key, index));
        }
    }
    prefixes.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
    (exact, prefixes)
}

fn find_route<'a, H: ?Sized>(
    id: &str,
    routes: &RouteMap,
    items: &'a [(&'static str, Box<H>)],
) -> Option<&'a H> {
    if let Some(&index) = routes.0.get(id) {
        return items.get(index).map(|(_, handler)| handler.as_ref());
    }
    routes
        .1
        .iter()
        .find(|(prefix, _)| id.starts_with(prefix))
        .and_then(|(_, index)| items.get(*index).map(|(_, handler)| handler.as_ref()))
}

fn command_cooldowns() -> &'static Mutex<HashMap<String, Instant>> {
    static COOLDOWNS: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    COOLDOWNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn take_command_cooldown(key: &str, cooldown_seconds: i64) -> Option<u64> {
    if cooldown_seconds <= 0 {
        return None;
    }
    let mut guard = command_cooldowns()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let now = Instant::now();
    if guard.len() > 4096 {
        guard.retain(|_, started| now.duration_since(*started) < Duration::from_secs(3600));
    }
    if let Some(started) = guard.get(key) {
        let elapsed = now.duration_since(*started).as_secs_f64();
        let total = cooldown_seconds as f64;
        if elapsed < total {
            return Some(((total - elapsed).ceil() as u64).max(1));
        }
    }
    guard.insert(key.to_string(), now);
    None
}

pub struct CommandManager {
    commands: HashMap<String, Box<dyn SlashCommand>>,
    command_order: Vec<String>,
    autocompletes: HashMap<String, Box<dyn AutocompleteHandler>>,
    buttons: Vec<(&'static str, Box<dyn crate::core::ButtonHandler>)>,
    button_routes: RouteMap,
    selects: Vec<(&'static str, Box<dyn crate::core::SelectHandler>)>,
    select_routes: RouteMap,
    modals: Vec<(&'static str, Box<dyn crate::core::ModalHandler>)>,
    modal_routes: RouteMap,
}

impl CommandManager {
    pub fn new() -> Self {
        let mut built: Vec<(String, Box<dyn SlashCommand>)> =
            inventory::iter::<CommandRegistration>
                .into_iter()
                .filter_map(|registration| {
                    let command = (registration.create)();
                    let definition = command.build();
                    let name = serde_json::to_value(&definition)
                        .ok()
                        .and_then(|value| {
                            value
                                .get("name")
                                .and_then(|n| n.as_str())
                                .map(str::to_string)
                        })
                        .unwrap_or_default();
                    (!name.is_empty()).then_some((name, command))
                })
                .collect();
        built.sort_by(|a, b| a.0.cmp(&b.0));
        let mut commands = HashMap::with_capacity(built.len());
        let mut command_order = Vec::with_capacity(built.len());
        for (name, command) in built {
            if commands.contains_key(&name) {
                tracing::error!(
                    "[Commands] Zduplikowana nazwa komendy /{name} - ignoruje kolejna rejestracje."
                );
                continue;
            }
            command_order.push(name.clone());
            commands.insert(name, command);
        }
        let mut autocompletes = HashMap::new();
        for registration in inventory::iter::<AutocompleteRegistration> {
            let name = registration.name.to_string();
            if autocompletes.contains_key(&name) {
                tracing::error!("[Commands] Zduplikowany autocomplete dla /{name} - ignoruje.");
                continue;
            }
            autocompletes.insert(name, (registration.create)());
        }
        let mut buttons: Vec<(&'static str, Box<dyn crate::core::ButtonHandler>)> =
            inventory::iter::<ButtonRegistration>
                .into_iter()
                .map(|registration| (registration.key, (registration.create)()))
                .collect();
        buttons.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        let button_keys: Vec<&'static str> = buttons.iter().map(|(key, _)| *key).collect();
        let mut selects: Vec<(&'static str, Box<dyn crate::core::SelectHandler>)> =
            inventory::iter::<SelectRegistration>
                .into_iter()
                .map(|registration| (registration.key, (registration.create)()))
                .collect();
        selects.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        let select_keys: Vec<&'static str> = selects.iter().map(|(key, _)| *key).collect();
        let mut modals: Vec<(&'static str, Box<dyn crate::core::ModalHandler>)> =
            inventory::iter::<ModalRegistration>
                .into_iter()
                .map(|registration| (registration.key, (registration.create)()))
                .collect();
        modals.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        let modal_keys: Vec<&'static str> = modals.iter().map(|(key, _)| *key).collect();
        Self {
            commands,
            command_order,
            autocompletes,
            buttons,
            button_routes: build_routes(&button_keys),
            selects,
            select_routes: build_routes(&select_keys),
            modals,
            modal_routes: build_routes(&modal_keys),
        }
    }

    pub fn definitions(&self) -> Vec<CreateCommand<'static>> {
        self.command_order
            .iter()
            .filter_map(|name| {
                self.commands
                    .get(name)
                    .map(|command| registry::decorate(command.build(), name))
            })
            .collect()
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.commands.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn count(&self) -> usize {
        self.commands.len()
    }

    pub fn command(&self, name: &str) -> Option<&dyn SlashCommand> {
        self.commands.get(name).map(|command| command.as_ref())
    }

    pub fn dispatch<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a Interaction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match interaction {
                Interaction::Command(command) => self.dispatch_command(ctx, command).await,
                Interaction::Autocomplete(command) => {
                    crate::utils::responder::set_handler(format!(
                        "autocomplete:{}",
                        command.data.name
                    ));
                    self.dispatch_autocomplete(ctx, command).await
                }
                Interaction::Component(component) => {
                    crate::utils::responder::set_handler(format!(
                        "component:{}",
                        component.data.custom_id
                    ));
                    self.dispatch_component(ctx, component).await
                }
                Interaction::Modal(modal) => {
                    crate::utils::responder::set_handler(format!("modal:{}", modal.data.custom_id));
                    self.dispatch_modal(ctx, modal).await
                }
                _ => {}
            }
        })
    }

    async fn dispatch_command(&self, ctx: &Context, command: &CommandInteraction) {
        let name = command.data.name.as_str();
        crate::utils::responder::set_handler(format!("command:{name}"));
        let Some(handler) = self.commands.get(name) else {
            tracing::error!("[Router] Brak handlera dla komendy /{name}");
            return;
        };
        if let Some(meta) = registry::meta(name) {
            let required = registry::permission_flags(meta.permissions);
            if !required.is_empty() && !crate::utils::interaction::has_permission(command, required)
            {
                registry::record_command_denied(name);
                tracing::info!(
                    target: "commands",
                    command = name,
                    guild_id = command.guild_id.map(|guild| guild.get()),
                    user_id = command.user.id.get(),
                    result = "denied_permissions",
                    "command denied"
                );
                let panel = crate::ui::warn("Brak uprawnień")
                    .text("Nie masz wymaganych uprawnień Discord do użycia tej komendy.");
                crate::utils::interaction::reply_panel(ctx, command, panel, true).await;
                return;
            }
        }
        if let Some(guild_id) = command.guild_id {
            let guild_key = guild_id.get().to_string();
            let policy = crate::storage::command_config::policy(&guild_key, name);
            let mut denial: Option<(&'static str, String, Option<i64>)> = None;
            if !policy.enabled {
                denial = Some((
                    "Komenda wyłączona",
                    "Ta komenda została wyłączona przez administratora serwera.".to_string(),
                    None,
                ));
            } else if !policy.allowed_channels.is_empty()
                && !policy
                    .allowed_channels
                    .iter()
                    .any(|channel| channel == &command.channel_id.get().to_string())
            {
                denial = Some((
                    "Komenda niedostępna na tym kanale",
                    "Ta komenda może być użyta wyłącznie na wyznaczonych kanałach.".to_string(),
                    None,
                ));
            } else if !policy.required_roles.is_empty() {
                let has_role = command.member.as_ref().is_some_and(|member| {
                    member.roles.iter().any(|role| {
                        policy
                            .required_roles
                            .iter()
                            .any(|id| id == &role.get().to_string())
                    })
                });
                if !has_role {
                    denial = Some((
                        "Brak wymaganej roli",
                        "Ta komenda wymaga jednej z ról skonfigurowanych przez administratora."
                            .to_string(),
                        None,
                    ));
                }
            }
            if denial.is_none() {
                let key = format!("{guild_key}:{}:{name}", command.user.id.get());
                if let Some(remaining) = take_command_cooldown(&key, policy.cooldown_seconds) {
                    let retry_at = chrono::Utc::now().timestamp() + remaining as i64;
                    denial = Some((
                        "Cooldown komendy",
                        format!(
                            "Kolejne użycie komendy będzie możliwe <t:{retry_at}:R> — pozostało **{remaining} s**."
                        ),
                        Some(retry_at),
                    ));
                }
            }
            if let Some((title, detail, _retry)) = denial {
                registry::record_command_denied(name);
                tracing::info!(
                    target: "commands",
                    command = name,
                    guild_id = guild_id.get(),
                    user_id = command.user.id.get(),
                    result = "denied_policy",
                    reason = title,
                    "command denied"
                );
                let panel = crate::ui::warn(title).text(detail);
                crate::utils::interaction::reply_panel(ctx, command, panel, true).await;
                return;
            }
        }
        let start = Instant::now();
        let result = AssertUnwindSafe(handler.run(ctx, command))
            .catch_unwind()
            .await;
        let elapsed = start.elapsed();
        let failed = result.is_err();
        registry::record_command(name, elapsed, failed);
        if failed {
            tracing::error!("[Router] Komenda /{name} zakonczona paniką.");
        }
        if elapsed > Duration::from_millis(1500) {
            tracing::error!("[Router] Wolna obsluga /{name}: {} ms", elapsed.as_millis());
        }
    }

    async fn dispatch_autocomplete(&self, ctx: &Context, command: &CommandInteraction) {
        let name = command.data.name.as_str();
        let Some(handler) = self.autocompletes.get(name) else {
            return;
        };
        let deadline = crate::utils::interaction::autocomplete_deadline();
        let result = tokio::time::timeout(
            deadline,
            AssertUnwindSafe(handler.handle(ctx, command)).catch_unwind(),
        )
        .await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                tracing::error!(
                    target: "interaction",
                    interaction_id = command.id.get(),
                    command = name,
                    handler = "autocomplete",
                    "handler autocomplete zakonczyl sie panika"
                );
            }
            Err(_) => {
                tracing::error!(
                    target: "interaction",
                    interaction_id = command.id.get(),
                    command = name,
                    handler = "autocomplete",
                    timeout_ms = deadline.as_millis() as u64,
                    "autocomplete przekroczyl limit czasu odpowiedzi"
                );
            }
        }
    }

    async fn dispatch_component(&self, ctx: &Context, component: &ComponentInteraction) {
        let id = component.data.custom_id.as_str();
        match &component.data.kind {
            ComponentInteractionDataKind::Button => {
                if let Some(handler) = find_route(id, &self.button_routes, &self.buttons) {
                    handler.handle(ctx, component).await;
                } else {
                    tracing::debug!("[Router] Brak handlera dla przycisku {id}");
                }
            }
            ComponentInteractionDataKind::StringSelect { .. } => {
                if let Some(handler) = find_route(id, &self.select_routes, &self.selects) {
                    handler.handle(ctx, component).await;
                } else {
                    tracing::debug!("[Router] Brak handlera dla select {id}");
                }
            }
            _ => {}
        }
    }

    async fn dispatch_modal(&self, ctx: &Context, modal: &ModalInteraction) {
        let id = modal.data.custom_id.as_str();
        if let Some(handler) = find_route(id, &self.modal_routes, &self.modals) {
            handler.handle(ctx, modal).await;
        } else {
            tracing::debug!("[Router] Brak handlera dla modala {id}");
        }
    }
}

impl Default for CommandManager {
    fn default() -> Self {
        Self::new()
    }
}
