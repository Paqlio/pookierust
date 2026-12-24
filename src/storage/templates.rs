//! Centralny rejestr szablonów wiadomości bota (Message Template Studio).
//!
//! Każdy szablon ma domyślną treść, listę dozwolonych placeholderów z opisem
//! i przykładem oraz opcjonalne nadpisanie per serwer. Zmiany są wersjonowane
//! w tabeli `template_versions` (wspólna baza SQLite).

use std::collections::BTreeSet;

use rusqlite::params;
use serde_json::{Map, Value, json};

pub struct PlaceholderDef {
    pub key: &'static str,
    pub description: &'static str,
    pub sample: &'static str,
}

pub struct TemplateDef {
    pub id: &'static str,
    pub name: &'static str,
    pub module: &'static str,
    pub description: &'static str,
    pub max_length: usize,
    pub placeholders: &'static [PlaceholderDef],
    pub default: fn() -> String,
}

const WELCOME_PLACEHOLDERS: &[PlaceholderDef] = &[
    PlaceholderDef {
        key: "user.mention",
        description: "Wzmianka nowego członka (<@id>).",
        sample: "<@123456789012345678>",
    },
    PlaceholderDef {
        key: "user.id",
        description: "Identyfikator nowego członka.",
        sample: "123456789012345678",
    },
    PlaceholderDef {
        key: "user.name",
        description: "Nazwa użytkownika (login Discord).",
        sample: "NowyCzlonek",
    },
    PlaceholderDef {
        key: "user.display_name",
        description: "Wyświetlana nazwa / nick.",
        sample: "Nowy Członek",
    },
    PlaceholderDef {
        key: "guild.name",
        description: "Nazwa serwera.",
        sample: "Silly Kawiarenka",
    },
    PlaceholderDef {
        key: "member.count",
        description: "Liczba członków serwera po dołączeniu.",
        sample: "123",
    },
];

const LEVELING_PLACEHOLDERS: &[PlaceholderDef] = &[
    PlaceholderDef {
        key: "user.mention",
        description: "Wzmianka użytkownika, który awansował.",
        sample: "<@123456789012345678>",
    },
    PlaceholderDef {
        key: "user.name",
        description: "Nazwa użytkownika (login).",
        sample: "NowyCzlonek",
    },
    PlaceholderDef {
        key: "user.display_name",
        description: "Wyświetlana nazwa / nick.",
        sample: "Nowy Członek",
    },
    PlaceholderDef {
        key: "guild.name",
        description: "Nazwa serwera.",
        sample: "Silly Kawiarenka",
    },
    PlaceholderDef {
        key: "level",
        description: "Nowy poziom.",
        sample: "5",
    },
    PlaceholderDef {
        key: "source",
        description: "Źródło XP: czatu tekstowego / kanałów głosowych.",
        sample: "czatu tekstowego",
    },
    PlaceholderDef {
        key: "xp",
        description: "Aktualne XP w bieżącym poziomie.",
        sample: "120",
    },
    PlaceholderDef {
        key: "needed",
        description: "XP potrzebne do następnego poziomu.",
        sample: "1000",
    },
    PlaceholderDef {
        key: "percent",
        description: "Procent postępu w bieżącym poziomie.",
        sample: "12",
    },
    PlaceholderDef {
        key: "rank",
        description: "Pozycja w rankingu serwera.",
        sample: "3",
    },
    PlaceholderDef {
        key: "rank_text",
        description: "Pozycja w rankingu tekstowym (XP czatu).",
        sample: "5",
    },
    PlaceholderDef {
        key: "rank_voice",
        description: "Pozycja w rankingu voice.",
        sample: "2",
    },
];

fn settings_or_default() -> crate::config::Settings {
    crate::state::try_state()
        .map(|state| state.settings())
        .unwrap_or_default()
}

fn default_chat() -> String {
    settings_or_default().welcome_chat_message
}
fn default_card_intro() -> String {
    settings_or_default().welcome_card_intro
}
fn default_card_start() -> String {
    settings_or_default().welcome_card_start
}
fn default_counter() -> String {
    settings_or_default().voice_counter_format
}
fn default_level_up() -> String {
    "## `🎉` Awans!\n`🎊`〡{user.mention} awansował(a) na **poziom {level}** {source}!\n-# Tak trzymaj — kolejny poziom już czeka!".to_string()
}
fn default_question_intro() -> String {
    "## Pytanie na dziś!\n{question}".to_string()
}
fn default_progression_dm() -> String {
    "**{title}**\n{body}".to_string()
}

pub const TEMPLATES: &[TemplateDef] = &[
    TemplateDef {
        id: "welcome.chat",
        name: "Powitanie na czacie",
        module: "member_join",
        description: "Wiadomość tekstowa wysyłana na kanał powitań po dołączeniu członka.",
        max_length: 1900,
        placeholders: WELCOME_PLACEHOLDERS,
        default: default_chat,
    },
    TemplateDef {
        id: "welcome.card_intro",
        name: "Karta powitalna – intro",
        module: "member_join",
        description: "Główna sekcja karty powitalnej (Components V2).",
        max_length: 2000,
        placeholders: WELCOME_PLACEHOLDERS,
        default: default_card_intro,
    },
    TemplateDef {
        id: "welcome.card_start",
        name: "Karta powitalna – „Zacznij od”",
        module: "member_join",
        description: "Sekcja z krokami startowymi na karcie powitalnej.",
        max_length: 2000,
        placeholders: WELCOME_PLACEHOLDERS,
        default: default_card_start,
    },
    TemplateDef {
        id: "welcome.counter_format",
        name: "Licznik członków",
        module: "member_join",
        description: "Nazwa kanału głosowego z liczbą członków serwera.",
        max_length: 100,
        placeholders: &[PlaceholderDef {
            key: "count",
            description: "Liczba członków serwera.",
            sample: "123",
        }],
        default: default_counter,
    },
    TemplateDef {
        id: "leveling.level_up",
        name: "Komunikat awansu",
        module: "leveling",
        description: "Treść sekcji awansu na nowy poziom (karta PNG i pola postępu są generowane osobno).",
        max_length: 1500,
        placeholders: LEVELING_PLACEHOLDERS,
        default: default_level_up,
    },
    TemplateDef {
        id: "daily_question.intro",
        name: "Pytanie dnia – treść",
        module: "daily_question",
        description: "Nagłówek i treść publikowanego pytania dnia. Pole „Dołącz do rozmowy” pozostaje stałe.",
        max_length: 1500,
        placeholders: &[
            PlaceholderDef {
                key: "question",
                description: "Treść wylosowanego pytania.",
                sample: "Jaka jest Twoja ulubiona pora roku?",
            },
            PlaceholderDef {
                key: "category",
                description: "Kategoria pytania (może być pusta).",
                sample: "Rozmowy",
            },
            PlaceholderDef {
                key: "hour",
                description: "Godzina publikacji (HH).",
                sample: "12",
            },
            PlaceholderDef {
                key: "minute",
                description: "Minuta publikacji (MM).",
                sample: "00",
            },
        ],
        default: default_question_intro,
    },
    TemplateDef {
        id: "progression.notification_dm",
        name: "Powiadomienie DM (progresja)",
        module: "progression",
        description: "Wiadomość prywatna z powiadomieniami aukcji, zadań i ekonomii.",
        max_length: 1500,
        placeholders: &[
            PlaceholderDef {
                key: "title",
                description: "Tytuł powiadomienia.",
                sample: "Obserwowana aukcja wkrótce się kończy",
            },
            PlaceholderDef {
                key: "body",
                description: "Treść powiadomienia.",
                sample: "Aukcja **Karta testowa** kończy się za 10 minut.",
            },
        ],
        default: default_progression_dm,
    },
];

pub fn definition(id: &str) -> Option<&'static TemplateDef> {
    TEMPLATES.iter().find(|def| def.id == id)
}

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Jednoprzebiegowe podstawianie `{klucz}` – wartości nie są ponownie przetwarzane.
pub fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after[..end];
        if let Some((_, value)) = vars.iter().find(|(name, _)| *name == key) {
            out.push_str(value);
        } else {
            out.push('{');
            out.push_str(key);
            out.push('}');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

pub fn extract_placeholders(template: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        let key = after[..end].trim();
        if !key.is_empty()
            && key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-')
            && seen.insert(key.to_string())
        {
            found.push(key.to_string());
        }
        rest = &after[end + 1..];
    }
    found
}

fn override_entry(guild_id: &str, id: &str) -> Option<Value> {
    let state = crate::state::try_state()?;
    state.message_templates.read(|root| {
        root.get("guilds")?
            .get(guild_id)?
            .get("templates")?
            .get(id)
            .cloned()
    })
}

pub fn effective_content(guild_id: &str, id: &str) -> Option<String> {
    let def = definition(id)?;
    if let Some(entry) = override_entry(guild_id, id)
        && let Some(text) = entry.get("content").and_then(Value::as_str)
    {
        return Some(text.to_string());
    }
    Some((def.default)())
}

/// Treść szablonu z fallbackiem (np. do wartości z config.toml, gdy brak nadpisania).
pub fn content_or(guild_id: &str, id: &str, fallback: &str) -> String {
    let Some(def) = definition(id) else {
        return fallback.to_string();
    };
    if let Some(entry) = override_entry(guild_id, id)
        && let Some(text) = entry.get("content").and_then(Value::as_str)
    {
        return text.to_string();
    }
    let default = (def.default)();
    if default.is_empty() {
        fallback.to_string()
    } else {
        default
    }
}

fn template_json(def: &TemplateDef, guild_id: &str) -> Value {
    let entry = override_entry(guild_id, def.id);
    let default_content = (def.default)();
    let content = entry
        .as_ref()
        .and_then(|item| item.get("content"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| default_content.clone());
    let placeholders: Vec<Value> = def
        .placeholders
        .iter()
        .map(|placeholder| {
            json!({
                "key": placeholder.key,
                "description": placeholder.description,
                "sample": placeholder.sample,
            })
        })
        .collect();
    json!({
        "id": def.id,
        "name": def.name,
        "module": def.module,
        "description": def.description,
        "content": content,
        "defaultContent": default_content,
        "overridden": entry.is_some(),
        "updatedAt": entry.as_ref().and_then(|item| item.get("updatedAt")).cloned().unwrap_or(Value::Null),
        "updatedBy": entry.as_ref().and_then(|item| item.get("updatedBy")).cloned().unwrap_or(Value::Null),
        "maxLength": def.max_length,
        "charCount": content.chars().count(),
        "placeholders": placeholders,
        "versionCount": version_count(guild_id, def.id),
        "runtimeAvailable": true,
    })
}

pub fn definitions(guild_id: &str) -> Vec<Value> {
    TEMPLATES
        .iter()
        .map(|def| template_json(def, guild_id))
        .collect()
}

pub fn template(guild_id: &str, id: &str) -> Option<Value> {
    definition(id).map(|def| template_json(def, guild_id))
}

fn ensure_versions_table(conn: &rusqlite::Connection) {
    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS template_versions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            guild_id TEXT NOT NULL,
            template_id TEXT NOT NULL,
            version INTEGER NOT NULL,
            actor_id TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            previous_content TEXT NOT NULL DEFAULT '',
            reason TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            UNIQUE(guild_id, template_id, version)
        );
        CREATE INDEX IF NOT EXISTS idx_template_versions_lookup ON template_versions(guild_id, template_id, version DESC);",
    );
}

fn version_count(guild_id: &str, id: &str) -> i64 {
    let Some(conn) = crate::storage::collection::shared_connection() else {
        return 0;
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    ensure_versions_table(&guard);
    guard
        .query_row(
            "SELECT COALESCE(MAX(version),0) FROM template_versions WHERE guild_id=?1 AND template_id=?2",
            params![guild_id, id],
            |row| row.get(0),
        )
        .unwrap_or(0)
}

fn record_version(
    guild_id: &str,
    template_id: &str,
    previous: &str,
    content: &str,
    actor: &str,
    reason: &str,
) -> i64 {
    if previous == content {
        return 0;
    }
    let Some(conn) = crate::storage::collection::shared_connection() else {
        return 0;
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    ensure_versions_table(&guard);
    let version: i64 = guard
        .query_row(
            "SELECT COALESCE(MAX(version),0)+1 FROM template_versions WHERE guild_id=?1 AND template_id=?2",
            params![guild_id, template_id],
            |row| row.get(0),
        )
        .unwrap_or(1);
    let _ = guard.execute(
        "INSERT INTO template_versions(guild_id,template_id,version,actor_id,content,previous_content,reason,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![guild_id, template_id, version, actor, content, previous, reason, now_epoch()],
    );
    version
}

fn validate_content(def: &TemplateDef, content: &str) -> Result<(), String> {
    if content.trim().is_empty() {
        return Err("Treść szablonu nie może być pusta.".into());
    }
    let length = content.chars().count();
    if length > def.max_length {
        return Err(format!(
            "Treść szablonu może mieć maksymalnie {} znaków (jest {length}).",
            def.max_length
        ));
    }
    let unknown: Vec<String> = extract_placeholders(content)
        .into_iter()
        .filter(|key| !def.placeholders.iter().any(|item| item.key == key))
        .collect();
    if !unknown.is_empty() {
        return Err(format!(
            "Nieznane placeholdery: {}. Dozwolone: {}.",
            unknown.join(", "),
            def.placeholders
                .iter()
                .map(|item| format!("{{{}}}", item.key))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(())
}

pub fn set_override(
    guild_id: &str,
    id: &str,
    content: &str,
    actor: &str,
    reason: &str,
) -> Result<Value, String> {
    let Some(def) = definition(id) else {
        return Err(format!("Nieznany szablon: {id}"));
    };
    let content = content.replace("\r\n", "\n").trim_end().to_string();
    validate_content(def, &content)?;
    let before = effective_content(guild_id, id).unwrap_or_default();
    let entry = json!({
        "content": content.clone(),
        "updatedAt": now_epoch(),
        "updatedBy": actor,
    });
    {
        let state = crate::state::state();
        let guild_id = guild_id.to_string();
        let id = id.to_string();
        let entry_clone = entry.clone();
        state.message_templates.write(|root| {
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
                .entry(guild_id)
                .or_insert_with(|| json!({ "templates": {} }));
            if !guild.is_object() {
                *guild = json!({ "templates": {} });
            }
            guild
                .as_object_mut()
                .expect("object")
                .entry("templates".to_string())
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .expect("object")
                .insert(id, entry_clone);
        });
        state.message_templates.save();
    }
    let version = record_version(guild_id, id, &before, &content, actor, reason);
    let mut result = template_json(def, guild_id);
    if let Some(object) = result.as_object_mut() {
        object.insert("version".into(), json!(version));
    }
    Ok(result)
}

pub fn reset_override(
    guild_id: &str,
    id: &str,
    actor: &str,
    reason: &str,
) -> Result<Value, String> {
    let Some(def) = definition(id) else {
        return Err(format!("Nieznany szablon: {id}"));
    };
    let before = effective_content(guild_id, id).unwrap_or_default();
    let default_content = (def.default)();
    let removed = {
        let state = crate::state::state();
        let removed = state.message_templates.write(|root| {
            root.get_mut("guilds")
                .and_then(Value::as_object_mut)
                .and_then(|guilds| guilds.get_mut(guild_id))
                .and_then(Value::as_object_mut)
                .and_then(|guild| guild.get_mut("templates"))
                .and_then(Value::as_object_mut)
                .and_then(|templates| templates.remove(id))
                .is_some()
        });
        if removed {
            state.message_templates.save();
        }
        removed
    };
    let version = if removed {
        record_version(guild_id, id, &before, &default_content, actor, reason)
    } else {
        0
    };
    let mut result = template_json(def, guild_id);
    if let Some(object) = result.as_object_mut() {
        object.insert("version".into(), json!(version));
        object.insert("changed".into(), json!(removed));
    }
    Ok(result)
}

pub fn preview(
    guild_id: &str,
    id: &str,
    content_override: Option<&str>,
    samples: Option<&Value>,
) -> Result<Value, String> {
    let Some(def) = definition(id) else {
        return Err(format!("Nieznany szablon: {id}"));
    };
    let content = content_override
        .map(str::to_string)
        .or_else(|| effective_content(guild_id, id))
        .unwrap_or_else(|| (def.default)());
    let mut vars: Vec<(String, String)> = Vec::new();
    for placeholder in def.placeholders {
        let sample = samples
            .and_then(|value| value.get(placeholder.key))
            .map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .unwrap_or_else(|| placeholder.sample.to_string());
        vars.push((placeholder.key.to_string(), sample));
    }
    let var_refs: Vec<(&str, &str)> = vars
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let rendered = render(&content, &var_refs);
    let unknown: Vec<String> = extract_placeholders(&content)
        .into_iter()
        .filter(|key| !def.placeholders.iter().any(|item| item.key == key))
        .collect();
    let length = content.chars().count();
    let samples_json: Map<String, Value> = vars
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    Ok(json!({
        "templateId": id,
        "rendered": rendered,
        "characters": rendered.chars().count(),
        "sourceCharacters": length,
        "unknownPlaceholders": unknown,
        "tooLong": length > def.max_length,
        "variables": samples_json,
    }))
}

pub fn history(guild_id: &str, id: &str, limit: usize) -> Vec<Value> {
    let Some(conn) = crate::storage::collection::shared_connection() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    ensure_versions_table(&guard);
    let mut items = Vec::new();
    if let Ok(mut stmt) = guard.prepare(
        "SELECT version,actor_id,content,previous_content,reason,created_at FROM template_versions WHERE guild_id=?1 AND template_id=?2 ORDER BY version DESC LIMIT ?3",
    ) && let Ok(rows) = stmt.query_map(params![guild_id, id, limit as i64], |row| {
        Ok(json!({
            "version": row.get::<_, i64>(0)?,
            "actorId": row.get::<_, String>(1)?,
            "content": row.get::<_, String>(2)?,
            "previousContent": row.get::<_, String>(3)?,
            "reason": row.get::<_, String>(4)?,
            "createdAt": row.get::<_, i64>(5)?,
        }))
    }) {
        items.extend(rows.flatten());
    }
    items
}

pub fn restore_version(
    guild_id: &str,
    id: &str,
    version_number: i64,
    actor: &str,
    reason: &str,
) -> Result<Value, String> {
    let Some(def) = definition(id) else {
        return Err(format!("Nieznany szablon: {id}"));
    };
    let Some(conn) = crate::storage::collection::shared_connection() else {
        return Err("Baza wersji szablonów jest niedostępna.".into());
    };
    let content: Option<String> = {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        ensure_versions_table(&guard);
        guard
            .query_row(
                "SELECT content FROM template_versions WHERE guild_id=?1 AND template_id=?2 AND version=?3",
                params![guild_id, id, version_number],
                |row| row.get(0),
            )
            .ok()
    };
    let Some(content) = content else {
        return Err(format!(
            "Nie znaleziono wersji v{version_number} szablonu {id}."
        ));
    };
    if content == (def.default)() {
        reset_override(guild_id, id, actor, reason)
    } else {
        set_override(guild_id, id, &content, actor, reason)
    }
}
