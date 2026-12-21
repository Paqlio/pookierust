use serenity::all::{ComponentInteraction, Context};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, SelectHandler, SelectRegistration,
};

struct MessageLogButton;

impl ButtonHandler for MessageLogButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            crate::logs::interaction::handle_component(ctx, interaction).await;
        })
    }
}

struct MessageLogSelect;

impl SelectHandler for MessageLogSelect {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            crate::logs::interaction::handle_component(ctx, interaction).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration {
        key: "mlog:",
        create: || Box::new(MessageLogButton),
    }
}

inventory::submit! {
    SelectRegistration {
        key: "mlog:",
        create: || Box::new(MessageLogSelect),
    }
}
