use serenity::all::{Context, FullEvent};

use crate::core::{BoxFuture, EventRegistration};
use crate::logs::service;

pub struct MessageLogsHandler;

impl crate::core::EventHandler for MessageLogsHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Ready, Message, MessageUpdate, MessageDelete, MessageDeleteBulk]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match event {
                FullEvent::Ready { .. } => {
                    let _ = service();
                }
                FullEvent::Message { new_message, .. } => {
                    service().on_message_received(ctx, new_message).await;
                }
                FullEvent::MessageUpdate {
                    old_if_available,
                    event,
                    ..
                } => {
                    service()
                        .on_message_update(ctx, old_if_available.as_ref(), &event.message)
                        .await;
                }
                FullEvent::MessageDelete {
                    channel_id,
                    deleted_message_id,
                    guild_id: Some(guild_id),
                    ..
                } => {
                    service()
                        .on_message_delete(ctx, *channel_id, *deleted_message_id, *guild_id)
                        .await;
                }
                FullEvent::MessageDeleteBulk {
                    channel_id,
                    multiple_deleted_messages_ids,
                    guild_id: Some(guild_id),
                    ..
                } => {
                    service()
                        .on_bulk_delete(
                            ctx,
                            *channel_id,
                            multiple_deleted_messages_ids,
                            *guild_id,
                        )
                        .await;
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(MessageLogsHandler) as Box<dyn crate::core::EventHandler>,
    }
}
