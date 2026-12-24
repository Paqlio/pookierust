use serenity::all::{
    CommandInteraction, ComponentInteraction, ComponentInteractionDataKind, Context,
    CreateActionRow, CreateButton, CreateCommand, CreateSelectMenu, CreateSelectMenuKind,
    CreateSelectMenuOption, Permissions,
};

use crate::commands::registry::{self, Category, CommandHelp};
use crate::core::{
    BoxFuture, CommandRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::ui::{self, Panel, assets};
use crate::utils::interaction::{component_update_panel, reply_panel};

struct HelpCommand;

impl SlashCommand for HelpCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("pomoc").description("Interaktywny katalog funkcji bota")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let avatar = ctx
                .cache
                .current_user()
                .avatar_url()
                .unwrap_or_else(|| ctx.cache.current_user().face());
            let permissions = command
                .member
                .as_ref()
                .and_then(|member| member.permissions)
                .unwrap_or(command.app_permissions);
            let panel = build_panel("overview", &avatar, permissions);
            reply_panel(ctx, command, panel, true).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(HelpCommand) }
}

struct HelpSelect;

impl SelectHandler for HelpSelect {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let selected = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.first().map(|value| value.to_string())
                }
                _ => None,
            }
            .unwrap_or_else(|| "overview".into());
            let avatar = ctx
                .cache
                .current_user()
                .avatar_url()
                .unwrap_or_else(|| ctx.cache.current_user().face());
            let permissions = interaction
                .member
                .as_ref()
                .and_then(|member| member.permissions)
                .unwrap_or(interaction.app_permissions);
            let panel = build_panel(&selected, &avatar, permissions);
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    SelectRegistration { key: "help_select", create: || Box::new(HelpSelect) }
}

fn visible_catalog(permissions: Permissions) -> Vec<CommandHelp> {
    let definitions = crate::command_manager().definitions();
    registry::help_catalog(&definitions)
        .into_iter()
        .filter(|entry| {
            registry::meta(&entry.name).is_none_or(|meta| registry::can_view(permissions, meta))
        })
        .collect()
}

fn category_entries(category: Category, permissions: Permissions) -> Vec<CommandHelp> {
    visible_catalog(permissions)
        .into_iter()
        .filter(|entry| entry.category == category)
        .collect()
}

fn category_for_id(id: &str) -> Option<Category> {
    Category::ALL.into_iter().find(|category| category.id() == id)
}

fn entry_text(entry: &CommandHelp) -> String {
    let title = if entry.name.contains(' ') {
        entry.name.clone()
    } else {
        format!("/{}", entry.name)
    };
    let mut text = format!("### {title}\n{}", entry.description);
    if entry.usages.len() > 1
        || entry
            .usages
            .first()
            .is_some_and(|usage| usage.contains(' ') && !usage.starts_with("Menu kontekstowe"))
    {
        let usages: Vec<String> = entry
            .usages
            .iter()
            .take(10)
            .map(|usage| format!("`{usage}`"))
            .collect();
        text.push_str(&format!("\n**Użycie:** {}", usages.join(" · ")));
    } else if let Some(usage) = entry.usages.first() {
        text.push_str(&format!("\n**Użycie:** `{usage}`"));
    }
    text.push_str(&format!("\n**Przykład:** `{}`", entry.example));
    if entry.permissions != "Wszyscy" {
        text.push_str(&format!("\n**Uprawnienia:** {}", entry.permissions));
    }
    text
}

fn build_panel(category_id: &str, avatar: &str, permissions: Permissions) -> Panel {
    let catalog = visible_catalog(permissions);
    let selected = category_for_id(category_id);
    let mut panel = match selected {
        Some(category) => {
            let entries = category_entries(category, permissions);
            let mut panel = ui::brand(format!("Pomoc · {}", category.label()))
                .text(format!(
                    "Wybierz kategorię, aby zobaczyć dostępne komendy.\n-# Widoczne funkcje: **{}**",
                    catalog.len()
                ))
                .separator();
            if entries.is_empty() {
                panel = panel.text("Brak dostępnych funkcji w tej kategorii dla Twoich uprawnień.");
            } else {
                for entry in &entries {
                    panel = panel.text(entry_text(entry));
                }
            }
            panel
        }
        None => {
            let mut panel = ui::brand("Centrum pomocy")
                .text(
                    "Wybierz kategorię z listy poniżej, aby zobaczyć dostępne komendy, przykłady użycia i wymagane uprawnienia.",
                )
                .separator();
            for category in Category::ALL {
                let count = catalog
                    .iter()
                    .filter(|entry| entry.category == category)
                    .count();
                if count == 0 {
                    continue;
                }
                panel = panel.field(
                    format!("`📂`〡{}", category.label()),
                    format!("{}\n-# Dostępne funkcje: **{count}**", category.description()),
                );
            }
            panel
        }
    };

    let mut options = vec![
        CreateSelectMenuOption::new("Przegląd", "overview")
            .description("Wszystkie kategorie i informacje ogólne"),
    ];
    for category in Category::ALL {
        let count = catalog
            .iter()
            .filter(|entry| entry.category == category)
            .count();
        if count == 0 {
            continue;
        }
        options.push(
            CreateSelectMenuOption::new(category.label(), category.id())
                .description(format!("{} ({} funkcji)", category.description(), count)),
        );
    }
    let select = CreateSelectMenu::new(
        "help_select",
        CreateSelectMenuKind::String {
            options: options.into(),
        },
    )
    .placeholder("Wybierz kategorię pomocy");
    panel = panel
        .separator()
        .banner("banner.png", assets::banner())
        .row(CreateActionRow::select_menu(select));
    if !crate::config::LINK.is_empty() {
        panel = panel.row(CreateActionRow::buttons(vec![
            CreateButton::new_link(crate::config::LINK).label("Strona"),
        ]));
    }
    let _ = avatar;
    panel.footer()
}
