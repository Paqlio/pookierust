use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Local, Timelike};
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context, CreateCommand,
    CreateCommandOption, CreateComponent, CreateMessage, FullEvent, GenericChannelId, Http,
    MessageFlags,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, EventHandler as CoreEventHandler,
    EventRegistration, SlashCommand,
};
use crate::models::{GiveawayHistory, GiveawayStored};
use crate::state::state;
use crate::ui::{self, Panel, trim};
use crate::utils::interaction::{
    actor_id, component_reply_panel, component_update_panel, is_admin, reply_panel, string_option,
};

struct GiveawayCommand;

impl SlashCommand for GiveawayCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("losowanie")
            .description("Rozpocznij losowanie nagrody na serwerze")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "czas", "Czas trwania, np. 30m, 2h, 1d")
                    .required(true),
            )
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "nagroda", "Nagroda do wygrania")
                    .required(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_giveaway(ctx, command).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(GiveawayCommand) }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_time_minutes(input: &str) -> i64 {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    let bytes = cleaned.as_bytes();
    let mut total: i64 = 0;
    let mut i = 0usize;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let Ok(value) = cleaned[start..i].parse::<i64>() else {
            continue;
        };
        if i >= bytes.len() {
            break;
        }
        let multiplier = match bytes[i] as char {
            'd' => 1440,
            'h' => 60,
            'm' => 1,
            _ => 0,
        };
        if multiplier > 0 {
            total = total.saturating_add(value.saturating_mul(multiplier));
            i += 1;
        }
    }
    total
}

fn build_panel(giveaway: &GiveawayStored) -> Panel {
    ui::brand("Losowanie")
        .text("Kliknij przycisk poniżej, aby wziąć udział.")
        .field("Nagroda", trim(&giveaway.prize, 200))
        .field("Uczestnicy", format!("`{}`", giveaway.participants.len()))
        .field("Organizator", &giveaway.organizer)
        .field(
            "Koniec",
            format!("<t:{}:R> · <t:{}:f>", giveaway.end_unix, giveaway.end_unix),
        )
        .footer()
        .buttons(vec![ui::button(
            "giveaway_join",
            format!("Weź udział ({})", giveaway.participants.len()),
            ButtonStyle::Primary,
        )])
}

async fn send_channel_panel(http: &Http, channel_id: GenericChannelId, panel: Panel) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        message = message.files(files);
    }
    if let Err(err) = channel_id.send_message(http, message).await {
        tracing::error!("[Giveaway] Nie udało się wysłać wiadomości: {err}");
    }
}

async fn handle_giveaway(ctx: &Context, command: &CommandInteraction) {
    if !is_admin(command) {
        reply_panel(
            ctx,
            command,
            ui::error("Brak uprawnień.").footer(),
            true,
        )
        .await;
        return;
    }

    let Some(time_raw) = string_option(command, "czas") else {
        reply_panel(
            ctx,
            command,
            ui::error("Brak wymaganych danych").footer(),
            true,
        )
        .await;
        return;
    };
    let Some(prize_raw) = string_option(command, "nagroda") else {
        reply_panel(
            ctx,
            command,
            ui::error("Brak wymaganych danych").footer(),
            true,
        )
        .await;
        return;
    };

    let total_minutes = parse_time_minutes(&time_raw);
    if total_minutes <= 0 {
        let panel = ui::error("Nieprawidłowy format czasu")
            .text("Przykłady: `30m`, `2h`, `1d`, `1d6h`, `2d12h30m`")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }

    let prize = prize_raw.trim().to_string();
    let organizer = format!("<@{}>", actor_id(command));
    let end_unix = unix_now().saturating_add(total_minutes.saturating_mul(60));
    let channel_id = command.channel_id;
    let giveaway = GiveawayStored {
        channel_id: channel_id.to_string(),
        prize,
        organizer,
        end_unix,
        participants: Vec::new(),
    };

    let panel = build_panel(&giveaway);
    reply_panel(ctx, command, panel, false).await;

    let message_id = match command.get_response(&ctx.http).await {
        Ok(message) => message.id,
        Err(err) => {
            tracing::error!("[Giveaway] Nie udało się pobrać wiadomości losowania: {err}");
            return;
        }
    };
    let id = message_id.to_string();

    let state = state();
    state.giveaways.write(|map| {
        map.insert(id.clone(), giveaway.clone());
    });
    state.giveaways.save();

    if let Some(guild_id) = command.guild_id {
        let now = Local::now();
        state.analytics.giveaway_started(
            &guild_id.to_string(),
            &now.format("%Y-%m-%d").to_string(),
            now.hour() as usize,
        );
    }

    if mark_active(&id) {
        spawn_end_task(ctx.http.clone(), id, end_unix);
    }
}

fn mark_active(id: &str) -> bool {
    state()
        .giveaway_active
        .write()
        .map(|mut set| set.insert(id.to_string()))
        .unwrap_or(false)
}

fn clear_active(id: &str) {
    if let Ok(mut set) = state().giveaway_active.write() {
        set.remove(id);
    }
}

fn spawn_end_task(http: Arc<Http>, id: String, end_unix: i64) {
    tokio::spawn(async move {
        let delay = end_unix.saturating_sub(unix_now()).max(0) as u64;
        if delay > 0 {
            tokio::time::sleep(Duration::from_secs(delay)).await;
        }
        end_giveaway(&http, &id).await;
    });
}

fn record_history(id: &str, giveaway: &GiveawayStored, winner: Option<&str>) {
    let state = state();
    let entry = GiveawayHistory {
        id: id.to_string(),
        channel_id: giveaway.channel_id.clone(),
        prize: giveaway.prize.clone(),
        organizer: giveaway.organizer.clone(),
        winner: winner.unwrap_or_default().to_string(),
        end_unix: giveaway.end_unix,
        finished_at: unix_now(),
        participants: giveaway.participants.clone(),
    };
    state.giveaway_history.write(|map| {
        map.insert(id.to_string(), entry);
        if map.len() > 500 {
            let oldest = {
                map.iter()
                    .min_by_key(|(_, item)| item.finished_at)
                    .map(|(key, _)| key.clone())
            };
            if let Some(oldest) = oldest {
                map.remove(&oldest);
            }
        }
    });
    state.giveaway_history.save();
}

/// Konczy losowanie, zapisuje historie i wysyla wynik na kanal.
pub async fn end_giveaway(http: &Http, id: &str) -> bool {
    clear_active(id);
    let state = state();
    let giveaway = state.giveaways.write(|map| map.remove(id));
    let Some(giveaway) = giveaway else {
        return false;
    };
    state.giveaways.save();

    let channel = giveaway.channel_id.parse::<GenericChannelId>().ok();
    let participants = &giveaway.participants;
    if participants.is_empty() {
        record_history(id, &giveaway, None);
        if let Some(channel) = channel {
            let panel = ui::warn("Losowanie zakończone")
                .text(format!(
                    "Nikt nie wziął udziału, nagroda **{}** przepadła.",
                    trim(&giveaway.prize, 200)
                ))
                .footer();
            send_channel_panel(http, channel, panel).await;
        }
        return true;
    }

    let winner = participants[rand::random_range(0..participants.len())].clone();
    record_history(id, &giveaway, Some(&winner));

    if let Some(channel) = channel {
        let panel = ui::success("Losowanie zakończone")
            .text(format!("<@{winner}>"))
            .field("Zwycięzca", format!("<@{winner}>"))
            .field("Nagroda", trim(&giveaway.prize, 200))
            .field("Uczestników", format!("`{}`", participants.len()))
            .text("Zwycięzca proszony jest o kontakt z administracją w sprawie odbioru nagrody.")
            .footer();
        send_channel_panel(http, channel, panel).await;
    }
    true
}

/// Anuluje aktywne losowanie bez wybierania zwyciezcy.
pub fn cancel_giveaway(id: &str) -> bool {
    clear_active(id);
    let state = state();
    let removed = state.giveaways.write(|map| map.remove(id).is_some());
    if removed {
        state.giveaways.save();
    }
    removed
}

/// Ponownie losuje zwyciezce z historii losowania.
pub async fn reroll_giveaway(http: &Http, id: &str) -> Option<String> {
    let state = state();
    let entry = state.giveaway_history.read(|map| map.get(id).cloned())?;
    if entry.participants.is_empty() {
        return None;
    }
    let mut candidates = entry.participants.clone();
    if candidates.len() > 1 && !entry.winner.is_empty() {
        candidates.retain(|candidate| candidate != &entry.winner);
    }
    if candidates.is_empty() {
        return None;
    }
    let winner = candidates[rand::random_range(0..candidates.len())].clone();

    state.giveaway_history.write(|map| {
        if let Some(item) = map.get_mut(id) {
            item.winner = winner.clone();
            item.finished_at = unix_now();
        }
    });
    state.giveaway_history.save();

    if let Ok(channel) = entry.channel_id.parse::<GenericChannelId>() {
        let panel = ui::success("Ponowne losowanie")
            .text(format!("<@{winner}>"))
            .field("Zwycięzca", format!("<@{winner}>"))
            .field("Nagroda", trim(&entry.prize, 200))
            .text("Wynik poprzedniego losowania został zastąpiony nowym.")
            .footer();
        send_channel_panel(http, channel, panel).await;
    }
    Some(winner)
}

fn resume_giveaways(http: Arc<Http>) {
    let entries: Vec<(String, i64)> = state().giveaways.read(|map| {
        map.iter()
            .map(|(id, giveaway)| (id.clone(), giveaway.end_unix))
            .collect()
    });
    for (id, end_unix) in entries {
        if mark_active(&id) {
            spawn_end_task(http.clone(), id, end_unix);
        }
    }
}

struct GiveawayReadyHandler;

impl CoreEventHandler for GiveawayReadyHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        &[crate::core::EventKind::Ready]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if matches!(event, FullEvent::Ready { .. }) {
                resume_giveaways(ctx.http.clone());
            }
        })
    }
}

inventory::submit! {
    EventRegistration { create: || Box::new(GiveawayReadyHandler) }
}

enum JoinResult {
    Ended,
    Already,
    Joined(GiveawayStored),
}

struct GiveawayJoinButton;

impl ButtonHandler for GiveawayJoinButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != "giveaway_join" {
                return;
            }
            let message_id = interaction.message.id.to_string();
            let user_id = interaction.user.id.get().to_string();
            let state = state();
            let result = state.giveaways.write(|map| {
                let Some(giveaway) = map.get_mut(&message_id) else {
                    return JoinResult::Ended;
                };
                if giveaway.participants.contains(&user_id) {
                    return JoinResult::Already;
                }
                giveaway.participants.push(user_id.clone());
                JoinResult::Joined(giveaway.clone())
            });

            match result {
                JoinResult::Ended => {
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::warn("Losowanie zostało już zakończone.").footer(),
                        true,
                    )
                    .await;
                }
                JoinResult::Already => {
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::warn("Bierzesz już udział w tym losowaniu.").footer(),
                        true,
                    )
                    .await;
                }
                JoinResult::Joined(giveaway) => {
                    state.giveaways.mark_dirty();
                    if let Some(guild_id) = interaction.guild_id {
                        let now = Local::now();
                        state.analytics.giveaway_join(
                            &guild_id.to_string(),
                            &user_id,
                            &now.format("%Y-%m-%d").to_string(),
                            now.hour() as usize,
                        );
                    }
                    component_update_panel(ctx, interaction, build_panel(&giveaway)).await;
                }
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "giveaway_join", create: || Box::new(GiveawayJoinButton) }
}
