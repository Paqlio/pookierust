use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Timelike, Utc};
use chrono_tz::Europe::Warsaw;
use serenity::all::{Context, FullEvent, GuildId, Member, RoleId, User, UserId};

use crate::config::Settings;
use crate::core::{BoxFuture, EventHandler, EventRegistration};
use crate::state::state;

const MAX_AUTHOR_CACHE: usize = 2000;

#[derive(Clone, Debug)]
struct VoiceSession {
    guild_id: String,
    user_id: String,
    channel_id: String,
    started_ms: i64,
    accrued_to_ms: i64,
}

fn sessions() -> &'static Mutex<HashMap<String, VoiceSession>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, VoiceSession>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn message_authors() -> &'static Mutex<HashMap<u64, String>> {
    static AUTHORS: OnceLock<Mutex<HashMap<u64, String>>> = OnceLock::new();
    AUTHORS.get_or_init(|| Mutex::new(HashMap::new()))
}

static VOICE_TICK_STARTED: AtomicBool = AtomicBool::new(false);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn warsaw_now() -> (chrono::NaiveDate, i32) {
    let now = Utc::now().with_timezone(&Warsaw);
    (now.date_naive(), now.hour() as i32)
}

fn warsaw_from_millis(ms: i64) -> Option<(chrono::NaiveDate, i32)> {
    DateTime::from_timestamp_millis(ms).map(|dt| {
        let zoned = dt.with_timezone(&Warsaw);
        (zoned.date_naive(), zoned.hour() as i32)
    })
}

fn ignored_channel(settings: &Settings, channel_id: &str) -> bool {
    settings.wrapped_ignored_channels.iter().any(|id| id == channel_id)
}

fn has_ignored_role<'a>(roles: impl IntoIterator<Item = &'a RoleId>, settings: &Settings) -> bool {
    if settings.wrapped_ignored_roles.is_empty() {
        return false;
    }
    roles
        .into_iter()
        .any(|role| settings.wrapped_ignored_roles.iter().any(|id| id == &role.get().to_string()))
}

fn remember_author(message_id: u64, user_id: String) {
    if let Ok(mut cache) = message_authors().lock() {
        if cache.len() >= MAX_AUTHOR_CACHE && !cache.contains_key(&message_id)
            && let Some(key) = cache.keys().next().copied() {
                cache.remove(&key);
            }
        cache.insert(message_id, user_id);
    }
}

fn author_for(message_id: u64) -> Option<String> {
    message_authors()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&message_id).cloned())
}

fn session_key(guild_id: &str, user_id: &str) -> String {
    format!("{guild_id}:{user_id}")
}

fn start_session(guild_id: &str, user_id: &str, channel_id: &str) {
    let key = session_key(guild_id, user_id);
    if let Ok(mut map) = sessions().lock() {
        let now = now_ms();
        map.entry(key).or_insert_with(|| VoiceSession {
            guild_id: guild_id.to_string(),
            user_id: user_id.to_string(),
            channel_id: channel_id.to_string(),
            started_ms: now,
            accrued_to_ms: now,
        });
    }
}

fn accrue_session(session: &mut VoiceSession, now_ms: i64) {
    if now_ms <= session.accrued_to_ms {
        return;
    }
    let guild_id = session.guild_id.clone();
    let user_id = session.user_id.clone();
    let channel_id = session.channel_id.clone();
    let mut cursor_ms = session.accrued_to_ms;
    while cursor_ms < now_ms {
        let Some(cursor) = DateTime::from_timestamp_millis(cursor_ms) else {
            break;
        };
        let zoned = cursor.with_timezone(&Warsaw);
        let date = zoned.date_naive();
        let hour = zoned.hour() as i32;
        let next_date = date + ChronoDuration::days(1);
        let Some(next_naive) = next_date.and_hms_opt(0, 0, 0) else {
            break;
        };
        let next_midnight = Warsaw
            .from_local_datetime(&next_naive)
            .single()
            .or_else(|| Warsaw.from_local_datetime(&next_naive).earliest());
        let Some(next_midnight) = next_midnight else {
            break;
        };
        let chunk_end = now_ms.min(next_midnight.timestamp_millis());
        let seconds = (chunk_end - cursor_ms) / 1000;
        if seconds > 0 {
            state()
                .analytics
                .voice_seconds_at(&guild_id, &user_id, &channel_id, seconds, date, hour);
        }
        cursor_ms = chunk_end;
    }
    session.accrued_to_ms = now_ms;
}

fn end_session(guild_id: &str, user_id: &str) {
    let key = session_key(guild_id, user_id);
    let Some(mut session) = sessions().lock().ok().and_then(|mut map| map.remove(&key)) else {
        return;
    };
    let now = now_ms();
    accrue_session(&mut session, now);
    let duration = ((now - session.started_ms) / 1000).max(0);
    if duration > 0
        && let Some((date, hour)) = warsaw_from_millis(now)
    {
        state().analytics.voice_session_at(
            &session.guild_id,
            &session.user_id,
            &session.channel_id,
            duration,
            date,
            hour,
        );
    }
}

pub(crate) fn voice_tick() {
    let now = now_ms();
    if let Ok(mut map) = sessions().lock() {
        for session in map.values_mut() {
            accrue_session(session, now);
        }
    }
}

fn flush_voice(now: i64, remove: bool) {
    let mut keys: Vec<String> = match sessions().lock() {
        Ok(map) => map.keys().cloned().collect(),
        Err(_) => return,
    };
    if !remove {
        // i tak aktywujemy wszystkie sesje; kopia kluczy wystarcza
    } else {
        keys.sort();
    }
    for key in keys {
        if remove {
            if let Some(mut session) = sessions().lock().ok().and_then(|mut map| map.remove(&key)) {
                accrue_session(&mut session, now);
            }
        } else if let Ok(mut map) = sessions().lock()
            && let Some(session) = map.get_mut(&key)
        {
            accrue_session(session, now);
        }
    }
}

fn ensure_voice_tick() {
    if VOICE_TICK_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let interval = crate::config_snapshot().wrapped_save_interval.max(30) as u64;
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let _ = crate::systems::scheduler::run("voice_tick", "schedule", async {
                voice_tick();
                Ok(())
            })
            .await;
        }
    });
}

fn lookup_member(ctx: &Context, guild_id: GuildId, user_id: UserId, new: &serenity::all::VoiceState, old: Option<&serenity::all::VoiceState>) -> Option<Member> {
    if let Some(member) = new.member.clone() {
        return Some(member);
    }
    if let Some(member) = old.and_then(|state| state.member.clone()) {
        return Some(member);
    }
    ctx.cache
        .guild(guild_id)
        .and_then(|guild| guild.members.get(&user_id).cloned())
}

fn initialize_sessions_from_cache(ctx: &Context, settings: &Settings) {
    let mut found: Vec<(String, String, String)> = Vec::new();
    for guild_id in ctx.cache.guilds() {
        let Some(guild) = ctx.cache.guild(guild_id) else {
            continue;
        };
        let afk = guild
            .afk_metadata
            .as_ref()
            .map(|metadata| metadata.afk_channel_id);
        for voice in guild.voice_states.iter() {
            let Some(channel_id) = voice.channel_id else {
                continue;
            };
            if Some(channel_id) == afk {
                continue;
            }
            let channel_key = channel_id.get().to_string();
            if ignored_channel(settings, &channel_key) {
                continue;
            }
            let member = guild
                .members
                .get(&voice.user_id)
                .or(voice.member.as_ref());
            let Some(member) = member else {
                continue;
            };
            if member.user.bot() || has_ignored_role(member.roles.iter(), settings) {
                continue;
            }
            found.push((
                guild_id.get().to_string(),
                voice.user_id.get().to_string(),
                channel_key,
            ));
        }
    }
    for (guild_id, user_id, channel_id) in found {
        start_session(&guild_id, &user_id, &channel_id);
    }
}

fn record_member_event(guild_id: &str, kind: &str, user: &User, member: Option<&Member>) {
    let now = chrono::Utc::now().timestamp();
    let name = match member {
        Some(member) => member.display_name().to_string(),
        None => user.display_name().to_string(),
    };
    let avatar = match member {
        Some(member) => member
            .avatar_url()
            .unwrap_or_else(|| user.avatar_url().unwrap_or_else(|| user.default_avatar_url())),
        None => user
            .avatar_url()
            .unwrap_or_else(|| user.default_avatar_url()),
    };
    let joined_at = member
        .and_then(|member| member.joined_at)
        .map(|timestamp| timestamp.unix_timestamp())
        .unwrap_or(0);
    state().member_events.record(
        guild_id,
        kind,
        &user.id.get().to_string(),
        &name,
        &avatar,
        now,
        user.id.created_at().unix_timestamp(),
        joined_at,
    );
}

struct TrackingHandler;

impl EventHandler for TrackingHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Ready, Message, ReactionAdd, GuildMemberAddition, GuildMemberRemoval, VoiceStateUpdate]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let settings = crate::config_shared();
            match event {
                FullEvent::Ready { .. } => {
                    ensure_voice_tick();
                    if !settings.wrapped_enabled {
                        return;
                    }
                    let now = now_ms();
                    flush_voice(now, true);
                    if let Ok(mut map) = sessions().lock() {
                        map.clear();
                    }
                    initialize_sessions_from_cache(ctx, &settings);
                }
                FullEvent::Message { new_message: message, .. } => {
                    if !settings.wrapped_enabled {
                        return;
                    }
                    let Some(guild_id) = message.guild_id else {
                        return;
                    };
                    if message.author.bot() || message.webhook_id.is_some() {
                        return;
                    }
                    let Some(member) = message.member.as_ref() else {
                        return;
                    };
                    if has_ignored_role(member.roles.iter(), &settings) {
                        return;
                    }
                    let channel_id = message.channel_id.get().to_string();
                    if ignored_channel(&settings, &channel_id) {
                        return;
                    }
                    let author_id = message.author.id.get().to_string();
                    remember_author(message.id.get(), author_id.clone());
                    if !settings.wrapped_track_messages {
                        return;
                    }
                    let zoned = DateTime::from_timestamp(message.timestamp.unix_timestamp(), 0)
                        .map(|dt| dt.with_timezone(&Warsaw));
                    let (date, hour) = match zoned {
                        Some(zoned) => (zoned.date_naive(), zoned.hour() as i32),
                        None => warsaw_now(),
                    };
                    let attachments = if settings.wrapped_track_attachments {
                        message.attachments.len() as i64
                    } else {
                        0
                    };
                    state().analytics.message_at(
                        &guild_id.get().to_string(),
                        &author_id,
                        &channel_id,
                        attachments,
                        date,
                        hour,
                    );
                }
                FullEvent::ReactionAdd { add_reaction, .. } => {
                    if !settings.wrapped_enabled || !settings.wrapped_track_reactions {
                        return;
                    }
                    let Some(guild_id) = add_reaction.guild_id else {
                        return;
                    };
                    let Some(user_id) = add_reaction.user_id else {
                        return;
                    };
                    if add_reaction
                        .member
                        .as_ref()
                        .is_some_and(|member| member.user.bot())
                    {
                        return;
                    }
                    if add_reaction.member.is_none()
                        && ctx
                            .cache
                            .guild(guild_id)
                            .and_then(|guild| guild.members.get(&user_id).map(|member| member.user.bot()))
                            .unwrap_or(false)
                    {
                        return;
                    }
                    let channel_id = add_reaction.channel_id.get().to_string();
                    if ignored_channel(&settings, &channel_id) {
                        return;
                    }
                    let author = author_for(add_reaction.message_id.get());
                    let (date, hour) = warsaw_now();
                    state().analytics.reaction_at(
                        &guild_id.get().to_string(),
                        &user_id.get().to_string(),
                        author.as_deref(),
                        date,
                        hour,
                    );
                }
                FullEvent::GuildMemberAddition { new_member: member, .. } => {
                    if member.user.bot() {
                        return;
                    }
                    let guild_key = member.guild_id.get().to_string();
                    record_member_event(
                        &guild_key,
                        crate::storage::member_events::JOIN,
                        &member.user,
                        Some(member),
                    );
                    if !settings.wrapped_enabled || !settings.wrapped_track_joins {
                        return;
                    }
                    let (date, hour) = warsaw_now();
                    state().analytics.join_at(&guild_key, date, hour);
                }
                FullEvent::GuildMemberRemoval {
                    guild_id,
                    user,
                    member_data_if_available,
                    ..
                } => {
                    if user.bot() {
                        return;
                    }
                    let guild_key = guild_id.get().to_string();
                    record_member_event(
                        &guild_key,
                        crate::storage::member_events::LEAVE,
                        user,
                        member_data_if_available.as_ref(),
                    );
                    if !settings.wrapped_enabled {
                        return;
                    }
                    end_session(&guild_key, &user.id.get().to_string());
                    if !settings.wrapped_track_leaves {
                        return;
                    }
                    let (date, hour) = warsaw_now();
                    state().analytics.leave_at(&guild_key, date, hour);
                }
                FullEvent::VoiceStateUpdate { old, new, .. } => {
                    if !settings.wrapped_enabled {
                        return;
                    }
                    let Some(guild_id) = new.guild_id.or_else(|| old.as_ref().and_then(|state| state.guild_id)) else {
                        return;
                    };
                    let member = lookup_member(ctx, guild_id, new.user_id, new, old.as_ref());
                    if let Some(member) = member.as_ref() {
                        if member.user.bot() {
                            return;
                        }
                    } else if ctx
                        .cache
                        .guild(guild_id)
                        .and_then(|guild| guild.members.get(&new.user_id).map(|m| m.user.bot()))
                        .unwrap_or(false)
                    {
                        return;
                    }
                    let guild_key = guild_id.get().to_string();
                    let user_key = new.user_id.get().to_string();
                    let left = old.as_ref().and_then(|state| state.channel_id);
                    let joined = new.channel_id;
                    if left.is_some() {
                        end_session(&guild_key, &user_key);
                    }
                    if let Some(channel_id) = joined {
                        let afk = ctx
                            .cache
                            .guild(guild_id)
                            .and_then(|guild| guild.afk_metadata.as_ref().map(|metadata| metadata.afk_channel_id));
                        let channel_key = channel_id.get().to_string();
                        if Some(channel_id) != afk
                            && !ignored_channel(&settings, &channel_key)
                            && !member
                                .as_ref()
                                .is_some_and(|member| has_ignored_role(member.roles.iter(), &settings))
                        {
                            start_session(&guild_key, &user_key, &channel_key);
                        }
                    }
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    EventRegistration { create: || Box::new(TrackingHandler) }
}
