use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serenity::all::{CreateMessage, UserId};

use crate::core::{BoxFuture, BotModule, ModuleRegistration};

fn started() -> bool {
    static STARTED: AtomicBool = AtomicBool::new(false);
    STARTED.swap(true, Ordering::SeqCst)
}

struct ProgressionScheduler;

impl BotModule for ProgressionScheduler {
    fn name(&self) -> &'static str {
        "progression scheduler"
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if started() {
                return Ok(());
            }
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(30));
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    let now = crate::storage::progression::now();
                    let _ = tokio::task::spawn_blocking(move || {
                        crate::storage::progression::tick(now);
                    })
                    .await;
                    if let Some(ctx) = crate::runtime::context() {
                        let pending = crate::storage::progression::pending_dm_notifications(20);
                        for (id, _guild, user_id, title, body) in pending {
                            let Ok(uid) = user_id.parse::<u64>() else {
                                crate::storage::progression::mark_notification_delivered(id, now);
                                continue;
                            };
                            let sent = match ctx.http.get_user(UserId::new(uid)).await {
                                Ok(user) => {
                                    let channel = match user.create_dm_channel(&ctx.http).await {
                                        Ok(channel) => channel,
                                        Err(_) => {
                                            crate::storage::progression::mark_notification_delivered(id, now);
                                            continue;
                                        }
                                    };
                                    let msg = CreateMessage::new().content(format!("**{title}**\n{body}"));
                                    channel.id.widen().send_message(&ctx.http, msg).await.is_ok()
                                }
                                Err(_) => false,
                            };
                            if sent {
                                crate::storage::progression::mark_notification_delivered(id, now);
                            } else {
                                // Nie ponawiamy w nieskończoność - oznaczamy jako dostarczone, wpis zostaje w Notification Center.
                                crate::storage::progression::mark_notification_delivered(id, now);
                            }
                        }
                    }
                }
            });
            Ok(())
        })
    }
}

inventory::submit! {
    ModuleRegistration { create: || Box::new(ProgressionScheduler) as Box<dyn BotModule> }
}
