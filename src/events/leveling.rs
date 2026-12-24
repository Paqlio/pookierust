use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Timelike};
use serenity::all::{ChannelId, Context, FullEvent, GuildId, Member, Message, UserId};

use crate::core::{BoxFuture, EventRegistration};
use crate::state::state;
use crate::storage::xp_needed;
use crate::ui;
use crate::ui::card::render_rank;
use crate::utils::images::load_avatar;
use crate::utils::interaction::{member_avatar, send_panel_to_channel};

static TEXT_COOLDOWNS: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
static VOICE_LOOP_STARTED: AtomicBool = AtomicBool::new(false);

fn cooldowns() -> &'static Mutex<HashMap<String, Instant>> {
    TEXT_COOLDOWNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_channel(value: &str) -> Option<ChannelId> {
    value.trim().parse::<u64>().ok().map(ChannelId::new)
}

fn text_cooldown_ok(user_id: &str, cooldown_secs: i64) -> bool {
    let Ok(mut map) = cooldowns().lock() else {
        return false;
    };
    let now = Instant::now();
    if cooldown_secs > 0
        && let Some(last) = map.get(user_id)
            && now.duration_since(*last) < Duration::from_secs(cooldown_secs as u64) {
                return false;
            }
    map.insert(user_id.to_string(), now);
    if map.len() > 5000 {
        let keep = (cooldown_secs.max(60) as u64).saturating_mul(2).max(300);
        let cutoff = Duration::from_secs(keep);
        map.retain(|_, seen| now.duration_since(*seen) < cutoff);
    }
    true
}

fn now_day_hour() -> (String, usize) {
    let now = Local::now();
    (now.format("%Y-%m-%d").to_string(), now.hour() as usize)
}

fn level_up_channel(ctx: &Context, guild_id: GuildId) -> Option<ChannelId> {
    let settings = state().settings_shared();
    if let Some(channel_id) = parse_channel(&settings.level_up_channel) {
        return Some(channel_id);
    }
    ctx.cache.guild(guild_id).and_then(|guild| guild.system_channel_id)
}

async fn fetch_member(ctx: &Context, guild_id: GuildId, user_id: UserId) -> Option<Member> {
    if let Some(guild) = ctx.cache.guild(guild_id)
        && let Some(member) = guild.members.get(&user_id) {
            return Some(member.clone());
        }
    ctx.http.get_member(guild_id, user_id).await.ok()
}

async fn member_info(ctx: &Context, guild_id: GuildId, user_id: UserId) -> (String, String, String) {
    if let Some(member) = fetch_member(ctx, guild_id, user_id).await {
        return (
            member.display_name().to_string(),
            member.user.name.to_string(),
            member_avatar(&member),
        );
    }
    let me = ctx.cache.current_user();
    let avatar = me
        .avatar_url()
        .unwrap_or_else(|| me.default_avatar_url());
    (format!("Użytkownik {user_id}"), user_id.get().to_string(), avatar)
}

async fn send_level_up(
    ctx: &Context,
    guild_id: GuildId,
    user_id: UserId,
    channel_id: ChannelId,
    text: bool,
    new_level: i32,
) {
    let user_key = user_id.to_string();
    let entry = state().levels.entry(&user_key);
    let ranks = state().levels.rank(&user_key);
    let (xp, needed) = if text {
        (entry.text_xp, xp_needed(entry.text_level))
    } else {
        (entry.voice_xp, xp_needed(entry.voice_level))
    };
    let needed = needed.max(1);
    let percent = ((xp as f64 / needed as f64) * 100.0).round() as i64;
    let (name, handle, avatar_url) = member_info(ctx, guild_id, user_id).await;
    let avatar = load_avatar(&avatar_url).await;
    let png = crate::utils::runtime::render(move || {
        render_rank(
            &name,
            &handle,
            entry.text_level,
            entry.text_xp,
            entry.voice_level,
            entry.voice_xp,
            ranks[0],
            ranks[1],
            ranks[2],
            avatar.as_ref(),
        )
    })
    .await;
    let Some(png) = png else {
        tracing::warn!("[Leveling] Pominięto karte awansu - kolejka renderowania pelna.");
        return;
    };
    let source = if text {
        "czatu tekstowego"
    } else {
        "kanałów głosowych"
    };
    let intro = format!(
        "## `🎉` Awans!\n`🎊`〡<@{user_id}> awansował(a) na **poziom {new_level}** {source}!\n-# Tak trzymaj — kolejny poziom już czeka!"
    );
    let panel = ui::brand("Nowy poziom!")
        .section(avatar_url, intro)
        .separator()
        .banner("levelup.png", png)
        .field(
            "`📈`〡Postęp",
            format!("`{xp} / {needed} XP` (`{percent}%`)"),
        )
        .field(
            "`🏆`〡Ranking",
            format!(
                "#{} na serwerze (`TC #{} · VC #{}`)",
                ranks[0], ranks[1], ranks[2]
            ),
        )
        .footer();
    if let Err(err) = send_panel_to_channel(ctx, channel_id.into(), panel).await {
        tracing::error!("[Leveling] Nie udało się wysłać komunikatu o awansie: {err}");
    }
}

async fn handle_message(ctx: &Context, message: &Message) {
    let Some(guild_id) = message.guild_id else {
        return;
    };
    if message.author.bot() || message.webhook_id.is_some() {
        return;
    }
    let settings = state().settings_shared();
    let user_id = message.author.id;
    let user_key = user_id.to_string();
    let _economy_reward = crate::storage::economy::try_text_reward(
        &guild_id.to_string(),
        &message.channel_id.to_string(),
        &user_key,
        &message.content,
        &[],
        crate::storage::economy::now_epoch(),
    );
    if !text_cooldown_ok(&user_key, settings.level_cooldown_seconds) {
        return;
    }
    let old_level = state().levels.entry(&user_key).text_level;
    let new_level = state()
        .levels
        .add_xp(&user_key, true, settings.level_text_xp);
    let level_ups = if new_level > 0 {
        (new_level - old_level).max(0) as i64
    } else {
        0
    };
    let (day, hour) = DateTime::from_timestamp(message.timestamp.unix_timestamp(), 0)
        .map(|dt| {
            let local = dt.with_timezone(&Local);
            (local.format("%Y-%m-%d").to_string(), local.hour() as usize)
        })
        .unwrap_or_else(now_day_hour);
    state().analytics.xp(
        &guild_id.to_string(),
        &user_key,
        settings.level_text_xp,
        0,
        level_ups,
        &day,
        hour,
    );
    state().weekly.add_xp(&user_key, settings.level_text_xp);
    if new_level > 0 {
        crate::storage::economy::reward_level_up(&guild_id.to_string(), &user_key, old_level, new_level, "text", crate::storage::economy::now_epoch());
        if let Some(channel_id) = level_up_channel(ctx, guild_id) {
            send_level_up(ctx, guild_id, user_id, channel_id, true, new_level).await;
        }
    }
}

async fn voice_tick(ctx: &Context) {
    let settings = state().settings_shared();
    let min_members = settings.voice_min_members.max(1);
    let voice_xp = settings.level_voice_xp;
    let mut work: Vec<(GuildId, Vec<(UserId, ChannelId)>)> = Vec::new();
    for guild_id in ctx.cache.guilds() {
        let Some(guild) = ctx.cache.guild(guild_id) else {
            continue;
        };
        let afk = guild
            .afk_metadata
            .as_ref()
            .map(|metadata| metadata.afk_channel_id);
        let mut by_channel: HashMap<ChannelId, Vec<(UserId, bool)>> = HashMap::new();
        for state_voice in guild.voice_states.iter() {
            let Some(channel_id) = state_voice.channel_id else {
                continue;
            };
            if Some(channel_id) == afk {
                continue;
            }
            let is_bot = guild
                .members
                .get(&state_voice.user_id)
                .map(|member| member.user.bot())
                .unwrap_or(false);
            if is_bot {
                continue;
            }
            let can_earn = !(state_voice.mute()
                || state_voice.self_mute()
                || state_voice.deaf()
                || state_voice.self_deaf());
            by_channel
                .entry(channel_id)
                .or_default()
                .push((state_voice.user_id, can_earn));
        }
        let mut eligible = Vec::new();
        for (channel_id, users) in by_channel {
            if users.len() as i64 >= min_members {
                let channel_for_users = users.iter().map(|(u, _)| *u).next();
                let _ = channel_for_users;
                eligible.extend(
                    users
                        .into_iter()
                        .filter_map(|(user_id, can_earn)| can_earn.then_some((user_id, channel_id))),
                );
            }
        }
        if !eligible.is_empty() {
            work.push((guild_id, eligible));
        }
    }
    for (guild_id, users) in work {
        for (user_id, channel_id) in users {
            let user_key = user_id.to_string();
            let _ = crate::storage::economy::on_voice_minute(
                &guild_id.to_string(),
                &channel_id.to_string(),
                &user_key,
                &[],
                crate::storage::economy::now_epoch(),
            );
            let old_level = state().levels.entry(&user_key).voice_level;
            let new_level = if voice_xp > 0 { state().levels.add_xp(&user_key, false, voice_xp) } else { 0 };
            let level_ups = if new_level > 0 {
                (new_level - old_level).max(0) as i64
            } else {
                0
            };
            let (day, hour) = now_day_hour();
            state().analytics.xp(
                &guild_id.to_string(),
                &user_key,
                0,
                voice_xp,
                level_ups,
                &day,
                hour,
            );
            if voice_xp > 0 {
                state().weekly.add_xp(&user_key, voice_xp);
            }
            if new_level > 0 {
                crate::storage::economy::reward_level_up(&guild_id.to_string(), &user_key, old_level, new_level, "voice", crate::storage::economy::now_epoch());
                if let Some(channel_id) = level_up_channel(ctx, guild_id) {
                    send_level_up(ctx, guild_id, user_id, channel_id, false, new_level).await;
                }
            }
        }
    }
}

pub struct LevelingHandler;

impl crate::core::EventHandler for LevelingHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Message, Ready]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match event {
                FullEvent::Message { new_message, .. } => {
                    handle_message(ctx, new_message).await;
                }
                FullEvent::Ready { .. }
                    if !VOICE_LOOP_STARTED.swap(true, Ordering::SeqCst) => {
                        let ctx = ctx.clone();
                        tokio::spawn(async move {
                            let mut interval =
                                tokio::time::interval(Duration::from_secs(60));
                            interval.tick().await;
                            loop {
                                interval.tick().await;
                                voice_tick(&ctx).await;
                            }
                        });
                    }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(LevelingHandler) as Box<dyn crate::core::EventHandler>,
    }
}
