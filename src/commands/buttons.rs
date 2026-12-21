use serenity::all::{ComponentInteraction, ComponentInteractionDataKind, Context};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, SelectHandler, SelectRegistration,
};
use crate::ui;
use crate::utils::interaction::component_reply_panel;

struct WebmsgButton;

impl ButtonHandler for WebmsgButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let panel = ui::brand("Wiadomość informacyjna")
                .text(
                    "Ta wiadomość została zaprojektowana w panelu. \
                     Użyj przycisków linków, aby przejść do wskazanych stron.",
                )
                .footer();
            component_reply_panel(ctx, interaction, panel, true).await;
        })
    }
}

struct WebmsgSelect;

impl SelectHandler for WebmsgSelect {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let values: Vec<String> = match &interaction.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.iter().map(|value| value.to_string()).collect()
                }
                _ => Vec::new(),
            };
            let panel = ui::brand("Wybór z wiadomości")
                .text(format!("Wybrano: **{}**", values.join(", ")))
                .footer();
            component_reply_panel(ctx, interaction, panel, true).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration {
        key: "webmsg:",
        create: || Box::new(WebmsgButton),
    }
}

inventory::submit! {
    SelectRegistration {
        key: "webmsg:",
        create: || Box::new(WebmsgSelect),
    }
}
