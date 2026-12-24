//! Per-guild command availability, cooldown and channel/role restrictions.
//!
//! Stored in memory via `JsonData` (backed by `command-config.json`) so runtime
//! command checks are cheap and do not query SQLite.

use serde_json::{Map, Value, json};

use crate::commands::registry;
use crate::state::state;

pub const MAX_RULES: usize = 25;
pub const MAX_COOLDOWN_SECONDS: i64 = 3600;

fn epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn guild_commands(guild_id: &str) -> Map<String, Value> {
    state().command_config.read(|root| {
        root.get("guilds")
            .and_then(|guilds| guilds.get(guild_id))
            .and_then(|guild| guild.get("commands"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    })
}

pub fn raw_override(guild_id: &str, command: &str) -> Option<Value> {
    guild_commands(guild_id).get(command).cloned()
}

fn normalized_ids(values: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = values
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 25
                && value.chars().all(|ch| ch.is_ascii_digit())
                && value.parse::<u64>().is_ok()
        })
        .map(str::to_string)
        .collect();
    ids.sort();
    ids.dedup();
    ids.truncate(MAX_RULES);
    ids
}

fn parse_ids(value: Option<&Value>) -> Option<Vec<String>> {
    let value = value?;
    let array = value.as_array()?;
    if array.len() > MAX_RULES {
        return None;
    }
    for item in array {
        let text = item.as_str()?;
        let trimmed = text.trim();
        if trimmed.is_empty()
            || trimmed.len() > 25
            || !trimmed.chars().all(|ch| ch.is_ascii_digit())
        {
            return None;
        }
        if trimmed.parse::<u64>().is_err() {
            return None;
        }
    }
    Some(normalized_ids(array))
}

fn effective_from_override(
    name: &str,
    meta: Option<&registry::CommandMeta>,
    override_value: Option<&Value>,
) -> Value {
    let default_cooldown = meta.map(|item| item.cooldown_seconds as i64).unwrap_or(0);
    let override_value = override_value.and_then(Value::as_object);
    let enabled = override_value
        .and_then(|item| item.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let cooldown = override_value
        .and_then(|item| item.get("cooldownSeconds"))
        .and_then(Value::as_i64)
        .unwrap_or(default_cooldown)
        .clamp(0, MAX_COOLDOWN_SECONDS);
    let required_roles = override_value
        .and_then(|item| item.get("requiredRoles"))
        .and_then(Value::as_array)
        .map(|values| normalized_ids(values))
        .unwrap_or_default();
    let allowed_channels = override_value
        .and_then(|item| item.get("allowedChannels"))
        .and_then(Value::as_array)
        .map(|values| normalized_ids(values))
        .unwrap_or_default();
    let overridden = override_value.is_some();
    json!({
        "name": name,
        "enabled": enabled,
        "cooldownSeconds": cooldown,
        "defaultCooldownSeconds": default_cooldown,
        "requiredRoles": required_roles,
        "allowedChannels": allowed_channels,
        "overridden": overridden,
        "updatedAt": override_value.and_then(|item| item.get("updatedAt")).cloned().unwrap_or(Value::Null),
        "updatedBy": override_value.and_then(|item| item.get("updatedBy")).cloned().unwrap_or(Value::Null),
        // Zmiany zasad są egzekwowane w runtime bez konieczności ponownej
        // rejestracji komend; synchronizacja z Discordem jest dostępna osobno.
        "requiresDiscordSync": false,
        "requiresRestart": false,
    })
}

pub fn effective_command(guild_id: &str, name: &str) -> Value {
    let meta = registry::meta(name);
    let override_value = raw_override(guild_id, name);
    effective_from_override(name, meta, override_value.as_ref())
}

pub fn effective_commands(guild_id: &str) -> Vec<Value> {
    let overrides = guild_commands(guild_id);
    let mut names: Vec<String> = registry::COMMANDS
        .iter()
        .map(|meta| meta.name.to_string())
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let meta = registry::meta(&name);
            effective_from_override(
                &name,
                Some(meta.unwrap_or(&registry::COMMANDS[0])),
                overrides.get(&name),
            )
        })
        .collect()
}

pub fn set_override(
    guild_id: &str,
    name: &str,
    patch: &Value,
    actor: &str,
) -> Result<Value, String> {
    let Some(meta) = registry::meta(name) else {
        return Err(format!("Nieznana komenda: {name}"));
    };
    if !patch.is_object() {
        return Err("Oczekiwano obiektu z polami konfiguracji komendy.".into());
    }
    let mut current = raw_override(guild_id, name)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    if let Some(value) = patch.get("enabled") {
        let Some(flag) = value.as_bool() else {
            return Err("Pole enabled musi być wartością logiczną.".into());
        };
        current.insert("enabled".into(), json!(flag));
    }
    if let Some(value) = patch.get("cooldownSeconds") {
        if value.is_null() {
            current.remove("cooldownSeconds");
        } else {
            let Some(number) = value.as_i64() else {
                return Err("Pole cooldownSeconds musi być liczbą całkowitą.".into());
            };
            if !(0..=MAX_COOLDOWN_SECONDS).contains(&number) {
                return Err(format!(
                    "Cooldown komendy musi mieścić się w zakresie 0-{MAX_COOLDOWN_SECONDS} s."
                ));
            }
            current.insert("cooldownSeconds".into(), json!(number));
        }
    }
    if let Some(value) = patch.get("requiredRoles") {
        let ids = parse_ids(Some(value))
            .ok_or_else(|| "Pole requiredRoles musi być listą ID ról.".to_string())?;
        if value
            .as_array()
            .is_some_and(|items| items.len() > MAX_RULES)
        {
            return Err(format!("Maksymalnie {MAX_RULES} wymaganych ról."));
        }
        current.insert(
            "requiredRoles".into(),
            Value::Array(ids.iter().cloned().map(Value::String).collect()),
        );
    }
    if let Some(value) = patch.get("allowedChannels") {
        let ids = parse_ids(Some(value))
            .ok_or_else(|| "Pole allowedChannels musi być listą ID kanałów.".to_string())?;
        if value
            .as_array()
            .is_some_and(|items| items.len() > MAX_RULES)
        {
            return Err(format!("Maksymalnie {MAX_RULES} dozwolonych kanałów."));
        }
        current.insert(
            "allowedChannels".into(),
            Value::Array(ids.iter().cloned().map(Value::String).collect()),
        );
    }
    current.insert("updatedAt".into(), json!(epoch()));
    current.insert("updatedBy".into(), json!(actor));
    let stored = Value::Object(current);
    let stored_clone = stored.clone();
    let guild_key = guild_id.to_string();
    let command_key = name.to_string();
    state().command_config.write(|root| {
        if !root.is_object() {
            *root = json!({ "guilds": {} });
        }
        let guilds = root
            .as_object_mut()
            .expect("object")
            .entry("guilds".to_string())
            .or_insert_with(|| json!({}));
        if !guilds.is_object() {
            *guilds = json!({});
        }
        let guild = guilds
            .as_object_mut()
            .expect("object")
            .entry(guild_key)
            .or_insert_with(|| json!({ "commands": {} }));
        if !guild.is_object() {
            *guild = json!({ "commands": {} });
        }
        guild
            .as_object_mut()
            .expect("object")
            .entry("commands".to_string())
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("object")
            .insert(command_key, stored_clone);
    });
    state().command_config.save();
    Ok(effective_from_override(name, Some(meta), Some(&stored)))
}

pub fn reset_override(guild_id: &str, name: &str) -> bool {
    if registry::meta(name).is_none() {
        return false;
    }
    let mutated = state().command_config.write(|root| {
        let Some(guilds) = root.get_mut("guilds").and_then(Value::as_object_mut) else {
            return false;
        };
        let Some(guild) = guilds.get_mut(guild_id).and_then(Value::as_object_mut) else {
            return false;
        };
        let Some(commands) = guild.get_mut("commands").and_then(Value::as_object_mut) else {
            return false;
        };
        commands.remove(name).is_some()
    });
    if mutated {
        state().command_config.save();
    }
    mutated
}

#[derive(Clone, Debug)]
pub struct CommandPolicy {
    pub enabled: bool,
    pub cooldown_seconds: i64,
    pub required_roles: Vec<String>,
    pub allowed_channels: Vec<String>,
}

pub fn policy(guild_id: &str, name: &str) -> CommandPolicy {
    let value = effective_command(guild_id, name);
    CommandPolicy {
        enabled: value
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        cooldown_seconds: value
            .get("cooldownSeconds")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, MAX_COOLDOWN_SECONDS),
        required_roles: value
            .get("requiredRoles")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        allowed_channels: value
            .get("allowedChannels")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    }
}
