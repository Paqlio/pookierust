use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Utc;
use serenity::all::{Context, FullEvent};

use crate::core::{BoxFuture, EventHandler, EventRegistration};

static STARTED: AtomicBool = AtomicBool::new(false);

struct AnimeSchedulerHandler;

impl EventHandler for AnimeSchedulerHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Ready]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let FullEvent::Ready { .. } = event {
                if STARTED.swap(true, Ordering::SeqCst) {
                    return;
                }
                crate::commands::anime::migrate_legacy_anime_file();
                let ctx = ctx.clone();
                let publish_ctx = ctx.clone();
                tokio::spawn(async move {
                    publish_loop(publish_ctx).await;
                });
                let update_ctx = ctx.clone();
                tokio::spawn(async move {
                    auto_update_loop(update_ctx).await;
                });
                let notify_ctx = ctx;
                tokio::spawn(async move {
                    notifications_loop(notify_ctx).await;
                });
            }
        })
    }
}

async fn publish_loop(ctx: Context) {
    // Krotki start opozniony, zeby zdazyl ustawic sie kontekst po Ready.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let mut retries: u32 = 0;
    let mut next_attempt: Option<tokio::time::Instant> = None;
    let mut gave_up_date: Option<String> = None;
    loop {
        let state = crate::state::state();
        let settings = state.anime.settings();
        let tz = crate::commands::anime::parse_tz(&settings.timezone);
        let now = Utc::now().with_timezone(&tz);
        let today = now.date_naive();
        let today_text = today.format("%Y-%m-%d").to_string();
        if crate::commands::anime::publication_for_date(&today_text).is_some() {
            retries = 0;
            next_attempt = None;
            gave_up_date = None;
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        }
        if gave_up_date.as_deref() == Some(today_text.as_str()) {
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        }
        let hour = settings.hour.clamp(0, 23) as u32;
        let minute = settings.minute.clamp(0, 59) as u32;
        let Some(scheduled) = crate::commands::anime::local_dt(tz, today, hour, minute) else {
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        };
        if now < scheduled {
            retries = 0;
            next_attempt = None;
            if gave_up_date.as_deref() != Some(today_text.as_str()) {
                gave_up_date = None;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        }
        if let Some(attempt_at) = next_attempt
            && tokio::time::Instant::now() < attempt_at
        {
            tokio::time::sleep(Duration::from_secs(15)).await;
            continue;
        }
        let guard = crate::systems::scheduler::begin("anime_publish", "schedule");
        let result = crate::commands::anime::scheduler_publish(&ctx, None, false).await;
        let published = result.status == "success" || result.status == "skipped";
        guard.finish(if published {
            Ok(())
        } else {
            Err(result.error.clone())
        });
        if published {
            retries = 0;
            next_attempt = None;
            gave_up_date = None;
        } else {
            retries += 1;
            if retries <= 3 {
                tracing::error!(
                    "[Anime] Ponawiam publikacje za 5 min ({}/3): {}",
                    retries, result.error
                );
                next_attempt =
                    Some(tokio::time::Instant::now() + Duration::from_secs(5 * 60));
            } else {
                retries = 0;
                next_attempt = None;
                gave_up_date = Some(today_text);
            }
        }
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
}

async fn auto_update_loop(ctx: Context) {
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        let _ = crate::systems::scheduler::run("anime_update", "schedule", async {
            crate::commands::anime::scheduler_auto_update(&ctx).await;
            Ok(())
        })
        .await;
        let minutes = crate::state::state()
            .anime
            .settings()
            .update_minutes
            .clamp(5, 1440) as u64;
        crate::systems::scheduler::set_interval("anime_update", minutes * 60);
        tokio::time::sleep(Duration::from_secs(minutes * 60)).await;
    }
}

async fn notifications_loop(ctx: Context) {
    tokio::time::sleep(Duration::from_secs(3 * 60)).await;
    loop {
        let _ = crate::systems::scheduler::run("anime_notifications", "schedule", async {
            crate::commands::anime::check_notifications(&ctx).await;
            Ok(())
        })
        .await;
        tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(AnimeSchedulerHandler) as Box<dyn EventHandler>,
    }
}
