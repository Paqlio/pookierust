use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::storage::LevelEntry;
use crate::ui::{self, bar, relative_time};
use crate::ui::panel::bar_width;
use crate::utils::interaction::{avatar_url, member_avatar, reply_panel, user_option, user_option_id};

struct UserCommand;

impl SlashCommand for UserCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("user")
            .description("Profil użytkownika (poziomy, ranking, moneta)")
            .add_option(CreateCommandOption::new(CommandOptionType::User, "uzytkownik", "Użytkownik do sprawdzenia (domyślnie Ty)"))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let target_user = user_option(command, "uzytkownik");
            let target_id = target_user
                .as_ref()
                .map(|u| u.id)
                .or_else(|| user_option_id(command, "uzytkownik"))
                .unwrap_or_else(|| command.member.as_ref().map(|m| m.user.id).unwrap_or(command.user.id));
            let local_member = command.member.as_deref().filter(|m| m.user.id == target_id);
            let (name, username, avatar, joined_at, bot) = if let Some(member) = local_member {
                (
                    member.display_name().to_string(),
                    member.user.name.to_string(),
                    member_avatar(member),
                    Some(member.joined_at.map(|t| t.unix_timestamp()).unwrap_or(0)),
                    member.user.bot(),
                )
            } else if let Some(user) = &target_user {
                (
                    user.display_name().to_string(),
                    user.name.to_string(),
                    avatar_url(user),
                    None,
                    user.bot(),
                )
            } else {
                (
                    command.user.display_name().to_string(),
                    command.user.name.to_string(),
                    avatar_url(&command.user),
                    None,
                    command.user.bot(),
                )
            };
            let id_string = target_id.get().to_string();
            let state = crate::state::state();
            let entry = state.levels.snapshot(&id_string).unwrap_or_default();
            let has_levels = state.levels.snapshot(&id_string).is_some();
            let ranks = state.levels.rank(&id_string);
            let roles = local_member
                .map(|m| m.roles.clone())
                .unwrap_or_default();
            let highest_role = roles
                .iter()
                .next()
                .map(|r| format!("<@&{}>", r.get()))
                .unwrap_or_else(|| "`Brak rangi`".into());
            let created = target_user
                .as_ref()
                .map(|u| u.id.created_at().unix_timestamp())
                .unwrap_or_else(|| target_id.created_at().unix_timestamp());
            let info_text = format!(
                "`📅`〡Konto Discord: **<t:{created}:D>**\n{}",
                joined_at
                    .map(|t| format!("`📥`〡Na serwerze od: **<t:{t}:D>**\n-# Dołączył(a) {}", relative_time(t)))
                    .unwrap_or_default()
            );
            let level_text = |label: &str, level: i32, xp: i64| {
                let needed = crate::storage::xp_needed(level).max(1);
                let ratio = (xp as f64 / needed as f64).clamp(0.0, 1.0);
                format!(
                    "`{}`〡**{}** • Poziom **{}**\n{} **{}%**\n-# {} / {} XP",
                    if label.starts_with('C') { "💬" } else { "🔊" },
                    label,
                    level,
                    bar_width(ratio, 16),
                    (ratio * 100.0).round() as i64,
                    xp,
                    needed
                )
            };
            let ranking_text = if has_levels {
                format!(
                    "`🏆`〡Globalny: **#{}**\n`💬`〡Tekstowy: **#{}**\n`🔊`〡Głosowy: **#{}**",
                    ranks[0], ranks[1], ranks[2]
                )
            } else {
                "-# Użytkownik nie zdobył jeszcze XP.\nNapisz coś na czacie lub dołącz do kanału głosowego!".into()
            };
            let coin = state.coinflip.find(&id_string);
            let coin_text = match coin.filter(|c| c.flips > 0) {
                Some(coin) => {
                    let percent = if coin.guesses > 0 {
                        (coin.wins as f64 * 100.0 / coin.guesses as f64).round() as i64
                    } else {
                        0
                    };
                    format!(
                        "`🪙`〡Wykonane rzuty: **{}**\n`✅`〡Poprawne trafienia: **{}** (`{percent}%`)\n`🔥`〡Aktualna seria: **{}**\n`🏆`〡Najlepsza seria: **{}**",
                        coin.flips, coin.wins, coin.streak, coin.best
                    )
                }
                None => "-# Brak rozegranych rzutów monetą.\nSpróbuj swoich sił za pomocą `/coinflip`!".into(),
            };
            let _ = bar(0.0);
            let mut panel = ui::brand("Profil użytkownika")
                .header(&avatar, &name, Some(&format!("-# @{username}\n`🎭`〡{highest_role}\n-# ID: {id_string}")))
                .heading("`ℹ️`〡Informacje o użytkowniku")
                .text(info_text)
                .separator()
                .heading("`📊`〡Poziomy aktywności")
                .text(level_text("Czat tekstowy", entry.text_level, entry.text_xp))
                .spacing()
                .text(level_text("Kanały głosowe", entry.voice_level, entry.voice_xp))
                .small(format!("Łącznie zdobyte XP: **{}**", entry.total()))
                .separator()
                .heading("`🏆`〡Ranking społeczności")
                .text(ranking_text)
                .separator()
                .heading("`🪙`〡Statystyki monety")
                .text(coin_text)
                .footer();
            if bot {
                panel = panel.small("To konto bota.");
            }
            let _ = LevelEntry::default();
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(UserCommand) }
}
