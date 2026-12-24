use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use chrono::{Datelike, Duration as ChronoDuration, Timelike, Utc, Weekday};
use chrono_tz::{Europe::Warsaw, Tz};
use serenity::all::{ChannelType, Context, GuildId};

use crate::core::{BotModule, BoxFuture, ModuleRegistration};
use crate::storage::analytics::AnalyticsPeriod;

fn publishing() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn begin_publishing(key: &str) -> bool {
    publishing()
        .lock()
        .map(|mut set| set.insert(key.to_string()))
        .unwrap_or(false)
}

fn finish_publishing(key: &str) {
    if let Ok(mut set) = publishing().lock() {
        set.remove(key);
    }
}

fn parse_weekday(value: &str) -> Weekday {
    match value.trim().to_uppercase().as_str() {
        "TUESDAY" => Weekday::Tue,
        "WEDNESDAY" => Weekday::Wed,
        "THURSDAY" => Weekday::Thu,
        "FRIDAY" => Weekday::Fri,
        "SATURDAY" => Weekday::Sat,
        "SUNDAY" => Weekday::Sun,
        _ => Weekday::Mon,
    }
}

fn after_scheduled_time(now: &chrono::DateTime<Tz>, hour: i32, minute: i32) -> bool {
    let hour = hour.clamp(0, 23) as u32;
    let minute = minute.clamp(0, 59) as u32;
    now.hour() > hour || (now.hour() == hour && now.minute() >= minute)
}

fn weekly_due(now: &chrono::DateTime<Tz>, settings: &crate::config::Settings) -> bool {
    now.weekday() == parse_weekday(&settings.wrapped_weekly_day)
        && after_scheduled_time(
            now,
            settings.wrapped_weekly_hour,
            settings.wrapped_weekly_minute,
        )
}

fn monthly_due(now: &chrono::DateTime<Tz>, settings: &crate::config::Settings) -> bool {
    now.day() == settings.wrapped_monthly_day.clamp(1, 28) as u32
        && after_scheduled_time(
            now,
            settings.wrapped_monthly_hour,
            settings.wrapped_monthly_minute,
        )
}

fn yearly_due(now: &chrono::DateTime<Tz>, settings: &crate::config::Settings) -> bool {
    now.month() == 1
        && now.day() == 1
        && after_scheduled_time(
            now,
            settings.wrapped_yearly_hour,
            settings.wrapped_yearly_minute,
        )
}

fn previous_year_month(year: i32, month: u32) -> (i32, u32) {
    if month <= 1 { (year - 1, 12) } else { (year, month - 1) }
}

fn channel_exists_in_guild(ctx: &Context, guild_id: GuildId, channel_id: u64) -> bool {
    let Some(guild) = ctx.cache.guild(guild_id) else {
        return false;
    };
    guild.channels().any(|channel| {
        channel.id().get() == channel_id
            && !matches!(
                channel.kind(),
                ChannelType::Voice | ChannelType::Category | ChannelType::Stage
            )
    })
}

fn publish_period(ctx: &Context, period: &AnalyticsPeriod, guild_ids: &[String], channel_id: u64) {
    let state = crate::state::state();
    for guild_key in guild_ids {
        if state
            .analytics
            .published_message(guild_key, &period.key)
            .is_some()
        {
            continue;
        }
        let Ok(raw_guild) = guild_key.parse::<u64>() else {
            continue;
        };
        let guild_id = GuildId::new(raw_guild);
        if !channel_exists_in_guild(ctx, guild_id, channel_id) {
            continue;
        }
        let key = format!("{guild_key}:{}", period.key);
        if !begin_publishing(&key) {
            continue;
        }
        let ctx_clone = ctx.clone();
        let guild_key = guild_key.clone();
        let period_clone = period.clone();
        let key_clone = key.clone();
        tokio::spawn(async move {
            if let Err(err) = crate::commands::wrapped::publish_wrapped_period(
                &ctx_clone,
                &guild_key,
                &period_clone,
                channel_id,
            )
            .await
            {
                tracing::error!("[Wrapped] Nie udało się opublikować Wrapped: {err}");
            }
            finish_publishing(&key_clone);
        });
    }
}

pub(crate) fn check() {
    let settings = crate::config_snapshot();
    if !settings.wrapped_enabled || settings.wrapped_channel.trim().is_empty() {
        return;
    }
    let Some(ctx) = crate::runtime::context() else {
        return;
    };
    let Ok(channel_id) = settings.wrapped_channel.parse::<u64>() else {
        return;
    };
    let timezone: Tz = settings
        .wrapped_timezone
        .trim()
        .parse::<Tz>()
        .unwrap_or(Warsaw);
    let now = Utc::now().with_timezone(&timezone);
    let today = now.date_naive();

    let mut guild_ids: Vec<String> = ctx
        .cache
        .guilds()
        .iter()
        .map(|id| id.get().to_string())
        .collect();
    if guild_ids.is_empty() {
        guild_ids = settings.web_allowed_guilds.clone();
    }
    if guild_ids.is_empty() {
        return;
    }

    if settings.wrapped_weekly_enabled && weekly_due(&now, &settings) {
        let period = AnalyticsPeriod::week(today - ChronoDuration::days(7));
        publish_period(ctx, &period, &guild_ids, channel_id);
    }
    if settings.wrapped_monthly_enabled && monthly_due(&now, &settings) {
        let (year, month) = previous_year_month(now.year(), now.month());
        let period = AnalyticsPeriod::month_ym(year, month);
        publish_period(ctx, &period, &guild_ids, channel_id);
    }
    if settings.wrapped_yearly_enabled && yearly_due(&now, &settings) {
        let period = AnalyticsPeriod::year(now.year() - 1);
        publish_period(ctx, &period, &guild_ids, channel_id);
    }
}

pub struct WrappedScheduler;

impl BotModule for WrappedScheduler {
    fn name(&self) -> &'static str {
        "wrapped scheduler"
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            static RUNNING: AtomicBool = AtomicBool::new(false);
            if RUNNING.swap(true, Ordering::SeqCst) {
                return Ok(());
            }
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(60));
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    let _ = crate::systems::scheduler::run(
                        "wrapped_scheduler",
                        "schedule",
                        async {
                            check();
                            Ok(())
                        },
                    )
                    .await;
                }
            });
            Ok(())
        })
    }

    fn save<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let state = crate::state::state();
            state.analytics.save();
            state.member_events.save();
        })
    }
}

inventory::submit! {
    ModuleRegistration { create: || Box::new(WrappedScheduler) }
}
