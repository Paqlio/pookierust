use std::time::Duration;

use base64::Engine;
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context, CreateActionRow,
    CreateButton, CreateCommand, CreateCommandOption,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::ui::{self, trim};
use crate::utils::interaction::{
    avatar_url, component_update_panel, edit_panel, integer_option, member_avatar, reply_panel,
    string_option, user_option,
};

struct CoinCommand {
    name: &'static str,
}

impl SlashCommand for CoinCommand {
    fn build(&self) -> CreateCommand<'static> {
        if self.name == "coinflip" {
            CreateCommand::new("coinflip")
                .description("Rzut monetą - orzeł czy reszka?")
                .add_option(
                    CreateCommandOption::new(CommandOptionType::String, "wybor", "Twój typ (opcjonalnie)")
                        .add_string_choice("Orzeł", "ORZEL")
                        .add_string_choice("Reszka", "RESZKA"),
                )
                .add_option(CreateCommandOption::new(CommandOptionType::String, "o_co", "O co rzucacie? np. kto płaci za kawę"))
                .add_option(
                    CreateCommandOption::new(CommandOptionType::Integer, "rzuty", "Liczba rzutów (1-10, domyślnie 1)")
                        .min_int_value(1)
                        .max_int_value(10),
                )
        } else {
            CreateCommand::new("moneta")
                .description("Statystyki rzutów monetą")
                .add_option(CreateCommandOption::new(CommandOptionType::User, "uzytkownik", "Czyje statystyki pokazać"))
        }
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.name == "coinflip" {
                handle_coinflip(ctx, command).await;
            } else {
                handle_moneta(ctx, command).await;
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(CoinCommand { name: "coinflip" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(CoinCommand { name: "moneta" }) }
}

async fn handle_coinflip(ctx: &Context, command: &CommandInteraction) {
    let Some(member) = command.member.as_deref() else { return };
    let guess = string_option(command, "wybor");
    let stake = string_option(command, "o_co").and_then(|s| {
        let trimmed = s.trim().to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    });
    let flips = integer_option(command, "rzuty").unwrap_or(1).clamp(1, 10) as i32;
    let pending = ui::brand("Rzut monetą")
        .header(member_avatar(member), member.display_name(), Some("`🪙`〡Rzucam monetą."))
        .text("`🪙`〡Chwila prawdy...")
        .footer();
    let pending = pending.add_file_bytes("banner.png", ui::assets::banner());
    let _ = pending;
    reply_panel(ctx, command, pending, false).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let user_id = member.user.id.get().to_string();
    let guild_id = command.guild_id.map(|g| g.get().to_string()).unwrap_or_default();
    let avatar = member_avatar(member);
    let panel = resolve_coinflip(&user_id, &guild_id, &avatar, flips, guess.as_deref(), stake.as_deref());
    edit_panel(ctx, command, panel).await;
}

fn resolve_coinflip(
    user_id: &str,
    guild_id: &str,
    avatar: &str,
    flips: i32,
    guess: Option<&str>,
    stake: Option<&str>,
) -> ui::Panel {
    let mut heads = 0;
    let mut line = String::new();
    for _ in 0..flips {
        let head = rand::random::<bool>();
        if head {
            heads += 1;
        }
        line.push_str(if head { "🪙" } else { "⚪" });
    }
    let tails = flips - heads;
    let tie = heads == tails;
    let state = crate::state::state();
    let entry = state.coinflip.mutate(user_id, |entry| entry.flips += flips as i64);
    let mut won: Option<bool> = None;
    let mut final_entry = entry.clone();
    if let Some(guess) = guess
        && !tie {
            let majority_heads = heads > tails;
            let is_win = (guess == "ORZEL" && majority_heads) || (guess == "RESZKA" && !majority_heads);
            won = Some(is_win);
            final_entry = state.coinflip.mutate(user_id, |entry| {
                entry.guesses += 1;
                if is_win {
                    entry.wins += 1;
                    entry.streak += 1;
                    if entry.streak > entry.best {
                        entry.best = entry.streak;
                    }
                } else {
                    entry.streak = 0;
                }
            });
        }
    state.coinflip.mark_dirty();
    if !guild_id.is_empty() {
        let now = chrono::Local::now();
        state.analytics.coinflip(
            guild_id,
            user_id,
            flips as i64,
            if won == Some(true) { 1 } else { 0 },
            &now.format("%Y-%m-%d").to_string(),
            now.hour() as usize,
        );
    }
    let title = if tie {
        "Remis!".to_string()
    } else if flips == 1 {
        if heads > tails { "Orzeł!".to_string() } else { "Reszka!".to_string() }
    } else if heads > tails {
        "Przewaga orła!".to_string()
    } else {
        "Przewaga reszki!".to_string()
    };
    let mut panel = ui::brand("Rzut monetą")
        .header(avatar, title, Some("`🪙`〡Wynik rzutu"));
    if flips > 1 {
        panel = panel.text(format!("`🪙`〡{line}  (`{heads}:{tails}`)"));
    }
    if let Some(stake) = stake {
        panel = panel.field("`📜`〡O co rzut", trim(stake, 200));
    }
    if let Some(guess) = guess {
        let guess_name = if guess == "ORZEL" { "Orzeł" } else { "Reszka" };
        if tie {
            panel = panel.field("`❓`〡Twój typ", format!("{guess_name} - remis, brak rozstrzygnięcia"));
        } else {
            let won = won.unwrap_or(false);
            panel = panel.field(
                format!("`{}`〡Twój typ", if won { "✅" } else { "❌" }),
                format!("{guess_name}{}", if won { " - trafiłeś!" } else { " - pudło" }),
            );
            panel = panel.field(
                "`🔥`〡Seria",
                format!("`{}` (rekord: `{}`)", final_entry.streak, final_entry.best),
            );
        }
    }
    let reroll = reroll_id(flips, guess, stake);
    panel
        .row(CreateActionRow::buttons(vec![
            CreateButton::new(reroll).label("🪙 Rzuć ponownie").style(ButtonStyle::Primary),
        ]))
        .footer()
}

fn reroll_id(flips: i32, guess: Option<&str>, stake: Option<&str>) -> String {
    let encoded_stake = match stake {
        Some(stake) if !stake.trim().is_empty() => base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(trim(stake, 40).as_bytes()),
        _ => "-".into(),
    };
    format!("coin:roll:{flips}:{}:{encoded_stake}", guess.unwrap_or("-"))
}

struct CoinButton;

impl ButtonHandler for CoinButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            if !id.starts_with("coin:roll:") {
                return;
            }
            let parts: Vec<&str> = id.splitn(5, ':').collect();
            if parts.len() < 5 {
                return;
            }
            let Ok(flips) = parts[2].parse::<i32>() else { return };
            let flips = flips.clamp(1, 10);
            let guess = if parts[3] == "-" { None } else { Some(parts[3]) };
            let stake = if parts[4] == "-" || parts[4].is_empty() {
                None
            } else {
                base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(parts[4])
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
            };
            crate::utils::interaction::component_defer(ctx, interaction).await;
            tokio::time::sleep(Duration::from_millis(900)).await;
            let user_id = interaction.user.id.get().to_string();
            let guild_id = interaction.guild_id.map(|g| g.get().to_string()).unwrap_or_default();
            let avatar = interaction.user.avatar_url().unwrap_or_else(|| interaction.user.face());
            let panel = resolve_coinflip(&user_id, &guild_id, &avatar, flips, guess, stake.as_deref());
            component_update_panel(ctx, interaction, panel).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "coin:roll:", create: || Box::new(CoinButton) }
}

async fn handle_moneta(ctx: &Context, command: &CommandInteraction) {
    let target = user_option(command, "uzytkownik");
    let (user_id, name, avatar, is_bot) = if let Some(user) = target {
        (
            user.id.get().to_string(),
            user.display_name().to_string(),
            avatar_url(&user),
            user.bot(),
        )
    } else if let Some(member) = command.member.as_deref() {
        (
            member.user.id.get().to_string(),
            member.display_name().to_string(),
            member_avatar(member),
            member.user.bot(),
        )
    } else {
        let user = &command.user;
        (user.id.get().to_string(), user.display_name().to_string(), avatar_url(user), user.bot())
    };
    if is_bot {
        reply_panel(ctx, command, ui::warn("Boty nie rzucają monetą 🪙").text("Sprawdź statystyki człowieka!").footer(), true).await;
        return;
    }
    let state = crate::state::state();
    let entry = state.coinflip.find(&user_id).unwrap_or_default();
    let percent = if entry.guesses > 0 {
        (entry.wins as f64 * 100.0 / entry.guesses as f64).round() as i64
    } else {
        0
    };
    let rank = if entry.best > 0 { state.coinflip.rank(&user_id) } else { 0 };
    let panel = ui::brand("Statystyki monety")
        .header(&avatar, &name, Some("`🪙`〡Rzuty monetą"))
        .field("`🪙`〡Rzuty", format!("**{}** • typowania **{}**", entry.flips, entry.guesses))
        .field("`✅`〡Trafienia", format!("**{}** z {} (`{percent}%`)", entry.wins, entry.guesses))
        .field("`🔥`〡Seria", format!("`{}` (rekord: `{}`)", entry.streak, entry.best))
        .field(
            "`🏆`〡Miejsce",
            if rank > 0 {
                format!("#{rank} w klasyfikacji rekordów")
            } else {
                "brak - zagraj o pierwszy rekord!".to_string()
            },
        )
        .footer();
    reply_panel(ctx, command, panel, false).await;
}

use chrono::Timelike;
