use chrono::{Local, Timelike, Utc};
use serenity::all::{
    CommandInteraction, CommandOptionType, ComponentInteraction, ComponentInteractionDataKind, Context,
    CreateActionRow, CreateCommand, CreateCommandOption, CreateSelectMenu, CreateSelectMenuKind,
    CreateSelectMenuOption,
};

use crate::core::{
    BoxFuture, CommandRegistration, SelectHandler, SelectRegistration, SlashCommand,
};
use crate::models::PollStored;
use crate::state::state;
use crate::ui::{self, Panel, bar, trim};
use crate::utils::interaction::{
    actor_id, component_reply_panel, component_update_panel, reply_panel, string_option,
};

const MAX_OPTIONS: usize = 10;
const TTL_MILLIS: i64 = 24 * 60 * 60 * 1000;

struct PollCommand;

impl SlashCommand for PollCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("poll")
            .description("Utwórz ankietę dla społeczności")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "pytanie", "Treść pytania")
                    .required(true),
            )
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "opcje",
                    "Odpowiedzi oddzielone przecinkami",
                )
                .required(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_poll(ctx, command).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(PollCommand) }
}

fn now_millis() -> i64 {
    Utc::now().timestamp_millis()
}

fn cleanup_expired() {
    let cutoff = now_millis() - TTL_MILLIS;
    let state = state();
    let removed = state.polls.write(|map| {
        let before = map.len();
        map.retain(|_, poll| poll.created_at >= cutoff);
        before != map.len()
    });
    if removed {
        state.polls.save();
    }
}

fn build_panel(poll_id: &str, poll: &PollStored) -> Panel {
    let total: usize = poll.votes.iter().map(Vec::len).sum();
    let mut panel = ui::brand("Ankieta").text(format!("**{}**", trim(&poll.question, 240)));

    for (index, option) in poll.options.iter().enumerate() {
        let count = poll.votes.get(index).map(Vec::len).unwrap_or(0);
        let ratio = if total > 0 {
            count as f64 / total as f64
        } else {
            0.0
        };
        panel = panel.field(
            format!("{}. {}", index + 1, option),
            format!("{}\n-# `{}` głosów", bar(ratio), count),
        );
    }

    let options: Vec<CreateSelectMenuOption<'static>> = poll
        .options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let count = poll.votes.get(index).map(Vec::len).unwrap_or(0);
            CreateSelectMenuOption::new(
                format!("{}. {}", index + 1, trim(option, 90)),
                index.to_string(),
            )
            .description(format!("{count} głosów"))
        })
        .collect();

    let menu = CreateSelectMenu::new(
        format!("poll_{poll_id}"),
        CreateSelectMenuKind::String {
            options: options.into(),
        },
    )
    .placeholder("Wybierz odpowiedź");

    panel
        .row(CreateActionRow::SelectMenu(menu))
        .field("Głosowanie", "Wybierz opcję z listy poniżej")
        .field("Autor", &poll.author)
        .footer()
}

async fn handle_poll(ctx: &Context, command: &CommandInteraction) {
    let Some(question) = string_option(command, "pytanie") else {
        let panel = ui::error("Brak wymaganych danych")
            .text("Użycie: `/poll <pytanie> <opcje oddzielone przecinkiem>`")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    };
    let Some(options_raw) = string_option(command, "opcje") else {
        let panel = ui::error("Brak wymaganych danych")
            .text("Użycie: `/poll <pytanie> <opcje oddzielone przecinkiem>`")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    };

    let options: Vec<String> = options_raw
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    if options.len() < 2 || options.len() > MAX_OPTIONS {
        let panel = ui::error("Nieprawidłowa liczba opcji")
            .text("Podaj od 2 do 10 opcji oddzielonych przecinkiem.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }

    cleanup_expired();
    let state = state();
    let mut raw_id = now_millis();
    let poll_id = state.polls.read(|map| loop {
        let candidate = raw_id.to_string();
        if !map.contains_key(&candidate) {
            break candidate;
        }
        raw_id += 1;
    });

    let votes = vec![Vec::new(); options.len()];
    let poll = PollStored {
        question,
        options,
        votes,
        author: format!("<@{}>", actor_id(command)),
        created_at: now_millis(),
    };

    state.polls.write(|map| {
        map.insert(poll_id.clone(), poll.clone());
    });
    state.polls.save();

    let panel = build_panel(&poll_id, &poll);
    reply_panel(ctx, command, panel, false).await;
}

struct PollSelect;

impl SelectHandler for PollSelect {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let custom_id = interaction.data.custom_id.as_str();
            let Some(poll_id) = custom_id.strip_prefix("poll_").map(str::to_string) else {
                return;
            };
            let selected = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    match values.first().and_then(|value| value.parse::<usize>().ok()) {
                        Some(index) => index,
                        None => return,
                    }
                }
                _ => return,
            };

            let state = state();
            let poll = state.polls.read(|map| map.get(&poll_id).cloned());
            let Some(mut poll) = poll else {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::warn("Ankieta wygasła")
                        .text("Ta ankieta nie jest już aktywna.")
                        .footer(),
                    true,
                )
                .await;
                return;
            };
            if now_millis() - poll.created_at > TTL_MILLIS {
                state.polls.write(|map| {
                    map.remove(&poll_id);
                });
                state.polls.save();
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::warn("Ankieta wygasła")
                        .text("Ta ankieta nie jest już aktywna.")
                        .footer(),
                    true,
                )
                .await;
                return;
            }
            if selected >= poll.options.len() {
                return;
            }
            if poll.votes.len() < poll.options.len() {
                poll.votes.resize_with(poll.options.len(), Vec::new);
            }

            let user_id = interaction.user.id.get().to_string();
            for votes in &mut poll.votes {
                votes.retain(|voter| voter != &user_id);
            }
            if let Some(votes) = poll.votes.get_mut(selected) {
                votes.push(user_id.clone());
            }

            state.polls.write(|map| {
                map.insert(poll_id.clone(), poll.clone());
            });
            state.polls.mark_dirty();

            if let Some(guild_id) = interaction.guild_id {
                let now = Local::now();
                state.analytics.poll_vote(
                    &guild_id.to_string(),
                    &user_id,
                    &now.format("%Y-%m-%d").to_string(),
                    now.hour() as usize,
                );
            }

            component_update_panel(ctx, interaction, build_panel(&poll_id, &poll)).await;
        })
    }
}

inventory::submit! {
    SelectRegistration { key: "poll_", create: || Box::new(PollSelect) }
}
