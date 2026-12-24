use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serenity::all::{
    CommandInteraction, Context, CreateCommand, CreateCommandOption, CommandOptionType,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::ui::{self, Panel};
use crate::utils::interaction::{defer, edit_panel, is_admin, reply_panel};

struct BasicCommand {
    name: &'static str,
}

fn build_command(name: &'static str) -> CreateCommand<'static> {
    match name {
        "ping" => CreateCommand::new("ping").description("Sprawdź opóźnienie bota i API Discorda"),
        "statystyki" => CreateCommand::new("statystyki").description("Pokaż statystyki serwera i bota"),
        "zapisz" => CreateCommand::new("zapisz").description("Zapisz wszystkie dane bota na dysk"),
        _ => CreateCommand::new(name).description(""),
    }
}

impl SlashCommand for BasicCommand {
    fn build(&self) -> CreateCommand<'static> {
        build_command(self.name)
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match self.name {
                "ping" => handle_ping(ctx, command).await,
                "statystyki" => handle_stats(ctx, command).await,
                "zapisz" => handle_save(ctx, command).await,
                _ => {}
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(BasicCommand { name: "ping" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(BasicCommand { name: "statystyki" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(BasicCommand { name: "zapisz" }) }
}

fn start_time() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

async fn handle_ping(ctx: &Context, command: &CommandInteraction) {
    let start = Instant::now();
    defer(ctx, command, false).await;
    let rest = start.elapsed().as_millis();
    let panel = ui::brand("Ping")
        .field("`🌐`〡REST (API)", format!("`{rest} ms`"))
        .footer();
    edit_panel(ctx, command, panel).await;
}

async fn handle_stats(ctx: &Context, command: &CommandInteraction) {
    let settings = crate::config_snapshot();
    let panel = ui::brand("Statystyki");
    let panel = if let Some(guild_id) = command.guild_id {
        if let Some(guild) = ctx.cache.guild(guild_id) {
            let total = guild.members.len();
            let online = guild.members_with_status(serenity::all::OnlineStatus::Online).count();
            let channels = guild.channels().count();
            let roles = guild.roles.len();
            panel
                .field("`👥`〡Członkowie", format!("**{total}** (online: **{online}**)"))
                .field("`🏠`〡Serwer", guild.name.clone())
                .field("`💬`〡Kanały", format!("**{channels}**"))
                .field("`🎭`〡Role", format!("**{roles}**"))
        } else {
            panel
        }
    } else {
        panel
    };
    let state = crate::state::state();
    let uptime = format_duration(start_time().elapsed());
    let panel = panel
        .separator()
        .field("`⏱️`〡Uptime bota", uptime)
        .field("`🗂️`〡Profile poziomów", format!("**{}**", state.levels.size()))
        .field("`📊`〡Moduły", format!("**{}**", crate::module_manager().names().len()))
        .field("`🔧`〡Wersja", "**1.0 (Rust)**")
        .field("`🏷️`〡Bot", settings.brand_name)
        .footer();
    reply_panel(ctx, command, panel, false).await;
}

fn format_duration(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let days = seconds / 86400;
    let hours = (seconds % 86400) / 3600;
    let minutes = (seconds % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes}min")
    } else if hours > 0 {
        format!("{hours}h {minutes}min")
    } else {
        format!("{minutes}min")
    }
}

async fn handle_save(ctx: &Context, command: &CommandInteraction) {
    if !is_admin(command) {
        reply_panel(ctx, command, ui::error("Brak uprawnień.").footer(), true).await;
        return;
    }
    defer(ctx, command, true).await;
    let state = crate::state::state();
    let ok = tokio::task::spawn_blocking(move || {
        state.save_all();
    })
    .await
    .is_ok();
    let panel = if ok {
        ui::success("Dane zapisane")
            .text("Wszystkie moduły zapisały swoje zmiany na dysk.")
            .footer()
    } else {
        ui::error("Nie udało się zapisać danych").footer()
    };
    edit_panel(ctx, command, panel).await;
}

#[allow(dead_code)]
fn _unused(_: Panel, _: CreateCommandOption<'static>, _: CommandOptionType) {}
