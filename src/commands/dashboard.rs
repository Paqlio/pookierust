use serenity::all::{CommandInteraction, Context, CreateActionRow, CreateButton, CreateCommand};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::ui::{self, assets};
use crate::utils::interaction::reply_panel;

struct DashboardCommand;

impl SlashCommand for DashboardCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("panel-www").description("Pokaż linki do panelu WWW i najważniejszych stron")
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
            let panel_url = settings.web_public_url.trim().trim_end_matches('/');
            if !panel_url.is_empty() {
                buttons.push(
                    CreateButton::new_link(format!("{panel_url}/command-manager.html"))
                        .label("Menedżer komend"),
                );
                buttons.push(
                    CreateButton::new_link(format!("{panel_url}/anime-collection.html"))
                        .label("Kolekcja"),
                );
                buttons.push(
                    CreateButton::new_link(format!("{panel_url}/economy.html"))
                        .label("Ekonomia"),
                );
                buttons.push(
                    CreateButton::new_link(format!("{panel_url}/progression.html"))
                        .label("Progresja"),
                );
            }
            let panel = ui::brand(format!("Panel {}", crate::config::BOT_NAME))
                .banner("banner.png", assets::banner())
                .text("Najważniejsze zasoby serwera w jednym miejscu.")
                .field("Centrum pomocy", "`/pomoc`")
                .field("Panel administracyjny", "`/panel`")
                .field("Propozycje", "`/propozycja`")
                .row(CreateActionRow::buttons(buttons))
                .footer();
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(DashboardCommand) }
}
