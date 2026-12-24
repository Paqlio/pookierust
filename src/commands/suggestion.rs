use std::collections::HashSet;

use chrono::{Local, Timelike, Utc};
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context, CreateCommand,
    CreateCommandOption, Permissions,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::models::Suggestion;
use crate::state::state;
use crate::ui::{self, Panel, trim};
use crate::utils::interaction::{
    actor_id, component_reply_panel, component_update_panel, reply_panel, string_option,
};

struct SuggestionCommand {
    name: &'static str,
}

impl SlashCommand for SuggestionCommand {
    fn build(&self) -> CreateCommand<'static> {
        match self.name {
            "suggestion" => CreateCommand::new("propozycja")
                .description("Zgłoś propozycję ulepszenia serwera")
                .add_option(
                    CreateCommandOption::new(CommandOptionType::String, "tresc", "Treść propozycji")
                        .required(true),
                ),
            _ => CreateCommand::new("stopka").description("Pokaż pięć najwyżej ocenionych propozycji"),
        }
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match self.name {
                "suggestion" => handle_submit(ctx, command).await,
                _ => handle_top(ctx, command).await,
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(SuggestionCommand { name: "suggestion" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(SuggestionCommand { name: "stopka" }) }
}

fn build_panel(id: &str, sug: &Suggestion, with_buttons: bool) -> Panel {
    let title = format!("Propozycja #{id}");
    let panel = match sug.status.as_str() {
        "accepted" => ui::success(format!("{title} · zaakceptowana")),
        "rejected" => ui::error(format!("{title} · odrzucona")),
        _ => ui::brand(title),
    };
    let mut panel = panel
        .text(trim(&sug.content, 3000))
        .field("Za", format!("`{}`", sug.upvotes.len()))
        .field("Przeciw", format!("`{}`", sug.downvotes.len()))
        .field("Autor", format!("<@{}>", sug.author))
        .footer();
    if with_buttons {
        panel = panel.buttons(vec![
            ui::button(
                format!("sug:up:{id}"),
                format!("Za ({})", sug.upvotes.len()),
                ButtonStyle::Success,
            ),
            ui::button(
                format!("sug:down:{id}"),
                format!("Przeciw ({})", sug.downvotes.len()),
                ButtonStyle::Danger,
            ),
            ui::button(
                format!("sug:accept:{id}"),
                "Akceptuj",
                ButtonStyle::Secondary,
            ),
            ui::button(
                format!("sug:reject:{id}"),
                "Odrzuć",
                ButtonStyle::Secondary,
            ),
        ]);
    }
    panel
}

async fn handle_submit(ctx: &Context, command: &CommandInteraction) {
    let Some(content) = string_option(command, "tresc") else {
        reply_panel(
            ctx,
            command,
            ui::error("Podaj treść propozycji.").footer(),
            true,
        )
        .await;
        return;
    };

    let id: String = uuid::Uuid::new_v4().to_string().chars().take(8).collect();
    let author_id = actor_id(command).get().to_string();
    let sug = Suggestion {
        author: author_id.clone(),
        content,
        status: "open".to_string(),
        timestamp: Utc::now().timestamp(),
        upvotes: HashSet::new(),
        downvotes: HashSet::new(),
    };

    let state = state();
    state.suggestions.write(|map| {
        map.insert(id.clone(), sug.clone());
        if map.len() > 5000 {
            let oldest = {
                map.iter()
                    .min_by_key(|(_, item)| item.timestamp)
                    .map(|(key, _)| key.clone())
            };
            if let Some(oldest) = oldest {
                map.remove(&oldest);
            }
        }
    });
    state.suggestions.mark_dirty();

    if let Some(guild_id) = command.guild_id {
        let now = Local::now();
        state.analytics.suggestion(
            &guild_id.to_string(),
            &author_id,
            &now.format("%Y-%m-%d").to_string(),
            now.hour() as usize,
        );
    }

    let panel = build_panel(&id, &sug, true);
    reply_panel(ctx, command, panel, false).await;
}

async fn handle_top(ctx: &Context, command: &CommandInteraction) {
    let state = state();
    let mut top: Vec<(String, Suggestion)> = state.suggestions.read(|map| {
        map.iter()
            .filter(|(_, sug)| sug.status == "open")
            .map(|(id, sug)| (id.clone(), sug.clone()))
            .collect()
    });
    top.sort_by_key(|a| std::cmp::Reverse(a.1.upvotes.len()));
    top.truncate(5);

    if top.is_empty() {
        let panel = ui::brand("Najlepsze propozycje")
            .text("Nie ma jeszcze żadnych aktywnych propozycji.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }

    let mut panel = ui::brand("Najlepsze propozycje")
        .text("Propozycje najwyżej ocenione przez społeczność.");
    for (id, sug) in top {
        panel = panel.field(
            format!(
                "#{} · {} za, {} przeciw",
                id,
                sug.upvotes.len(),
                sug.downvotes.len()
            ),
            trim(&sug.content, 200),
        );
    }
    reply_panel(ctx, command, panel.footer(), true).await;
}

fn parse_custom_id(custom_id: &str) -> Option<(&str, &str)> {
    if let Some(rest) = custom_id.strip_prefix("sug:") {
        let (action, id) = rest.split_once(':')?;
        if !id.is_empty() {
            return Some((action, id));
        }
        return None;
    }
    const LEGACY: [(&str, &str); 5] = [
        ("sug_up_", "up"),
        ("sug_down_", "down"),
        ("sug_accept_", "accept"),
        ("sug_reject_", "reject"),
        ("sug_close_", "close"),
    ];
    for (prefix, action) in LEGACY {
        if let Some(id) = custom_id.strip_prefix(prefix)
            && !id.is_empty() {
                return Some((action, id));
            }
    }
    None
}

fn is_admin_component(interaction: &ComponentInteraction) -> bool {
    interaction.app_permissions.contains(Permissions::ADMINISTRATOR)
        || interaction
            .member
            .as_ref()
            .and_then(|member| member.permissions)
            .is_some_and(|permissions| permissions.contains(Permissions::ADMINISTRATOR))
}

struct SuggestionButton;

impl ButtonHandler for SuggestionButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let custom_id = interaction.data.custom_id.as_str();
            let Some((action, sug_id)) = parse_custom_id(custom_id) else {
                return;
            };
            let sug_id = sug_id.to_string();
            let state = state();

            let exists = state.suggestions.read(|map| map.contains_key(&sug_id));
            if !exists {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Ta propozycja już nie istnieje.").footer(),
                    true,
                )
                .await;
                return;
            }

            let user_id = interaction.user.id.get().to_string();
            match action {
                "up" | "down" => {
                    let is_up = action == "up";
                    let updated = state.suggestions.write(|map| {
                        let sug = map.get_mut(&sug_id)?;
                        if is_up {
                            if !sug.upvotes.remove(&user_id) {
                                sug.upvotes.insert(user_id.clone());
                                sug.downvotes.remove(&user_id);
                            }
                        } else if !sug.downvotes.remove(&user_id) {
                            sug.downvotes.insert(user_id.clone());
                            sug.upvotes.remove(&user_id);
                        }
                        Some(sug.clone())
                    });
                    match updated {
                        Some(sug) => {
                            state.suggestions.mark_dirty();
                            let panel = build_panel(&sug_id, &sug, true);
                            component_update_panel(ctx, interaction, panel).await;
                        }
                        None => {
                            component_reply_panel(
                                ctx,
                                interaction,
                                ui::error("Ta propozycja już nie istnieje.").footer(),
                                true,
                            )
                            .await;
                        }
                    }
                }
                "accept" | "reject" | "close" => {
                    if !is_admin_component(interaction) {
                        component_reply_panel(
                            ctx,
                            interaction,
                            ui::error("Tylko administracja może rozpatrywać propozycje.").footer(),
                            true,
                        )
                        .await;
                        return;
                    }
                    let status = if action == "reject" {
                        "rejected"
                    } else {
                        "accepted"
                    };
                    let updated = state.suggestions.write(|map| {
                        let sug = map.get_mut(&sug_id)?;
                        sug.status = status.to_string();
                        Some(sug.clone())
                    });
                    match updated {
                        Some(sug) => {
                            state.suggestions.mark_dirty();
                            let panel = build_panel(&sug_id, &sug, false);
                            component_update_panel(ctx, interaction, panel).await;
                        }
                        None => {
                            component_reply_panel(
                                ctx,
                                interaction,
                                ui::error("Ta propozycja już nie istnieje.").footer(),
                                true,
                            )
                            .await;
                        }
                    }
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "sug:", create: || Box::new(SuggestionButton) }
}
inventory::submit! {
    ButtonRegistration { key: "sug_", create: || Box::new(SuggestionButton) }
}
