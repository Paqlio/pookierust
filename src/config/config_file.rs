use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use serde_json::{Map, Value, json};

pub const CONFIG_FILE_NAME: &str = "config.toml";
const DEFAULT_TEMPLATE: &str = include_str!("../../resources/config.toml");

pub struct ConfigFile {
    path: PathBuf,
    root: RwLock<Value>,
    save_lock: Mutex<()>,
}

impl ConfigFile {
    pub fn new(path: PathBuf) -> Self {
        let file = Self {
            path,
            root: RwLock::new(Value::Object(Map::new())),
            save_lock: Mutex::new(()),
        };
        if !file.path.exists() && !file.migrate_legacy() {
            let defaults = default_root();
            if let Ok(mut root) = file.root.write() {
                *root = defaults;
            }
            file.save();
        }
        file.load();
        file
    }

    fn migrate_legacy(&self) -> bool {
        let Some(parent) = self.path.parent() else {
            return false;
        };
        let json_path = parent.join("config.json");
        let yaml_path = parent.join("config.yml");
        let (legacy_path, parsed) = if json_path.exists() {
            let parsed = fs::read_to_string(&json_path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .filter(Value::is_object);
            match parsed {
                Some(value) => (json_path.clone(), Some(value)),
                None => {
                    tracing::error!(
                        "[Config] Nie udalo sie odczytac starego {} - uzywam wartosci domyslnych.",
                        json_path.display()
                    );
                    (json_path.clone(), None)
                }
            }
        } else if yaml_path.exists() {
            let parsed = fs::read_to_string(&yaml_path)
                .ok()
                .map(|text| super::legacy_yaml::parse(&text))
                .filter(Value::is_object);
            (yaml_path.clone(), parsed)
        } else {
            return false;
        };

        let mut merged = default_root();
        if let Some(value) = parsed {
            merge_into(&mut merged, &value);
        }
        if let Ok(mut root) = self.root.write() {
            *root = merged;
        }
        self.save();

        let archive_name = format!(
            "{}.migrated",
            legacy_path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("config")
        );
        let archived = parent.join(archive_name);
        if fs::rename(&legacy_path, &archived).is_ok() {
            tracing::info!(
                "[Config] Zmigrowano {} -> {} (kopia: {})",
                legacy_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("config"),
                self.path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(CONFIG_FILE_NAME),
                archived
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("config.migrated")
            );
        }
        true
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) {
        let mut value = fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| parse_toml(&text))
            .unwrap_or_else(|| {
                if self.path.exists() {
                    tracing::error!(
                        "[Config] Nie udalo sie wczytac {} - sprawdz skladnie TOML.",
                        self.path.display()
                    );
                }
                default_root()
            });
        // Uzupelnij brakujace klucze z szablonu domyslnego, zachowujac wartosci uzytkownika.
        let mut merged = default_root();
        if value.is_object() {
            merge_into(&mut merged, &value);
        }
        value = merged;
        if let Ok(mut root) = self.root.write() {
            *root = value;
        }
    }

    pub fn save(&self) -> bool {
        let _guard = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        let value = self.snapshot();
        let text = render_config(&value);
        match crate::storage::json::atomic_write(&self.path, text.as_bytes()) {
            Ok(()) => true,
            Err(err) => {
                crate::metrics::metrics()
                    .disk_errors
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::error!(
                    "[Config] Nie udalo sie zapisac {}: {err}",
                    self.path.display()
                );
                false
            }
        }
    }

    pub fn snapshot(&self) -> Value {
        self.root
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| Value::Object(Map::new()))
    }

    fn get_value(&self, path: &str) -> Option<Value> {
        let guard = self.root.read().ok()?;
        let mut current = &*guard;
        for part in path.split('.') {
            current = current.as_object()?.get(part)?;
        }
        Some(current.clone())
    }

    pub fn get_string(&self, path: &str, fallback: &str) -> String {
        match self.get_value(path) {
            Some(Value::String(value)) => value,
            Some(Value::Null) | None => fallback.to_string(),
            Some(value) => value.to_string(),
        }
    }

    pub fn get_bool(&self, path: &str, fallback: bool) -> bool {
        match self.get_value(path) {
            Some(Value::Bool(value)) => value,
            Some(Value::String(value)) if value.eq_ignore_ascii_case("true") => true,
            Some(Value::String(value)) if value.eq_ignore_ascii_case("false") => false,
            _ => fallback,
        }
    }

    pub fn get_i64(&self, path: &str, fallback: i64) -> i64 {
        match self.get_value(path) {
            Some(Value::Number(number)) => number
                .as_i64()
                .or_else(|| number.as_f64().map(|v| v as i64))
                .unwrap_or(fallback),
            Some(Value::String(text)) => text.trim().parse().unwrap_or(fallback),
            _ => fallback,
        }
    }

    pub fn get_i32(&self, path: &str, fallback: i32) -> i32 {
        self.get_i64(path, fallback as i64) as i32
    }

    pub fn get_string_list(&self, path: &str) -> Vec<String> {
        match self.get_value(path) {
            Some(Value::Array(items)) => items
                .into_iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text),
                    Value::Null => None,
                    other => Some(other.to_string()),
                })
                .collect(),
            Some(Value::String(text)) => vec![text],
            _ => Vec::new(),
        }
    }

    pub fn set(&self, path: &str, value: Value) {
        let mut guard = match self.root.write() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        let parts: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            return;
        }
        if !guard.is_object() {
            *guard = Value::Object(Map::new());
        }
        set_nested(&mut guard, &parts, value);
    }

    pub fn set_string(&self, path: &str, value: &str) {
        self.set(path, Value::String(value.to_string()));
    }

    pub fn set_bool(&self, path: &str, value: bool) {
        self.set(path, Value::Bool(value));
    }

    pub fn set_i64(&self, path: &str, value: i64) {
        self.set(path, json!(value));
    }

    pub fn contains(&self, path: &str) -> bool {
        self.get_value(path).is_some_and(|value| !value.is_null())
    }
}

fn default_root() -> Value {
    parse_toml(DEFAULT_TEMPLATE).unwrap_or_else(|| Value::Object(Map::new()))
}

fn parse_toml(text: &str) -> Option<Value> {
    let parsed: toml::Value = toml::from_str(text).ok()?;
    serde_json::to_value(parsed).ok().filter(Value::is_object)
}

fn merge_into(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(overlay_map)) => {
            for (key, value) in overlay_map {
                if let Some(existing) = base_map.get_mut(key) {
                    if existing.is_object() && value.is_object() {
                        merge_into(existing, value);
                    } else if !value.is_null() {
                        *existing = value.clone();
                    }
                } else {
                    base_map.insert(key.clone(), value.clone());
                }
            }
        }
        (base, overlay) => *base = overlay.clone(),
    }
}

fn set_nested(current: &mut Value, parts: &[&str], value: Value) {
    let Some(map) = current.as_object_mut() else {
        *current = Value::Object(Map::new());
        return set_nested(current, parts, value);
    };
    let Some((first, rest)) = parts.split_first() else {
        return;
    };
    if rest.is_empty() {
        if value.is_null() {
            map.remove(*first);
        } else {
            map.insert((*first).to_string(), value);
        }
        return;
    }
    let child = map
        .entry((*first).to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !child.is_object() {
        *child = Value::Object(Map::new());
    }
    set_nested(child, rest, value);
}

type KeyDef = (&'static str, &'static str);

fn table_at<'a>(root: &'a Value, path: &[&str]) -> Option<&'a Map<String, Value>> {
    let mut current = root.as_object()?;
    for part in path {
        current = current.get(*part)?.as_object()?;
    }
    Some(current)
}

fn push_comments(out: &mut String, comments: &str) {
    for line in comments.lines() {
        if line.trim().is_empty() {
            out.push_str("#\n");
        } else {
            out.push_str("# ");
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
}

fn format_scalar(value: &Value) -> String {
    match value {
        Value::String(text) => serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string()),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => "\"\"".to_string(),
        other => format_value(other, ""),
    }
}

fn format_value(value: &Value, indent: &str) -> String {
    match value {
        Value::String(text) => serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string()),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => "\"\"".to_string(),
        Value::Array(items) => {
            if items.is_empty() {
                return "[]".to_string();
            }
            let all_scalar = items
                .iter()
                .all(|item| matches!(item, Value::String(_) | Value::Bool(_) | Value::Number(_)));
            if all_scalar {
                let parts: Vec<String> = items.iter().map(format_scalar).collect();
                let inline = format!("[{}]", parts.join(", "));
                if inline.chars().count() <= 72 && !inline.contains('\n') {
                    return inline;
                }
                let mut out = String::from("[\n");
                for part in parts {
                    out.push_str(indent);
                    out.push_str("  ");
                    out.push_str(&part);
                    out.push_str(",\n");
                }
                out.push_str(indent);
                out.push(']');
                return out;
            }
            let mut out = String::from("[\n");
            for item in items {
                out.push_str(indent);
                out.push_str("  ");
                out.push_str(&format_value(item, &format!("{indent}  ")));
                out.push_str(",\n");
            }
            out.push_str(indent);
            out.push(']');
            out
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{key} = {}", format_value(item, indent)))
                .collect();
            format!("{{ {} }}", parts.join(", "))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_section(
    out: &mut String,
    root: &Value,
    path: &[&str],
    title: &str,
    keys: &[KeyDef],
    children: &[&str],
) {
    let Some(table) = table_at(root, path) else {
        return;
    };
    out.push('\n');
    if !title.is_empty() {
        push_comments(out, title);
    }
    out.push('[');
    out.push_str(&path.join("."));
    out.push_str("]\n");
    for (key, comment) in keys {
        let Some(value) = table.get(*key) else {
            continue;
        };
        if *key == "token" && value.as_str().is_some_and(|text| text.trim().is_empty()) {
            continue;
        }
        if !comment.is_empty() {
            push_comments(out, comment);
        }
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(&format_value(value, ""));
        out.push('\n');
    }
    for (key, value) in table {
        if keys.iter().any(|(known, _)| known == key) || children.contains(&key.as_str()) {
            continue;
        }
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(&format_value(value, ""));
        out.push('\n');
    }
}

fn emit_generic_table(out: &mut String, path: &[&str], table: &Map<String, Value>) {
    let has_scalar = table.iter().any(|(_, value)| !value.is_object());
    if has_scalar {
        out.push_str(&format!("\n[{}]\n", path.join(".")));
        for (key, value) in table {
            if value.is_object() {
                continue;
            }
            out.push_str(key);
            out.push_str(" = ");
            out.push_str(&format_value(value, ""));
            out.push('\n');
        }
    }
    for (key, value) in table {
        if let Some(child) = value.as_object() {
            let mut child_path: Vec<&str> = path.to_vec();
            child_path.push(key.as_str());
            emit_generic_table(out, &child_path, child);
        }
    }
}

fn render_config(root: &Value) -> String {
    let mut out = String::new();
    out.push_str(
        "# ============================================================================\n\
         #  Pookie-chan (Rust) - konfiguracja bota\n\
         # ============================================================================\n\
         #  Ten plik jest wczytywany przy starcie bota.\n\
         #  Wszystkie identyfikatory Discord to snowflake (15-19 cyfr).\n\
         #  Puste pole \"\" oznacza \"nie ustawiono / wyłączone\".\n\
         #  Token bota ustaw w zmiennej środowiskowej DISCORD_TOKEN (zalecane)\n\
         #  albo w bot.token (nie commituj sekretów!).\n\
         # ============================================================================\n",
    );
    const KNOWN_TOP: &[&str] = &[
        "bot",
        "discord",
        "branding",
        "wrapped",
        "web",
        "message-logs",
        "deployment",
        "logging",
    ];
    if let Some(map) = root.as_object() {
        for (key, value) in map {
            if !KNOWN_TOP.contains(&key.as_str()) && !value.is_object() {
                out.push_str(key);
                out.push_str(" = ");
                out.push_str(&format_value(value, ""));
                out.push('\n');
            }
        }
    }

    emit_section(
        &mut out,
        root,
        &["bot"],
        "BOT - tożsamość i status",
        &[
            (
                "status",
                "Tekst statusu wyświetlany pod nazwą bota (\"Ogląda ...\").",
            ),
            (
                "token",
                "Opcjonalny fallback tokenu (zalecane: zmienna DISCORD_TOKEN).",
            ),
            (
                "log-channel",
                "Kanał logów bota (tickety, moderacja, zdarzenia administracyjne).",
            ),
            (
                "verify-role",
                "Rola nadawana po kliknięciu \"Akceptuję regulamin\".",
            ),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["discord"],
        "DISCORD - kanały, role i moduły",
        &[(
            "auto-role",
            "Rola nadawana automatycznie przy dołączeniu na serwer.",
        )],
        &[
            "channels",
            "welcome",
            "tickets",
            "questions",
            "leveling",
            "voice",
            "moderation",
            "invites",
            "anime",
        ],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "channels"],
        "Kanały główne",
        &[
            (
                "ticket",
                "Kanał, na którym publikowany jest panel centrum pomocy (/panel).",
            ),
            ("ban", "Kanał logów banów (opcjonalny)."),
            ("report", "Kanał raportów (opcjonalny)."),
            ("welcome", "Kanał powitań z kartą powitalną PNG."),
            ("rules", "Kanał, na którym publikowany jest regulamin."),
            ("welcome-chat", "Tekstowy kanal powitan (opcjonalny)."),
            ("roles", "Kanal wyboru rol (przycisk w karcie powitalnej)."),
            (
                "intro",
                "Kanal przedstawiania sie (przycisk w karcie powitalnej).",
            ),
            (
                "voice-counter",
                "Kanał głosowy pokazujący liczbę osób na serwerze (opcjonalny).",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "welcome"],
        "Powitania i karta powitalna",
        &[
            (
                "chat-message",
                "Tresc powitania na czacie. Placeholdery: {user.mention}, {user.name}, {guild.name}, {member.count}.",
            ),
            (
                "card-intro",
                "Tresc sekcji intro karty powitalnej (Components V2).",
            ),
            ("card-start", "Tresc sekcji 'Zacznij od' karty powitalnej."),
            (
                "counter-format",
                "Format nazwy licznika czlonkow; placeholder {count}.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "tickets"],
        "System zgłoszeń (tickety)",
        &[
            (
                "category",
                "Kategoria, w której tworzone są nowe kanały zgłoszeń.",
            ),
            ("support-role", "Rola obsługi widząca wszystkie zgłoszenia."),
            (
                "close-countdown-seconds",
                "Ile sekund trwa odliczanie przed usunięciem kanału zgłoszenia (1-120).",
            ),
            (
                "max-archive-messages",
                "Maksymalna liczba wiadomości pobieranych do archiwum (100-10000).",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "questions"],
        "Pytanie dnia",
        &[
            ("channel", "Kanał codziennego pytania dnia."),
            (
                "ping-role",
                "Rola pingowana przy publikacji pytania (opcjonalna).",
            ),
            ("hour", "Godzina publikacji (0-23) w strefie Europe/Warsaw."),
            ("minute", "Minuta publikacji (0-59)."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "leveling"],
        "Poziomy i rankingi",
        &[
            (
                "level-up-channel",
                "Kanał komunikatów o awansie na nowy poziom (puste = kanał systemowy).",
            ),
            (
                "voice-min-members",
                "Minimalna liczba osób na kanale głosowym, aby naliczać XP.",
            ),
            ("text-xp", "XP za wiadomość tekstową."),
            ("voice-xp", "XP za minutę spędzoną na kanale głosowym."),
            (
                "text-cooldown-seconds",
                "Cooldown na XP tekstowe w sekundach.",
            ),
            (
                "weekly-role",
                "Rola zwycięzcy tygodniowego rankingu (opcjonalna).",
            ),
            (
                "weekly-channel",
                "Kanał ogłoszeń zwycięzcy tygodnia (opcjonalny).",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "voice"],
        "Kanały tymczasowe (join-to-create)",
        &[(
            "hub-channel",
            "Kanał-hub \"join to create\" dla kanałów tymczasowych.",
        )],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "moderation"],
        "Moderacja",
        &[
            (
                "log-channel",
                "Kanał logów akcji moderacyjnych (opcjonalny).",
            ),
            (
                "warn-limit",
                "Liczba ostrzeżeń, po której użytkownik jest automatycznie wyciszany.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "invites"],
        "Zaproszenia",
        &[
            ("log-channel", "Kanał logów zaproszeń (opcjonalny)."),
            (
                "reward-role",
                "Rola-nagroda za zaproszenie wymaganej liczby osób (opcjonalna).",
            ),
            (
                "reward-threshold",
                "Próg zaproszeń do nadania roli-nagrody.",
            ),
            (
                "xp-per-invite",
                "XP przyznawane za jedno zaakceptowane zaproszenie.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["discord", "anime"],
        "Harmonogram anime",
        &[
            ("channel", "Kanał harmonogramu premier anime."),
            ("hour", "Godzina publikacji harmonogramu (0-23)."),
            ("minute", "Minuta publikacji harmonogramu (0-59)."),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["branding"],
        "BRANDING - kolory i podpisy",
        &[
            ("primary-color", "Główny kolor akcentu (#RRGGBB)."),
            ("success-color", "Kolor sukcesu (#RRGGBB)."),
            ("warning-color", "Kolor ostrzeżenia (#RRGGBB)."),
            ("danger-color", "Kolor błędu (#RRGGBB)."),
            ("muted-color", "Kolor wyciszony (#RRGGBB)."),
            (
                "name",
                "Nazwa wyświetlana w stopkach wiadomości i panelach.",
            ),
            ("footer", "Dodatkowa stopka pod nazwą (np. nazwa serwera)."),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["wrapped"],
        "SILLY WRAPPED - podsumowania aktywności",
        &[
            ("enabled", "Czy system Silly Wrapped jest włączony."),
            (
                "channel-id",
                "Kanał automatycznych publikacji podsumowań (opcjonalny).",
            ),
            ("timezone", "Strefa czasowa harmonogramów i statystyk."),
        ],
        &[
            "weekly",
            "monthly",
            "yearly",
            "tracking",
            "storage",
            "rendering",
            "interactive",
            "privacy",
        ],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "weekly"],
        "Wrapped tygodniowy",
        &[
            ("enabled", "Czy publikować podsumowanie tygodniowe."),
            ("day", "Dzień tygodnia: MONDAY, TUESDAY, ..."),
            ("time", "Godzina publikacji w formacie HH:MM."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "monthly"],
        "Wrapped miesięczny",
        &[
            ("enabled", "Czy publikować podsumowanie miesięczne."),
            ("day", "Dzień miesiąca (1-28)."),
            ("time", "Godzina publikacji w formacie HH:MM."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "yearly"],
        "Wrapped roczny",
        &[
            ("enabled", "Czy publikować podsumowanie roczne."),
            ("time", "Godzina publikacji w formacie HH:MM."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "tracking"],
        "Zakres zbieranych danych",
        &[
            ("messages", "Zliczaj wiadomości."),
            ("voice", "Zliczaj czas na kanałach głosowych."),
            ("reactions", "Zliczaj reakcje."),
            ("attachments", "Zliczaj załączniki."),
            ("joins", "Zliczaj wejścia na serwer."),
            ("leaves", "Zliczaj wyjścia z serwera."),
            ("leveling", "Zapisuj statystyki XP i poziomów."),
            (
                "entertainment",
                "Zapisuj quizy, monety, giveawaye, ankiety itd.",
            ),
            (
                "ignored-channels",
                "Lista ID kanałów wykluczonych z analityki.",
            ),
            ("ignored-roles", "Lista ID ról wykluczonych z analityki."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "storage"],
        "Retencja i zapis danych",
        &[
            (
                "daily-retention-days",
                "Ile dni trzymać szczegółowe dane dzienne.",
            ),
            ("hourly-retention-days", "Ile dni trzymać dane godzinowe."),
            (
                "save-interval-seconds",
                "Co ile sekund zapisywać dane (min. 30).",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "rendering"],
        "Renderowanie kart",
        &[
            (
                "cache-duration-seconds",
                "Czas cache wyrenderowanych kart PNG w sekundach.",
            ),
            (
                "max-concurrent-renders",
                "Maksymalna liczba równoczesnych renderów.",
            ),
            (
                "max-queued-renders",
                "Maksymalna liczba zadań w kolejce renderowania.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "interactive"],
        "Interaktywny panel Wrapped",
        &[
            (
                "max-sessions",
                "Maksymalna liczba aktywnych sesji panelu Wrapped (1-256).",
            ),
            (
                "session-ttl-seconds",
                "Czas ważności sesji panelu Wrapped w sekundach (60-86400).",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["wrapped", "privacy"],
        "Prywatność",
        &[
            (
                "allow-other-user-wrapped",
                "Czy można oglądać Wrapped innych użytkowników.",
            ),
            (
                "allow-opt-out",
                "Czy użytkownicy mogą ukryć swoje podsumowania.",
            ),
            (
                "exclude-private-channels",
                "Czy wykluczyć kanały prywatne z analityki.",
            ),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["web"],
        "PANEL WWW (Axum)",
        &[
            ("enabled", "Czy uruchamiać wbudowany panel WWW."),
            ("host", "Adres nasłuchiwania (127.0.0.1 = tylko lokalnie)."),
            ("port", "Port panelu."),
            (
                "public-url",
                "Publiczny adres panelu (używany do linków i OAuth).",
            ),
        ],
        &["oauth", "auth", "session", "security", "analytics", "audit"],
    );
    emit_section(
        &mut out,
        root,
        &["web", "oauth"],
        "OAuth2 Discord",
        &[
            (
                "client-id",
                "Client ID aplikacji Discord (można nadpisać zmienną DISCORD_CLIENT_ID).",
            ),
            (
                "client-secret",
                "Client Secret (zalecane: zmienna DISCORD_CLIENT_SECRET lub data/oauth-secret.txt).",
            ),
            (
                "redirect-uri",
                "Adres callback OAuth2 dodany w Discord Developer Portal.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["web", "auth"],
        "Logowanie do panelu",
        &[
            (
                "mode",
                "Tryb logowania: \"oauth\" (Discord) lub \"password\".",
            ),
            (
                "password",
                "Hasło awaryjne panelu (opcjonalne, można ustawić WEB_PANEL_PASSWORD).",
            ),
            (
                "discord-user-id",
                "ID użytkownika Discord posiadającego uprawnienia administratora panelu.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["web", "session"],
        "Sesje",
        &[
            (
                "duration-hours",
                "Czas trwania sesji panelu w godzinach (1-720).",
            ),
            (
                "secure-cookies",
                "true przy HTTPS/produkcji; false dla lokalnego HTTP.",
            ),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["web", "security"],
        "Bezpieczeństwo",
        &[
            (
                "allowed-origins",
                "Dozwolone originy CORS (frontend dev + adres panelu).",
            ),
            ("rate-limit-per-minute", "Limit zapytań API na minutę."),
            ("max-upload-size-mb", "Maksymalny rozmiar uploadu w MB."),
            (
                "trust-proxy",
                "Ufaj nagłówkom X-Forwarded-* (tylko za reverse proxy).",
            ),
            ("hsts", "Nagłówek HSTS (włącz na HTTPS)."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["web", "analytics"],
        "Analityka panelu",
        &[(
            "cache-duration-seconds",
            "Cache odpowiedzi analitycznych w sekundach.",
        )],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["web", "audit"],
        "Audyt panelu",
        &[
            ("enabled", "Czy zapisywać dziennik audytu panelu."),
            ("retention-days", "Ile dni trzymać wpisy audytu."),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["message-logs"],
        "LOGI WIADOMOŚCI (SQLite + panele Discord)",
        &[
            ("log-bots", "Czy logować wiadomości botów."),
            ("log-webhooks", "Czy logować wiadomości webhooków."),
            (
                "log-attachments",
                "Czy archiwizować załączniki usuniętych/edytowanych wiadomości.",
            ),
            ("max-file-mb", "Maksymalny rozmiar pojedynczego pliku w MB."),
            (
                "max-archive-mb",
                "Maksymalny rozmiar całego archiwum załączników w MB.",
            ),
            ("retention-days", "Ile dni trzymać wpisy logów."),
            ("attachment-retention-days", "Ile dni trzymać załączniki."),
            (
                "max-versions",
                "Maksymalna liczba wersji edytowanej wiadomości.",
            ),
            ("archive-roles", "Role mogące pobierać archiwa/transkrypty."),
        ],
        &["channels", "excluded"],
    );
    emit_section(
        &mut out,
        root,
        &["message-logs", "channels"],
        "Kanały logów",
        &[
            (
                "delete",
                "Kanał logów usuniętych wiadomości (puste = brak).",
            ),
            ("edit", "Kanał logów edytowanych wiadomości (puste = brak)."),
            ("bulk", "Kanał logów masowych usunięć (puste = brak)."),
        ],
        &[],
    );
    emit_section(
        &mut out,
        root,
        &["message-logs", "excluded"],
        "Wykluczenia z logowania",
        &[
            ("channels", "Kanały wykluczone z logowania."),
            ("categories", "Kategorie wykluczone z logowania."),
            ("roles", "Role wykluczone z logowania."),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["deployment"],
        "DEPLOYMENT / ŚRODOWISKO",
        &[
            ("environment", "Środowisko: \"production\" lub \"staging\"."),
            ("staging-guild-id", "ID serwera testowego (staging)."),
            (
                "allowed-guilds",
                "Lista dozwolonych ID serwerów (pusta = wszystkie).",
            ),
        ],
        &[],
    );

    emit_section(
        &mut out,
        root,
        &["logging"],
        "LOGI (tracing)",
        &[(
            "level",
            "Poziom logowania: trace, debug, info, warn, error (POOKIE_LOG ma priorytet).",
        )],
        &[],
    );

    if let Some(map) = root.as_object() {
        for (key, value) in map {
            if KNOWN_TOP.contains(&key.as_str()) {
                continue;
            }
            if let Some(child) = value.as_object() {
                emit_generic_table(&mut out, &[key.as_str()], child);
            }
        }
    }
    out
}
