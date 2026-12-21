use chrono::{Datelike, Duration, NaiveDate};
use serenity::all::{CommandInteraction, Context, CreateCommand};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::ui;
use crate::utils::interaction::{avatar_url, member_avatar, reply_panel};

struct WeeklyCommand;

impl SlashCommand for WeeklyCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("tydzien").description("Ranking XP z ostatniego tygodnia")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let state = crate::state::state();
            let sorted = state.weekly.sorted();
            if sorted.is_empty() {
                let panel = ui::warn("Ranking tygodniowy jest pusty")
                    .text("`📊`〡Nikt nie zdobył XP w tym tygodniu.\n-# Napisz coś lub wejdź na voice!")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let start = state.weekly.week_start_date();
            let start_text = format!("{:02}.{:02}.{:04}", start.day(), start.month(), start.year());
            let end = start + Duration::days(6);
            let end_text = format!("{:02}.{:02}.{:04}", end.day(), end.month(), end.year());
            let guild = command.guild_id.and_then(|gid| ctx.cache.guild(gid).as_deref().cloned());
            let icon_url = guild
                .as_ref()
                .and_then(|g| g.icon_url())
                .unwrap_or_else(|| {
                    ctx.cache
                        .current_user()
                        .avatar_url()
                        .unwrap_or_else(|| ctx.cache.current_user().face())
                });
            let weekly_total: i64 = sorted.iter().map(|(_, xp)| *xp).sum();
            let header = format!(
                "## 🥇 Ranking tygodniowy\n**Tydzień {start_text} – {end_text}**\n`📖`〡Ranking XP tygodnia • reset w poniedziałek o 00:00"
            );
            let mut panel = ui::brand("")
                .section(&icon_url, header)
                .separator()
                .text(format!(
                    "`📊`〡**{}** osób • **{weekly_total} XP** w tym tygodniu",
                    sorted.len()
                ))
                .separator();
            let medals = ["🥇", "🥈", "🥉"];
            for (index, (user_id, xp)) in sorted.iter().take(7).enumerate() {
                let icon = if index < 3 { medals[index].to_string() } else { format!("`#{:02}`", index + 1) };
                let member = guild.as_ref().and_then(|g| g.members.get(&serenity::all::UserId::new(user_id.parse().unwrap_or(0)))).cloned();
                let mention = format!("<@{user_id}>");
                let text = format!("### {icon}〡{mention}\n**{xp} XP**");
                if let Some(member) = member {
                    panel = panel.section(member_avatar(&member), text);
                } else {
                    panel = panel.text(text);
                }
            }
            if let Some(member) = command.member.as_deref() {
                let user_id = member.user.id.get().to_string();
                let my_xp = state.weekly.xp_for(&user_id);
                let place = state.weekly.rank_for(&user_id);
                panel = panel.separator().section(
                    member_avatar(member),
                    format!(
                        "### `📍`〡Twoja pozycja\n{}",
                        if place > 0 {
                            format!("**#{place}** • **{my_xp} XP**")
                        } else {
                            "Nie masz jeszcze XP w tym tygodniu!".to_string()
                        }
                    ),
                );
            }
            if let Some(winner) = state.weekly.last_winner()
                && !winner.trim().is_empty() {
                    panel = panel.small(format!("Poprzedni zwycięzca: <@{winner}>"));
                }
            reply_panel(ctx, command, panel.footer(), false).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(WeeklyCommand) }
}

#[allow(dead_code)]
fn _unused(_: NaiveDate, _: fn(&serenity::all::User) -> String) {
    let _ = avatar_url;
}
