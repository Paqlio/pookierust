use chrono::{Datelike, Utc};
use serenity::all::{Context, FullEvent};

use crate::core::{BoxFuture, EventHandler, EventRegistration, EventKind};
use crate::storage::progression as prog;

pub struct ProgressionEvents;

impl EventHandler for ProgressionEvents {
    fn events(&self) -> &'static [EventKind] {
        &[EventKind::ReactionAdd]
    }

    fn handle<'a>(&'a self, _ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let FullEvent::ReactionAdd { add_reaction, .. } = event else {
                return;
            };
            let Some(guild_id) = add_reaction.guild_id else {
                return;
            };
            let Some(reactor_id) = add_reaction.user_id else {
                return;
            };
            if add_reaction.member.as_ref().is_some_and(|m| m.user.bot()) {
                return;
            }
            let guild = guild_id.get().to_string();
            let reactor = reactor_id.get().to_string();
            let now = prog::now();
            let emoji = add_reaction.emoji.to_string();
            prog::record_event(
                &guild,
                &reactor,
                "REACTIONS_ADDED",
                1.0,
                &format!(
                    "react:{}:{}:{}:{}",
                    guild, add_reaction.message_id, reactor, emoji
                ),
                now,
            );
            if let Some(author_id) = add_reaction.message_author_id {
                let author = author_id.get().to_string();
                if author != reactor && !author_id.get().to_string().is_empty() {
                    let date = chrono::DateTime::from_timestamp(now, 0)
                        .unwrap_or_else(Utc::now);
                    let day = format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day());
                    prog::record_event(
                        &guild,
                        &author,
                        "UNIQUE_REACTION_AUTHORS",
                        1.0,
                        &format!("react_author:{guild}:{author}:{day}:{reactor}"),
                        now,
                    );
                }
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(ProgressionEvents) as Box<dyn EventHandler>,
    }
}
