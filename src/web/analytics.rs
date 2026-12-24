use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use serenity::all::{ChannelId, Guild, UserId};

use crate::state::state;
use crate::storage::analytics::AnalyticsPeriod;

const MAX_CACHE_ENTRIES: usize = 256;

struct CachedSnapshot {
    value: Value,
    expires_at: Instant,
}

fn cache() -> &'static Mutex<HashMap<String, CachedSnapshot>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedSnapshot>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn period_key(period: Option<&str>, month: Option<i32>, year: Option<i32>) -> String {
    if let Some(period) = period.filter(|value| !value.trim().is_empty())
        && (period.starts_with("month:") || period.starts_with("week:") || period.starts_with("year:") || period.starts_with("custom:"))
        && month.is_none()
    {
        return period.trim().to_string();
    }
    AnalyticsPeriod::resolve(
        period.filter(|value| !value.trim().is_empty()),
        month.map(|value| value as i64),
        year.map(|value| value as i64),
    )
    .key
}

fn enrich_user(user: &mut Value, guild: Option<&Guild>) {
    if !user.is_object() {
        return;
    }
    let id = user
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return;
    }
    if let Some(guild) = guild
        && let Ok(raw) = id.parse::<u64>()
        && let Some(member) = guild.members.get(&UserId::new(raw))
        && let Some(obj) = user.as_object_mut()
    {
        obj.insert("name".into(), json!(member.display_name()));
        let avatar = member
            .avatar_url()
            .unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user));
        obj.insert("avatar".into(), json!(avatar));
    }
    if let Some(guild) = guild
        && let Some(obj) = user.as_object_mut()
    {
        for (field, name_field, prefix) in [
            ("topTextChannel", "topTextChannelName", "#"),
            ("topVoiceChannel", "topVoiceChannelName", ""),
        ] {
            if let Some(channel_id) = obj
                .get(field)
                .and_then(Value::as_str)
                .map(str::to_string)
                && let Ok(raw) = channel_id.parse::<u64>()
                    && let Some(channel) = guild.viewable_channels.get(&ChannelId::new(raw))
                {
                    obj.insert(
                        name_field.into(),
                        json!(format!("{prefix}{}", channel.base.name)),
                    );
                }
        }
    }
}

fn enrich_list(list: &mut Value, guild: Option<&Guild>) {
    if let Some(array) = list.as_array_mut() {
        for item in array.iter_mut() {
            enrich_user(item, guild);
        }
    }
}

fn enrich_channels(list: &mut Value, guild: Option<&Guild>) {
    let Some(guild) = guild else {
        return;
    };
    if let Some(array) = list.as_array_mut() {
        for channel in array.iter_mut() {
            let id = channel
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Ok(raw) = id.parse::<u64>()
                && let Some(found) = guild.viewable_channels.get(&ChannelId::new(raw))
                && let Some(obj) = channel.as_object_mut()
            {
                obj.insert("name".into(), json!(found.base.name.to_string()));
            }
        }
    }
}

fn enrich_snapshot(mut value: Value, guild: Option<&Guild>) -> Value {
    if let Some(obj) = value.as_object_mut() {
        if let Some(period) = obj.get_mut("period").and_then(Value::as_object_mut)
            && !period.contains_key("end")
                && let Some(end) = period.get("endExclusive").cloned()
            {
                period.insert("end".into(), end);
            }
        if let Some(target) = obj.get_mut("target") {
            enrich_user(target, guild);
        }
        for key in ["users", "topMessages", "topVoice", "topXp", "topActive"] {
            if let Some(list) = obj.get_mut(key) {
                enrich_list(list, guild);
            }
        }
        for key in ["textChannels", "voiceChannels"] {
            if let Some(list) = obj.get_mut(key) {
                enrich_channels(list, guild);
            }
        }
        if let Some(previous) = obj.get_mut("previous")
            && previous.is_object()
        {
            let taken = previous.take();
            *previous = enrich_snapshot(taken, guild);
        }
    }
    value
}

pub fn snapshot(
    guild_id: &str,
    period_key: &str,
    month: Option<i32>,
    year: Option<i32>,
    target: Option<&str>,
    guild: Option<&Guild>,
) -> Value {
    let period = if period_key.trim().starts_with("month:")
        || period_key.trim().starts_with("week:")
        || period_key.trim().starts_with("year:")
    {
        AnalyticsPeriod::from_key(period_key.trim())
    } else {
        AnalyticsPeriod::resolve(
            if period_key.trim().is_empty() {
                None
            } else {
                Some(period_key)
            },
            month.map(|value| value as i64),
            year.map(|value| value as i64),
        )
    };
    let ttl_seconds = state().settings_shared().web_analytics_cache_seconds.max(0) as u64;
    let cache_key = format!(
        "{guild_id}:{}:{}",
        period.key,
        target.unwrap_or("")
    );
    let now = Instant::now();
    if ttl_seconds > 0
        && let Ok(mut guard) = cache().lock()
        && let Some(entry) = guard.get(&cache_key) {
            if entry.expires_at > now {
                return entry.value.clone();
            }
            guard.remove(&cache_key);
        }
    let (snapshot, previous) = state()
        .analytics
        .aggregate_with_previous(guild_id, &period, target);
    let mut value = snapshot.to_json_value(true, previous.as_ref());
    if target.is_none()
        && let Some(obj) = value.as_object_mut()
    {
        obj.insert("target".into(), json!({}));
    }
    let value = enrich_snapshot(value, guild);
    if ttl_seconds > 0
        && let Ok(mut guard) = cache().lock()
    {
        if guard.len() >= MAX_CACHE_ENTRIES {
            guard.retain(|_, entry| entry.expires_at > now);
            if guard.len() >= MAX_CACHE_ENTRIES
                && let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, entry)| entry.expires_at)
                    .map(|(key, _)| key.clone())
            {
                guard.remove(&oldest);
            }
        }
        guard.insert(
            cache_key,
            CachedSnapshot {
                value: value.clone(),
                expires_at: now + Duration::from_secs(ttl_seconds),
            },
        );
    }
    value
}

pub fn invalidate_cache() {
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }
}
