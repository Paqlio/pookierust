use serenity::all::{CommandInteraction, Context, CreateActionRow, CreateButton, CreateCommand};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::ui::{self, assets};
use crate::utils::interaction::reply_panel;

struct DashboardCommand;

impl SlashCommand for DashboardCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("dashboard").description("Panel główny z najważniejszymi linkami")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let settings = crate::config_snapshot();
            let guild_id = command.guild_id.map(|g| g.to_string()).unwrap_or_default();
            let rules_url = format!("https://discord.com/channels/{guild_id}/{}", settings.rules_channel);
            let mut buttons = Vec::new();
            if !crate::config::LINK.trim().is_empty() {
                buttons.push(CreateButton::new_link(crate::config::LINK).label("Strona"));
            }
            buttons.push(CreateButton::new_link(rules_url).label("Regulamin"));
            let panel = ui::brand(format!("Panel {}", crate::config::BOT_NAME))
                .banner("banner.png", assets::banner())
                .text("Najważniejsze zasoby serwera w jednym miejscu.")
                .field("Centrum pomocy", "`/help`")
                .field("Zgłoszenia", "`/ticket`")
                .field("Propozycje", "`/suggestion`")
                .row(CreateActionRow::buttons(buttons))
                .footer();
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(DashboardCommand) }
}
