use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use chrono::{Duration, Months, Utc};
use chrono_tz::Europe::Warsaw;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use serenity::all::nonmax::NonMaxU16;
use serenity::all::{
    ChannelId, ChannelType, Colour, Context, CreateChannel, EditChannel, EditRole, Guild, GuildId,
    GuildChannelRef, PermissionOverwrite, PermissionOverwriteType, Permissions, RoleId, UserId,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::models::{Backup, BackupSettings, BackupState};
use crate::state::state;

const DATA_FILES: [&str; 6] = [
    "workflows.json",
    "custom-commands.json",
    "automod.json",
    "questions.json",
    "web-notifications.json",
    "web-alerts.json",
];
const MAX_JOBS: usize = 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RestoreJob {
    pub id: String,
    pub backup_id: String,
    pub guild_id: String,
    pub status: String,
    pub total: i32,
    pub completed: i32,
    pub failed: i32,
    pub restore_data: bool,
    pub author: String,
    pub steps: Vec<String>,
    pub errors: Vec<String>,
    pub started_at: i64,
    pub finished_at: i64,
}

impl Default for RestoreJob {
    fn default() -> Self {
        Self {
            id: String::new(),
            backup_id: String::new(),
            guild_id: String::new(),
            status: "running".into(),
            total: 0,
            completed: 0,
            failed: 0,
            restore_data: false,
            author: String::new(),
            steps: Vec::new(),
            errors: Vec::new(),
            started_at: 0,
            finished_at: 0,
        }
    }
}

impl RestoreJob {
    pub fn step(&mut self, text: impl Into<String>) {
        self.steps.push(text.into());
        if self.steps.len() > 200 {
            self.steps.remove(0);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Operation {
    #[serde(rename = "type")]
    pub kind: String,
    pub resource: String,
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RestoreResult {
    pub ok: bool,
    pub completed: Vec<String>,
    pub errors: Vec<String>,
}

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn data_dir() -> PathBuf {
    state().data_dir.clone()
}

fn folder() -> PathBuf {
    data_dir().join("server-backups")
}

fn reload_store() {
    if crate::state::try_state().is_some() {
        state().server_backups.load();
    }
}

fn normalize_settings(settings: &mut BackupSettings) {
    settings.hour = settings.hour.clamp(0, 23);
    settings.minute = settings.minute.clamp(0, 59);
    settings.retention = settings.retention.clamp(1, 3650);
    settings.max_backups = settings.max_backups.clamp(1, 200);
}

fn normalize_state(data: &mut BackupState) {
    normalize_settings(&mut data.settings);
}

pub fn normalize_backups() {
    reload_store();
    state().server_backups.write(normalize_state);
    state().server_backups.save();
}

pub fn list() -> Vec<Backup> {
    reload_store();
    let mut backups = state().server_backups.read(|data| data.backups.clone());
    backups.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    backups
}

pub fn settings() -> BackupSettings {
    reload_store();
    let mut current = state().server_backups.read(|data| data.settings.clone());
    normalize_settings(&mut current);
    current
}

pub fn update_settings(mut settings: BackupSettings) -> BackupSettings {
    reload_store();
    normalize_settings(&mut settings);
    state().server_backups.write(|data| {
        data.settings = settings.clone();
    });
    state().server_backups.save();
    settings
}

pub fn find(id: &str) -> Option<Backup> {
    reload_store();
    state().server_backups.read(|data| {
        data.backups
            .iter()
            .find(|backup| backup.id.as_str() == id)
            .cloned()
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn channel_type_name(kind: ChannelType) -> String {
    kind.name().to_uppercase()
}

fn value_string(value: Option<&Value>, fallback: &str) -> String {
    match value {
        None | Some(Value::Null) => fallback.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

fn field_string(object: &Value, key: &str, fallback: &str) -> String {
    value_string(object.get(key), fallback)
}

fn field_i64(object: &Value, key: &str, fallback: i64) -> i64 {
    match object.get(key) {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|value| value as i64))
            .unwrap_or(fallback),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(fallback),
        _ => fallback,
    }
}

fn field_u64(object: &Value, key: &str, fallback: u64) -> u64 {
    match object.get(key) {
        Some(Value::Number(number)) => number
            .as_u64()
            .or_else(|| number.as_i64().map(|value| value as u64))
            .unwrap_or(fallback),
        Some(Value::String(text)) => text.trim().parse::<u64>().unwrap_or(fallback),
        _ => fallback,
    }
}

fn field_bool(object: &Value, key: &str) -> bool {
    match object.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn list_of_objects(raw: Option<&Value>) -> Vec<Value> {
    raw.and_then(Value::as_array)
        .map(|items| items.iter().filter(|item| item.is_object()).cloned().collect())
        .unwrap_or_default()
}

fn snapshot(guild: &Guild) -> Value {
    let mut roles = Vec::new();
    for role in guild.roles.iter() {
        roles.push(json!({
            "id": role.id.get().to_string(),
            "name": role.name.to_string(),
            "color": role.colour.0,
            "hoist": role.hoist(),
            "mentionable": role.mentionable(),
            "managed": role.managed(),
            "position": role.position,
            "permissions": role.permissions.bits() as i64,
        }));
    }
    let mut channels = Vec::new();
    for channel_ref in guild.channels() {
        let GuildChannelRef::Viewable(channel) = channel_ref else {
            continue;
        };
        let mut item = serde_json::Map::new();
        item.insert("id".into(), json!(channel.id.get().to_string()));
        item.insert("name".into(), json!(channel.base.name.to_string()));
        item.insert(
            "type".into(),
            json!(channel_type_name(channel.base.kind)),
        );
        item.insert(
            "parentId".into(),
            json!(channel
                .parent_id
                .map(|id| id.get().to_string())
                .unwrap_or_default()),
        );
        if matches!(
            channel.base.kind,
            ChannelType::Text | ChannelType::Forum | ChannelType::News
        ) {
            if let Some(topic) = &channel.topic {
                item.insert("topic".into(), json!(topic.to_string()));
            }
            item.insert("nsfw".into(), json!(channel.nsfw));
            item.insert(
                "slowmode".into(),
                json!(channel
                    .base
                    .rate_limit_per_user
                    .map(|value| value.get())
                    .unwrap_or(0)),
            );
        }
        if channel.base.kind == ChannelType::Voice {
            item.insert(
                "bitrate".into(),
                json!(channel.bitrate.map(|value| value.get()).unwrap_or(64000)),
            );
            item.insert(
                "userLimit".into(),
                json!(channel.user_limit.map(|value| value.get()).unwrap_or(0)),
            );
        }
        let mut overwrites = Vec::new();
        for overwrite in channel.permission_overwrites.iter() {
            let (kind, id) = match overwrite.kind {
                PermissionOverwriteType::Role(role_id) => ("role", role_id.get().to_string()),
                PermissionOverwriteType::Member(user_id) => ("member", user_id.get().to_string()),
                _ => continue,
            };
            overwrites.push(json!({
                "id": id,
                "type": kind,
                "allowed": overwrite.allow.bits() as i64,
                "denied": overwrite.deny.bits() as i64,
            }));
        }
        item.insert("overwrites".into(), Value::Array(overwrites));
        channels.push(Value::Object(item));
    }
    let mut payload = serde_json::Map::new();
    payload.insert("roles".into(), Value::Array(roles));
    payload.insert("channels".into(), Value::Array(channels));
    payload.insert("guildName".into(), json!(guild.name.to_string()));
    payload.insert("guildId".into(), json!(guild.id.get().to_string()));
    payload.insert("memberCount".into(), json!(guild.member_count.get()));
    payload.insert("createdAt".into(), json!(now_epoch()));
    for file in DATA_FILES {
        let path = data_dir().join(file);
        if path.is_file()
            && let Ok(text) = fs::read_to_string(&path)
        {
            payload.insert(format!("data:{file}"), json!(text));
        } else if let Err(error) = fs::metadata(&path)
            && path.exists() {
                tracing::error!("[ServerBackup] Nie odczytano {file}: {error}");
            }
    }
    Value::Object(payload)
}

fn prune_locked(data: &mut BackupState) {
    let max_backups = data.settings.max_backups.max(1) as usize;
    let retention = data.settings.retention.max(1) as i64;
    data.backups
        .sort_by_key(|a| std::cmp::Reverse(a.created_at));
    let dir = folder();
    while data.backups.len() > max_backups {
        let removed = data.backups.pop();
        if let Some(backup) = removed {
            let _ = fs::remove_file(dir.join(format!("{}.json", backup.id)));
        }
    }
    let cutoff = now_epoch() - retention * 86_400;
    let mut kept = Vec::new();
    for backup in data.backups.drain(..) {
        if backup.created_at < cutoff {
            let _ = fs::remove_file(dir.join(format!("{}.json", backup.id)));
        } else {
            kept.push(backup);
        }
    }
    data.backups = kept;
}

pub async fn create_backup(
    guild_id: GuildId,
    label: &str,
    author: &str,
    auto: bool,
) -> Result<Backup, String> {
    let Some(ctx) = crate::runtime::context() else {
        return Err("Bot nie jest polaczony z Discordem.".into());
    };
    create_backup_with_ctx(ctx, guild_id, label, author, auto).await
}

pub async fn create_backup_string(
    guild_id: &str,
    label: &str,
    author: &str,
    auto: bool,
) -> Result<Backup, String> {
    let Some(guild_id) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return Err("Nieprawidłowy identyfikator serwera.".into());
    };
    create_backup(guild_id, label, author, auto).await
}

pub async fn create_backup_with_ctx(
    ctx: &Context,
    guild_id: GuildId,
    label: &str,
    author: &str,
    auto: bool,
) -> Result<Backup, String> {
    let Some(guild) = ctx.cache.guild(guild_id).as_deref().cloned() else {
        return Err("Brak serwera.".into());
    };
    let timestamp = Utc::now().with_timezone(&Warsaw).format("%Y%m%d-%H%M%S");
    let uuid = Uuid::new_v4().to_string();
    let id = format!("server-{timestamp}-{}", &uuid[..6.min(uuid.len())]);
    let label = if label.trim().is_empty() {
        if auto {
            "Kopia automatyczna"
        } else {
            "Kopia ręczna"
        }
    } else {
        label.trim()
    };
    let payload = snapshot(&guild);
    let text = serde_json::to_string_pretty(&payload).map_err(|err| err.to_string())?;
    let bytes = text.into_bytes();
    let dir = folder();
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    fs::write(dir.join(format!("{id}.json")), &bytes).map_err(|err| err.to_string())?;
    let mut backup = Backup {
        id,
        guild_id: guild_id.to_string(),
        label: label.to_string(),
        created_at: now_epoch(),
        author: if author.is_empty() {
            "system".into()
        } else {
            author.to_string()
        },
        schema_version: 2,
        bytes: bytes.len() as i64,
        sha256: sha256_hex(&bytes),
        status: "completed".into(),
        items: Vec::new(),
        is_auto: auto,
    };
    if let Some(object) = payload.as_object() {
        let mut all_items: Vec<String> = Vec::new();
        for key in [
            "roles",
            "channels",
            "guildName",
            "guildId",
            "memberCount",
            "createdAt",
        ] {
            if object.contains_key(key) {
                all_items.push(key.to_string());
            }
        }
        for file in DATA_FILES {
            let key = format!("data:{file}");
            if object.contains_key(&key) {
                all_items.push(key);
            }
        }
        backup.items = all_items;
    }
    reload_store();
    state().server_backups.write(|data| {
        data.backups.push(backup.clone());
        prune_locked(data);
    });
    state().server_backups.save();
    Ok(backup)
}

pub fn detail(id: &str) -> Result<Option<Value>, String> {
    let Some(backup) = find(id) else {
        return Ok(None);
    };
    let path = folder().join(format!("{id}.json"));
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path).map_err(|err| err.to_string())?;
    if !backup.sha256.trim().is_empty() && backup.sha256 != sha256_hex(&bytes) {
        return Err("Suma kontrolna kopii nie zgadza się - plik jest uszkodzony.".into());
    }
    serde_json::from_slice::<Value>(&bytes)
        .map(Some)
        .map_err(|err| err.to_string())
}

pub fn backup_detail(id: &str) -> Result<Option<Value>, String> {
    detail(id)
}

pub fn delete(id: &str) -> bool {
    reload_store();
    let removed = state().server_backups.write(|data| {
        let before = data.backups.len();
        data.backups.retain(|backup| backup.id.as_str() != id);
        data.backups.len() != before
    });
    if removed {
        let _ = fs::remove_file(folder().join(format!("{id}.json")));
        state().server_backups.save();
    }
    removed
}

pub async fn plan_restore(id: &str, guild_id: GuildId) -> Result<Vec<Operation>, String> {
    let payload = match detail(id) {
        Ok(Some(payload)) => payload,
        Ok(None) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let Some(ctx) = crate::runtime::context() else {
        return Err("Bot nie jest polaczony z Discordem.".into());
    };
    let Some(guild) = ctx.cache.guild(guild_id).as_deref().cloned() else {
        return Err("Brak serwera.".into());
    };
    let mut operations = Vec::new();
    for role in list_of_objects(payload.get("roles")) {
        let name = field_string(&role, "name", "null");
        if name == "@everyone" {
            continue;
        }
        let existing = guild
            .roles
            .iter()
            .any(|item| item.name.as_str() == name.as_str());
        operations.push(Operation {
            kind: if existing { "update" } else { "create" }.into(),
            resource: "role".into(),
            name,
            detail: if existing {
                "Rola istnieje; zaktualizuj uprawnienia i wygląd.".into()
            } else {
                "Rola zostanie utworzona.".into()
            },
        });
    }
    for channel in list_of_objects(payload.get("channels")) {
        let name = field_string(&channel, "name", "null");
        let kind = field_string(&channel, "type", "null");
        let existing = guild.channels().any(|item| match item {
            GuildChannelRef::Viewable(viewable) => {
                viewable.base.name.as_str() == name.as_str()
                    && channel_type_name(viewable.base.kind) == kind
            }
            GuildChannelRef::Obfuscated(_) => false,
        });
        operations.push(Operation {
            kind: if existing { "update" } else { "create" }.into(),
            resource: "channel".into(),
            name,
            detail: if existing {
                "Kanał istnieje; zaktualizuj ustawienia i uprawnienia.".into()
            } else {
                "Kanał zostanie utworzony.".into()
            },
        });
    }
    for file in DATA_FILES {
        if payload.get(format!("data:{file}")).is_some() {
            operations.push(Operation {
                kind: "restore".into(),
                resource: "data".into(),
                name: file.to_string(),
                detail: "Plik zostanie przywrócony z kopii.".into(),
            });
        }
    }
    Ok(operations)
}

pub async fn plan_restore_string(id: &str, guild_id: &str) -> Result<Vec<Operation>, String> {
    let Some(guild_id) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return Err("Nieprawidłowy identyfikator serwera.".into());
    };
    plan_restore(id, guild_id).await
}

fn jobs_store() -> &'static Mutex<HashMap<String, RestoreJob>> {
    static JOBS: OnceLock<Mutex<HashMap<String, RestoreJob>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn track(job: RestoreJob) {
    let mut jobs = jobs_store().lock().unwrap_or_else(|e| e.into_inner());
    jobs.insert(job.id.clone(), job);
    if jobs.len() > MAX_JOBS
        && let Some(oldest_id) = jobs
            .values()
            .filter(|job| job.status != "running")
            .min_by_key(|job| job.started_at)
            .map(|job| job.id.clone())
    {
        jobs.remove(&oldest_id);
    }
}

pub fn job(id: &str) -> Option<RestoreJob> {
    jobs_store()
        .lock()
        .ok()
        .and_then(|jobs| jobs.get(id).cloned())
}

pub fn jobs(guild_id: Option<&str>) -> Vec<RestoreJob> {
    let mut list: Vec<RestoreJob> = jobs_store()
        .lock()
        .map(|jobs| {
            jobs.values()
                .filter(|job| guild_id.is_none_or(|guild| job.guild_id.as_str() == guild))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    list.sort_by_key(|a| std::cmp::Reverse(a.started_at));
    list
}

fn fail(job: &mut RestoreJob, errors: &mut Vec<String>, message: String) {
    errors.push(message.clone());
    job.errors.push(message);
}

async fn apply_channel_settings(
    ctx: &Context,
    channel_id: ChannelId,
    kind: &str,
    data: &Value,
) -> Result<(), String> {
    let mut edit = EditChannel::new();
    let mut touched = false;
    if matches!(kind, "TEXT" | "NEWS" | "FORUM") {
        if let Some(topic) = data.get("topic").and_then(Value::as_str) {
            edit = edit.topic(topic.to_string());
        }
        edit = edit.nsfw(field_bool(data, "nsfw"));
        let slowmode = field_i64(data, "slowmode", 0).clamp(0, 21600) as u16;
        if let Some(value) = NonMaxU16::new(slowmode) {
            edit = edit.rate_limit_per_user(value);
        }
        touched = true;
    } else if kind == "VOICE" {
        let bitrate = field_i64(data, "bitrate", 64000).clamp(8000, 384000) as u32;
        edit = edit.bitrate(bitrate);
        let limit = field_i64(data, "userLimit", 0).clamp(0, 99) as u16;
        if let Some(value) = NonMaxU16::new(limit) {
            edit = edit.user_limit(value);
        }
        touched = true;
    }
    if !touched {
        return Ok(());
    }
    channel_id
        .edit(&ctx.http, edit)
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

async fn restore_internal(
    ctx: &Context,
    id: &str,
    guild_id: GuildId,
    restore_data: bool,
    confirm: bool,
    job: &mut RestoreJob,
    author: &str,
) -> RestoreResult {
    if !confirm {
        job.status = "failed".into();
        job.errors.push("Brak potwierdzenia operacji.".into());
        job.finished_at = now_epoch();
        return RestoreResult {
            ok: false,
            completed: Vec::new(),
            errors: vec!["Brak potwierdzenia operacji.".into()],
        };
    }
    let payload = match detail(id) {
        Ok(Some(payload)) => payload,
        Ok(None) => {
            job.status = "failed".into();
            job.errors.push("Nie znaleziono kopii.".into());
            job.finished_at = now_epoch();
            return RestoreResult {
                ok: false,
                completed: Vec::new(),
                errors: vec!["Nie znaleziono kopii.".into()],
            };
        }
        Err(error) => {
            job.status = "failed".into();
            job.errors.push(error.clone());
            job.finished_at = now_epoch();
            return RestoreResult {
                ok: false,
                completed: Vec::new(),
                errors: vec![error],
            };
        }
    };
    let Some(guild) = ctx.cache.guild(guild_id).as_deref().cloned() else {
        job.status = "failed".into();
        job.errors.push("Brak serwera.".into());
        job.finished_at = now_epoch();
        return RestoreResult {
            ok: false,
            completed: Vec::new(),
            errors: vec!["Brak serwera.".into()],
        };
    };
    let mut completed = Vec::new();
    let mut errors = Vec::new();
    let mut role_map: HashMap<String, RoleId> = HashMap::new();
    let mut channel_map: HashMap<String, ChannelId> = HashMap::new();
    let mut created_channels: Vec<(Value, ChannelId)> = Vec::new();
    let roles = list_of_objects(payload.get("roles"));
    let channels = list_of_objects(payload.get("channels"));
    job.total = roles.len() as i32
        + channels.len() as i32
        + if restore_data {
            DATA_FILES.len() as i32
        } else {
            0
        };
    track(job.clone());

    let mut known_roles: HashMap<String, (RoleId, bool, bool)> = guild
        .roles
        .iter()
        .map(|role| {
            (
                role.name.to_string(),
                (
                    role.id,
                    role.managed(),
                    role.id.get() == guild_id.get(),
                ),
            )
        })
        .collect();
    let mut roles_sorted = roles;
    roles_sorted.sort_by_key(|role| field_i64(role, "position", 0));
    for role in &roles_sorted {
        let name = field_string(role, "name", "null");
        let old_id = field_string(role, "id", "null");
        if name == "@everyone" {
            role_map.insert(old_id, guild_id.everyone_role());
            continue;
        }
        if let Some((existing, managed, public)) = known_roles.get(&name).copied() {
            role_map.insert(old_id, existing);
            if !managed && !public {
                let builder = EditRole::new()
                    .colour(Colour::new(field_i64(role, "color", 0).max(0) as u32))
                    .hoist(field_bool(role, "hoist"))
                    .mentionable(field_bool(role, "mentionable"))
                    .permissions(Permissions::from_bits_truncate(field_u64(
                        role,
                        "permissions",
                        0,
                    )));
                match guild_id.edit_role(&ctx.http, existing, builder).await {
                    Ok(_) => completed.push(format!("Zaktualizowano rolę {name}")),
                    Err(error) => fail(
                        job,
                        &mut errors,
                        format!("Rola {name}: {error}"),
                    ),
                }
            }
            job.completed += 1;
            track(job.clone());
            continue;
        }
        let builder = EditRole::new()
            .name(name.clone())
            .colour(Colour::new(field_i64(role, "color", 0).max(0) as u32))
            .hoist(field_bool(role, "hoist"))
            .mentionable(field_bool(role, "mentionable"))
            .permissions(Permissions::from_bits_truncate(field_u64(
                role,
                "permissions",
                0,
            )));
        match guild_id.create_role(&ctx.http, builder).await {
            Ok(created) => {
                role_map.insert(old_id, created.id);
                known_roles.insert(
                    name.clone(),
                    (
                        created.id,
                        created.managed(),
                        created.id.get() == guild_id.get(),
                    ),
                );
                completed.push(format!("Utworzono rolę {name}"));
                job.step(format!("Rola: {name}"));
            }
            Err(error) => fail(job, &mut errors, format!("Rola {name}: {error}")),
        }
        job.completed += 1;
        track(job.clone());
    }

    let mut existing_channels: Vec<serenity::all::GuildChannel> = guild
        .channels()
        .filter_map(|channel| match channel {
            GuildChannelRef::Viewable(viewable) => Some(viewable.clone()),
            GuildChannelRef::Obfuscated(_) => None,
        })
        .collect();
    let mut channels_sorted = channels.clone();
    channels_sorted.sort_by_key(|channel| {
        if field_string(channel, "type", "") == "CATEGORY" {
            0
        } else {
            1
        }
    });
    for channel in &channels_sorted {
        let name = field_string(channel, "name", "null");
        let kind_name = field_string(channel, "type", "null");
        let old_id = field_string(channel, "id", "null");
        let parent_old = field_string(channel, "parentId", "");
        let mapped_parent = channel_map.get(&parent_old).copied();
        let existing = existing_channels.iter().find(|item| {
            item.base.name.as_str() == name.as_str()
                && channel_type_name(item.base.kind) == kind_name
                && mapped_parent.is_none_or(|parent| item.parent_id == Some(parent))
        });
        if let Some(existing) = existing {
            let existing_id = existing.id;
            channel_map.insert(old_id, existing_id);
            created_channels.push((channel.clone(), existing_id));
            match apply_channel_settings(ctx, existing_id, &kind_name, channel).await {
                Ok(()) => job.step(format!("Zaktualizowano kanał: {name}")),
                Err(error) => errors.push(format!("Kanał {name}: {error}")),
            }
            job.completed += 1;
            track(job.clone());
            continue;
        }
        let kind = match kind_name.as_str() {
            "CATEGORY" => ChannelType::Category,
            "VOICE" => ChannelType::Voice,
            "FORUM" => ChannelType::Forum,
            "STAGE" => ChannelType::Stage,
            "NEWS" => ChannelType::News,
            _ => ChannelType::Text,
        };
        let mut builder = CreateChannel::new(name.clone()).kind(kind);
        if kind != ChannelType::Category
            && let Some(parent) = mapped_parent
        {
            builder = builder.category(parent);
        }
        match guild_id.create_channel(&ctx.http, builder).await {
            Ok(created) => {
                channel_map.insert(old_id, created.id);
                created_channels.push((channel.clone(), created.id));
                match apply_channel_settings(ctx, created.id, &kind_name, channel).await {
                    Ok(()) => {}
                    Err(error) => errors.push(format!("Kanał {name}: {error}")),
                }
                completed.push(format!("Utworzono kanał {name}"));
                job.step(format!("Kanał: {name}"));
                existing_channels.push(created);
            }
            Err(error) => {
                fail(job, &mut errors, format!("Kanał {name}: {error}"));
            }
        }
        job.completed += 1;
        track(job.clone());
    }

    for (channel, channel_id) in &created_channels {
        let name = field_string(channel, "name", "null");
        for overwrite in list_of_objects(channel.get("overwrites")) {
            let allowed = Permissions::from_bits_truncate(field_u64(&overwrite, "allowed", 0));
            let denied = Permissions::from_bits_truncate(field_u64(&overwrite, "denied", 0));
            let target_id = field_string(&overwrite, "id", "");
            let kind = if field_string(&overwrite, "type", "role") == "member" {
                let Some(user_id) = crate::utils::helpers::parse_user_id(&target_id) else {
                    continue;
                };
                let cached_exists = ctx
                    .cache
                    .guild(guild_id)
                    .is_some_and(|guild| guild.members.contains_key(&user_id));
                let exists =
                    cached_exists || ctx.http.get_member(guild_id, user_id).await.is_ok();
                if !exists {
                    continue;
                }
                PermissionOverwriteType::Member(UserId::new(user_id.get()))
            } else {
                let Some(role_id) = role_map.get(&target_id).copied() else {
                    continue;
                };
                PermissionOverwriteType::Role(role_id)
            };
            let target = PermissionOverwrite {
                allow: allowed,
                deny: denied,
                kind,
            };
            if let Err(error) = channel_id
                .create_permission(&ctx.http, target, None)
                .await
            {
                errors.push(format!("Uprawnienia {name}: {error}"));
            }
        }
    }

    if restore_data {
        for file in DATA_FILES {
            let Some(value) = payload.get(format!("data:{file}")) else {
                continue;
            };
            let path = data_dir().join(file);
            let text = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let result: Result<(), std::io::Error> = (|| {
                if path.is_file() {
                    let backup_path = path.with_file_name(format!(
                        "{file}.before-restore-{}",
                        now_epoch()
                    ));
                    fs::copy(&path, backup_path)?;
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, text)
            })();
            match result {
                Ok(()) => {
                    completed.push(format!("Przywrócono dane {file}"));
                    job.step(format!("Dane: {file}"));
                }
                Err(error) => fail(job, &mut errors, format!("Dane {file}: {error}")),
            }
            job.completed += 1;
            track(job.clone());
        }
    }
    job.status = if errors.is_empty() {
        "completed".into()
    } else {
        "partial".into()
    };
    job.failed = errors.len() as i32;
    job.finished_at = now_epoch();
    track(job.clone());
    tracing::info!(
        "[ServerBackup] Restore {id} ({}): {} operacji, {} błędów.",
        job.id,
        completed.len(),
        errors.len()
    );
    let _ = author;
    RestoreResult {
        ok: errors.is_empty(),
        completed,
        errors,
    }
}

pub async fn restore(
    id: &str,
    guild_id: &str,
    restore_data: bool,
    confirm: bool,
    author: &str,
) -> RestoreResult {
    let Some(ctx) = crate::runtime::context() else {
        return RestoreResult {
            ok: false,
            completed: Vec::new(),
            errors: vec!["Bot nie jest polaczony z Discordem.".into()],
        };
    };
    let Some(guild_id) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return RestoreResult {
            ok: false,
            completed: Vec::new(),
            errors: vec!["Nieprawidłowy identyfikator serwera.".into()],
        };
    };
    let mut job = RestoreJob {
        id: format!("restore-{}", &Uuid::new_v4().to_string()[..12]),
        backup_id: id.to_string(),
        guild_id: guild_id.to_string(),
        status: "running".into(),
        restore_data,
        author: if author.is_empty() {
            "dashboard".into()
        } else {
            author.to_string()
        },
        started_at: now_epoch(),
        ..Default::default()
    };
    job.backup_id = id.to_string();
    job.guild_id = guild_id.to_string();
    job.restore_data = restore_data;
    job.started_at = now_epoch();
    track(job.clone());
    restore_internal(ctx, id, guild_id, restore_data, confirm, &mut job, author).await
}

pub async fn restore_async(
    id: &str,
    guild_id: &str,
    restore_data: bool,
    author: &str,
) -> RestoreJob {
    let mut job = RestoreJob {
        id: format!("restore-{}", &Uuid::new_v4().to_string()[..12]),
        backup_id: id.to_string(),
        guild_id: guild_id.to_string(),
        status: "running".into(),
        restore_data,
        author: if author.is_empty() {
            "dashboard".into()
        } else {
            author.to_string()
        },
        started_at: now_epoch(),
        ..Default::default()
    };
    job.backup_id = id.to_string();
    job.guild_id = guild_id.to_string();
    job.restore_data = restore_data;
    job.started_at = now_epoch();
    track(job.clone());
    let mut spawned_job = job.clone();
    let id_owned = id.to_string();
    let author_owned = job.author.clone();
    tokio::spawn(async move {
        let Some(ctx) = crate::runtime::context().cloned() else {
            spawned_job.status = "failed".into();
            spawned_job
                .errors
                .push("Bot nie jest polaczony z Discordem.".into());
            spawned_job.finished_at = now_epoch();
            track(spawned_job);
            return;
        };
        let Some(guild_id_num) = crate::utils::helpers::parse_guild_id(&spawned_job.guild_id)
        else {
            spawned_job.status = "failed".into();
            spawned_job
                .errors
                .push("Nieprawidłowy identyfikator serwera.".into());
            spawned_job.finished_at = now_epoch();
            track(spawned_job);
            return;
        };
        if let Err(error) = detail(&id_owned) {
            spawned_job.status = "failed".into();
            spawned_job.errors.push(error);
            spawned_job.finished_at = now_epoch();
            track(spawned_job);
            return;
        }
        restore_internal(
            &ctx,
            &id_owned,
            guild_id_num,
            spawned_job.restore_data,
            true,
            &mut spawned_job,
            &author_owned,
        )
        .await;
    });
    job
}

pub async fn auto_tick() {
    let settings = settings();
    if !settings.enabled {
        return;
    }
    let last = list().into_iter().next();
    let now = Utc::now().with_timezone(&Warsaw);
    if let Some(last) = last {
        let Some(last_at) = chrono::DateTime::from_timestamp(last.created_at, 0)
            .map(|utc| utc.with_timezone(&Warsaw))
        else {
            return;
        };
        let due = match settings.frequency.as_str() {
            "WEEKLY" => last_at + Duration::weeks(1),
            "MONTHLY" => last_at
                .checked_add_months(Months::new(1))
                .unwrap_or(last_at + Duration::days(30)),
            "CUSTOM" => last_at + Duration::hours(24),
            _ => last_at + Duration::days(1),
        };
        if now < due {
            return;
        }
    }
    let Some(target) = now
        .date_naive()
        .and_hms_opt(settings.hour.clamp(0, 23) as u32, settings.minute.clamp(0, 59) as u32, 0)
        .and_then(|naive| naive.and_local_timezone(Warsaw).single())
    else {
        return;
    };
    if now < target {
        return;
    }
    let Some(ctx) = crate::runtime::context() else {
        return;
    };
    for guild_id in ctx.cache.guilds() {
        if let Err(error) = create_backup_with_ctx(
            ctx,
            guild_id,
            "Kopia automatyczna",
            "scheduler",
            true,
        )
        .await
        {
            tracing::error!("[ServerBackup] Automatyczna kopia: {error}");
        }
    }
}
