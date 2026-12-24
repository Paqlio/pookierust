#![allow(clippy::collapsible_if, clippy::collapsible_match)]
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Map, Value};

use crate::state::state;
use crate::storage::JsonData;

use super::common::{clamp_f64, clamp_i32, now};

fn json_obj() -> Value {
    Value::Object(Map::new())
}

fn obj_mut(value: &mut Value) -> &mut Map<String, Value> {
    if !value.is_object() {
        *value = json_obj();
    }
    value.as_object_mut().expect("object")
}

fn data_dir() -> PathBuf {
    state().data_dir.clone()
}

// ------------------------------------------------------------------ audit log

#[allow(clippy::too_many_arguments)]
pub fn audit_record(
    guild_id: &str,
    actor_id: &str,
    action: &str,
    module: &str,
    target: Option<&str>,
    old_value: Option<&str>,
    new_value: Option<&str>,
    result: Option<&str>,
    reason: Option<&str>,
) -> Option<Value> {
    audit_record_full(
        guild_id,
        actor_id,
        action,
        module,
        None,
        target,
        old_value,
        new_value,
        result,
        reason,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn audit_record_full(
    guild_id: &str,
    actor_id: &str,
    action: &str,
    module: &str,
    entity_type: Option<&str>,
    target: Option<&str>,
    old_value: Option<&str>,
    new_value: Option<&str>,
    result: Option<&str>,
    reason: Option<&str>,
    reversible: bool,
) -> Option<Value> {
    if !state().settings().web_audit_enabled {
        return None;
    }
    let entry = json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "guildId": guild_id,
        "actorId": actor_id,
        "action": action,
        "module": module,
        "entityType": entity_type,
        "target": target,
        "oldValue": old_value,
        "newValue": new_value,
        "result": result,
        "reason": reason,
        "timestamp": now(),
        "reversible": reversible,
        "revertedAt": 0,
        "revertOf": null,
    });
    let stored = entry.clone();
    state().web_audit.write(|root| {
        let map = obj_mut(root);
        let entries = map
            .entry("entries".to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = entries.as_array_mut() {
            list.push(stored.clone());
        } else {
            *entries = Value::Array(vec![stored.clone()]);
        }
    });
    state().web_audit.mark_dirty();
    Some(entry)
}

pub fn audit_find(guild_id: Option<&str>, id: &str) -> Option<Value> {
    if id.trim().is_empty() {
        return None;
    }
    state().web_audit.read(|root| {
        let entries = root.get("entries").and_then(Value::as_array)?;
        entries.iter().find_map(|entry| {
            let matches_id = entry.get("id").and_then(Value::as_str) == Some(id);
            let matches_guild = guild_id.is_none_or(|guild| {
                entry.get("guildId").and_then(Value::as_str) == Some(guild)
            });
            (matches_id && matches_guild).then(|| entry.clone())
        })
    })
}

pub fn audit_mark_reverted(guild_id: &str, id: &str, revert_entry_id: Option<&str>) -> bool {
    let mut changed = false;
    state().web_audit.write(|root| {
        let Some(entries) = root.get_mut("entries").and_then(Value::as_array_mut) else {
            return;
        };
        if let Some(entry) = entries.iter_mut().find(|entry| {
            entry.get("id").and_then(Value::as_str) == Some(id)
                && entry.get("guildId").and_then(Value::as_str) == Some(guild_id)
        }) {
            let reversible = entry
                .get("reversible")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let reverted_at = entry
                .get("revertedAt")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if reversible && reverted_at <= 0 {
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert("revertedAt".into(), json!(now()));
                    obj.insert(
                        "revertOf".into(),
                        revert_entry_id
                            .map(|value| json!(value))
                            .unwrap_or(Value::Null),
                    );
                }
                changed = true;
            }
        }
    });
    if changed {
        state().web_audit.mark_dirty();
    }
    changed
}

pub fn audit_list(guild_id: Option<&str>, limit: usize, offset: usize) -> Vec<Value> {
    state().web_audit.read(|root| {
        let Some(entries) = root.get("entries").and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut result = Vec::new();
        let mut skipped = 0usize;
        for entry in entries.iter().rev() {
            if let Some(guild) = guild_id
                && entry.get("guildId").and_then(Value::as_str) != Some(guild)
            {
                continue;
            }
            if skipped < offset {
                skipped += 1;
                continue;
            }
            result.push(entry.clone());
            if result.len() >= limit {
                break;
            }
        }
        result
    })
}

pub fn audit_list_target(guild_id: &str, target: &str, limit: usize) -> Vec<Value> {
    if target.trim().is_empty() {
        return Vec::new();
    }
    state().web_audit.read(|root| {
        let Some(entries) = root.get("entries").and_then(Value::as_array) else {
            return Vec::new();
        };
        entries
            .iter()
            .rev()
            .filter(|entry| {
                entry.get("guildId").and_then(Value::as_str) == Some(guild_id)
                    && entry.get("target").and_then(Value::as_str) == Some(target)
            })
            .take(limit)
            .cloned()
            .collect()
    })
}

pub fn audit_save() {
    let retention = state().settings().web_audit_retention_days.max(1) as i64;
    let cutoff = now() - retention * 86400;
    state().web_audit.write(|root| {
        let map = obj_mut(root);
        let entries = map
            .entry("entries".to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = entries.as_array_mut() {
            list.retain(|entry| {
                entry
                    .get("timestamp")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    >= cutoff
            });
            if list.len() > 5000 {
                let drain = list.len() - 5000;
                list.drain(0..drain);
            }
        } else {
            *entries = Value::Array(Vec::new());
        }
    });
    state().web_audit.save();
}

// ------------------------------------------------------------------ alerts

pub fn alert_state() -> Value {
    state().web_alerts.read(|root| {
        let mut value = if root.is_object() {
            root.clone()
        } else {
            json!({ "alerts": [], "rules": {} })
        };
        let map = obj_mut(&mut value);
        if !map.get("alerts").is_some_and(Value::is_array) {
            map.insert("alerts".into(), json!([]));
        }
        if !map.get("rules").is_some_and(Value::is_object) {
            map.insert("rules".into(), json!({}));
        }
        value
    })
}

pub fn alert_save() {
    let normalized = alert_state();
    state().web_alerts.write(|root| {
        *root = normalized.clone();
    });
    state().web_alerts.save();
}

pub fn alert_count_all() -> usize {
    alert_state()
        .get("alerts")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

pub fn alert_rules(guild_id: &str) -> Vec<Value> {
    alert_state()
        .get("rules")
        .and_then(|rules| rules.get(guild_id))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub fn alert_rule(guild_id: &str, kind: &str) -> Option<Value> {
    alert_rules(guild_id)
        .into_iter()
        .find(|rule| rule.get("type").and_then(Value::as_str) == Some(kind))
}

pub fn alert_save_rule(
    guild_id: &str,
    kind: &str,
    priority: &str,
    enabled: bool,
    cooldown_seconds: i32,
    discord_channel_id: &str,
) -> Option<Value> {
    if kind.trim().is_empty() {
        return None;
    }
    let priority = if priority.trim().is_empty() {
        "warning"
    } else {
        priority
    };
    let cooldown_seconds = clamp_i32(cooldown_seconds, 30, 86400);
    let result;
    let mut root = alert_state();
    {
        let map = obj_mut(&mut root);
        let rules = map
            .entry("rules".to_string())
            .or_insert_with(|| json!({}));
        let rules_map = obj_mut(rules);
        let list = rules_map
            .entry(guild_id.to_string())
            .or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let items = list.as_array_mut().expect("array");
        if let Some(existing) = items
            .iter_mut()
            .find(|rule| rule.get("type").and_then(Value::as_str) == Some(kind))
        {
            if let Some(obj) = existing.as_object_mut() {
                obj.insert("priority".into(), json!(priority));
                obj.insert("enabled".into(), json!(enabled));
                obj.insert("cooldownSeconds".into(), json!(cooldown_seconds));
                obj.insert("discordChannelId".into(), json!(discord_channel_id.trim()));
            }
            result = Some(existing.clone());
        } else {
            let rule = json!({
                "type": kind,
                "priority": priority,
                "enabled": enabled,
                "cooldownSeconds": cooldown_seconds,
                "discordChannelId": discord_channel_id.trim(),
            });
            items.push(rule.clone());
            result = Some(rule);
        }
    }
    state().web_alerts.write(|stored| *stored = root);
    state().web_alerts.mark_dirty();
    result
}

pub fn alert_delete_rule(guild_id: &str, kind: &str) -> bool {
    let mut removed = false;
    let mut root = alert_state();
    if let Some(rules) = root.get_mut("rules").and_then(Value::as_object_mut)
        && let Some(items) = rules.get_mut(guild_id).and_then(Value::as_array_mut)
    {
        let before = items.len();
        items.retain(|rule| rule.get("type").and_then(Value::as_str) != Some(kind));
        removed = before != items.len();
    }
    if removed {
        state().web_alerts.write(|stored| *stored = root);
        state().web_alerts.mark_dirty();
    }
    removed
}

#[allow(clippy::too_many_arguments)]
pub fn alert_raise(
    guild_id: &str,
    kind: &str,
    priority: &str,
    title: &str,
    detail: &str,
    module: &str,
    dedupe_key: &str,
    default_cooldown: i32,
) -> Option<Value> {
    if guild_id.trim().is_empty() || kind.trim().is_empty() {
        return None;
    }
    let rule = alert_rule(guild_id, kind);
    if let Some(rule) = &rule
        && !rule.get("enabled").and_then(Value::as_bool).unwrap_or(true)
    {
        return None;
    }
    let effective_priority = rule
        .as_ref()
        .and_then(|rule| rule.get("priority").and_then(Value::as_str))
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(if priority.is_empty() { "warning" } else { priority });
    let cooldown = rule
        .as_ref()
        .and_then(|rule| rule.get("cooldownSeconds").and_then(Value::as_i64))
        .filter(|value| *value > 0)
        .unwrap_or(default_cooldown.max(30) as i64);
    let key = if dedupe_key.trim().is_empty() {
        kind
    } else {
        dedupe_key
    };
    let timestamp = now();
    let mut root = alert_state();
    let mut result = None;
    let mut changed = false;
    if let Some(alerts) = root.get_mut("alerts").and_then(Value::as_array_mut) {
        if let Some(alert) = alerts.iter_mut().find(|alert| {
            alert.get("guildId").and_then(Value::as_str) == Some(guild_id)
                && alert.get("dedupeKey").and_then(Value::as_str) == Some(key)
                && timestamp - alert.get("createdAt").and_then(Value::as_i64).unwrap_or(0)
                    < cooldown
        }) {
            if let Some(obj) = alert.as_object_mut() {
                obj.insert("title".into(), json!(title));
                obj.insert("detail".into(), json!(detail));
                obj.insert("priority".into(), json!(effective_priority));
            }
            changed = true;
            result = Some(alert.clone());
        } else {
            let alert = json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "guildId": guild_id,
                "type": kind,
                "priority": effective_priority,
                "title": title,
                "detail": detail,
                "module": module,
                "dedupeKey": key,
                "createdAt": timestamp,
                "readAt": 0,
                "mutedUntil": 0,
                "deliveredAt": 0,
            });
            alerts.push(alert.clone());
            result = Some(alert);
            changed = true;
        }
        if alerts.len() > 1200 {
            alerts.sort_by(|a, b| {
                b.get("createdAt")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
            });
            alerts.truncate(1200);
        }
    }
    if changed {
        state().web_alerts.write(|stored| *stored = root);
        state().web_alerts.mark_dirty();
    }
    result
}

pub fn alert_list(guild_id: &str, limit: usize, include_muted: bool) -> Vec<Value> {
    let now = now();
    let mut alerts = alert_state()
        .get("alerts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    alerts.sort_by(|a, b| {
        b.get("createdAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
    });
    alerts
        .into_iter()
        .filter(|alert| {
            alert.get("guildId").and_then(Value::as_str) == Some(guild_id)
                && (include_muted
                    || alert.get("mutedUntil").and_then(Value::as_i64).unwrap_or(0) <= now)
        })
        .take(limit)
        .collect()
}

pub fn alert_unread(guild_id: &str) -> usize {
    let now = now();
    alert_state()
        .get("alerts")
        .and_then(Value::as_array)
        .map(|alerts| {
            alerts
                .iter()
                .filter(|alert| {
                    alert.get("guildId").and_then(Value::as_str) == Some(guild_id)
                        && alert.get("readAt").and_then(Value::as_i64).unwrap_or(0) == 0
                        && alert.get("mutedUntil").and_then(Value::as_i64).unwrap_or(0) <= now
                })
                .count()
        })
        .unwrap_or(0)
}

pub fn alert_find(guild_id: &str, id: &str) -> Option<Value> {
    alert_state()
        .get("alerts")
        .and_then(Value::as_array)
        .and_then(|alerts| {
            alerts.iter().find(|alert| {
                alert.get("id").and_then(Value::as_str) == Some(id)
                    && alert.get("guildId").and_then(Value::as_str) == Some(guild_id)
            })
        })
        .cloned()
}

fn alert_update<F: FnOnce(&mut Map<String, Value>)>(guild_id: &str, id: &str, f: F) -> bool {
    let mut root = alert_state();
    let mut changed = false;
    if let Some(alerts) = root.get_mut("alerts").and_then(Value::as_array_mut)
        && let Some(alert) = alerts.iter_mut().find(|alert| {
            alert.get("id").and_then(Value::as_str) == Some(id)
                && alert.get("guildId").and_then(Value::as_str) == Some(guild_id)
        })
            && let Some(obj) = alert.as_object_mut() {
                f(obj);
                changed = true;
            }
    if changed {
        state().web_alerts.write(|stored| *stored = root);
        state().web_alerts.mark_dirty();
    }
    changed
}

pub fn alert_mark_delivered(guild_id: &str, id: &str) -> bool {
    alert_update(guild_id, id, |obj| {
        obj.insert("deliveredAt".into(), json!(now()));
    })
}

pub fn alert_mark_read(guild_id: &str, id: &str) -> bool {
    alert_update(guild_id, id, |obj| {
        obj.insert("readAt".into(), json!(now()));
    })
}

pub fn alert_mute(guild_id: &str, id: &str, minutes: i32) -> bool {
    alert_update(guild_id, id, |obj| {
        obj.insert(
            "mutedUntil".into(),
            json!(now() + minutes.max(1) as i64 * 60),
        );
    })
}

pub fn alert_mark_all_read(guild_id: &str) -> bool {
    let mut root = alert_state();
    let mut changed = false;
    let timestamp = now();
    if let Some(alerts) = root.get_mut("alerts").and_then(Value::as_array_mut) {
        for alert in alerts.iter_mut() {
            if alert.get("guildId").and_then(Value::as_str) == Some(guild_id)
                && alert.get("readAt").and_then(Value::as_i64).unwrap_or(0) == 0
            {
                if let Some(obj) = alert.as_object_mut() {
                    obj.insert("readAt".into(), json!(timestamp));
                }
                changed = true;
            }
        }
    }
    if changed {
        state().web_alerts.write(|stored| *stored = root);
        state().web_alerts.mark_dirty();
    }
    changed
}

// ------------------------------------------------------------------ notifications

pub fn notification_state() -> Value {
    state().web_notifications.read(|root| {
        let mut value = if root.is_object() {
            root.clone()
        } else {
            json!({ "items": {} })
        };
        let map = obj_mut(&mut value);
        if !map.get("items").is_some_and(Value::is_object) {
            map.insert("items".into(), json!({}));
        }
        value
    })
}

pub fn notification_save() {
    let mut root = notification_state();
    if let Some(items) = root.get_mut("items").and_then(Value::as_object_mut) {
        for list in items.values_mut() {
            if let Some(array) = list.as_array_mut() {
                array.retain(|item| item.get("title").is_some_and(Value::is_string));
                array.sort_by(|a, b| {
                    b.get("createdAt")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
                });
                array.truncate(300);
            }
        }
    }
    state().web_notifications.write(|stored| *stored = root);
    state().web_notifications.save();
}

fn notification_key(guild_id: &str, user_id: &str) -> String {
    format!("{guild_id}:{user_id}")
}

#[allow(clippy::too_many_arguments)]
pub fn notification_add(
    guild_id: &str,
    user_id: &str,
    kind: &str,
    level: &str,
    title: &str,
    detail: &str,
    module: &str,
    target: &str,
    dedupe_key: &str,
    persistent: bool,
) -> Option<Value> {
    if guild_id.trim().is_empty() || user_id.trim().is_empty() || title.trim().is_empty() {
        return None;
    }
    let level = match level {
        "success" | "error" | "warning" | "info" => level,
        _ => "info",
    };
    let kind = if kind.trim().is_empty() {
        "operation".to_string()
    } else if kind.chars().count() > 64 {
        kind.chars().take(64).collect::<String>()
    } else {
        kind.to_string()
    };
    let timestamp = now();
    let key = notification_key(guild_id, user_id);
    let mut root = notification_state();
    let result;
    let items = root
        .get_mut("items")
        .and_then(Value::as_object_mut)
        .expect("items");
    let list = items
        .entry(key)
        .or_insert_with(|| Value::Array(Vec::new()));
    if !list.is_array() {
        *list = Value::Array(Vec::new());
    }
    let array = list.as_array_mut().expect("array");
    if !dedupe_key.trim().is_empty()
        && let Some(existing) = array.iter_mut().find(|existing| {
            existing.get("dedupeKey").and_then(Value::as_str) == Some(dedupe_key)
                && timestamp - existing.get("createdAt").and_then(Value::as_i64).unwrap_or(0)
                    < 45
        }) {
            if let Some(obj) = existing.as_object_mut() {
                let count = obj.get("count").and_then(Value::as_i64).unwrap_or(1) + 1;
                obj.insert("count".into(), json!(count));
                obj.insert("createdAt".into(), json!(timestamp));
                obj.insert("detail".into(), json!(detail));
                obj.insert("readAt".into(), json!(0));
            }
            result = Some(existing.clone());
            state().web_notifications.write(|stored| *stored = root);
            state().web_notifications.mark_dirty();
            return result;
        }
    let item = json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "guildId": guild_id,
        "userId": user_id,
        "type": kind,
        "level": level,
        "title": super::common::truncate_chars(title, 160),
        "detail": super::common::truncate_chars(detail, 1200),
        "module": module,
        "target": target,
        "dedupeKey": dedupe_key,
        "persistent": persistent,
        "count": 1,
        "createdAt": timestamp,
        "readAt": 0,
    });
    array.push(item.clone());
    result = Some(item);
    state().web_notifications.write(|stored| *stored = root);
    state().web_notifications.mark_dirty();
    result
}

pub fn notification_list(
    guild_id: &str,
    user_id: &str,
    limit: usize,
    unread_only: bool,
    level: &str,
) -> Vec<Value> {
    let key = notification_key(guild_id, user_id);
    let mut list = notification_state()
        .get("items")
        .and_then(|items| items.get(&key))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    list.sort_by(|a, b| {
        b.get("createdAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
    });
    list.into_iter()
        .filter(|item| {
            !(unread_only && item.get("readAt").and_then(Value::as_i64).unwrap_or(0) != 0)
                && (level.trim().is_empty()
                    || item.get("level").and_then(Value::as_str) == Some(level))
        })
        .take(limit.clamp(1, 300))
        .collect()
}

pub fn notification_unread(guild_id: &str, user_id: &str) -> usize {
    let key = notification_key(guild_id, user_id);
    notification_state()
        .get("items")
        .and_then(|items| items.get(&key))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter(|item| item.get("readAt").and_then(Value::as_i64).unwrap_or(0) == 0)
                .count()
        })
        .unwrap_or(0)
}

fn notification_item_json(item: &Value) -> Value {
    json!({
        "id": item.get("id").cloned().unwrap_or(Value::Null),
        "type": item.get("type").cloned().unwrap_or(Value::Null),
        "level": item.get("level").cloned().unwrap_or(Value::Null),
        "title": item.get("title").cloned().unwrap_or(Value::Null),
        "detail": item.get("detail").cloned().unwrap_or(Value::Null),
        "module": item.get("module").cloned().unwrap_or(Value::Null),
        "target": item.get("target").cloned().unwrap_or(Value::Null),
        "count": item.get("count").cloned().unwrap_or(json!(1)),
        "persistent": item.get("persistent").cloned().unwrap_or(json!(false)),
        "createdAt": item.get("createdAt").cloned().unwrap_or(json!(0)),
        "readAt": item.get("readAt").cloned().unwrap_or(json!(0)),
    })
}

pub fn notification_public(item: &Value) -> Value {
    notification_item_json(item)
}

fn notification_update<F: FnOnce(&mut Vec<Value>)>(guild_id: &str, user_id: &str, f: F) {
    let key = notification_key(guild_id, user_id);
    let mut root = notification_state();
    if let Some(items) = root.get_mut("items").and_then(Value::as_object_mut)
        && let Some(list) = items.get_mut(&key).and_then(Value::as_array_mut) {
            f(list);
        }
    state().web_notifications.write(|stored| *stored = root);
    state().web_notifications.mark_dirty();
}

pub fn notification_mark_read(guild_id: &str, user_id: &str, id: &str) -> bool {
    let mut found = false;
    notification_update(guild_id, user_id, |list| {
        if let Some(item) = list
            .iter_mut()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
        {
            found = true;
            if let Some(obj) = item.as_object_mut()
                && obj.get("readAt").and_then(Value::as_i64).unwrap_or(0) == 0
            {
                obj.insert("readAt".into(), json!(now()));
            }
        }
    });
    found
}

pub fn notification_mark_all_read(guild_id: &str, user_id: &str) -> usize {
    let mut changed = 0usize;
    let timestamp = now();
    notification_update(guild_id, user_id, |list| {
        for item in list.iter_mut() {
            if item.get("readAt").and_then(Value::as_i64).unwrap_or(0) == 0 {
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("readAt".into(), json!(timestamp));
                }
                changed += 1;
            }
        }
    });
    changed
}

pub fn notification_delete(guild_id: &str, user_id: &str, id: &str) -> bool {
    let mut removed = false;
    notification_update(guild_id, user_id, |list| {
        let before = list.len();
        list.retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
        removed = before != list.len();
    });
    removed
}

pub fn notification_clear_read(guild_id: &str, user_id: &str) -> usize {
    let mut removed = 0usize;
    notification_update(guild_id, user_id, |list| {
        let before = list.len();
        list.retain(|item| item.get("readAt").and_then(Value::as_i64).unwrap_or(0) == 0);
        removed = before - list.len();
    });
    removed
}

// ------------------------------------------------------------------ preferences

const PREF_ALLOWED: &[&str] = &[
    "tables",
    "savedViews",
    "favorites",
    "shortcuts",
    "notifications",
    "drafts",
    "dashboard",
];

fn pref_key(guild_id: &str, user_id: &str) -> String {
    format!("{guild_id}:{user_id}")
}

fn pref_state() -> Value {
    state().web_preferences.read(|root| {
        let mut value = if root.is_object() {
            root.clone()
        } else {
            json!({ "entries": {} })
        };
        let map = obj_mut(&mut value);
        if !map.get("entries").is_some_and(Value::is_object) {
            map.insert("entries".into(), json!({}));
        }
        value
    })
}

fn pref_entry<'a>(root: &'a mut Value, guild_id: &str, user_id: &str) -> &'a mut Map<String, Value> {
    let key = pref_key(guild_id, user_id);
    let map = obj_mut(root);
    let entries = map
        .entry("entries".to_string())
        .or_insert_with(|| json!({}));
    let entries_map = obj_mut(entries);
    let entry = entries_map
        .entry(key)
        .or_insert_with(|| json!({ "data": {}, "revision": 0, "updatedAt": 0 }));
    if !entry.is_object() {
        *entry = json!({ "data": {}, "revision": 0, "updatedAt": 0 });
    }
    let obj = entry.as_object_mut().expect("object");
    if !obj.get("data").is_some_and(Value::is_object) {
        obj.insert("data".into(), json!({}));
    }
    obj
}

pub fn preference_get(guild_id: &str, user_id: &str) -> (Value, i64) {
    let mut root = pref_state();
    let entry = pref_entry(&mut root, guild_id, user_id);
    let data = entry
        .get("data")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let revision = entry.get("revision").and_then(Value::as_i64).unwrap_or(0);
    (data, revision)
}

pub fn preference_patch(
    guild_id: &str,
    user_id: &str,
    patch: &Value,
    expected_revision: Option<i64>,
) -> (Value, i64, bool) {
    let mut root = pref_state();
    let entry = pref_entry(&mut root, guild_id, user_id);
    let current_revision = entry.get("revision").and_then(Value::as_i64).unwrap_or(0);
    if let Some(expected) = expected_revision
        && expected != current_revision
    {
        let data = entry.get("data").cloned().unwrap_or_else(|| json!({}));
        return (data, current_revision, true);
    }
    if let Some(obj) = patch.as_object() {
        for (key, value) in obj {
            if !PREF_ALLOWED.contains(&key.as_str()) {
                continue;
            }
            if value.is_null() {
                if let Some(data) = entry.get_mut("data").and_then(Value::as_object_mut) {
                    data.remove(key);
                }
                continue;
            }
            if value.to_string().chars().count() > 64000 {
                continue;
            }
            if let Some(data) = entry.get_mut("data").and_then(Value::as_object_mut) {
                data.insert(key.clone(), value.clone());
            }
        }
    }
    let next = current_revision + 1;
    let timestamp = now();
    entry.insert("revision".into(), json!(next));
    entry.insert("updatedAt".into(), json!(timestamp));
    let data = entry.get("data").cloned().unwrap_or_else(|| json!({}));
    state().web_preferences.write(|stored| *stored = root);
    state().web_preferences.mark_dirty();
    (data, next, false)
}

pub fn preference_save() {
    let mut root = pref_state();
    if let Some(entries) = root.get_mut("entries").and_then(Value::as_object_mut) {
        entries.retain(|_, entry| entry.get("data").is_some_and(Value::is_object));
        if entries.len() > 500 {
            let mut keys: Vec<(String, i64)> = entries
                .iter()
                .map(|(key, entry)| {
                    (
                        key.clone(),
                        entry.get("updatedAt").and_then(Value::as_i64).unwrap_or(0),
                    )
                })
                .collect();
            keys.sort_by_key(|a| std::cmp::Reverse(a.1));
            let keep: std::collections::HashSet<String> =
                keys.into_iter().take(500).map(|(key, _)| key).collect();
            entries.retain(|key, _| keep.contains(key));
        }
    }
    state().web_preferences.write(|stored| *stored = root);
    state().web_preferences.save();
}

// ------------------------------------------------------------------ appearance

fn appearance_store() -> &'static JsonData<Value> {
    static STORE: OnceLock<JsonData<Value>> = OnceLock::new();
    STORE.get_or_init(|| {
        let store = JsonData::new(data_dir().join("web-appearance.json"));
        store.load();
        store
    })
}

fn default_user_theme() -> Value {
    json!({
        "themeMode": "system",
        "activeThemeId": "pookie-pink",
        "light": {},
        "dark": {},
        "fontFamily": "Plus Jakarta Sans",
        "monoFont": "JetBrains Mono",
        "fontScale": 1.0,
        "navWeight": 500,
        "headingScale": 1.0,
        "sidebarWidth": 248,
        "sidebarCollapsed": false,
        "cardRadius": 16,
        "buttonRadius": 8,
        "inputRadius": 8,
        "shadowIntensity": 1.0,
        "borders": true,
        "density": "default",
        "iconScale": 1.0,
        "animations": "full",
        "chartAnimations": true,
        "borderStyle": "solid",
        "dashboardLayout": "default",
        "dashboardWidgets": [],
        "sidebarFavorites": [],
        "sidebarRecent": [],
        "sidebarOrder": [],
        "sidebarSections": {},
        "sidebarCompact": false,
        "tablePreferences": {},
        "notificationPreferences": {},
        "revision": 0,
        "updatedAt": 0,
        "schemaVersion": 2,
    })
}

fn merge_user_theme(source: &Value) -> Value {
    let mut result = default_user_theme();
    if let (Some(target), Some(src)) = (result.as_object_mut(), source.as_object()) {
        for (key, value) in src {
            if target.contains_key(key) && !value.is_null() {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    if !result.get("light").is_some_and(Value::is_object) {
        result["light"] = json!({});
    }
    if !result.get("dark").is_some_and(Value::is_object) {
        result["dark"] = json!({});
    }
    result
}

fn appearance_state() -> Value {
    appearance_store().read(|root| {
        let mut value = if root.is_object() {
            root.clone()
        } else {
            json!({ "users": {}, "themes": {} })
        };
        let map = obj_mut(&mut value);
        if !map.get("users").is_some_and(Value::is_object) {
            map.insert("users".into(), json!({}));
        }
        if !map.get("themes").is_some_and(Value::is_object) {
            map.insert("themes".into(), json!({}));
        }
        value
    })
}

fn appearance_write(root: Value) {
    appearance_store().write(|stored| *stored = root.clone());
    appearance_store().save();
}

pub fn appearance_themes(user_id: &str) -> Vec<Value> {
    let mut list = appearance_state()
        .get("themes")
        .and_then(|themes| themes.get(user_id))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    list.sort_by(|a, b| {
        b.get("updatedAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("updatedAt").and_then(Value::as_i64).unwrap_or(0))
    });
    list
}

pub fn appearance_get(user_id: &str) -> (Value, Vec<Value>, i64) {
    let mut root = appearance_state();
    let prefs = {
        let users = obj_mut(&mut root)
            .entry("users".to_string())
            .or_insert_with(|| json!({}));
        let users_map = obj_mut(users);
        let stored = users_map
            .get(user_id)
            .cloned()
            .unwrap_or_else(default_user_theme);
        let merged = merge_user_theme(&stored);
        users_map.insert(user_id.to_string(), merged.clone());
        merged
    };
    let revision = prefs.get("revision").and_then(Value::as_i64).unwrap_or(0);
    appearance_store().write(|stored| *stored = root);
    appearance_store().mark_dirty();
    (prefs, appearance_themes(user_id), revision)
}

fn valid_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

const COLOR_KEYS: &[&str] = &[
    "primary",
    "primaryContent",
    "secondary",
    "secondaryContent",
    "accent",
    "accentContent",
    "background",
    "surface",
    "surfaceSecondary",
    "border",
    "textPrimary",
    "textSecondary",
    "sidebar",
    "sidebarActive",
    "chart1",
    "chart2",
    "chart3",
    "chart4",
    "chart5",
    "success",
    "warning",
    "error",
    "info",
    "primaryHover",
    "primaryActive",
    "primarySoft",
    "primaryBorder",
    "primaryFocus",
    "primaryMuted",
    "neutral",
    "neutralContent",
    "base100",
    "base200",
    "base300",
    "baseContent",
];

const FONTS: &[&str] = &[
    "Plus Jakarta Sans",
    "Inter",
    "Manrope",
    "DM Sans",
    "Geist",
    "Lexend Deca",
    "System Default",
];
const MONO_FONTS: &[&str] = &["JetBrains Mono", "System Mono"];

fn merge_palette(target: &mut Map<String, Value>, source: &Value) {
    let Some(source) = source.as_object() else {
        return;
    };
    for (key, value) in source {
        if !COLOR_KEYS.contains(&key.as_str()) {
            continue;
        }
        let Some(text) = value.as_str() else {
            continue;
        };
        if valid_color(text) {
            target.insert(key.clone(), json!(text));
        }
    }
}

fn replace_palette(target: &mut Value, source: &Value) {
    let mut map = Map::new();
    merge_palette(&mut map, source);
    *target = Value::Object(map);
}

fn safe_id(value: &str) -> String {
    if !value.is_empty()
        && value.len() <= 48
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        value.to_string()
    } else {
        "pookie-pink".to_string()
    }
}

pub fn appearance_patch(
    user_id: &str,
    patch: &Value,
    expected_revision: Option<i64>,
) -> (Value, Vec<Value>, bool) {
    let mut root = appearance_state();
    let prefs = {
        let users = obj_mut(&mut root)
            .entry("users".to_string())
            .or_insert_with(|| json!({}));
        let users_map = obj_mut(users);
        let stored = users_map
            .get(user_id)
            .cloned()
            .unwrap_or_else(default_user_theme);
        let mut prefs = merge_user_theme(&stored);
        let current_revision = prefs.get("revision").and_then(Value::as_i64).unwrap_or(0);
        if let Some(expected) = expected_revision
            && expected != current_revision
        {
            return (prefs, appearance_themes(user_id), true);
        }
        if let Some(obj) = patch.as_object() {
            for (key, value) in obj {
                match key.as_str() {
                    "light" | "dark" => {
                        if value.is_object() {
                            let target = prefs
                                .as_object_mut()
                                .and_then(|prefs| prefs.get_mut(key))
                                .expect("palette");
                            replace_palette(target, value);
                        }
                    }
                    "themeMode" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = match text.as_str() {
                            "light" | "dark" | "system" => text,
                            _ => "system".to_string(),
                        };
                        prefs["themeMode"] = json!(valid);
                    }
                    "activeThemeId" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        prefs["activeThemeId"] = json!(safe_id(&text));
                    }
                    "fontFamily" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = if FONTS.contains(&text.as_str()) {
                            text
                        } else {
                            "Plus Jakarta Sans".to_string()
                        };
                        prefs["fontFamily"] = json!(valid);
                    }
                    "monoFont" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = if MONO_FONTS.contains(&text.as_str()) {
                            text
                        } else {
                            "JetBrains Mono".to_string()
                        };
                        prefs["monoFont"] = json!(valid);
                    }
                    "density" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = match text.as_str() {
                            "compact" | "comfortable" => text,
                            _ => "default".to_string(),
                        };
                        prefs["density"] = json!(valid);
                    }
                    "animations" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = match text.as_str() {
                            "off" | "limited" => text,
                            _ => "full".to_string(),
                        };
                        prefs["animations"] = json!(valid);
                    }
                    "fontScale" => {
                        let current = prefs["fontScale"].as_f64().unwrap_or(1.0);
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["fontScale"] = json!(clamp_f64(value, 0.85, 1.3));
                    }
                    "headingScale" => {
                        let current = prefs["headingScale"].as_f64().unwrap_or(1.0);
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["headingScale"] = json!(clamp_f64(value, 0.85, 1.3));
                    }
                    "shadowIntensity" => {
                        let current = prefs["shadowIntensity"].as_f64().unwrap_or(1.0);
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["shadowIntensity"] = json!(clamp_f64(value, 0.0, 2.0));
                    }
                    "iconScale" => {
                        let current = prefs["iconScale"].as_f64().unwrap_or(1.0);
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["iconScale"] = json!(clamp_f64(value, 0.85, 1.25));
                    }
                    "navWeight" => {
                        let current = prefs["navWeight"].as_i64().unwrap_or(500) as f64;
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["navWeight"] = json!(clamp_f64(value, 400.0, 700.0) as i64);
                    }
                    "sidebarWidth" => {
                        let current = prefs["sidebarWidth"].as_i64().unwrap_or(248) as f64;
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["sidebarWidth"] = json!(clamp_f64(value, 220.0, 300.0) as i64);
                    }
                    "cardRadius" => {
                        let current = prefs["cardRadius"].as_i64().unwrap_or(16) as f64;
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["cardRadius"] = json!(clamp_f64(value, 0.0, 24.0) as i64);
                    }
                    "buttonRadius" => {
                        let current = prefs["buttonRadius"].as_i64().unwrap_or(8) as f64;
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["buttonRadius"] = json!(clamp_f64(value, 0.0, 16.0) as i64);
                    }
                    "inputRadius" => {
                        let current = prefs["inputRadius"].as_i64().unwrap_or(8) as f64;
                        let value = super::common::f64_value(value).unwrap_or(current);
                        prefs["inputRadius"] = json!(clamp_f64(value, 0.0, 16.0) as i64);
                    }
                    "sidebarCollapsed" | "borders" | "chartAnimations" | "sidebarCompact" => {
                        if let Some(flag) = super::common::bool_value(value) {
                            prefs[key.as_str()] = json!(flag);
                        }
                    }
                    "borderStyle" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = match text.as_str() {
                            "solid" | "dashed" | "none" => text,
                            _ => "solid".to_string(),
                        };
                        prefs["borderStyle"] = json!(valid);
                    }
                    "dashboardLayout" => {
                        let text = super::common::string_value(value).unwrap_or_default();
                        let valid = match text.as_str() {
                            "default" | "compact" | "wide" => text,
                            _ => "default".to_string(),
                        };
                        prefs["dashboardLayout"] = json!(valid);
                    }
                    "dashboardWidgets" => {
                        if let Some(list) = value.as_array() {
                            let mut clean = Vec::new();
                            for item in list.iter().take(30) {
                                if let Some(name) = item.as_str() {
                                    let name = name.trim();
                                    if !name.is_empty() && name.len() <= 48 {
                                        clean.push(json!(name));
                                    }
                                } else if let Some(obj) = item.as_object() {
                                    let id = obj.get("id").and_then(Value::as_str).unwrap_or("").trim();
                                    if id.is_empty() || id.len() > 48 {
                                        continue;
                                    }
                                    let size = obj.get("size").and_then(Value::as_str).unwrap_or("medium");
                                    let size = match size {
                                        "small" | "medium" | "large" | "wide" | "full" => size,
                                        _ => "medium",
                                    };
                                    clean.push(json!({ "id": id, "size": size }));
                                }
                            }
                            prefs["dashboardWidgets"] = Value::Array(clean);
                        }
                    }
                    "sidebarFavorites" | "sidebarRecent" | "sidebarOrder" => {
                        if let Some(list) = value.as_array() {
                            let limit = if key == "sidebarRecent" { 12 } else { 80 };
                            let clean: Vec<Value> = list
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::trim)
                                .filter(|item| !item.is_empty() && item.len() <= 96)
                                .take(limit)
                                .map(|item| json!(item))
                                .collect();
                            prefs[key.as_str()] = Value::Array(clean);
                        }
                    }
                    "sidebarSections" | "notificationPreferences" => {
                        if let Some(obj) = value.as_object() {
                            let mut clean = Map::new();
                            for (section, flag) in obj.iter().take(64) {
                                if section.len() <= 64
                                    && let Some(flag) = super::common::bool_value(flag)
                                {
                                    clean.insert(section.clone(), json!(flag));
                                }
                            }
                            prefs[key.as_str()] = Value::Object(clean);
                        }
                    }
                    "tablePreferences" => {
                        if value.is_object() && value.to_string().len() <= 16_384 {
                            prefs["tablePreferences"] = value.clone();
                        }
                    }
                    _ => {}
                }
            }
        }
        prefs["updatedAt"] = json!(now());
        let revision = prefs.get("revision").and_then(Value::as_i64).unwrap_or(0) + 1;
        prefs["revision"] = json!(revision);
        users_map.insert(user_id.to_string(), prefs.clone());
        prefs
    };
    appearance_write(root);
    (prefs, appearance_themes(user_id), false)
}

pub fn appearance_reset(user_id: &str) -> (Value, Vec<Value>, i64) {
    let mut root = appearance_state();
    let prefs = {
        let users = obj_mut(&mut root)
            .entry("users".to_string())
            .or_insert_with(|| json!({}));
        let users_map = obj_mut(users);
        let previous = users_map
            .get(user_id)
            .and_then(|item| item.get("revision").and_then(Value::as_i64))
            .unwrap_or(0);
        let mut prefs = default_user_theme();
        prefs["revision"] = json!(if previous > 0 { previous + 1 } else { 1 });
        prefs["updatedAt"] = json!(now());
        users_map.insert(user_id.to_string(), prefs.clone());
        prefs
    };
    let revision = prefs.get("revision").and_then(Value::as_i64).unwrap_or(1);
    appearance_write(root);
    (prefs, appearance_themes(user_id), revision)
}

pub fn appearance_find_theme(user_id: &str, id: &str) -> Option<Value> {
    appearance_state()
        .get("themes")
        .and_then(|themes| themes.get(user_id))
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|theme| theme.get("id").and_then(Value::as_str) == Some(id))
        })
        .cloned()
}

fn safe_theme_name(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    let name = if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    };
    name.chars().take(60).collect()
}

pub fn appearance_save_theme(user_id: &str, input: &Value) -> Result<Value, String> {
    let mut root = appearance_state();
    let input_id = super::common::str_of(input, "id", "");
    let input_id = input_id.trim();
    let current_themes = root
        .get("themes")
        .and_then(|themes| themes.get(user_id))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let existing = if input_id.is_empty() {
        None
    } else {
        current_themes
            .iter()
            .find(|theme| theme.get("id").and_then(Value::as_str) == Some(input_id))
            .cloned()
    };
    if existing.is_none() && current_themes.len() >= 20 {
        return Err("Limit motywów: 20.".to_string());
    }
    let id = existing
        .as_ref()
        .and_then(|theme| theme.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or_else(|| {
            let raw: String = uuid::Uuid::new_v4().to_string().replace('-', "");
            format!("theme-{}", raw.chars().take(12).collect::<String>())
        });
    let fallback_name = existing
        .as_ref()
        .and_then(|theme| theme.get("name").and_then(Value::as_str))
        .unwrap_or("Mój motyw");
    let name = safe_theme_name(&super::common::str_of(input, "name", ""), fallback_name);
    let mut light = Map::new();
    merge_palette(&mut light, input.get("light").unwrap_or(&Value::Null));
    let mut dark = Map::new();
    merge_palette(&mut dark, input.get("dark").unwrap_or(&Value::Null));
    let timestamp = now();
    let created = existing
        .as_ref()
        .and_then(|theme| theme.get("createdAt").and_then(Value::as_i64))
        .unwrap_or(timestamp);
    let theme = json!({
        "id": id,
        "ownerId": user_id,
        "name": name,
        "light": Value::Object(light),
        "dark": Value::Object(dark),
        "createdAt": created,
        "updatedAt": timestamp,
        "schemaVersion": 1,
    });
    {
        let map = obj_mut(&mut root);
        let themes = map
            .entry("themes".to_string())
            .or_insert_with(|| json!({}));
        let themes_map = obj_mut(themes);
        let list = themes_map
            .entry(user_id.to_string())
            .or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let array = list.as_array_mut().expect("array");
        if let Some(existing_item) = array
            .iter_mut()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
        {
            *existing_item = theme.clone();
        } else {
            array.push(theme.clone());
        }
        if array.len() > 20 {
            array.sort_by(|a, b| {
                b.get("updatedAt")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .cmp(&a.get("updatedAt").and_then(Value::as_i64).unwrap_or(0))
            });
            array.truncate(20);
        }
    }
    appearance_write(root);
    Ok(theme)
}

pub fn appearance_delete_theme(user_id: &str, id: &str) -> bool {
    let mut root = appearance_state();
    let mut removed = false;
    if let Some(list) = root
        .get_mut("themes")
        .and_then(Value::as_object_mut)
        .and_then(|themes| themes.get_mut(user_id))
        .and_then(Value::as_array_mut)
    {
        let before = list.len();
        list.retain(|theme| theme.get("id").and_then(Value::as_str) != Some(id));
        removed = before != list.len();
    }
    if removed {
        appearance_write(root);
    }
    removed
}

// ------------------------------------------------------------------ jobs

fn job_active() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn job_init() {
    let timestamp = now();
    let mut changed = false;
    state().job_state.write(|store| {
        store.jobs.retain(|job| {
            job.get("id").is_some_and(|value| value.is_string())
                && job.get("type").is_some_and(|value| value.is_string())
        });
        for job in store.jobs.iter_mut() {
            let status = job.get("status").and_then(Value::as_str).unwrap_or("");
            if status == "running" || status == "queued" {
                if let Some(obj) = job.as_object_mut() {
                    obj.insert("status".into(), json!("failed"));
                    obj.insert(
                        "error".into(),
                        json!("Zadanie przerwane przez restart serwera."),
                    );
                    obj.insert("finishedAt".into(), json!(timestamp));
                }
                changed = true;
            }
        }
        store.jobs.sort_by(|a, b| {
            b.get("createdAt")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
        });
        if store.jobs.len() > 250 {
            store.jobs.truncate(250);
            changed = true;
        }
    });
    if changed {
        state().job_state.save();
    }
}

pub fn job_running() -> usize {
    job_active()
        .lock()
        .map(|map| map.len())
        .unwrap_or(0)
}

pub fn job_total() -> usize {
    state().job_state.read(|store| store.jobs.len())
}

pub fn job_create(kind: &str, guild_id: &str, user_id: &str) -> Value {
    let id: String = uuid::Uuid::new_v4().to_string().replace('-', "").chars().take(16).collect();
    let timestamp = now();
    let job = json!({
        "id": id,
        "type": kind,
        "guildId": guild_id,
        "userId": user_id,
        "status": "queued",
        "progress": 0,
        "message": "Oczekuje na wykonanie.",
        "createdAt": timestamp,
        "startedAt": 0,
        "finishedAt": 0,
        "resultFile": null,
        "result": null,
        "error": null,
        "cancelRequested": false,
    });
    if job_running() >= 50 {
        let mut failed = job;
        failed["status"] = json!("failed");
        failed["error"] = json!("Kolejka zadań jest pełna. Spróbuj ponownie później.");
        failed["finishedAt"] = json!(timestamp);
        return failed;
    }
    state().job_state.write(|store| {
        store.jobs.insert(0, job.clone());
        if store.jobs.len() > 250 {
            store.jobs.truncate(250);
        }
    });
    state().job_state.mark_dirty();
    job_active()
        .lock()
        .map(|mut map| {
            map.insert(id.clone(), Arc::new(AtomicBool::new(false)));
        })
        .ok();
    job
}

pub fn job_set_field(id: &str, key: &str, value: Value) {
    state().job_state.write(|store| {
        if let Some(job) = store
            .jobs
            .iter_mut()
            .find(|job| job.get("id").and_then(Value::as_str) == Some(id))
            && let Some(obj) = job.as_object_mut()
        {
            obj.insert(key.to_string(), value);
        }
    });
    state().job_state.mark_dirty();
}

pub fn job_start(id: &str) {
    state().job_state.write(|store| {
        if let Some(job) = store
            .jobs
            .iter_mut()
            .find(|job| job.get("id").and_then(Value::as_str) == Some(id))
            && let Some(obj) = job.as_object_mut()
        {
            obj.insert("status".into(), json!("running"));
            obj.insert("startedAt".into(), json!(now()));
            obj.insert("message".into(), json!("W trakcie wykonywania."));
        }
    });
    state().job_state.mark_dirty();
}

pub fn job_progress(id: &str, percent: i32, message: &str) {
    let percent = clamp_i32(percent, 0, 100);
    state().job_state.write(|store| {
        if let Some(job) = store
            .jobs
            .iter_mut()
            .find(|job| job.get("id").and_then(Value::as_str) == Some(id))
            && let Some(obj) = job.as_object_mut()
        {
            let current = obj.get("progress").and_then(Value::as_i64).unwrap_or(0) as i32;
            if percent >= current + 5 || percent >= 100 {
                obj.insert("progress".into(), json!(percent));
                if !message.trim().is_empty() {
                    obj.insert("message".into(), json!(message));
                }
            } else if !message.trim().is_empty() {
                obj.insert("message".into(), json!(message));
            }
        }
    });
    state().job_state.mark_dirty();
}

pub fn job_finish(id: &str, status: &str, message: Option<&str>, error: Option<&str>) {
    let timestamp = now();
    state().job_state.write(|store| {
        if let Some(job) = store
            .jobs
            .iter_mut()
            .find(|job| job.get("id").and_then(Value::as_str) == Some(id))
            && let Some(obj) = job.as_object_mut()
        {
            obj.insert("status".into(), json!(status));
            obj.insert("finishedAt".into(), json!(timestamp));
            if let Some(message) = message {
                obj.insert("message".into(), json!(message));
            }
            if let Some(error) = error {
                obj.insert("error".into(), json!(error));
            }
        }
    });
    if let Ok(mut active) = job_active().lock() {
        active.remove(id);
    }
    state().job_state.save();
}

pub fn job_checkpoint(id: &str) -> Result<(), String> {
    let cancelled = job_active()
        .lock()
        .ok()
        .and_then(|map| map.get(id).cloned())
        .map(|flag| flag.load(Ordering::SeqCst))
        .unwrap_or(false)
        || state().job_state.read(|store| {
            store
                .jobs
                .iter()
                .find(|job| job.get("id").and_then(Value::as_str) == Some(id))
                .and_then(|job| job.get("cancelRequested").and_then(Value::as_bool))
                .unwrap_or(false)
        });
    if cancelled {
        Err("Zadanie anulowane.".to_string())
    } else {
        Ok(())
    }
}

pub fn job_public_json(job: &Value) -> Value {
    let status = job.get("status").and_then(Value::as_str).unwrap_or("queued");
    let result_file = job
        .get("resultFile")
        .and_then(Value::as_str)
        .unwrap_or("");
    let download = !result_file.trim().is_empty() && status == "succeeded";
    let cancellable = status == "queued" || status == "running";
    json!({
        "id": job.get("id").cloned().unwrap_or(Value::Null),
        "type": job.get("type").cloned().unwrap_or(Value::Null),
        "status": status,
        "progress": job.get("progress").cloned().unwrap_or(json!(0)),
        "message": job.get("message").cloned().unwrap_or(json!("")),
        "createdAt": job.get("createdAt").cloned().unwrap_or(json!(0)),
        "startedAt": job.get("startedAt").cloned().unwrap_or(json!(0)),
        "finishedAt": job.get("finishedAt").cloned().unwrap_or(json!(0)),
        "result": job.get("result").cloned().unwrap_or(Value::Null),
        "error": job.get("error").cloned().unwrap_or(Value::Null),
        "download": download,
        "cancellable": cancellable,
    })
}

pub fn job_list(guild_id: &str, user_id: &str, limit: usize) -> Vec<Value> {
    state().job_state.read(|store| {
        let mut jobs: Vec<Value> = store
            .jobs
            .iter()
            .filter(|job| {
                job.get("guildId").and_then(Value::as_str) == Some(guild_id)
                    && job.get("userId").and_then(Value::as_str) == Some(user_id)
            })
            .cloned()
            .collect();
        jobs.sort_by(|a, b| {
            b.get("createdAt")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
        });
        jobs.into_iter()
            .take(limit.clamp(1, 100))
            .map(|job| job_public_json(&job))
            .collect()
    })
}

pub fn job_find_raw(guild_id: &str, user_id: &str, id: &str) -> Option<Value> {
    state().job_state.read(|store| {
        store.jobs.iter().find_map(|job| {
            let matches = job.get("id").and_then(Value::as_str) == Some(id)
                && job.get("guildId").and_then(Value::as_str) == Some(guild_id)
                && job.get("userId").and_then(Value::as_str) == Some(user_id);
            matches.then(|| job.clone())
        })
    })
}

pub fn job_find(guild_id: &str, user_id: &str, id: &str) -> Option<Value> {
    job_find_raw(guild_id, user_id, id).map(|job| job_public_json(&job))
}

pub fn job_cancel(guild_id: &str, user_id: &str, id: &str) -> bool {
    let Some(job) = job_find_raw(guild_id, user_id, id) else {
        return false;
    };
    let status = job.get("status").and_then(Value::as_str).unwrap_or("");
    if status != "queued" && status != "running" {
        return false;
    }
    if let Ok(active) = job_active().lock()
        && let Some(flag) = active.get(id)
    {
        flag.store(true, Ordering::SeqCst);
    }
    job_set_field(id, "cancelRequested", json!(true));
    if status == "queued" {
        job_finish(id, "cancelled", Some("Zadanie anulowane."), None);
    } else {
        job_set_field(id, "message", json!("Anulowanie…"));
    }
    state().job_state.save();
    true
}

pub fn exports_folder() -> PathBuf {
    let folder = data_dir().join("exports");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

pub fn job_result_file_path(result_file: &str) -> Option<PathBuf> {
    let name = result_file.trim();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return None;
    }
    let folder = data_dir().join("exports");
    let file = folder.join(name);
    file.is_file().then_some(file)
}
