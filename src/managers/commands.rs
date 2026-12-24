use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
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
                    self.dispatch_autocomplete(ctx, command).await
                }
                Interaction::Component(component) => self.dispatch_component(ctx, component).await,
                Interaction::Modal(modal) => self.dispatch_modal(ctx, modal).await,
                _ => {}
            }
        })
    }

    async fn dispatch_command(&self, ctx: &Context, command: &CommandInteraction) {
        let name = command.data.name.as_str();
        let Some(handler) = self.commands.get(name) else {
            tracing::error!("[Router] Brak handlera dla komendy /{name}");
            return;
        };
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
        if let Some(handler) = self.autocompletes.get(name) {
            handler.handle(ctx, command).await;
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
