use serenity::all::{ChunkGuildFilter, Context, FullEvent};

use crate::core::{BoxFuture, EventHandler, EventRegistration};

struct ReadyHandler;

impl EventHandler for ReadyHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Ready]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let FullEvent::Ready { data_about_bot, .. } = event {
                crate::runtime::set_context(ctx.clone());
                tracing::info!("[Discord] Zalogowano jako {}", data_about_bot.user.name);
                let guilds: Vec<_> = data_about_bot.guilds.iter().map(|g| g.id).collect();
                for guild in &data_about_bot.guilds {
                    ctx.chunk_guild(guild.id, None, false, ChunkGuildFilter::None, None);
                }
                let registration_ctx = ctx.clone();
                tokio::spawn(async move {
                    crate::ensure_commands_registered(&registration_ctx, &guilds).await;
                });
            }
        })
    }
}

inventory::submit! {
    EventRegistration { create: || Box::new(ReadyHandler) }
}
