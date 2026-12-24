use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Timelike, Utc};
use chrono_tz::Europe::Warsaw;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const RARITIES: [&str; 5] = ["common", "uncommon", "rare", "epic", "legendary"];

pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn rarity_label(rarity: &str) -> &'static str {
    match rarity {
        "legendary" => "Legendarna",
        "epic" => "Epicka",
        "rare" => "Rzadka",
        "uncommon" => "Niepospolita",
        _ => "Zwykła",
    }
}

pub fn rarity_color(rarity: &str) -> u32 {
    match rarity {
        "legendary" => 0xF59E0B,
        "epic" => 0xA855F7,
        "rare" => 0x3B82F6,
        "uncommon" => 0x22C55E,
        _ => 0x94A3B8,
    }
}

pub fn rarity_stars(rarity: &str) -> u8 {
    match rarity {
        "legendary" => 5,
        "epic" => 4,
        "rare" => 3,
        "uncommon" => 2,
        _ => 1,
    }
}

pub fn rarity_base_value(rarity: &str) -> i64 {
    match rarity {
        "legendary" => 4000,
        "epic" => 1500,
        "rare" => 600,
        "uncommon" => 250,
        _ => 100,
    }
}

pub fn bond_level(xp: i64) -> i64 {
    (1 + xp.max(0) / 5).clamp(1, 10)
}

pub fn bond_title(level: i64) -> &'static str {
    match level {
        10 => "Dusza bliźniacza",
        8..=9 => "Wierny towarzysz",
        6..=7 => "Bliski przyjaciel",
        4..=5 => "Zaufany kompan",
        2..=3 => "Znajomy",
        _ => "Nowy początek",
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CollectionSettings {
    pub rolls_per_hour: i64,
    pub roll_reset_timezone: String,
    pub roll_cooldown_seconds: i64,
    pub card_ttl_seconds: i64,
    pub max_active_rolls: i64,
    pub claim_limit_hours: i64,
    pub claim_mode: String,
    pub claim_priority_seconds: i64,
    pub chance_common: f64,
    pub chance_uncommon: f64,
    pub chance_rare: f64,
    pub chance_epic: f64,
    pub chance_legendary: f64,
    pub pity_epic: i64,
    pub pity_legendary: i64,
    pub wishlist_limit: i64,
    pub trade_enabled: bool,
    pub release_enabled: bool,
    pub release_crystals: i64,
    pub daily_crystals: i64,
    pub notifications_enabled: bool,
    pub allowed_channels: Vec<String>,
    pub excluded_channels: Vec<String>,
    pub excluded_characters: Vec<i64>,
    pub excluded_series: Vec<String>,
    pub common_max_favourites: i64,
    pub uncommon_max_favourites: i64,
    pub rare_max_favourites: i64,
    pub epic_max_favourites: i64,
    pub pool_refresh_hours: i64,
}

impl Default for CollectionSettings {
    fn default() -> Self {
        Self {
            rolls_per_hour: 10,
            roll_reset_timezone: "Europe/Warsaw".into(),
            roll_cooldown_seconds: 3,
            card_ttl_seconds: 60,
            max_active_rolls: 1,
            claim_limit_hours: 3,
            claim_mode: "priority".into(),
            claim_priority_seconds: 10,
            chance_common: 45.0,
            chance_uncommon: 30.0,
            chance_rare: 17.0,
            chance_epic: 7.0,
            chance_legendary: 1.0,
            pity_epic: 30,
            pity_legendary: 100,
            wishlist_limit: 10,
            trade_enabled: true,
            release_enabled: true,
            release_crystals: 5,
            daily_crystals: 5,
            notifications_enabled: true,
            allowed_channels: Vec::new(),
            excluded_channels: Vec::new(),
            excluded_characters: Vec::new(),
            excluded_series: Vec::new(),
            common_max_favourites: 6500,
            uncommon_max_favourites: 9000,
            rare_max_favourites: 12000,
            epic_max_favourites: 20000,
            pool_refresh_hours: 24,
        }
    }
}

impl CollectionSettings {
    pub fn rarity_for(&self, favourites: i64) -> &'static str {
        if favourites <= self.common_max_favourites {
            "common"
        } else if favourites <= self.uncommon_max_favourites {
            "uncommon"
        } else if favourites <= self.rare_max_favourites {
            "rare"
        } else if favourites <= self.epic_max_favourites {
            "epic"
        } else {
            "legendary"
        }
    }

    pub fn value_for(&self, rarity: &str, favourites: i64) -> i64 {
        rarity_base_value(rarity) + favourites.max(0) / 10
    }

    pub fn weights(&self) -> [(&'static str, f64); 5] {
        [
            ("common", self.chance_common.max(0.0)),
            ("uncommon", self.chance_uncommon.max(0.0)),
            ("rare", self.chance_rare.max(0.0)),
            ("epic", self.chance_epic.max(0.0)),
            ("legendary", self.chance_legendary.max(0.0)),
        ]
    }

    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        if self.rolls_per_hour < 1 {
            issues.push("rollsPerHour musi być >= 1".into());
        }
        if self.roll_cooldown_seconds < 0 {
            issues.push("rollCooldownSeconds nie może być ujemne".into());
        }
        if self.card_ttl_seconds < 5 {
            issues.push("cardTtlSeconds musi być >= 5".into());
        }
        if self.claim_limit_hours < 1 {
            issues.push("claimLimitHours musi być >= 1".into());
        }
        if !matches!(
            self.claim_mode.as_str(),
            "priority" | "roller_only" | "anyone"
        ) {
            issues.push("claimMode musi być priority, roller_only lub anyone".into());
        }
        let total: f64 = self.weights().iter().map(|(_, w)| *w).sum();
        if total <= 0.0 {
            issues.push("Suma szans rzadkości musi być większa od zera".into());
        }
        if self.pity_epic < 1 || self.pity_legendary < 1 {
            issues.push("Progi pity muszą być >= 1".into());
        }
        if self.wishlist_limit < 0 {
            issues.push("wishlistLimit nie może być ujemny".into());
        }
        issues
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterRow {
    pub character_id: i64,
    pub name: String,
    pub native_name: String,
    pub image: String,
    pub site_url: String,
    pub description: String,
    pub favourites: i64,
    pub gender: String,
    pub has_anime: bool,
    pub has_manga: bool,
    pub series: String,
    pub series_json: Vec<String>,
    pub rarity: String,
    pub value: i64,
    pub updated_at: i64,
    pub blocked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OwnershipRow {
    pub guild_id: String,
    pub user_id: String,
    pub character_id: i64,
    pub claimed_at: i64,
    pub favorite: bool,
    pub tradeable: bool,
    pub bond_xp: i64,
    pub bond_level: i64,
    pub last_bond_at: i64,
}

#[derive(Clone, Debug)]
pub struct CollectionEntry {
    pub character: CharacterRow,
    pub claimed_at: i64,
    pub favorite: bool,
    pub tradeable: bool,
    pub bond_xp: i64,
    pub bond_level: i64,
    pub last_bond_at: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CollectionSummary {
    pub count: i64,
    pub total_value: i64,
    pub legendary_count: i64,
    pub epic_count: i64,
    pub rare_count: i64,
    pub uncommon_count: i64,
    pub common_count: i64,
    pub favorite_name: String,
    pub rarest_name: String,
    pub series_counts: Vec<(String, i64)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LimitsInfo {
    pub used: i64,
    pub max: i64,
    pub remaining: i64,
    pub reset_at: i64,
    pub cooldown_until: i64,
    pub claim_last_at: i64,
    pub claim_next_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ActiveRoll {
    pub roll_id: String,
    pub guild_id: String,
    pub channel_id: String,
    pub user_id: String,
    pub character_id: i64,
    pub rarity: String,
    pub filter_type: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub priority_until: i64,
    pub status: String,
    pub claimed_by: Option<String>,
    pub claimed_at: Option<i64>,
    pub message_id: Option<String>,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum ClaimOutcome {
    Claimed { character: CharacterRow },
    AlreadyOwned { owner_id: String },
    RollExpired,
    RollAlreadyClaimed,
    PriorityLocked { until: i64 },
    RollerOnly,
    ClaimCooldown { next_at: i64 },
    Blocked,
}

#[derive(Clone, Debug, Serialize)]
pub struct OwnershipHistoryRow {
    pub character_id: i64,
    pub user_id: String,
    pub from_user_id: Option<String>,
    pub action: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TradeRow {
    pub id: String,
    pub guild_id: String,
    pub from_user_id: String,
    pub to_user_id: String,
    pub status: String,
    pub offered_crystals: i64,
    pub requested_crystals: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub expires_at: i64,
    pub message_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TradeItem {
    pub trade_id: String,
    pub character_id: i64,
    pub direction: String,
    pub name: String,
    pub rarity: String,
    pub value: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AchievementRow {
    pub key: String,
    pub label: String,
    pub description: String,
    pub reward_crystals: i64,
    pub unlocked_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LeaderboardRow {
    pub user_id: String,
    pub value: i64,
    pub extra: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuditRow {
    pub id: i64,
    pub guild_id: String,
    pub actor_id: String,
    pub action: String,
    pub target: String,
    pub reason: String,
    pub detail: String,
    pub created_at: i64,
}

pub const ACHIEVEMENTS: &[(&str, &str, &str, i64)] = &[
    (
        "first_character",
        "Pierwsza postać",
        "Przejmij pierwszą postać",
        25,
    ),
    ("collection_10", "10 postaci", "Zbierz 10 postaci", 50),
    ("collection_25", "25 postaci", "Zbierz 25 postaci", 100),
    ("collection_50", "50 postaci", "Zbierz 50 postaci", 200),
    ("collection_100", "100 postaci", "Zbierz 100 postaci", 500),
    (
        "first_legendary",
        "Pierwsza legendarna",
        "Zdobądź legendarną postać",
        150,
    ),
    (
        "legendary_collector",
        "Kolekcjoner legend",
        "Zbierz 5 legendarnych postaci",
        500,
    ),
    (
        "series_collector",
        "Kolekcjoner serii",
        "Zbierz 5 postaci z jednej serii",
        100,
    ),
    (
        "first_trade",
        "Pierwsza wymiana",
        "Przeprowadź pierwszą wymianę",
        75,
    ),
    ("rolls_100", "100 losowań", "Wykonaj 100 losowań", 100),
    ("rolls_1000", "1000 losowań", "Wykonaj 1000 losowań", 500),
    (
        "max_bond",
        "Maksymalna więź",
        "Osiągnij maksymalny poziom więzi",
        250,
    ),
];

struct CollectionDb {
    connection: Mutex<Connection>,
    data_dir: PathBuf,
}

static DB: OnceLock<CollectionDb> = OnceLock::new();

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS characters (
    character_id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    native_name TEXT NOT NULL DEFAULT '',
    image TEXT NOT NULL DEFAULT '',
    site_url TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    favourites INTEGER NOT NULL DEFAULT 0,
    gender TEXT NOT NULL DEFAULT '',
    has_anime INTEGER NOT NULL DEFAULT 0,
    has_manga INTEGER NOT NULL DEFAULT 0,
    series TEXT NOT NULL DEFAULT '',
    series_json TEXT NOT NULL DEFAULT '[]',
    rarity TEXT NOT NULL DEFAULT 'common',
    value INTEGER NOT NULL DEFAULT 100,
    updated_at INTEGER NOT NULL DEFAULT 0,
    blocked INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_characters_rarity ON characters(rarity);
CREATE INDEX IF NOT EXISTS idx_characters_name ON characters(name);
CREATE TABLE IF NOT EXISTS ownership (
    guild_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    user_id TEXT NOT NULL,
    claimed_at INTEGER NOT NULL,
    favorite INTEGER NOT NULL DEFAULT 0,
    tradeable INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (guild_id, character_id)
);
CREATE INDEX IF NOT EXISTS idx_ownership_user ON ownership(guild_id, user_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_ownership_unique ON ownership(guild_id, user_id, character_id);
CREATE TABLE IF NOT EXISTS ownership_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    user_id TEXT NOT NULL,
    from_user_id TEXT,
    action TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_char ON ownership_history(guild_id, character_id);
CREATE TABLE IF NOT EXISTS character_bonds (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    bond_xp INTEGER NOT NULL DEFAULT 0,
    last_bond_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id, character_id)
);
CREATE TABLE IF NOT EXISTS user_roll_limits (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    hour_key TEXT NOT NULL DEFAULT '',
    rolls_used INTEGER NOT NULL DEFAULT 0,
    bonus_rolls INTEGER NOT NULL DEFAULT 0,
    last_roll_at INTEGER NOT NULL DEFAULT 0,
    cooldown_until INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS user_claim_limits (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    last_claim_at INTEGER NOT NULL DEFAULT 0,
    claims_total INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS active_rolls (
    roll_id TEXT PRIMARY KEY,
    guild_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    rarity TEXT NOT NULL,
    filter_type TEXT NOT NULL DEFAULT 'all',
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    priority_until INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'open',
    claimed_by TEXT,
    claimed_at INTEGER,
    message_id TEXT
);
CREATE INDEX IF NOT EXISTS idx_active_rolls_user ON active_rolls(guild_id, user_id, status);
CREATE TABLE IF NOT EXISTS wishlists (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    added_at INTEGER NOT NULL,
    notify INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (guild_id, user_id, character_id)
);
CREATE TABLE IF NOT EXISTS trades (
    id TEXT PRIMARY KEY,
    guild_id TEXT NOT NULL,
    from_user_id TEXT NOT NULL,
    to_user_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft',
    offered_crystals INTEGER NOT NULL DEFAULT 0,
    requested_crystals INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    message_id TEXT
);
CREATE INDEX IF NOT EXISTS idx_trades_users ON trades(guild_id, from_user_id, to_user_id, status);
CREATE TABLE IF NOT EXISTS trade_items (
    trade_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    direction TEXT NOT NULL,
    PRIMARY KEY (trade_id, character_id, direction),
    FOREIGN KEY (trade_id) REFERENCES trades(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS collection_achievements (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    achievement TEXT NOT NULL,
    unlocked_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id, achievement)
);
CREATE TABLE IF NOT EXISTS crystal_wallets (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    balance INTEGER NOT NULL DEFAULT 0 CHECK (balance >= 0),
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS crystal_transactions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    amount INTEGER NOT NULL,
    reason TEXT NOT NULL,
    ref TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_crystal_tx ON crystal_transactions(guild_id, user_id, created_at);
CREATE TABLE IF NOT EXISTS release_rewards (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id, character_id)
);
CREATE TABLE IF NOT EXISTS pity_counters (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    epic_counter INTEGER NOT NULL DEFAULT 0,
    legendary_counter INTEGER NOT NULL DEFAULT 0,
    total_rolls INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS collection_settings (
    guild_id TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS collection_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS blocked_users (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    blocked_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS legacy_claims (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    native_name TEXT NOT NULL DEFAULT '',
    anime TEXT NOT NULL DEFAULT '',
    image TEXT NOT NULL DEFAULT '',
    site_url TEXT NOT NULL DEFAULT '',
    role TEXT NOT NULL DEFAULT '',
    claimed_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS legacy_migrations (
    guild_id TEXT PRIMARY KEY,
    migrated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS migration_conflicts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    user_ids TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
"#;

fn db() -> Option<&'static CollectionDb> {
    DB.get()
}

pub fn init(data_dir: &PathBuf) -> Result<(), String> {
    if DB.get().is_some() {
        return Ok(());
    }
    fs::create_dir_all(data_dir).ok();
    let path = data_dir.join("anime-collection.db");
    let connection = Connection::open(&path).map_err(|err| format!("SQLite: {err}"))?;
    connection
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|err| err.to_string())?;
    connection
        .execute_batch(SCHEMA)
        .map_err(|err| err.to_string())?;
    let db = CollectionDb {
        connection: Mutex::new(connection),
        data_dir: data_dir.clone(),
    };
    {
        let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
        let loaded: i64 = conn
            .query_row("SELECT COUNT(*) FROM legacy_claims", [], |row| row.get(0))
            .unwrap_or(0);
        if loaded == 0 {
            load_legacy_claims(&conn, &data_dir.join("postacie.json"));
        }
    }
    let _ = DB.set(db);
    Ok(())
}

fn load_legacy_claims(conn: &Connection, path: &std::path::Path) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        tracing::warn!(
            "[Collection] Nie udało się odczytać legacy {}",
            path.display()
        );
        return;
    };
    let Some(map) = value.as_object() else {
        return;
    };
    for (user_id, claim) in map {
        let Some(character_id) = claim.get("characterId").and_then(Value::as_u64) else {
            continue;
        };
        let get = |key: &str| {
            claim
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let _ = conn.execute(
            "INSERT INTO legacy_claims(user_id, character_id, name, native_name, anime, image, site_url, role, claimed_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                user_id,
                character_id as i64,
                get("name"),
                get("nativeName"),
                get("anime"),
                get("image"),
                get("siteUrl"),
                get("role"),
                claim.get("claimedAt").and_then(Value::as_i64).unwrap_or(0),
            ],
        );
    }
}

pub fn migrate_guild(guild_id: &str) -> Vec<(i64, String)> {
    let mut conflicts = Vec::new();
    let Some(db) = db() else {
        return conflicts;
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = conn.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return conflicts;
    };
    let already: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM legacy_migrations WHERE guild_id=?1",
            params![guild_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if already > 0 {
        return conflicts;
    }
    let mut stmt = tx
        .prepare(
            "SELECT character_id, GROUP_CONCAT(user_id), COUNT(*) FROM legacy_claims GROUP BY character_id",
        )
        .ok();
    let mut duplicate_ids = Vec::new();
    if let Some(stmt) = stmt.as_mut()
        && let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        && let Ok(rows) = rows.collect::<Result<Vec<_>, _>>()
    {
        for (char_id, users, count) in rows {
            if count > 1 {
                let _ = tx.execute(
                    "INSERT INTO migration_conflicts(guild_id, character_id, user_ids, created_at) VALUES (?1,?2,?3,?4)",
                    params![guild_id, char_id, users.clone(), now_epoch()],
                );
                conflicts.push((char_id, users.clone()));
                duplicate_ids.push(char_id);
            }
        }
    }
    drop(stmt);
    let Ok(mut stmt) = tx.prepare(
        "SELECT user_id, character_id, name, native_name, anime, image, site_url, role, claimed_at FROM legacy_claims ORDER BY id",
    ) else {
        return conflicts;
    };
    #[allow(clippy::type_complexity)]
    let claims: Vec<(
        String,
        i64,
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
    )> = stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    drop(stmt);
    for (user_id, char_id, name, native_name, anime, image, site_url, _role, claimed_at) in claims {
        if duplicate_ids.contains(&char_id) {
            continue;
        }
        let rarity = "common";
        let value = rarity_base_value(rarity);
        let _ = tx.execute(
            "INSERT OR IGNORE INTO characters(character_id, name, native_name, image, site_url, description, favourites, gender, has_anime, has_manga, series, series_json, rarity, value, updated_at)
             VALUES (?1,?2,?3,?4,?5,'',0,'',1,0,?6,'[]',?7,?8,?9)",
            params![
                char_id,
                name,
                native_name,
                image,
                site_url,
                anime,
                rarity,
                value,
                now_epoch()
            ],
        );
        let claimed = if claimed_at <= 0 {
            now_epoch()
        } else {
            claimed_at
        };
        let _ = tx.execute(
            "INSERT OR IGNORE INTO ownership(guild_id, character_id, user_id, claimed_at, favorite, tradeable) VALUES (?1,?2,?3,?4,0,1)",
            params![guild_id, char_id, user_id, claimed],
        );
        let _ = tx.execute(
            "INSERT OR IGNORE INTO character_bonds(guild_id, user_id, character_id, bond_xp, last_bond_at) VALUES (?1,?2,?3,0,0)",
            params![guild_id, user_id, char_id],
        );
        let _ = tx.execute(
            "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,NULL,'migrated',?4)",
            params![guild_id, char_id, user_id, claimed],
        );
    }
    let _ = tx.execute(
        "INSERT OR REPLACE INTO legacy_migrations(guild_id, migrated_at) VALUES (?1,?2)",
        params![guild_id, now_epoch()],
    );
    let _ = tx.commit();
    conflicts
}

pub fn migration_conflict_count(guild_id: &str) -> i64 {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT COUNT(*) FROM migration_conflicts WHERE guild_id=?1",
        params![guild_id],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

pub fn migration_conflicts(guild_id: &str) -> Vec<(i64, String)> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(
        "SELECT character_id, user_ids FROM migration_conflicts WHERE guild_id=?1 ORDER BY id",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

pub fn get_settings(guild_id: &str) -> CollectionSettings {
    let Some(db) = db() else {
        return CollectionSettings::default();
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT value_json FROM collection_settings WHERE guild_id=?1",
        params![guild_id],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|text| serde_json::from_str::<CollectionSettings>(&text).ok())
    .unwrap_or_default()
}

pub fn save_settings(guild_id: &str, settings: &CollectionSettings) -> Result<(), String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let text = serde_json::to_string(settings).map_err(|err| err.to_string())?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "INSERT INTO collection_settings(guild_id, value_json) VALUES (?1,?2)
         ON CONFLICT(guild_id) DO UPDATE SET value_json=excluded.value_json",
        params![guild_id, text],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

pub fn upsert_characters(chars: &[CharacterRow]) -> Result<usize, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let mut inserted = 0;
    for ch in chars {
        let series_json = serde_json::to_string(&ch.series_json).unwrap_or_else(|_| "[]".into());
        let changed = tx
            .execute(
                "INSERT INTO characters(character_id, name, native_name, image, site_url, description, favourites, gender, has_anime, has_manga, series, series_json, rarity, value, updated_at, blocked)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
                 ON CONFLICT(character_id) DO UPDATE SET
                    name=excluded.name,
                    native_name=excluded.native_name,
                    image=excluded.image,
                    site_url=excluded.site_url,
                    description=excluded.description,
                    favourites=excluded.favourites,
                    gender=excluded.gender,
                    has_anime=excluded.has_anime,
                    has_manga=excluded.has_manga,
                    series=excluded.series,
                    series_json=excluded.series_json,
                    rarity=excluded.rarity,
                    value=excluded.value,
                    updated_at=excluded.updated_at",
                params![
                    ch.character_id,
                    ch.name,
                    ch.native_name,
                    ch.image,
                    ch.site_url,
                    ch.description,
                    ch.favourites,
                    ch.gender,
                    ch.has_anime as i64,
                    ch.has_manga as i64,
                    ch.series,
                    series_json,
                    ch.rarity,
                    ch.value,
                    ch.updated_at,
                    ch.blocked as i64,
                ],
            )
            .map_err(|err| err.to_string())?;
        inserted += changed;
    }
    tx.commit().map_err(|err| err.to_string())?;
    Ok(inserted)
}

pub fn character_count() -> i64 {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row("SELECT COUNT(*) FROM characters", [], |row| row.get(0))
        .unwrap_or(0)
}

pub fn pool_last_refresh() -> i64 {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row("SELECT MAX(updated_at) FROM characters", [], |row| {
        row.get::<_, Option<i64>>(0)
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}

fn row_to_character(row: &rusqlite::Row<'_>) -> rusqlite::Result<CharacterRow> {
    let series_json: String = row.get(11)?;
    Ok(CharacterRow {
        character_id: row.get(0)?,
        name: row.get(1)?,
        native_name: row.get(2)?,
        image: row.get(3)?,
        site_url: row.get(4)?,
        description: row.get(5)?,
        favourites: row.get(6)?,
        gender: row.get(7)?,
        has_anime: row.get::<_, i64>(8)? != 0,
        has_manga: row.get::<_, i64>(9)? != 0,
        series: row.get(10)?,
        series_json: serde_json::from_str(&series_json).unwrap_or_default(),
        rarity: row.get(12)?,
        value: row.get(13)?,
        updated_at: row.get(14)?,
        blocked: row.get::<_, i64>(15)? != 0,
    })
}

const CHAR_COLS: &str = "character_id,name,native_name,image,site_url,description,favourites,gender,has_anime,has_manga,series,series_json,rarity,value,updated_at,blocked";
const CHAR_COLS_C: &str = "c.character_id,c.name,c.native_name,c.image,c.site_url,c.description,c.favourites,c.gender,c.has_anime,c.has_manga,c.series,c.series_json,c.rarity,c.value,c.updated_at,c.blocked";

pub fn candidate_for_rarity(
    guild_id: &str,
    rarity: &str,
    filter_type: &str,
    settings: &CollectionSettings,
) -> Option<CharacterRow> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let sql = format!("SELECT {CHAR_COLS} FROM characters WHERE blocked=0 AND rarity=?1");
    let mut stmt = conn.prepare(&sql).ok()?;
    let chars: Vec<CharacterRow> = stmt
        .query_map(params![rarity], row_to_character)
        .ok()?
        .flatten()
        .collect();
    let mut candidates: Vec<CharacterRow> = chars
        .into_iter()
        .filter(|ch| match filter_type {
            "waifu" => ch.gender.eq_ignore_ascii_case("female"),
            "husbando" => ch.gender.eq_ignore_ascii_case("male"),
            "anime" => ch.has_anime,
            "manga" => ch.has_manga,
            _ => true,
        })
        .filter(|ch| !settings.excluded_characters.contains(&ch.character_id))
        .filter(|ch| {
            !settings
                .excluded_series
                .iter()
                .any(|series| ch.series.eq_ignore_ascii_case(series.trim()))
        })
        .collect();
    if candidates.is_empty() {
        let _ = guild_id;
        return None;
    }
    let index = rand::random_range(0..candidates.len());
    Some(candidates.swap_remove(index))
}

pub fn rarity_available_counts(
    guild_id: &str,
    filter_type: &str,
    settings: &CollectionSettings,
) -> HashMap<&'static str, usize> {
    let mut map = HashMap::new();
    let Some(db) = db() else { return map };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(&format!(
        "SELECT {CHAR_COLS} FROM characters WHERE blocked=0"
    )) else {
        return map;
    };
    let chars: Vec<CharacterRow> = stmt
        .query_map([], row_to_character)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    for ch in chars {
        let ok = match filter_type {
            "waifu" => ch.gender.eq_ignore_ascii_case("female"),
            "husbando" => ch.gender.eq_ignore_ascii_case("male"),
            "anime" => ch.has_anime,
            "manga" => ch.has_manga,
            _ => true,
        } && !settings.excluded_characters.contains(&ch.character_id)
            && !settings
                .excluded_series
                .iter()
                .any(|series| ch.series.eq_ignore_ascii_case(series.trim()));
        if ok {
            let r = RARITIES
                .iter()
                .find(|r| **r == ch.rarity)
                .copied()
                .unwrap_or("common");
            *map.entry(r).or_insert(0usize) += 1;
        }
    }
    let _ = guild_id;
    map
}

pub fn pick_rarity(
    settings: &CollectionSettings,
    epic_counter: i64,
    legendary_counter: i64,
    available: &HashMap<&'static str, usize>,
) -> Option<&'static str> {
    if settings.pity_legendary > 0
        && legendary_counter >= settings.pity_legendary - 1
        && available.get("legendary").copied().unwrap_or(0) > 0
    {
        return Some("legendary");
    }
    if settings.pity_epic > 0 && epic_counter >= settings.pity_epic - 1 {
        for rarity in ["legendary", "epic"] {
            if available.get(rarity).copied().unwrap_or(0) > 0 {
                return Some(rarity);
            }
        }
    }
    let weights = settings.weights();
    let total: f64 = weights
        .iter()
        .filter(|(r, _)| available.get(r).copied().unwrap_or(0) > 0)
        .map(|(_, w)| *w)
        .sum();
    if total <= 0.0 {
        for rarity in RARITIES {
            if available.get(rarity).copied().unwrap_or(0) > 0 {
                return Some(rarity);
            }
        }
        return None;
    }
    let mut roll = rand::random_range(0.0..total);
    for (rarity, weight) in weights {
        if available.get(rarity).copied().unwrap_or(0) == 0 || weight <= 0.0 {
            continue;
        }
        if roll < weight {
            return Some(rarity);
        }
        roll -= weight;
    }
    RARITIES
        .iter()
        .copied()
        .find(|r| available.get(r).copied().unwrap_or(0) > 0)
}

fn warsaw_hour_key(now: i64) -> (String, i64) {
    let dt = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&Warsaw);
    let key = format!(
        "{}-{:02}-{:02}-{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour()
    );
    let next_hour = now + (3600 - (dt.minute() as i64 * 60 + dt.second() as i64)).max(1);
    (key, next_hour)
}

pub fn warsaw_day(now: i64) -> String {
    let dt = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&Warsaw);
    format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day())
}

pub fn limits_info(
    guild_id: &str,
    user_id: &str,
    settings: &CollectionSettings,
    now: i64,
) -> LimitsInfo {
    let Some(db) = db() else {
        return LimitsInfo {
            used: 0,
            max: settings.rolls_per_hour,
            remaining: settings.rolls_per_hour,
            reset_at: now + 3600,
            cooldown_until: 0,
            claim_last_at: 0,
            claim_next_at: 0,
        };
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let (hour_key, reset_at) = warsaw_hour_key(now);
    let (used, bonus, last_roll, cooldown_until) = conn
        .query_row(
            "SELECT hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until FROM user_roll_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| {
                let key: String = row.get(0)?;
                let used: i64 = if key == hour_key { row.get(1)? } else { 0 };
                Ok((used, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, i64>(4)?))
            },
        )
        .unwrap_or((0, 0, 0, 0));
    let max = settings.rolls_per_hour + bonus;
    let claim_last: i64 = conn
        .query_row(
            "SELECT last_claim_at FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let claim_next_at = if claim_last > 0 {
        (claim_last + settings.claim_limit_hours * 3600).max(0)
    } else {
        0
    };
    let cooldown_until = cooldown_until
        .max(last_roll + settings.roll_cooldown_seconds)
        .max(if cooldown_until > now {
            cooldown_until
        } else {
            0
        });
    LimitsInfo {
        used,
        max,
        remaining: (max - used).max(0),
        reset_at,
        cooldown_until,
        claim_last_at: claim_last,
        claim_next_at,
    }
}

pub struct CreateRollRequest<'a> {
    pub roll_id: &'a str,
    pub guild_id: &'a str,
    pub channel_id: &'a str,
    pub user_id: &'a str,
    pub character_id: i64,
    pub rarity: &'a str,
    pub filter_type: &'a str,
    pub settings: &'a CollectionSettings,
    pub replace_roll_id: Option<&'a str>,
}

pub fn create_roll(req: CreateRollRequest<'_>, now: i64) -> Result<LimitsInfo, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let blocked: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM blocked_users WHERE guild_id=?1 AND user_id=?2",
            params![req.guild_id, req.user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if blocked > 0 {
        return Err("Użytkownik jest zablokowany w systemie kolekcjonerskim.".into());
    }
    if let Some(replace) = req.replace_roll_id {
        tx.execute(
            "UPDATE active_rolls SET status='expired' WHERE roll_id=?1 AND guild_id=?2 AND user_id=?3 AND status='open'",
            params![replace, req.guild_id, req.user_id],
        )
        .ok();
    }
    tx.execute(
        "UPDATE active_rolls SET status='expired' WHERE guild_id=?1 AND user_id=?2 AND status='open' AND expires_at<=?3",
        params![req.guild_id, req.user_id, now],
    )
    .ok();
    let active: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND user_id=?2 AND status='open' AND expires_at>?3",
            params![req.guild_id, req.user_id, now],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if active > 0 {
        return Err("Masz już aktywną kartę. Poczekaj, aż wygaśnie lub ją przejmij.".into());
    }
    let (hour_key, reset_at) = warsaw_hour_key(now);
    tx.execute(
        "INSERT OR IGNORE INTO user_roll_limits(guild_id, user_id, hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until) VALUES (?1,?2,?3,0,0,0,0)",
        params![req.guild_id, req.user_id, hour_key],
    )
    .map_err(|err| err.to_string())?;
    let (stored_key, used, bonus, last_roll, cooldown): (String, i64, i64, i64, i64) = tx
        .query_row(
            "SELECT hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until FROM user_roll_limits WHERE guild_id=?1 AND user_id=?2",
            params![req.guild_id, req.user_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .map_err(|err| err.to_string())?;
    let used = if stored_key == hour_key { used } else { 0 };
    let max = req.settings.rolls_per_hour + bonus;
    if used >= max {
        return Err(format!(
            "Wykorzystano limit losowań. Odnowienie o <t:{}:R>.",
            reset_at
        ));
    }
    let next_allowed = last_roll.max(cooldown) + req.settings.roll_cooldown_seconds;
    if next_allowed > now {
        return Err(format!(
            "Poczekaj jeszcze chwilę. Następne losowanie o <t:{next_allowed}:R>."
        ));
    }
    tx.execute(
        "UPDATE active_rolls SET status='expired' WHERE guild_id=?1 AND user_id=?2 AND status='open' AND expires_at<=?3",
        params![req.guild_id, req.user_id, now],
    )
    .ok();
    tx.execute(
        "UPDATE user_roll_limits SET hour_key=?3, rolls_used=?4, last_roll_at=?5, cooldown_until=?6 WHERE guild_id=?1 AND user_id=?2",
        params![
            req.guild_id,
            req.user_id,
            hour_key,
            used + 1,
            now,
            now + req.settings.roll_cooldown_seconds
        ],
    )
    .map_err(|err| err.to_string())?;
    let is_epic_plus = matches!(req.rarity, "epic" | "legendary");
    let is_legendary = req.rarity == "legendary";
    tx.execute(
        "INSERT INTO pity_counters(guild_id, user_id, epic_counter, legendary_counter, total_rolls) VALUES (?1,?2,?3,?4,1)
         ON CONFLICT(guild_id, user_id) DO UPDATE SET
            epic_counter = CASE WHEN ?5 THEN 0 ELSE epic_counter + 1 END,
            legendary_counter = CASE WHEN ?6 THEN 0 ELSE legendary_counter + 1 END,
            total_rolls = total_rolls + 1",
        params![
            req.guild_id,
            req.user_id,
            if is_epic_plus { 0 } else { 1 },
            if is_legendary { 0 } else { 1 },
            is_epic_plus,
            is_legendary
        ],
    )
    .map_err(|err| err.to_string())?;
    let expires_at = now + req.settings.card_ttl_seconds;
    let priority_until = if req.settings.claim_mode == "priority" {
        now + req.settings.claim_priority_seconds
    } else {
        0
    };
    tx.execute(
        "INSERT INTO active_rolls(roll_id, guild_id, channel_id, user_id, character_id, rarity, filter_type, created_at, expires_at, priority_until, status)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'open')",
        params![
            req.roll_id,
            req.guild_id,
            req.channel_id,
            req.user_id,
            req.character_id,
            req.rarity,
            req.filter_type,
            now,
            expires_at,
            priority_until
        ],
    )
    .map_err(|err| err.to_string())?;
    tx.commit().map_err(|err| err.to_string())?;
    Ok(LimitsInfo {
        used: used + 1,
        max,
        remaining: (max - used - 1).max(0),
        reset_at,
        cooldown_until: now + req.settings.roll_cooldown_seconds,
        claim_last_at: 0,
        claim_next_at: 0,
    })
}

fn row_to_active_roll(row: &rusqlite::Row<'_>) -> rusqlite::Result<ActiveRoll> {
    Ok(ActiveRoll {
        roll_id: row.get(0)?,
        guild_id: row.get(1)?,
        channel_id: row.get(2)?,
        user_id: row.get(3)?,
        character_id: row.get(4)?,
        rarity: row.get(5)?,
        filter_type: row.get(6)?,
        created_at: row.get(7)?,
        expires_at: row.get(8)?,
        priority_until: row.get(9)?,
        status: row.get(10)?,
        claimed_by: row.get(11)?,
        claimed_at: row.get(12)?,
        message_id: row.get(13)?,
    })
}

pub fn get_active_roll(roll_id: &str) -> Option<ActiveRoll> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT roll_id,guild_id,channel_id,user_id,character_id,rarity,filter_type,created_at,expires_at,priority_until,status,claimed_by,claimed_at,message_id FROM active_rolls WHERE roll_id=?1",
        params![roll_id],
        row_to_active_roll,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn get_character(character_id: i64) -> Option<CharacterRow> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        &format!("SELECT {CHAR_COLS} FROM characters WHERE character_id=?1"),
        params![character_id],
        row_to_character,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn search_characters(term: &str, limit: usize) -> Vec<CharacterRow> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let like = format!("%{}%", term.trim());
    let Ok(mut stmt) = conn.prepare(&format!(
        "SELECT {CHAR_COLS} FROM characters WHERE blocked=0 AND (name LIKE ?1 OR native_name LIKE ?1 OR series LIKE ?1) ORDER BY favourites DESC LIMIT ?2"
    )) else {
        return Vec::new();
    };
    stmt.query_map(params![like, limit as i64], row_to_character)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

pub fn character_name_list(prefix: &str, limit: usize) -> Vec<(String, i64)> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let like = format!("%{}%", prefix.trim());
    let Ok(mut stmt) = conn.prepare(
        "SELECT name, character_id FROM characters WHERE blocked=0 AND name LIKE ?1 ORDER BY favourites DESC LIMIT ?2",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![like, limit as i64], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn owner_of(guild_id: &str, character_id: i64) -> Option<(String, i64, bool, String)> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT o.user_id, o.claimed_at, o.tradeable, c.name FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.character_id=?2",
        params![guild_id, character_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0, row.get(3)?)),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn ownership_for_user(
    guild_id: &str,
    user_id: &str,
    character_id: i64,
) -> Option<OwnershipRow> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT o.guild_id,o.user_id,o.character_id,o.claimed_at,o.favorite,o.tradeable,
                COALESCE(b.bond_xp,0), COALESCE(b.last_bond_at,0)
         FROM ownership o LEFT JOIN character_bonds b ON b.guild_id=o.guild_id AND b.user_id=o.user_id AND b.character_id=o.character_id
         WHERE o.guild_id=?1 AND o.user_id=?2 AND o.character_id=?3",
        params![guild_id, user_id, character_id],
        |row| {
            let xp: i64 = row.get(6)?;
            Ok(OwnershipRow {
                guild_id: row.get(0)?,
                user_id: row.get(1)?,
                character_id: row.get(2)?,
                claimed_at: row.get(3)?,
                favorite: row.get::<_, i64>(4)? != 0,
                tradeable: row.get::<_, i64>(5)? != 0,
                bond_xp: xp,
                bond_level: bond_level(xp),
                last_bond_at: row.get(7)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

pub fn claim_character(
    guild_id: &str,
    user_id: &str,
    roll_id: &str,
    settings: &CollectionSettings,
    now: i64,
) -> ClaimOutcome {
    let Some(db) = db() else {
        return ClaimOutcome::RollExpired;
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = conn.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return ClaimOutcome::RollExpired;
    };
    let roll = tx
        .query_row(
            "SELECT roll_id,guild_id,channel_id,user_id,character_id,rarity,filter_type,created_at,expires_at,priority_until,status,claimed_by,claimed_at,message_id FROM active_rolls WHERE roll_id=?1",
            params![roll_id],
            row_to_active_roll,
        )
        .optional();
    let Ok(Some(roll)) = roll else {
        return ClaimOutcome::RollExpired;
    };
    if roll.guild_id != guild_id {
        return ClaimOutcome::RollExpired;
    }
    if roll.status == "claimed" {
        return ClaimOutcome::RollAlreadyClaimed;
    }
    if roll.status != "open" || roll.expires_at <= now {
        let _ = tx.execute(
            "UPDATE active_rolls SET status='expired' WHERE roll_id=?1 AND status='open'",
            params![roll_id],
        );
        let _ = tx.commit();
        return ClaimOutcome::RollExpired;
    }
    if settings.claim_mode == "roller_only" && roll.user_id != user_id {
        return ClaimOutcome::RollerOnly;
    }
    if settings.claim_mode == "priority" && roll.user_id != user_id && now < roll.priority_until {
        return ClaimOutcome::PriorityLocked {
            until: roll.priority_until,
        };
    }
    if let Some((owner_id, _, _, _)) = tx
        .query_row(
            "SELECT user_id, claimed_at, tradeable, '' FROM ownership WHERE guild_id=?1 AND character_id=?2",
            params![guild_id, roll.character_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .ok()
        .flatten()
    {
        return ClaimOutcome::AlreadyOwned { owner_id };
    }
    let blocked: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM blocked_users WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if blocked > 0 {
        return ClaimOutcome::Blocked;
    }
    let last_claim: i64 = tx
        .query_row(
            "SELECT last_claim_at FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or(0);
    let next_at = last_claim + settings.claim_limit_hours * 3600;
    if last_claim > 0 && next_at > now {
        return ClaimOutcome::ClaimCooldown { next_at };
    }
    let changed = tx
        .execute(
            "INSERT OR IGNORE INTO ownership(guild_id, character_id, user_id, claimed_at, favorite, tradeable) VALUES (?1,?2,?3,?4,0,1)",
            params![guild_id, roll.character_id, user_id, now],
        )
        .unwrap_or(0);
    if changed == 0 {
        let owner_id = tx
            .query_row(
                "SELECT user_id FROM ownership WHERE guild_id=?1 AND character_id=?2",
                params![guild_id, roll.character_id],
                |row| row.get(0),
            )
            .unwrap_or_default();
        return ClaimOutcome::AlreadyOwned { owner_id };
    }
    let _ = tx.execute(
        "INSERT OR IGNORE INTO character_bonds(guild_id, user_id, character_id, bond_xp, last_bond_at) VALUES (?1,?2,?3,0,0)",
        params![guild_id, user_id, roll.character_id],
    );
    let _ = tx.execute(
        "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,NULL,'claimed',?4)",
        params![guild_id, roll.character_id, user_id, now],
    );
    let _ = tx.execute(
        "INSERT INTO user_claim_limits(guild_id, user_id, last_claim_at, claims_total) VALUES (?1,?2,?3,1)
         ON CONFLICT(guild_id, user_id) DO UPDATE SET last_claim_at=?3, claims_total=claims_total+1",
        params![guild_id, user_id, now],
    );
    let _ = tx.execute(
        "UPDATE active_rolls SET status='claimed', claimed_by=?2, claimed_at=?3 WHERE roll_id=?1",
        params![roll_id, user_id, now],
    );
    let Some(character) = tx
        .query_row(
            &format!("SELECT {CHAR_COLS} FROM characters WHERE character_id=?1"),
            params![roll.character_id],
            row_to_character,
        )
        .optional()
        .ok()
        .flatten()
    else {
        return ClaimOutcome::RollExpired;
    };
    let _ = tx.commit();
    ClaimOutcome::Claimed { character }
}

pub fn collection_entries(
    guild_id: &str,
    user_id: &str,
    sort: &str,
    search: &str,
) -> (Vec<CollectionEntry>, CollectionSummary) {
    let Some(db) = db() else {
        return (Vec::new(), CollectionSummary::default());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(&format!(
        "SELECT {CHAR_COLS_C}, o.claimed_at, o.favorite, o.tradeable,
                COALESCE(b.bond_xp,0), COALESCE(b.last_bond_at,0)
         FROM ownership o JOIN characters c ON c.character_id=o.character_id
         LEFT JOIN character_bonds b ON b.guild_id=o.guild_id AND b.user_id=o.user_id AND b.character_id=o.character_id
         WHERE o.guild_id=?1 AND o.user_id=?2"
    )) else {
        return (Vec::new(), CollectionSummary::default());
    };
    let mut entries: Vec<CollectionEntry> = stmt
        .query_map(params![guild_id, user_id], |row| {
            let ch = row_to_character(row)?;
            let xp: i64 = row.get(19)?;
            Ok(CollectionEntry {
                character: ch,
                claimed_at: row.get(16)?,
                favorite: row.get::<_, i64>(17)? != 0,
                tradeable: row.get::<_, i64>(18)? != 0,
                bond_xp: xp,
                bond_level: bond_level(xp),
                last_bond_at: row.get(20)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    let query = search.trim().to_lowercase();
    if !query.is_empty() {
        entries.retain(|entry| {
            entry.character.name.to_lowercase().contains(&query)
                || entry.character.series.to_lowercase().contains(&query)
                || entry.character.native_name.to_lowercase().contains(&query)
        });
    }
    entries.sort_by(|a, b| {
        b.favorite.cmp(&a.favorite).then_with(|| match sort {
            "name" => a
                .character
                .name
                .to_lowercase()
                .cmp(&b.character.name.to_lowercase()),
            "rarity" => rarity_stars(&b.character.rarity)
                .cmp(&rarity_stars(&a.character.rarity))
                .then_with(|| b.character.value.cmp(&a.character.value)),
            "value" => b.character.value.cmp(&a.character.value),
            "popularity" => b.character.favourites.cmp(&a.character.favourites),
            "obtained" => b.claimed_at.cmp(&a.claimed_at),
            "bond" => b
                .bond_level
                .cmp(&a.bond_level)
                .then_with(|| b.bond_xp.cmp(&a.bond_xp)),
            _ => b.character.value.cmp(&a.character.value),
        })
    });
    let mut summary = CollectionSummary {
        count: entries.len() as i64,
        ..Default::default()
    };
    let mut series: HashMap<String, i64> = HashMap::new();
    for entry in &entries {
        summary.total_value += entry.character.value;
        match entry.character.rarity.as_str() {
            "legendary" => summary.legendary_count += 1,
            "epic" => summary.epic_count += 1,
            "rare" => summary.rare_count += 1,
            "uncommon" => summary.uncommon_count += 1,
            _ => summary.common_count += 1,
        }
        if !entry.character.series.trim().is_empty() {
            *series.entry(entry.character.series.clone()).or_insert(0) += 1;
        }
        if entry.favorite && summary.favorite_name.is_empty() {
            summary.favorite_name = entry.character.name.clone();
        }
    }
    if let Some(rarest) = entries
        .iter()
        .max_by_key(|entry| (rarity_stars(&entry.character.rarity), entry.character.value))
    {
        summary.rarest_name = format!(
            "{} ({})",
            rarest.character.name,
            rarity_label(&rarest.character.rarity)
        );
    }
    let mut series_counts: Vec<(String, i64)> = series.into_iter().collect();
    series_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    series_counts.truncate(5);
    summary.series_counts = series_counts;
    (entries, summary)
}

pub fn owned_entries_shuffled(guild_id: &str, user_id: &str, limit: usize) -> Vec<CollectionEntry> {
    let (mut entries, _) = collection_entries(guild_id, user_id, "rarity", "");
    entries.truncate(limit);
    entries
}

pub fn ownership_history(
    guild_id: &str,
    character_id: i64,
    limit: usize,
) -> Vec<OwnershipHistoryRow> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(
        "SELECT character_id, user_id, from_user_id, action, created_at FROM ownership_history WHERE guild_id=?1 AND character_id=?2 ORDER BY created_at DESC LIMIT ?3",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, character_id, limit as i64], |row| {
        Ok(OwnershipHistoryRow {
            character_id: row.get(0)?,
            user_id: row.get(1)?,
            from_user_id: row.get(2)?,
            action: row.get(3)?,
            created_at: row.get(4)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn set_favorite(guild_id: &str, user_id: &str, character_id: i64) -> Option<bool> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let current: Option<i64> = conn
        .query_row(
            "SELECT favorite FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild_id, user_id, character_id],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let current = current?;
    let next = if current == 0 { 1 } else { 0 };
    conn.execute(
        "UPDATE ownership SET favorite=?4 WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
        params![guild_id, user_id, character_id, next],
    )
    .ok()?;
    Some(next != 0)
}

pub fn increase_bond(
    guild_id: &str,
    user_id: &str,
    character_id: i64,
    now: i64,
) -> Result<(i64, i64), String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let owns: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild_id, user_id, character_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if owns == 0 {
        return Err("Nie posiadasz tej postaci.".into());
    }
    conn.execute(
        "INSERT OR IGNORE INTO character_bonds(guild_id, user_id, character_id, bond_xp, last_bond_at) VALUES (?1,?2,?3,0,0)",
        params![guild_id, user_id, character_id],
    )
    .ok();
    let (xp, last): (i64, i64) = conn
        .query_row(
            "SELECT bond_xp, last_bond_at FROM character_bonds WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild_id, user_id, character_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| err.to_string())?;
    if last > 0 && warsaw_day(last) == warsaw_day(now) {
        let next_day = now + (86400 - (now.rem_euclid(86400))).max(1);
        return Err(format!(
            "Dziś już zwiększono więź z tą postacią. Kolejna szansa <t:{}:R>.",
            next_day
        ));
    }
    let next_xp = (xp + 1).min(45);
    conn.execute(
        "UPDATE character_bonds SET bond_xp=?4, last_bond_at=?5 WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
        params![guild_id, user_id, character_id, next_xp, now],
    )
    .map_err(|err| err.to_string())?;
    Ok((next_xp, bond_level(next_xp)))
}

pub fn wallet_balance(guild_id: &str, user_id: &str) -> i64 {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT balance FROM crystal_wallets WHERE guild_id=?1 AND user_id=?2",
        params![guild_id, user_id],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

fn add_crystals_tx(
    tx: &rusqlite::Transaction<'_>,
    guild_id: &str,
    user_id: &str,
    amount: i64,
    reason: &str,
    reference: &str,
    now: i64,
) -> Result<i64, String> {
    if amount < 0 {
        return Err("Ujemna kwota kryształów.".into());
    }
    if amount == 0 {
        return Ok(0);
    }
    let existing: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM crystal_transactions WHERE guild_id=?1 AND user_id=?2 AND reason=?3 AND ref=?4",
            params![guild_id, user_id, reason, reference],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if existing > 0 {
        return Ok(0);
    }
    tx.execute(
        "INSERT INTO crystal_wallets(guild_id, user_id, balance) VALUES (?1,?2,?3)
         ON CONFLICT(guild_id, user_id) DO UPDATE SET balance=balance+?3",
        params![guild_id, user_id, amount],
    )
    .map_err(|err| err.to_string())?;
    tx.execute(
        "INSERT INTO crystal_transactions(guild_id, user_id, amount, reason, ref, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
        params![guild_id, user_id, amount, reason, reference, now],
    )
    .map_err(|err| err.to_string())?;
    Ok(amount)
}

pub fn grant_crystals(
    guild_id: &str,
    user_id: &str,
    amount: i64,
    reason: &str,
    reference: &str,
    now: i64,
) -> i64 {
    let Some(db) = db() else { return 0 };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = conn.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return 0;
    };
    let result =
        add_crystals_tx(&tx, guild_id, user_id, amount, reason, reference, now).unwrap_or(0);
    let _ = tx.commit();
    result
}

pub fn claim_daily_crystals(
    guild_id: &str,
    user_id: &str,
    settings: &CollectionSettings,
    now: i64,
) -> Result<i64, String> {
    if !settings.release_enabled && settings.daily_crystals <= 0 {
        return Err("Ekonomia kryształów jest wyłączona.".into());
    }
    let amount = settings.daily_crystals.max(0);
    if amount == 0 {
        return Err("Dzienna nagroda jest wyłączona.".into());
    }
    let day = warsaw_day(now);
    let granted = grant_crystals(guild_id, user_id, amount, "daily", &day, now);
    if granted == 0 {
        Err("Odebrałeś/aś już dzisiejszą nagrodę. Wróć jutro!".into())
    } else {
        Ok(granted)
    }
}

pub fn release_character(
    guild_id: &str,
    user_id: &str,
    character_id: i64,
    settings: &CollectionSettings,
    now: i64,
) -> Result<(String, i64), String> {
    if !settings.release_enabled {
        return Err("Wypuszczanie postaci jest wyłączone.".into());
    }
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let name: String = tx
        .query_row(
            "SELECT c.name FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.user_id=?2 AND o.character_id=?3",
            params![guild_id, user_id, character_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "Nie posiadasz tej postaci.".to_string())?;
    let changed = tx
        .execute(
            "DELETE FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild_id, user_id, character_id],
        )
        .map_err(|err| err.to_string())?;
    if changed == 0 {
        return Err("Nie posiadasz tej postaci.".into());
    }
    tx.execute(
        "DELETE FROM trade_items WHERE direction='offer' AND character_id=?1 AND trade_id IN (SELECT id FROM trades WHERE guild_id=?2 AND from_user_id=?3 AND status='draft')",
        params![character_id, guild_id, user_id],
    )
    .ok();
    tx.execute(
        "DELETE FROM trade_items WHERE direction='request' AND character_id=?1 AND trade_id IN (SELECT id FROM trades WHERE guild_id=?2 AND to_user_id=?3 AND status='draft')",
        params![character_id, guild_id, user_id],
    )
    .ok();
    tx.execute(
        "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,?3,'released',?4)",
        params![guild_id, character_id, user_id, now],
    )
    .ok();
    let rewarded = add_crystals_tx(
        &tx,
        guild_id,
        user_id,
        settings.release_crystals.max(0),
        "release",
        &character_id.to_string(),
        now,
    )
    .unwrap_or(0);
    if rewarded > 0 {
        tx.execute(
            "INSERT OR IGNORE INTO release_rewards(guild_id, user_id, character_id, created_at) VALUES (?1,?2,?3,?4)",
            params![guild_id, user_id, character_id, now],
        )
        .ok();
    }
    tx.commit().map_err(|err| err.to_string())?;
    Ok((name, rewarded))
}

pub fn pity_state(guild_id: &str, user_id: &str) -> (i64, i64, i64) {
    let Some(db) = db() else { return (0, 0, 0) };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT epic_counter, legendary_counter, total_rolls FROM pity_counters WHERE guild_id=?1 AND user_id=?2",
        params![guild_id, user_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .unwrap_or((0, 0, 0))
}

pub fn evaluate_achievements(
    guild_id: &str,
    user_id: &str,
    now: i64,
) -> Vec<(String, String, i64)> {
    let Some(db) = db() else { return Vec::new() };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = conn.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return Vec::new();
    };
    let count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let legendaries: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.user_id=?2 AND c.rarity='legendary'",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let series_max: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(cnt),0) FROM (SELECT COUNT(*) AS cnt FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.user_id=?2 AND c.series<>'' GROUP BY c.series)",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let trades: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM trades WHERE guild_id=?1 AND (from_user_id=?2 OR to_user_id=?2) AND status='completed'",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let (_, _, total_rolls) = tx
        .query_row(
            "SELECT epic_counter, legendary_counter, total_rolls FROM pity_counters WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)),
        )
        .unwrap_or((0, 0, 0));
    let max_bond: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(bond_xp),0) FROM character_bonds WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let earned: Vec<bool> = vec![
        count >= 1,
        count >= 10,
        count >= 25,
        count >= 50,
        count >= 100,
        legendaries >= 1,
        legendaries >= 5,
        series_max >= 5,
        trades >= 1,
        total_rolls >= 100,
        total_rolls >= 1000,
        bond_level(max_bond) >= 10,
    ];
    let mut unlocked = Vec::new();
    for (index, (key, label, description, reward)) in ACHIEVEMENTS.iter().enumerate() {
        if !earned.get(index).copied().unwrap_or(false) {
            continue;
        }
        let changed = tx
            .execute(
                "INSERT OR IGNORE INTO collection_achievements(guild_id, user_id, achievement, unlocked_at) VALUES (?1,?2,?3,?4)",
                params![guild_id, user_id, key, now],
            )
            .unwrap_or(0);
        if changed > 0 {
            let _ = add_crystals_tx(&tx, guild_id, user_id, *reward, "achievement", key, now);
            unlocked.push((key.to_string(), format!("{label}: {description}"), *reward));
        }
    }
    let _ = tx.commit();
    unlocked
}

pub fn achievements_view(guild_id: &str, user_id: &str) -> Vec<AchievementRow> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    ACHIEVEMENTS
        .iter()
        .map(|(key, label, description, reward)| {
            let unlocked_at: Option<i64> = conn
                .query_row(
                    "SELECT unlocked_at FROM collection_achievements WHERE guild_id=?1 AND user_id=?2 AND achievement=?3",
                    params![guild_id, user_id, key],
                    |row| row.get(0),
                )
                .optional()
                .ok()
                .flatten();
            AchievementRow {
                key: key.to_string(),
                label: label.to_string(),
                description: description.to_string(),
                reward_crystals: *reward,
                unlocked_at,
            }
        })
        .collect()
}

pub fn crystal_history(
    guild_id: &str,
    user_id: &str,
    limit: usize,
) -> Vec<(i64, String, i64, String, i64)> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(
        "SELECT amount, reason, ref, created_at, id FROM crystal_transactions WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT ?3",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, user_id, limit as i64], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

// ------------------------------------------------------------------ wishlists

pub fn wishlist_add(
    guild_id: &str,
    user_id: &str,
    character_id: i64,
    limit: i64,
    now: i64,
) -> Result<(), String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM wishlists WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM wishlists WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild_id, user_id, character_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if exists > 0 {
        return Err("Ta postać jest już na Twojej liście życzeń.".into());
    }
    if count >= limit {
        return Err(format!("Limit listy życzeń to **{limit}** postaci."));
    }
    conn.execute(
        "INSERT INTO wishlists(guild_id, user_id, character_id, added_at, notify) VALUES (?1,?2,?3,?4,1)",
        params![guild_id, user_id, character_id, now],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

pub fn wishlist_remove(guild_id: &str, user_id: &str, character_id: i64) -> bool {
    let Some(db) = db() else { return false };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "DELETE FROM wishlists WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
        params![guild_id, user_id, character_id],
    )
    .map(|changed| changed > 0)
    .unwrap_or(false)
}

pub fn wishlist_entries(guild_id: &str, user_id: &str) -> Vec<(CharacterRow, i64, bool)> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(&format!(
        "SELECT {CHAR_COLS_C}, w.added_at, w.notify FROM wishlists w JOIN characters c ON c.character_id=w.character_id WHERE w.guild_id=?1 AND w.user_id=?2 ORDER BY c.rarity DESC, c.name"
    )) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, user_id], |row| {
        Ok((
            row_to_character(row)?,
            row.get(16)?,
            row.get::<_, i64>(17)? != 0,
        ))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn wishlist_toggle_notify(guild_id: &str, user_id: &str) -> bool {
    let Some(db) = db() else { return false };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let current: i64 = conn
        .query_row(
            "SELECT COALESCE(MIN(notify),1) FROM wishlists WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| row.get(0),
        )
        .unwrap_or(1);
    let next = if current != 0 { 0 } else { 1 };
    conn.execute(
        "UPDATE wishlists SET notify=?3 WHERE guild_id=?1 AND user_id=?2",
        params![guild_id, user_id, next],
    )
    .ok();
    next != 0
}

pub fn wishlist_fans(guild_id: &str, character_id: i64) -> Vec<String> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(
        "SELECT user_id FROM wishlists WHERE guild_id=?1 AND character_id=?2 AND notify=1",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, character_id], |row| row.get(0))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

// ------------------------------------------------------------------ trades

pub fn trade_create(
    guild_id: &str,
    from_user_id: &str,
    to_user_id: &str,
    offered_crystals: i64,
    requested_crystals: i64,
    now: i64,
) -> Result<TradeRow, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let expires = now + 900;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "INSERT INTO trades(id, guild_id, from_user_id, to_user_id, status, offered_crystals, requested_crystals, created_at, updated_at, expires_at) VALUES (?1,?2,?3,?4,'draft',?5,?6,?7,?7,?8)",
        params![
            id,
            guild_id,
            from_user_id,
            to_user_id,
            offered_crystals.max(0),
            requested_crystals.max(0),
            now,
            expires
        ],
    )
    .map_err(|err| err.to_string())?;
    Ok(TradeRow {
        id,
        guild_id: guild_id.to_string(),
        from_user_id: from_user_id.to_string(),
        to_user_id: to_user_id.to_string(),
        status: "draft".into(),
        offered_crystals: offered_crystals.max(0),
        requested_crystals: requested_crystals.max(0),
        created_at: now,
        updated_at: now,
        expires_at: expires,
        message_id: None,
    })
}

pub fn trade_get(id: &str) -> Option<TradeRow> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT id,guild_id,from_user_id,to_user_id,status,offered_crystals,requested_crystals,created_at,updated_at,expires_at,message_id FROM trades WHERE id=?1",
        params![id],
        |row| {
            Ok(TradeRow {
                id: row.get(0)?,
                guild_id: row.get(1)?,
                from_user_id: row.get(2)?,
                to_user_id: row.get(3)?,
                status: row.get(4)?,
                offered_crystals: row.get(5)?,
                requested_crystals: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
                expires_at: row.get(9)?,
                message_id: row.get(10)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

pub fn trade_items(trade_id: &str) -> Vec<TradeItem> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(
        "SELECT ti.trade_id, ti.character_id, ti.direction, c.name, c.rarity, c.value FROM trade_items ti JOIN characters c ON c.character_id=ti.character_id WHERE ti.trade_id=?1 ORDER BY ti.direction, c.name",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![trade_id], |row| {
        Ok(TradeItem {
            trade_id: row.get(0)?,
            character_id: row.get(1)?,
            direction: row.get(2)?,
            name: row.get(3)?,
            rarity: row.get(4)?,
            value: row.get(5)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn trade_add_items(
    trade_id: &str,
    user_id: &str,
    direction: &str,
    character_ids: &[i64],
) -> Result<(), String> {
    let Some(trade) = trade_get(trade_id) else {
        return Err("Nie znaleziono oferty.".into());
    };
    if trade.status != "draft" {
        return Err("Oferta została już wysłana.".into());
    }
    let expected_owner = if direction == "offer" {
        &trade.from_user_id
    } else {
        &trade.to_user_id
    };
    if user_id != expected_owner {
        return Err("Nie możesz zmieniać tej części oferty.".into());
    }
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    for character_id in character_ids {
        let owns: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
                params![trade.guild_id, expected_owner, character_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if owns == 0 {
            return Err("Nie posiadasz wybranej postaci.".into());
        }
        let in_other: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM trade_items WHERE trade_id=?1 AND character_id=?2 AND direction<>?3",
                params![trade_id, character_id, direction],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if in_other > 0 {
            return Err("Ta postać jest już w drugiej części oferty.".into());
        }
        conn.execute(
            "INSERT OR IGNORE INTO trade_items(trade_id, character_id, direction) VALUES (?1,?2,?3)",
            params![trade_id, character_id, direction],
        )
        .map_err(|err| err.to_string())?;
    }
    conn.execute(
        "UPDATE trades SET updated_at=?2, status='draft' WHERE id=?1",
        params![trade_id, now_epoch()],
    )
    .ok();
    Ok(())
}

pub fn trade_send(trade_id: &str, user_id: &str, now: i64) -> Result<TradeRow, String> {
    let Some(mut trade) = trade_get(trade_id) else {
        return Err("Nie znaleziono oferty.".into());
    };
    if trade.from_user_id != user_id {
        return Err("Tylko autor oferty może ją wysłać.".into());
    }
    let items = trade_items(trade_id);
    let offered = items
        .iter()
        .filter(|item| item.direction == "offer")
        .count();
    let requested = items
        .iter()
        .filter(|item| item.direction == "request")
        .count();
    if offered == 0
        && requested == 0
        && trade.offered_crystals == 0
        && trade.requested_crystals == 0
    {
        return Err("Dodaj przynajmniej jedną postać lub kryształy.".into());
    }
    if trade.status != "draft" {
        return Err("Oferta nie jest już szkicem.".into());
    }
    if trade.offered_crystals > wallet_balance(&trade.guild_id, &trade.from_user_id) {
        return Err("Nie masz wystarczającej liczby kryształów na ofertę.".into());
    }
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let changed = conn
        .execute(
            "UPDATE trades SET status='pending', updated_at=?2, expires_at=?3 WHERE id=?1 AND status='draft'",
            params![trade_id, now, now + 900],
        )
        .unwrap_or(0);
    if changed == 0 {
        return Err("Nie udało się wysłać oferty.".into());
    }
    trade.status = "pending".into();
    trade.updated_at = now;
    trade.expires_at = now + 900;
    Ok(trade)
}

pub enum TradeActionOutcome {
    Updated(TradeRow, String),
    Error(String),
}

pub fn trade_target_accept(trade_id: &str, user_id: &str, now: i64) -> TradeActionOutcome {
    let Some(trade) = trade_get(trade_id) else {
        return TradeActionOutcome::Error("Nie znaleziono oferty.".into());
    };
    if trade.to_user_id != user_id {
        return TradeActionOutcome::Error("Ta oferta nie jest skierowana do Ciebie.".into());
    }
    if trade.expires_at <= now {
        let _ = trade_set_status(trade_id, "expired");
        return TradeActionOutcome::Error("Oferta wygasła.".into());
    }
    if trade.status != "pending" {
        return TradeActionOutcome::Error("Oferta nie oczekuje na akceptację.".into());
    }
    match trade_set_status(trade_id, "target_accepted") {
        Ok(true) => TradeActionOutcome::Updated(
            trade_get(trade_id).unwrap_or(trade),
            "Odbiorca zaakceptował ofertę. Teraz autor oferty musi potwierdzić finalizację.".into(),
        ),
        _ => TradeActionOutcome::Error("Nie udało się zaakceptować oferty.".into()),
    }
}

pub fn trade_set_status(trade_id: &str, status: &str) -> Result<bool, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "UPDATE trades SET status=?2, updated_at=?3 WHERE id=?1",
        params![trade_id, status, now_epoch()],
    )
    .map(|changed| changed > 0)
    .map_err(|err| err.to_string())
}

pub fn trade_finalize(trade_id: &str, user_id: &str, now: i64) -> Result<TradeRow, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let trade = tx
        .query_row(
            "SELECT id,guild_id,from_user_id,to_user_id,status,offered_crystals,requested_crystals,created_at,updated_at,expires_at,message_id FROM trades WHERE id=?1",
            params![trade_id],
            |row| {
                Ok(TradeRow {
                    id: row.get(0)?,
                    guild_id: row.get(1)?,
                    from_user_id: row.get(2)?,
                    to_user_id: row.get(3)?,
                    status: row.get(4)?,
                    offered_crystals: row.get(5)?,
                    requested_crystals: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                    expires_at: row.get(9)?,
                    message_id: row.get(10)?,
                })
            },
        )
        .optional()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "Nie znaleziono oferty.".to_string())?;
    if trade.from_user_id != user_id {
        return Err("Tylko autor oferty może potwierdzić finalizację.".into());
    }
    if trade.status != "target_accepted" {
        return Err("Oferta nie została jeszcze zaakceptowana przez odbiorcę.".into());
    }
    let items: Vec<(i64, String)> = {
        let mut stmt = tx
            .prepare("SELECT character_id, direction FROM trade_items WHERE trade_id=?1")
            .map_err(|err| err.to_string())?;
        stmt.query_map(params![trade_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    };
    let offered: Vec<i64> = items
        .iter()
        .filter(|(_, d)| d == "offer")
        .map(|(id, _)| *id)
        .collect();
    let requested: Vec<i64> = items
        .iter()
        .filter(|(_, d)| d == "request")
        .map(|(id, _)| *id)
        .collect();
    for char_id in &offered {
        let owns: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
                params![trade.guild_id, trade.from_user_id, char_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if owns == 0 {
            return Err("Autor oferty nie posiada już oferowanej postaci.".into());
        }
    }
    for char_id in &requested {
        let owns: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
                params![trade.guild_id, trade.to_user_id, char_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if owns == 0 {
            return Err("Odbiorca nie posiada już oczekiwanej postaci.".into());
        }
    }
    if trade.offered_crystals > 0 {
        let balance: i64 = tx
            .query_row(
                "SELECT balance FROM crystal_wallets WHERE guild_id=?1 AND user_id=?2",
                params![trade.guild_id, trade.from_user_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if balance < trade.offered_crystals {
            return Err("Autor oferty nie ma wystarczającej liczby kryształów.".into());
        }
    }
    if trade.requested_crystals > 0 {
        let balance: i64 = tx
            .query_row(
                "SELECT balance FROM crystal_wallets WHERE guild_id=?1 AND user_id=?2",
                params![trade.guild_id, trade.to_user_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if balance < trade.requested_crystals {
            return Err("Odbiorca nie ma wystarczającej liczby kryształów.".into());
        }
    }
    for char_id in &offered {
        tx.execute(
            "DELETE FROM ownership WHERE guild_id=?1 AND character_id=?2",
            params![trade.guild_id, char_id],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO ownership(guild_id, character_id, user_id, claimed_at, favorite, tradeable) VALUES (?1,?2,?3,?4,0,1)",
            params![trade.guild_id, char_id, trade.to_user_id, now],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO character_bonds(guild_id, user_id, character_id, bond_xp, last_bond_at) VALUES (?1,?2,?3,0,0)",
            params![trade.guild_id, trade.to_user_id, char_id],
        )
        .ok();
        tx.execute(
            "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,?4,'trade',?5)",
            params![trade.guild_id, char_id, trade.to_user_id, trade.from_user_id, now],
        )
        .ok();
    }
    for char_id in &requested {
        tx.execute(
            "DELETE FROM ownership WHERE guild_id=?1 AND character_id=?2",
            params![trade.guild_id, char_id],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO ownership(guild_id, character_id, user_id, claimed_at, favorite, tradeable) VALUES (?1,?2,?3,?4,0,1)",
            params![trade.guild_id, char_id, trade.from_user_id, now],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO character_bonds(guild_id, user_id, character_id, bond_xp, last_bond_at) VALUES (?1,?2,?3,0,0)",
            params![trade.guild_id, trade.from_user_id, char_id],
        )
        .ok();
        tx.execute(
            "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,?4,'trade',?5)",
            params![trade.guild_id, char_id, trade.from_user_id, trade.to_user_id, now],
        )
        .ok();
    }
    if trade.offered_crystals > 0 {
        tx.execute(
            "UPDATE crystal_wallets SET balance=balance-?3 WHERE guild_id=?1 AND user_id=?2",
            params![trade.guild_id, trade.from_user_id, trade.offered_crystals],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO crystal_wallets(guild_id, user_id, balance) VALUES (?1,?2,?3)
             ON CONFLICT(guild_id, user_id) DO UPDATE SET balance=balance+?3",
            params![trade.guild_id, trade.to_user_id, trade.offered_crystals],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO crystal_transactions(guild_id, user_id, amount, reason, ref, created_at) VALUES (?1,?2,?3,'trade',?4,?5)",
            params![trade.guild_id, trade.from_user_id, -trade.offered_crystals, trade_id, now],
        )
        .ok();
        tx.execute(
            "INSERT INTO crystal_transactions(guild_id, user_id, amount, reason, ref, created_at) VALUES (?1,?2,?3,'trade',?4,?5)",
            params![trade.guild_id, trade.to_user_id, trade.offered_crystals, trade_id, now],
        )
        .ok();
    }
    if trade.requested_crystals > 0 {
        tx.execute(
            "UPDATE crystal_wallets SET balance=balance-?3 WHERE guild_id=?1 AND user_id=?2",
            params![trade.guild_id, trade.to_user_id, trade.requested_crystals],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO crystal_wallets(guild_id, user_id, balance) VALUES (?1,?2,?3)
             ON CONFLICT(guild_id, user_id) DO UPDATE SET balance=balance+?3",
            params![trade.guild_id, trade.from_user_id, trade.requested_crystals],
        )
        .map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO crystal_transactions(guild_id, user_id, amount, reason, ref, created_at) VALUES (?1,?2,?3,'trade',?4,?5)",
            params![trade.guild_id, trade.to_user_id, -trade.requested_crystals, trade_id, now],
        )
        .ok();
        tx.execute(
            "INSERT INTO crystal_transactions(guild_id, user_id, amount, reason, ref, created_at) VALUES (?1,?2,?3,'trade',?4,?5)",
            params![trade.guild_id, trade.from_user_id, trade.requested_crystals, trade_id, now],
        )
        .ok();
    }
    tx.execute(
        "UPDATE trades SET status='completed', updated_at=?2 WHERE id=?1",
        params![trade_id, now],
    )
    .map_err(|err| err.to_string())?;
    tx.commit().map_err(|err| err.to_string())?;
    drop(conn);
    let _ = evaluate_achievements(&trade.guild_id, &trade.from_user_id, now);
    let _ = evaluate_achievements(&trade.guild_id, &trade.to_user_id, now);
    trade_get(trade_id).ok_or_else(|| "Nie znaleziono oferty po finalizacji.".into())
}

pub fn active_trades_for(guild_id: &str, user_id: &str, now: i64) -> Vec<TradeRow> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "UPDATE trades SET status='expired', updated_at=?3 WHERE guild_id=?1 AND status IN ('pending','target_accepted') AND expires_at<=?3",
        params![guild_id, now],
    )
    .ok();
    let Ok(mut stmt) = conn.prepare(
        "SELECT id,guild_id,from_user_id,to_user_id,status,offered_crystals,requested_crystals,created_at,updated_at,expires_at,message_id FROM trades WHERE guild_id=?1 AND (from_user_id=?2 OR to_user_id=?2) AND status IN ('pending','target_accepted') ORDER BY updated_at DESC LIMIT 10",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, user_id], |row| {
        Ok(TradeRow {
            id: row.get(0)?,
            guild_id: row.get(1)?,
            from_user_id: row.get(2)?,
            to_user_id: row.get(3)?,
            status: row.get(4)?,
            offered_crystals: row.get(5)?,
            requested_crystals: row.get(6)?,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
            expires_at: row.get(9)?,
            message_id: row.get(10)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn cancel_all_trades(guild_id: &str) -> usize {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "UPDATE trades SET status='cancelled', updated_at=?2 WHERE guild_id=?1 AND status IN ('draft','pending','target_accepted')",
        params![guild_id, now_epoch()],
    )
    .unwrap_or(0)
}

// ------------------------------------------------------------------ leaderboards

pub fn leaderboard(guild_id: &str, kind: &str, period: &str) -> Vec<LeaderboardRow> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_epoch();
    let cutoff = match period {
        "weekly" => now - 7 * 86400,
        "monthly" => now - 30 * 86400,
        _ => 0,
    };
    let sql = match kind {
        "value" => "SELECT o.user_id, SUM(c.value), COUNT(*) FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.claimed_at>=?2 GROUP BY o.user_id ORDER BY 2 DESC LIMIT 25".to_string(),
        "legendary" => "SELECT o.user_id, SUM(CASE WHEN c.rarity='legendary' THEN 1 ELSE 0 END), COUNT(*) FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.claimed_at>=?2 GROUP BY o.user_id HAVING 2>0 ORDER BY 2 DESC, 3 DESC LIMIT 25".to_string(),
        "trades" => "SELECT user_id, COUNT(*), 0 FROM (SELECT from_user_id AS user_id FROM trades WHERE guild_id=?1 AND status='completed' AND updated_at>=?2 UNION ALL SELECT to_user_id FROM trades WHERE guild_id=?1 AND status='completed' AND updated_at>=?2) GROUP BY user_id ORDER BY 2 DESC LIMIT 25".to_string(),
        "bond" => "SELECT b.user_id, MAX(b.bond_xp), MAX(c.value) FROM character_bonds b JOIN ownership o ON o.guild_id=b.guild_id AND o.user_id=b.user_id AND o.character_id=b.character_id JOIN characters c ON c.character_id=b.character_id WHERE b.guild_id=?1 AND o.claimed_at>=?2 GROUP BY b.user_id ORDER BY 2 DESC LIMIT 25".to_string(),
        _ => "SELECT user_id, COUNT(*), COALESCE(SUM(value),0) FROM (SELECT o.user_id AS user_id, c.value AS value FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.claimed_at>=?2) GROUP BY user_id ORDER BY 2 DESC LIMIT 25".to_string(),
    };
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, cutoff], |row| {
        Ok(LeaderboardRow {
            user_id: row.get(0)?,
            value: row.get(1)?,
            extra: row.get(2)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

// ------------------------------------------------------------------ admin / audit

pub fn audit_record_db(
    guild_id: &str,
    actor_id: &str,
    action: &str,
    target: &str,
    reason: &str,
    detail: &str,
    now: i64,
) {
    if let Some(db) = db() {
        let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
        let _ = conn.execute(
            "INSERT INTO collection_audit(guild_id, actor_id, action, target, reason, detail, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![guild_id, actor_id, action, target, reason, detail, now],
        );
    }
    crate::web::stores::audit_record(
        guild_id,
        actor_id,
        &format!("collection.{action}"),
        "anime-collection",
        Some(target),
        None,
        Some(detail),
        Some("success"),
        Some(reason),
    );
}

pub fn audit_list(guild_id: &str, limit: usize) -> Vec<AuditRow> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = conn.prepare(
        "SELECT id,guild_id,actor_id,action,target,reason,detail,created_at FROM collection_audit WHERE guild_id=?1 ORDER BY id DESC LIMIT ?2",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild_id, limit as i64], |row| {
        Ok(AuditRow {
            id: row.get(0)?,
            guild_id: row.get(1)?,
            actor_id: row.get(2)?,
            action: row.get(3)?,
            target: row.get(4)?,
            reason: row.get(5)?,
            detail: row.get(6)?,
            created_at: row.get(7)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn admin_stats(guild_id: &str) -> Value {
    let Some(db) = db() else { return Value::Null };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let scalar = |sql: &str| -> i64 {
        conn.query_row(sql, params![guild_id], |row| row.get(0))
            .unwrap_or(0)
    };
    serde_json::json!({
        "characters": scalar("SELECT COUNT(*) FROM characters"),
        "blockedCharacters": scalar("SELECT COUNT(*) FROM characters WHERE blocked=1"),
        "ownerships": scalar("SELECT COUNT(*) FROM ownership WHERE guild_id=?1"),
        "activeRolls": scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='open' AND expires_at>strftime('%s','now')"),
        "totalRolls": conn.query_row("SELECT COALESCE(SUM(total_rolls),0) FROM pity_counters WHERE guild_id=?1", params![guild_id], |r| r.get::<_, i64>(0)).unwrap_or(0),
        "activeTrades": scalar("SELECT COUNT(*) FROM trades WHERE guild_id=?1 AND status IN ('draft','pending','target_accepted')"),
        "completedTrades": scalar("SELECT COUNT(*) FROM trades WHERE guild_id=?1 AND status='completed'"),
        "blockedUsers": scalar("SELECT COUNT(*) FROM blocked_users WHERE guild_id=?1"),
        "migrationConflicts": scalar("SELECT COUNT(*) FROM migration_conflicts WHERE guild_id=?1"),
        "totalCrystals": conn.query_row("SELECT COALESCE(SUM(balance),0) FROM crystal_wallets WHERE guild_id=?1", params![guild_id], |r| r.get::<_, i64>(0)).unwrap_or(0),
    })
}

pub fn admin_reset_limits(guild_id: &str, user_id: &str, now: i64) {
    if let Some(db) = db() {
        let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
        let _ = conn.execute(
            "DELETE FROM user_roll_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
        );
        let _ = conn.execute(
            "DELETE FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
        );
        let _ = conn.execute(
            "UPDATE active_rolls SET status='expired' WHERE guild_id=?1 AND user_id=?2 AND status='open'",
            params![guild_id, user_id],
        );
        let _ = now;
    }
}

pub fn admin_grant_rolls(guild_id: &str, user_id: &str, amount: i64) {
    if let Some(db) = db() {
        let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
        let _ = conn.execute(
            "INSERT INTO user_roll_limits(guild_id, user_id, hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until) VALUES (?1,?2,'',0,?3,0,0)
             ON CONFLICT(guild_id, user_id) DO UPDATE SET bonus_rolls=bonus_rolls+?3",
            params![guild_id, user_id, amount.max(0)],
        );
    }
}

pub fn admin_change_owner(
    guild_id: &str,
    character_id: i64,
    new_user_id: &str,
    actor_id: &str,
    now: i64,
) -> Result<String, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let name: String = tx
        .query_row(
            "SELECT name FROM characters WHERE character_id=?1",
            params![character_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "Nie znaleziono postaci.".to_string())?;
    let previous: Option<String> = tx
        .query_row(
            "SELECT user_id FROM ownership WHERE guild_id=?1 AND character_id=?2",
            params![guild_id, character_id],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    tx.execute(
        "INSERT INTO ownership(guild_id, character_id, user_id, claimed_at, favorite, tradeable) VALUES (?1,?2,?3,?4,0,1)
         ON CONFLICT(guild_id, character_id) DO UPDATE SET user_id=excluded.user_id, claimed_at=excluded.claimed_at",
        params![guild_id, character_id, new_user_id, now],
    )
    .map_err(|err| err.to_string())?;
    tx.execute(
        "INSERT OR IGNORE INTO character_bonds(guild_id, user_id, character_id, bond_xp, last_bond_at) VALUES (?1,?2,?3,0,0)",
        params![guild_id, new_user_id, character_id],
    )
    .ok();
    tx.execute(
        "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,?4,'admin_transfer',?5)",
        params![guild_id, character_id, new_user_id, previous, now],
    )
    .ok();
    tx.commit().map_err(|err| err.to_string())?;
    let _ = actor_id;
    Ok(name)
}

pub fn admin_remove_ownership(
    guild_id: &str,
    character_id: i64,
    now: i64,
) -> Result<Option<String>, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let previous: Option<String> = conn
        .query_row(
            "SELECT user_id FROM ownership WHERE guild_id=?1 AND character_id=?2",
            params![guild_id, character_id],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(owner) = previous else {
        return Ok(None);
    };
    conn.execute(
        "DELETE FROM ownership WHERE guild_id=?1 AND character_id=?2",
        params![guild_id, character_id],
    )
    .map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT INTO ownership_history(guild_id, character_id, user_id, from_user_id, action, created_at) VALUES (?1,?2,?3,?3,'admin_released',?4)",
        params![guild_id, character_id, owner, now],
    )
    .ok();
    Ok(Some(owner))
}

pub fn admin_block_character(character_id: i64, blocked: bool) -> Result<String, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let name: String = conn
        .query_row(
            "SELECT name FROM characters WHERE character_id=?1",
            params![character_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "Nie znaleziono postaci.".to_string())?;
    conn.execute(
        "UPDATE characters SET blocked=?2 WHERE character_id=?1",
        params![character_id, blocked as i64],
    )
    .map_err(|err| err.to_string())?;
    Ok(name)
}

pub fn admin_block_user(
    guild_id: &str,
    user_id: &str,
    blocked: bool,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    if blocked {
        conn.execute(
            "INSERT INTO blocked_users(guild_id, user_id, reason, blocked_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(guild_id, user_id) DO UPDATE SET reason=excluded.reason, blocked_at=excluded.blocked_at",
            params![guild_id, user_id, reason, now],
        )
        .map_err(|err| err.to_string())?;
    } else {
        conn.execute(
            "DELETE FROM blocked_users WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[allow(clippy::collapsible_if)]
pub fn dashboard_data(guild_id: &str) -> Value {
    let Some(db) = db() else {
        return Value::Null;
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let mut characters = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT character_id,name,series,rarity,value,favourites,gender,blocked,updated_at FROM characters ORDER BY favourites DESC LIMIT 250",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "name": row.get::<_, String>(1)?,
                "series": row.get::<_, String>(2)?,
                "rarity": row.get::<_, String>(3)?,
                "value": row.get::<_, i64>(4)?,
                "favourites": row.get::<_, i64>(5)?,
                "gender": row.get::<_, String>(6)?,
                "blocked": row.get::<_, i64>(7)? != 0,
                "updatedAt": row.get::<_, i64>(8)?,
            }))
        }) {
            characters.extend(rows.flatten());
        }
    }
    let mut ownerships = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT o.character_id,o.user_id,c.name,c.rarity,c.value,c.series,o.claimed_at,o.favorite,
                COALESCE(b.bond_xp,0) FROM ownership o JOIN characters c ON c.character_id=o.character_id
         LEFT JOIN character_bonds b ON b.guild_id=o.guild_id AND b.user_id=o.user_id AND b.character_id=o.character_id
         WHERE o.guild_id=?1 ORDER BY o.claimed_at DESC LIMIT 250",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            let xp: i64 = row.get(8)?;
            Ok(serde_json::json!({
                "characterId": row.get::<_, i64>(0)?,
                "userId": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "rarity": row.get::<_, String>(3)?,
                "value": row.get::<_, i64>(4)?,
                "series": row.get::<_, String>(5)?,
                "claimedAt": row.get::<_, i64>(6)?,
                "favorite": row.get::<_, i64>(7)? != 0,
                "bondXp": xp,
                "bondLevel": bond_level(xp),
            }))
        }) {
            ownerships.extend(rows.flatten());
        }
    }
    let mut rolls = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT roll_id,user_id,character_id,rarity,filter_type,created_at,expires_at,status,claimed_by FROM active_rolls WHERE guild_id=?1 ORDER BY created_at DESC LIMIT 100",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            Ok(serde_json::json!({
                "rollId": row.get::<_, String>(0)?,
                "userId": row.get::<_, String>(1)?,
                "characterId": row.get::<_, i64>(2)?,
                "rarity": row.get::<_, String>(3)?,
                "filterType": row.get::<_, String>(4)?,
                "createdAt": row.get::<_, i64>(5)?,
                "expiresAt": row.get::<_, i64>(6)?,
                "status": row.get::<_, String>(7)?,
                "claimedBy": row.get::<_, Option<String>>(8)?,
            }))
        }) {
            rolls.extend(rows.flatten());
        }
    }
    let mut trades = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id,from_user_id,to_user_id,status,offered_crystals,requested_crystals,created_at,updated_at,expires_at FROM trades WHERE guild_id=?1 ORDER BY created_at DESC LIMIT 100",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "from": row.get::<_, String>(1)?,
                "to": row.get::<_, String>(2)?,
                "status": row.get::<_, String>(3)?,
                "offeredCrystals": row.get::<_, i64>(4)?,
                "requestedCrystals": row.get::<_, i64>(5)?,
                "createdAt": row.get::<_, i64>(6)?,
                "updatedAt": row.get::<_, i64>(7)?,
                "expiresAt": row.get::<_, i64>(8)?,
            }))
        }) {
            trades.extend(rows.flatten());
        }
    }
    let mut economy = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT user_id,amount,reason,ref,created_at FROM crystal_transactions WHERE guild_id=?1 ORDER BY id DESC LIMIT 100",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            Ok(serde_json::json!({
                "userId": row.get::<_, String>(0)?,
                "amount": row.get::<_, i64>(1)?,
                "reason": row.get::<_, String>(2)?,
                "ref": row.get::<_, String>(3)?,
                "createdAt": row.get::<_, i64>(4)?,
            }))
        }) {
            economy.extend(rows.flatten());
        }
    }
    let achievements: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM collection_achievements WHERE guild_id=?1",
            params![guild_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let conflicts: Vec<Value> = migration_conflicts(guild_id)
        .into_iter()
        .map(|(id, users)| serde_json::json!({"characterId": id, "userIds": users}))
        .collect();
    let history: Vec<Value> = audit_list(guild_id, 100)
        .into_iter()
        .map(|row| serde_json::to_value(row).unwrap_or(Value::Null))
        .collect();
    serde_json::json!({
        "stats": admin_stats(guild_id),
        "settings": get_settings(guild_id),
        "characters": characters,
        "ownerships": ownerships,
        "rolls": rolls,
        "trades": trades,
        "economy": economy,
        "achievementUnlockCount": achievements,
        "achievementDefinitions": ACHIEVEMENTS.iter().map(|(key,label,description,reward)| serde_json::json!({"key": key, "label": label, "description": description, "reward": reward})).collect::<Vec<_>>(),
        "conflicts": conflicts,
        "history": history,
    })
}

pub fn export_json(guild_id: &str) -> Result<String, String> {
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let mut ownership = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT o.guild_id,o.character_id,o.user_id,o.claimed_at,o.favorite,o.tradeable,c.name,c.rarity,c.value,c.series
                 FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1",
            )
            .map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map(params![guild_id], |row| {
                Ok(serde_json::json!({
                    "guildId": row.get::<_, String>(0)?,
                    "characterId": row.get::<_, i64>(1)?,
                    "userId": row.get::<_, String>(2)?,
                    "claimedAt": row.get::<_, i64>(3)?,
                    "favorite": row.get::<_, i64>(4)? != 0,
                    "tradeable": row.get::<_, i64>(5)? != 0,
                    "name": row.get::<_, String>(6)?,
                    "rarity": row.get::<_, String>(7)?,
                    "value": row.get::<_, i64>(8)?,
                    "series": row.get::<_, String>(9)?,
                }))
            })
            .map_err(|err| err.to_string())?;
        ownership.extend(rows.flatten());
    }
    let payload = serde_json::json!({
        "exportedAt": now_epoch(),
        "guildId": guild_id,
        "settings": get_settings(guild_id),
        "ownership": ownership,
        "stats": admin_stats(guild_id),
        "audit": audit_list(guild_id, 200),
    });
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
    let path = db.data_dir.join("anime-collection-export.json");
    let _ = crate::storage::json::atomic_write(&path, text.as_bytes());
    Ok(path.display().to_string())
}
