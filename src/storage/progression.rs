#![allow(
    clippy::collapsible_if,
    clippy::needless_borrow,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::if_same_then_else,
    clippy::manual_range_contains,
    clippy::manual_clamp,
    clippy::unnecessary_sort_by,
    clippy::cloned_ref_to_slice_refs,
    clippy::possible_missing_else,
    clippy::useless_format,
    clippy::field_reassign_with_default
)]
use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{Datelike, TimeZone, Utc};
use chrono_tz::Europe::Warsaw;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage::economy as eco;

pub fn now() -> i64 {
    eco::now_epoch()
}
fn nid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn conn() -> Option<&'static Mutex<Connection>> {
    crate::storage::collection::shared_connection()
}
fn warsaw_day(now: i64) -> String {
    chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&Warsaw)
        .format("%Y-%m-%d")
        .to_string()
}

pub fn rarity_color(rarity: &str) -> u32 {
    match rarity {
        "mythic" => 0xEF4444,
        "limited" => 0xEC4899,
        "legendary" => 0xF59E0B,
        "epic" => 0xA855F7,
        "rare" => 0x3B82F6,
        "uncommon" => 0x22C55E,
        _ => 0x94A3B8,
    }
}
pub fn rarity_label(rarity: &str) -> &'static str {
    match rarity {
        "mythic" => "Mityczna",
        "limited" => "Limitowana",
        "legendary" => "Legendarna",
        "epic" => "Epicka",
        "rare" => "Rzadka",
        "uncommon" => "Niepospolita",
        _ => "Zwykła",
    }
}

pub fn qualified_message(content: &str) -> bool {
    let trimmed = content.trim();
    let len = trimmed.chars().count();
    if len < 5 || len > 2000 {
        return false;
    }
    let alnum: Vec<char> = trimmed.chars().filter(|c| c.is_alphanumeric()).collect();
    if alnum.len() < 4 {
        return false;
    }
    let unique: std::collections::HashSet<char> = alnum.iter().copied().collect();
    if alnum.len() > 8 && unique.len() <= 2 {
        return false;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if !words.is_empty()
        && words
            .iter()
            .all(|w| w.starts_with('@') || w.starts_with("<@"))
    {
        return false;
    }
    true
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS item_definitions (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL DEFAULT '', name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT 'general', item_type TEXT NOT NULL, rarity TEXT NOT NULL DEFAULT 'common',
    image TEXT NOT NULL DEFAULT '', emoji TEXT NOT NULL DEFAULT '', max_stack INTEGER NOT NULL DEFAULT 1,
    base_price INTEGER NOT NULL DEFAULT 0, sellable INTEGER NOT NULL DEFAULT 1, tradeable INTEGER NOT NULL DEFAULT 1,
    auctionable INTEGER NOT NULL DEFAULT 1, usable INTEGER NOT NULL DEFAULT 1, equippable INTEGER NOT NULL DEFAULT 0,
    removable INTEGER NOT NULL DEFAULT 1, expires_seconds INTEGER NOT NULL DEFAULT 0, requirements_json TEXT NOT NULL DEFAULT '{}',
    effects_json TEXT NOT NULL DEFAULT '[]', metadata_json TEXT NOT NULL DEFAULT '{}', active INTEGER NOT NULL DEFAULT 1,
    version INTEGER NOT NULL DEFAULT 1, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS item_definition_versions (
    definition_id TEXT NOT NULL, version INTEGER NOT NULL, snapshot_json TEXT NOT NULL, created_at INTEGER NOT NULL,
    PRIMARY KEY (definition_id, version)
);
CREATE TABLE IF NOT EXISTS inventory_entries (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, definition_id TEXT NOT NULL, quantity INTEGER NOT NULL DEFAULT 0 CHECK (quantity >= 0),
    reserved INTEGER NOT NULL DEFAULT 0 CHECK (reserved >= 0), updated_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id, definition_id)
);
CREATE TABLE IF NOT EXISTS item_instances (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, definition_id TEXT NOT NULL,
    equipped INTEGER NOT NULL DEFAULT 0, expires_at INTEGER NOT NULL DEFAULT 0, metadata_json TEXT NOT NULL DEFAULT '{}', created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_item_instances_user ON item_instances(guild_id, user_id);
CREATE TABLE IF NOT EXISTS inventory_reservations (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, definition_id TEXT NOT NULL, quantity INTEGER NOT NULL,
    kind TEXT NOT NULL, ref_id TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'active', expires_at INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS inventory_transactions (
    id INTEGER PRIMARY KEY AUTOINCREMENT, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, definition_id TEXT NOT NULL,
    amount INTEGER NOT NULL, kind TEXT NOT NULL, module TEXT NOT NULL DEFAULT '', reason TEXT NOT NULL DEFAULT '', ref TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS active_effects (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, effect_type TEXT NOT NULL, value REAL NOT NULL DEFAULT 0,
    source TEXT NOT NULL DEFAULT '', item_id TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, expires_at INTEGER NOT NULL DEFAULT 0,
    metadata_json TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX IF NOT EXISTS idx_active_effects_user ON active_effects(guild_id, user_id, expires_at);
CREATE TABLE IF NOT EXISTS auctions (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, seller_id TEXT NOT NULL, source_type TEXT NOT NULL, source_id TEXT NOT NULL,
    quantity INTEGER NOT NULL DEFAULT 1, item_name TEXT NOT NULL, rarity TEXT NOT NULL DEFAULT 'common', image TEXT NOT NULL DEFAULT '',
    starting_price INTEGER NOT NULL, current_price INTEGER NOT NULL, min_price INTEGER NOT NULL DEFAULT 0, buy_now INTEGER NOT NULL DEFAULT 0,
    min_increment INTEGER NOT NULL DEFAULT 1, fee_percent REAL NOT NULL DEFAULT 5.0, status TEXT NOT NULL DEFAULT 'ACTIVE',
    current_bidder_id TEXT, bid_count INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, ends_at INTEGER NOT NULL,
    original_ends_at INTEGER NOT NULL, extended_seconds INTEGER NOT NULL DEFAULT 0, max_extension_seconds INTEGER NOT NULL DEFAULT 1800,
    anti_sniping INTEGER NOT NULL DEFAULT 1, auto_bid_enabled INTEGER NOT NULL DEFAULT 1, message_id TEXT, settled_at INTEGER NOT NULL DEFAULT 0,
    cancelled_reason TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_auctions_active ON auctions(guild_id, status, ends_at);
CREATE TABLE IF NOT EXISTS auction_bids (
    id INTEGER PRIMARY KEY AUTOINCREMENT, auction_id TEXT NOT NULL, user_id TEXT NOT NULL, amount INTEGER NOT NULL,
    max_auto INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS auction_watchlists (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, auction_id TEXT NOT NULL, created_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id, auction_id)
);
CREATE TABLE IF NOT EXISTS auction_settlements (
    id INTEGER PRIMARY KEY AUTOINCREMENT, auction_id TEXT NOT NULL UNIQUE, guild_id TEXT NOT NULL, seller_id TEXT NOT NULL,
    winner_id TEXT, final_price INTEGER NOT NULL DEFAULT 0, fee INTEGER NOT NULL DEFAULT 0, seller_amount INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS auction_auto_bids (
    auction_id TEXT NOT NULL, user_id TEXT NOT NULL, max_amount INTEGER NOT NULL, created_at INTEGER NOT NULL,
    PRIMARY KEY (auction_id, user_id)
);
CREATE TABLE IF NOT EXISTS quest_definitions (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL DEFAULT '', name TEXT NOT NULL, description TEXT NOT NULL, icon TEXT NOT NULL DEFAULT '📜',
    category TEXT NOT NULL DEFAULT 'general', difficulty TEXT NOT NULL DEFAULT 'easy', period_type TEXT NOT NULL DEFAULT 'DAILY',
    logic TEXT NOT NULL DEFAULT 'ALL', objectives_json TEXT NOT NULL, rewards_json TEXT NOT NULL DEFAULT '[]',
    weight INTEGER NOT NULL DEFAULT 1, requirements_json TEXT NOT NULL DEFAULT '{}', required_modules_json TEXT NOT NULL DEFAULT '[]',
    allowed_channels_json TEXT NOT NULL DEFAULT '[]', excluded_channels_json TEXT NOT NULL DEFAULT '[]',
    allowed_roles_json TEXT NOT NULL DEFAULT '[]', excluded_roles_json TEXT NOT NULL DEFAULT '[]',
    max_completions INTEGER NOT NULL DEFAULT 1, rerollable INTEGER NOT NULL DEFAULT 1, active INTEGER NOT NULL DEFAULT 1,
    optional INTEGER NOT NULL DEFAULT 0, starts_at INTEGER NOT NULL DEFAULT 0, ends_at INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 1, created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS quest_definition_versions (
    definition_id TEXT NOT NULL, version INTEGER NOT NULL, snapshot_json TEXT NOT NULL, created_at INTEGER NOT NULL,
    PRIMARY KEY (definition_id, version)
);
CREATE TABLE IF NOT EXISTS quest_assignments (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, period_key TEXT NOT NULL, definition_id TEXT NOT NULL,
    definition_version INTEGER NOT NULL DEFAULT 1, difficulty TEXT NOT NULL, mandatory INTEGER NOT NULL DEFAULT 1,
    objectives_json TEXT NOT NULL, rewards_json TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'active',
    assigned_at INTEGER NOT NULL, completed_at INTEGER NOT NULL DEFAULT 0, claimed_at INTEGER NOT NULL DEFAULT 0,
    reward_expires_at INTEGER NOT NULL DEFAULT 0, progress_json TEXT NOT NULL DEFAULT '{}'
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_quest_assign_unique ON quest_assignments(guild_id, user_id, period_key, definition_id);
CREATE TABLE IF NOT EXISTS quest_reward_claims (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, period_key TEXT NOT NULL, kind TEXT NOT NULL, ref TEXT NOT NULL, claimed_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL DEFAULT '{}', PRIMARY KEY (guild_id, user_id, period_key, kind, ref)
);
CREATE TABLE IF NOT EXISTS quest_streaks (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, current_streak INTEGER NOT NULL DEFAULT 0, longest_streak INTEGER NOT NULL DEFAULT 0,
    last_completed_day TEXT NOT NULL DEFAULT '', total_days INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS quest_rerolls (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, day_key TEXT NOT NULL, free_used INTEGER NOT NULL DEFAULT 0,
    extra_tickets INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (guild_id, user_id, day_key)
);
CREATE TABLE IF NOT EXISTS quest_schedules (
    guild_id TEXT NOT NULL, day_key TEXT NOT NULL, mode TEXT NOT NULL DEFAULT 'individual', set_json TEXT NOT NULL DEFAULT '[]',
    PRIMARY KEY (guild_id, day_key)
);
CREATE TABLE IF NOT EXISTS quest_settings (
    guild_id TEXT PRIMARY KEY, value_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS reward_bundles (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL DEFAULT '', name TEXT NOT NULL, rewards_json TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS processed_domain_events (
    guild_id TEXT NOT NULL, event_id TEXT NOT NULL, event_type TEXT NOT NULL, processed_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, event_id)
);
CREATE TABLE IF NOT EXISTS progression_settings (
    guild_id TEXT PRIMARY KEY, value_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS auction_status_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT, auction_id TEXT NOT NULL, guild_id TEXT NOT NULL,
    from_status TEXT NOT NULL DEFAULT '', to_status TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_auction_history_auction ON auction_status_history(auction_id);
CREATE TABLE IF NOT EXISTS progression_notifications (
    id INTEGER PRIMARY KEY AUTOINCREMENT, guild_id TEXT NOT NULL, user_id TEXT NOT NULL,
    kind TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', data_json TEXT NOT NULL DEFAULT '{}',
    read_at INTEGER NOT NULL DEFAULT 0, delivered_at INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_progression_notifications_user ON progression_notifications(guild_id, user_id, created_at);
CREATE TABLE IF NOT EXISTS progression_notification_preferences (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, dm_enabled INTEGER NOT NULL DEFAULT 1,
    watchlist_enabled INTEGER NOT NULL DEFAULT 1, price_alerts INTEGER NOT NULL DEFAULT 1, updated_at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS quest_event_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, event_type TEXT NOT NULL,
    amount REAL NOT NULL, event_id TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS auction_watch_notifications (
    auction_id TEXT NOT NULL, user_id TEXT NOT NULL, kind TEXT NOT NULL, created_at INTEGER NOT NULL,
    PRIMARY KEY (auction_id, user_id, kind)
);
"#;

pub fn init() -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak połączenia SQLite.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    seed_defaults(&mut guard);
    Ok(())
}

fn seed_defaults(conn: &mut Connection) {
    let now = now();
    let items: Vec<(
        &str,
        &str,
        &str,
        &str,
        &str,
        &str,
        &str,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        &str,
    )> = vec![
        (
            "xp_booster",
            "XP Booster",
            "Zwiększa zdobywane XP o 50% na 60 minut.",
            "booster",
            "booster",
            "uncommon",
            "⚡",
            250,
            1,
            1,
            1,
            1,
            1,
            0,
            1,
            3600,
            r#"[{"type":"GRANT_XP_BOOST","value":0.5,"duration":3600}]"#,
        ),
        (
            "money_booster",
            "Money Booster",
            "Zwiększa nagrody ekonomiczne za aktywność o 25% na 60 minut.",
            "booster",
            "booster",
            "uncommon",
            "💰",
            300,
            1,
            1,
            1,
            1,
            1,
            0,
            1,
            3600,
            r#"[{"type":"GRANT_MONEY_BOOST","value":0.25,"duration":3600}]"#,
        ),
        (
            "roll_ticket",
            "Roll Ticket",
            "Dodaje 3 dodatkowe losowania anime.",
            "ticket",
            "ticket",
            "rare",
            "🎟️",
            400,
            1,
            1,
            1,
            1,
            1,
            0,
            1,
            0,
            r#"[{"type":"GRANT_EXTRA_ROLLS","value":3}]"#,
        ),
        (
            "quest_reroll_ticket",
            "Quest Reroll Ticket",
            "Pozwala wymienić jedno aktywne zadanie dzienne.",
            "ticket",
            "ticket",
            "rare",
            "🔄",
            300,
            1,
            1,
            1,
            1,
            1,
            0,
            1,
            0,
            r#"[{"type":"GRANT_QUEST_REROLL","value":1}]"#,
        ),
        (
            "auction_ticket",
            "Auction Ticket",
            "Zwiększa limit aktywnych aukcji o 1 w ramach maksymalnego limitu.",
            "ticket",
            "ticket",
            "epic",
            "🔨",
            500,
            1,
            1,
            1,
            1,
            1,
            0,
            1,
            0,
            r#"[{"type":"GRANT_AUCTION_SLOT","value":1}]"#,
        ),
        (
            "profile_frame_pookie",
            "Ramka Pookie",
            "Kosmetyczna ramka profilu Pookie-chan.",
            "cosmetic",
            "cosmetic",
            "limited",
            "🌸",
            600,
            1,
            1,
            1,
            0,
            1,
            1,
            1,
            0,
            r#"[{"type":"EQUIP_PROFILE_FRAME","value":1}]"#,
        ),
        (
            "material_stardust",
            "Gwiezdny pył",
            "Stackowalny materiał do przyszłego craftingu.",
            "material",
            "material",
            "common",
            "✨",
            15,
            999,
            1,
            1,
            1,
            0,
            0,
            1,
            0,
            "[]",
        ),
        (
            "material_crystal_shard",
            "Odłamek kryształu",
            "Stackowalny materiał rzemieślniczy.",
            "material",
            "material",
            "uncommon",
            "💎",
            40,
            999,
            1,
            1,
            1,
            0,
            0,
            1,
            0,
            "[]",
        ),
    ];
    for (
        id,
        name,
        desc,
        category,
        kind,
        rarity,
        emoji,
        price,
        max_stack,
        sellable,
        tradeable,
        auctionable,
        usable,
        equippable,
        removable,
        expires,
        effects,
    ) in items
    {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM item_definitions WHERE id=?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            let _ = conn.execute(
                "INSERT INTO item_definitions(id,guild_id,name,description,category,item_type,rarity,emoji,max_stack,base_price,sellable,tradeable,auctionable,usable,equippable,removable,expires_seconds,effects_json,active,version,created_at,updated_at)
                 VALUES (?1,'',?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,1,1,?18,?18)",
                params![id, name, desc, category, kind, rarity, emoji, max_stack, price, sellable, tradeable, auctionable, usable, equippable, removable, expires, effects, now],
            );
        }
    }
    let quests: Vec<(&str, &str, &str, &str, &str, &str, i64, Value, Value)> = vec![
        (
            "q_chat_15",
            "Rozmowny",
            "Wyślij 15 kwalifikujących się wiadomości.",
            "💬",
            "easy",
            "ALL",
            75,
            json!([{"type":"MESSAGE_COUNT","target":15}]),
            json!([{"type":"coins","amount":75}]),
        ),
        (
            "q_voice_15",
            "Głos kawiarenki",
            "Spędź 15 minut na kanale głosowym.",
            "🔊",
            "easy",
            "ALL",
            50,
            json!([{"type":"VOICE_DURATION","target":15}]),
            json!([{"type":"coins","amount":50}]),
        ),
        (
            "q_daily",
            "Regularny bywalec",
            "Odbierz nagrodę dzienną.",
            "📅",
            "easy",
            "ALL",
            50,
            json!([{"type":"DAILY_REWARD_CLAIMED","target":1}]),
            json!([{"type":"coins","amount":50}]),
        ),
        (
            "q_rolls_5",
            "Łowca postaci",
            "Wykonaj 5 losowań anime.",
            "🎲",
            "easy",
            "ALL",
            75,
            json!([{"type":"ANIME_ROLLS","target":5}]),
            json!([{"type":"coins","amount":75}]),
        ),
        (
            "q_react_5",
            "Dobra reakcja",
            "Dodaj reakcje do 5 różnych wiadomości.",
            "👍",
            "easy",
            "ALL",
            50,
            json!([{"type":"REACTIONS_ADDED","target":5}]),
            json!([{"type":"coins","amount":50}]),
        ),
        (
            "q_schedule",
            "Miłośnik anime",
            "Sprawdź harmonogram premier anime.",
            "📺",
            "easy",
            "ALL",
            25,
            json!([{"type":"ANIME_SCHEDULE_VIEWED","target":1}]),
            json!([{"type":"coins","amount":25}]),
        ),
        (
            "q_chat_40",
            "Dusza towarzystwa",
            "Wyślij 40 kwalifikujących się wiadomości.",
            "💬",
            "medium",
            "ALL",
            150,
            json!([{"type":"MESSAGE_COUNT","target":40}]),
            json!([{"type":"coins","amount":150}]),
        ),
        (
            "q_voice_30",
            "Dobre towarzystwo",
            "Spędź 30 minut na kanale głosowym.",
            "🔊",
            "medium",
            "ALL",
            100,
            json!([{"type":"VOICE_DURATION","target":30}]),
            json!([{"type":"coins","amount":100}]),
        ),
        (
            "q_channels_3",
            "Odkrywca",
            "Bądź aktywny na 3 różnych kanałach tekstowych.",
            "🗺️",
            "medium",
            "ALL",
            75,
            json!([{"type":"UNIQUE_TEXT_CHANNELS","target":3}]),
            json!([{"type":"coins","amount":75}]),
        ),
        (
            "q_xp_200",
            "Aktywny członek",
            "Zdobądź 200 XP.",
            "⭐",
            "medium",
            "ALL",
            150,
            json!([{"type":"XP_EARNED","target":200}]),
            json!([{"type":"coins","amount":150}]),
        ),
        (
            "q_rolls_15",
            "Poszukiwacz skarbów",
            "Wykonaj 15 losowań anime.",
            "🎲",
            "medium",
            "ALL",
            150,
            json!([{"type":"ANIME_ROLLS","target":15}]),
            json!([{"type":"coins","amount":150}]),
        ),
        (
            "q_hours_3",
            "Stały bywalec",
            "Bądź aktywny w 3 różnych godzinach.",
            "🕒",
            "medium",
            "ALL",
            150,
            json!([{"type":"ACTIVE_HOURS","target":3}]),
            json!([{"type":"coins","amount":150}]),
        ),
        (
            "q_react_authors",
            "Doceniony",
            "Otrzymaj reakcje od 3 różnych osób.",
            "🌟",
            "medium",
            "ALL",
            100,
            json!([{"type":"UNIQUE_REACTION_AUTHORS","target":3}]),
            json!([{"type":"coins","amount":100}]),
        ),
        (
            "q_voice_90",
            "Długie rozmowy",
            "Spędź 90 minut na kanale głosowym.",
            "🔊",
            "hard",
            "ALL",
            250,
            json!([{"type":"VOICE_DURATION","target":90}]),
            json!([{"type":"coins","amount":250}]),
        ),
        (
            "q_chat_75",
            "Serce społeczności",
            "Wyślij 75 kwalifikujących się wiadomości.",
            "💬",
            "hard",
            "ALL",
            300,
            json!([{"type":"MESSAGE_COUNT","target":75}]),
            json!([{"type":"coins","amount":300}]),
        ),
        (
            "q_xp_500",
            "Zaangażowany",
            "Zdobądź 500 XP.",
            "⭐",
            "hard",
            "ALL",
            300,
            json!([{"type":"XP_EARNED","target":500}]),
            json!([{"type":"coins","amount":300}]),
        ),
        (
            "q_both",
            "Wszechstronny",
            "Wyślij 25 wiadomości ORAZ spędź 45 minut na VC.",
            "🏅",
            "hard",
            "ALL",
            300,
            json!([{"type":"MESSAGE_COUNT","target":25},{"type":"VOICE_DURATION","target":45}]),
            json!([{"type":"coins","amount":300}]),
        ),
        (
            "q_rolls_25",
            "Wytrwały kolekcjoner",
            "Wykonaj 25 losowań anime.",
            "🎲",
            "hard",
            "ALL",
            250,
            json!([{"type":"ANIME_ROLLS","target":25}]),
            json!([{"type":"coins","amount":250}]),
        ),
        (
            "q_buy_char",
            "Kolekcjoner",
            "Kup postać anime z losowania.",
            "🃏",
            "optional",
            "ALL",
            100,
            json!([{"type":"CHARACTER_PURCHASES","target":1}]),
            json!([{"type":"coins","amount":100}]),
        ),
        (
            "q_sell_item",
            "Handlarz",
            "Sprzedaj przedmiot.",
            "🏷️",
            "optional",
            "ALL",
            150,
            json!([{"type":"ITEM_SOLD","target":1}]),
            json!([{"type":"coins","amount":150}]),
        ),
        (
            "q_win_auction",
            "Licytujący",
            "Wygraj aukcję.",
            "🏆",
            "optional",
            "ALL",
            100,
            json!([{"type":"AUCTIONS_WON","target":1}]),
            json!([{"type":"coins","amount":100}]),
        ),
        (
            "q_sell_auction",
            "Sprzedawca",
            "Zakończ sprzedaż na aukcji.",
            "💰",
            "optional",
            "ALL",
            150,
            json!([{"type":"AUCTIONS_SOLD","target":1}]),
            json!([{"type":"coins","amount":150}]),
        ),
        (
            "q_use_item",
            "Przygotowany",
            "Użyj przedmiotu użytkowego.",
            "🎁",
            "optional",
            "ALL",
            50,
            json!([{"type":"ITEMS_USED","target":1}]),
            json!([{"type":"coins","amount":50}]),
        ),
    ];
    for (id, name, desc, icon, diff, logic, reward, objectives, rewards) in quests {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM quest_definitions WHERE id=?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            let _ = conn.execute(
                "INSERT INTO quest_definitions(id,guild_id,name,description,icon,category,difficulty,period_type,logic,objectives_json,rewards_json,weight,optional,version,created_at,updated_at) VALUES (?1,'',?2,?3,?4,'general',?5,'DAILY',?6,?7,?8,1,?9,1,?10,?10)",
                params![id,name,desc,icon,diff,logic,objectives.to_string(),rewards.to_string(),i64::from(diff=="optional"),now],
            );
        }
        let _ = rewards;
        let _ = reward;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub item_type: String,
    pub rarity: String,
    pub image: String,
    pub emoji: String,
    pub max_stack: i64,
    pub base_price: i64,
    pub sellable: bool,
    pub tradeable: bool,
    pub auctionable: bool,
    pub usable: bool,
    pub equippable: bool,
    pub removable: bool,
    pub expires_seconds: i64,
    pub requirements: Value,
    pub effects: Value,
    pub metadata: Value,
    pub active: bool,
    pub version: i64,
}

fn row_def(r: &rusqlite::Row<'_>) -> rusqlite::Result<ItemDefinition> {
    Ok(ItemDefinition {
        id: r.get(0)?,
        name: r.get(1)?,
        description: r.get(2)?,
        category: r.get(3)?,
        item_type: r.get(4)?,
        rarity: r.get(5)?,
        image: r.get(6)?,
        emoji: r.get(7)?,
        max_stack: r.get(8)?,
        base_price: r.get(9)?,
        sellable: r.get::<_, i64>(10)? != 0,
        tradeable: r.get::<_, i64>(11)? != 0,
        auctionable: r.get::<_, i64>(12)? != 0,
        usable: r.get::<_, i64>(13)? != 0,
        equippable: r.get::<_, i64>(14)? != 0,
        removable: r.get::<_, i64>(15)? != 0,
        expires_seconds: r.get(16)?,
        requirements: serde_json::from_str(&r.get::<_, String>(17)?).unwrap_or(json!({})),
        effects: serde_json::from_str(&r.get::<_, String>(18)?).unwrap_or(json!([])),
        metadata: serde_json::from_str(&r.get::<_, String>(19)?).unwrap_or(json!({})),
        active: r.get::<_, i64>(20)? != 0,
        version: r.get(21)?,
    })
}
const DEF_COLS: &str = "id,name,description,category,item_type,rarity,image,emoji,max_stack,base_price,sellable,tradeable,auctionable,usable,equippable,removable,expires_seconds,requirements_json,effects_json,metadata_json,active,version";

pub fn definitions(guild: &str, search: &str) -> Vec<ItemDefinition> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let like = format!("%{}%", search.trim());
    let Ok(mut stmt) = guard.prepare(&format!("SELECT {DEF_COLS} FROM item_definitions WHERE (guild_id='' OR guild_id=?1) AND (name LIKE ?2 OR id LIKE ?2) ORDER BY rarity DESC, name LIMIT 100")) else { return Vec::new() };
    stmt.query_map(params![guild, like], row_def)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}
pub fn definition(guild: &str, id: &str) -> Option<ItemDefinition> {
    let conn = conn()?;
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.query_row(&format!("SELECT {DEF_COLS} FROM item_definitions WHERE id=?1 AND (guild_id='' OR guild_id=?2)"), params![id, guild], row_def).optional().ok().flatten()
}
fn definition_tx(tx: &Transaction<'_>, guild: &str, id: &str) -> Option<ItemDefinition> {
    tx.query_row(
        &format!(
            "SELECT {DEF_COLS} FROM item_definitions WHERE id=?1 AND (guild_id='' OR guild_id=?2)"
        ),
        params![id, guild],
        row_def,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn save_definition(
    guild: &str,
    def: &ItemDefinition,
    now: i64,
) -> Result<ItemDefinition, String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let old_version: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(version),0) FROM item_definition_versions WHERE definition_id=?1",
            params![def.id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let existing: Option<(String, i64)> = tx
        .query_row(
            "SELECT guild_id, version FROM item_definitions WHERE id=?1",
            params![def.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    if let Some((owner_guild, _)) = &existing {
        if !owner_guild.is_empty() && owner_guild != guild {
            return Err("Nie możesz edytować definicji innego serwera.".into());
        }
    }
    let version = if existing.is_some() {
        old_version + 1
    } else {
        1
    };
    let mut d = def.clone();
    d.version = version;
    let snapshot = serde_json::to_string(&d).unwrap_or_else(|_| "{}".into());
    tx.execute("INSERT INTO item_definition_versions(definition_id,version,snapshot_json,created_at) VALUES (?1,?2,?3,?4) ON CONFLICT(definition_id,version) DO UPDATE SET snapshot_json=excluded.snapshot_json", params![d.id, version, snapshot, now]).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO item_definitions(id,guild_id,name,description,category,item_type,rarity,image,emoji,max_stack,base_price,sellable,tradeable,auctionable,usable,equippable,removable,expires_seconds,requirements_json,effects_json,metadata_json,active,version,created_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?24)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name,description=excluded.description,category=excluded.category,item_type=excluded.item_type,rarity=excluded.rarity,image=excluded.image,emoji=excluded.emoji,max_stack=excluded.max_stack,base_price=excluded.base_price,sellable=excluded.sellable,tradeable=excluded.tradeable,auctionable=excluded.auctionable,usable=excluded.usable,equippable=excluded.equippable,removable=excluded.removable,expires_seconds=excluded.expires_seconds,requirements_json=excluded.requirements_json,effects_json=excluded.effects_json,metadata_json=excluded.metadata_json,active=excluded.active,version=excluded.version,updated_at=excluded.updated_at",
        params![d.id, guild, d.name, d.description, d.category, d.item_type, d.rarity, d.image, d.emoji, d.max_stack, d.base_price, d.sellable as i64, d.tradeable as i64, d.auctionable as i64, d.usable as i64, d.equippable as i64, d.removable as i64, d.expires_seconds, d.requirements.to_string(), d.effects.to_string(), d.metadata.to_string(), d.active as i64, version, now],
    ).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(d)
}

fn item_tx_log(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    def: &str,
    amount: i64,
    kind: &str,
    module: &str,
    reason: &str,
    reference: &str,
    now: i64,
) -> Result<(), String> {
    tx.execute("INSERT INTO inventory_transactions(guild_id,user_id,definition_id,amount,kind,module,reason,ref,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![guild, user, def, amount, kind, module, reason, reference, now]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn grant_item(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    module: &str,
    reason: &str,
    reference: &str,
    now: i64,
) -> Result<i64, String> {
    if quantity <= 0 {
        return Err("Ilość musi być dodatnia.".into());
    }
    let Some(d) = definition(guild, def_id) else {
        return Err("Nieznany przedmiot.".into());
    };
    if d.max_stack > 1 {
        let conn = conn().ok_or("Brak bazy.")?;
        let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = guard
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,?4,0,?5) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+?4, updated_at=?5", params![guild, user, def_id, quantity, now]).map_err(|e| e.to_string())?;
        item_tx_log(
            &tx, guild, user, def_id, quantity, "GRANT", module, reason, reference, now,
        )?;
        let total: i64 = tx.query_row("SELECT quantity FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| r.get(0)).unwrap_or(quantity);
        tx.commit().map_err(|e| e.to_string())?;
        Ok(total)
    } else {
        let conn = conn().ok_or("Brak bazy.")?;
        let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = guard
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let expires = if d.expires_seconds > 0 {
            now + d.expires_seconds
        } else {
            0
        };
        for _ in 0..quantity.min(100) {
            let id = nid();
            tx.execute("INSERT INTO item_instances(id,guild_id,user_id,definition_id,equipped,expires_at,metadata_json,created_at) VALUES (?1,?2,?3,?4,0,?5,'{}',?6)", params![id, guild, user, def_id, expires, now]).map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,1,0,?4) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+1, updated_at=?4", params![guild, user, def_id, now]).map_err(|e| e.to_string())?;
        }
        item_tx_log(
            &tx,
            guild,
            user,
            def_id,
            quantity.min(100),
            "GRANT",
            module,
            reason,
            reference,
            now,
        )?;
        let total: i64 = tx.query_row("SELECT quantity FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| r.get(0)).unwrap_or(quantity.min(100));
        tx.commit().map_err(|e| e.to_string())?;
        Ok(total)
    }
}

pub fn available_quantity(guild: &str, user: &str, def_id: &str) -> i64 {
    let Some(conn) = conn() else { return 0 };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.query_row("SELECT quantity-reserved FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| r.get(0)).unwrap_or(0)
}

pub fn remove_item(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    module: &str,
    reason: &str,
    reference: &str,
    now: i64,
) -> Result<(), String> {
    if quantity <= 0 {
        return Err("Ilość musi być dodatnia.".into());
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let (qty, reserved): (i64, i64) = tx.query_row("SELECT quantity, reserved FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten().unwrap_or((0, 0));
    if qty - reserved < quantity {
        return Err("Brak dostępnej ilości przedmiotu (część może być zarezerwowana).".into());
    }
    tx.execute("UPDATE inventory_entries SET quantity=quantity-?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id, quantity, now]).map_err(|e| e.to_string())?;
    if let Some(d) = definition_tx(&tx, guild, def_id) {
        if d.max_stack <= 1 {
            let ids: Vec<String> = {
                let mut s = tx.prepare("SELECT id FROM item_instances WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3 AND equipped=0 ORDER BY created_at DESC LIMIT ?4").map_err(|e| e.to_string())?;
                s.query_map(params![guild, user, def_id, quantity], |r| r.get(0))
                    .map(|r| r.flatten().collect())
                    .unwrap_or_default()
            };
            for id in ids {
                tx.execute("DELETE FROM item_instances WHERE id=?1", params![id])
                    .ok();
            }
        }
    }
    item_tx_log(
        &tx, guild, user, def_id, -quantity, "REMOVE", module, reason, reference, now,
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct InventoryItemView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub item_type: String,
    pub rarity: String,
    pub emoji: String,
    pub image: String,
    pub quantity: i64,
    pub reserved: i64,
    pub available: i64,
    pub effects: Value,
    pub sellable: bool,
    pub tradeable: bool,
    pub auctionable: bool,
    pub usable: bool,
    pub equippable: bool,
    pub removable: bool,
    pub expires_seconds: i64,
    pub max_stack: i64,
    pub base_price: i64,
}

pub fn inventory(guild: &str, user: &str) -> Vec<InventoryItemView> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT e.definition_id,e.quantity,e.reserved,d.name,d.description,d.category,d.item_type,d.rarity,d.emoji,d.effects_json,d.sellable,d.tradeable,d.auctionable,d.usable,d.equippable,d.removable,d.image,d.expires_seconds,d.max_stack,d.base_price FROM inventory_entries e JOIN item_definitions d ON d.id=e.definition_id WHERE e.guild_id=?1 AND e.user_id=?2 AND e.quantity>0 ORDER BY d.rarity DESC, d.name") else { return Vec::new() };
    stmt.query_map(params![guild, user], |r| {
        let q: i64 = r.get(1)?;
        let res: i64 = r.get(2)?;
        Ok(InventoryItemView {
            id: r.get(0)?,
            name: r.get(3)?,
            description: r.get(4)?,
            category: r.get(5)?,
            item_type: r.get(6)?,
            rarity: r.get(7)?,
            emoji: r.get(8)?,
            quantity: q,
            reserved: res,
            available: q - res,
            effects: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or(json!([])),
            sellable: r.get::<_, i64>(10)? != 0,
            tradeable: r.get::<_, i64>(11)? != 0,
            auctionable: r.get::<_, i64>(12)? != 0,
            usable: r.get::<_, i64>(13)? != 0,
            equippable: r.get::<_, i64>(14)? != 0,
            removable: r.get::<_, i64>(15)? != 0,
            image: r.get(16)?,
            expires_seconds: r.get(17)?,
            max_stack: r.get(18)?,
            base_price: r.get(19)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn active_effects(guild: &str, user: &str) -> Vec<(String, String, f64, String, i64, i64)> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT id,effect_type,value,source,started_at,expires_at FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND (expires_at=0 OR expires_at>?3) ORDER BY expires_at") else { return Vec::new() };
    stmt.query_map(params![guild, user, now()], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn effect_bonus(guild: &str, user: &str, effect_type: &str) -> f64 {
    active_effects(guild, user)
        .into_iter()
        .filter(|(_, t, _, _, _, _)| t == effect_type)
        .map(|(_, _, v, _, _, _)| v)
        .fold(0.0, f64::max)
        .min(5.0)
}
pub fn xp_multiplier(guild: &str, user: &str) -> f64 {
    1.0 + effect_bonus(guild, user, "GRANT_XP_BOOST").clamp(0.0, 5.0)
}
pub fn money_multiplier(guild: &str, user: &str) -> f64 {
    1.0 + effect_bonus(guild, user, "GRANT_MONEY_BOOST").clamp(0.0, 5.0)
}
pub fn has_effect(guild: &str, user: &str, effect_type: &str) -> f64 {
    effect_bonus(guild, user, effect_type)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EffectSettings {
    pub merge_mode: String,
    pub max_bonus: f64,
    pub max_duration_seconds: i64,
    pub allow_reroll_stacking: bool,
}
impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            merge_mode: "extend".into(),
            max_bonus: 5.0,
            max_duration_seconds: 86_400,
            allow_reroll_stacking: true,
        }
    }
}

pub fn effect_settings(guild: &str) -> EffectSettings {
    let Some(conn) = conn() else {
        return EffectSettings::default();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .query_row(
            "SELECT value_json FROM progression_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("effects").cloned())
        .and_then(|v| serde_json::from_value::<EffectSettings>(v).ok())
        .unwrap_or_default()
}

pub fn save_effect_settings(guild: &str, rules: &EffectSettings) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut root: Value = guard
        .query_row(
            "SELECT value_json FROM progression_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(json!({}));
    if !root.is_object() {
        root = json!({});
    }
    root["effects"] = serde_json::to_value(rules).unwrap_or(json!({}));
    guard.execute("INSERT INTO progression_settings(guild_id,value_json) VALUES (?1,?2) ON CONFLICT(guild_id) DO UPDATE SET value_json=excluded.value_json", params![guild, root.to_string()]).map_err(|e| e.to_string())?;
    Ok(())
}

fn apply_effects_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    def: &ItemDefinition,
    rules: &EffectSettings,
    now: i64,
) -> Result<(), String> {
    let effects = def.effects.as_array().cloned().unwrap_or_default();
    for effect in effects {
        let kind = effect.get("type").and_then(Value::as_str).unwrap_or("");
        let value = effect.get("value").and_then(Value::as_f64).unwrap_or(0.0);
        let duration = effect
            .get("duration")
            .and_then(Value::as_i64)
            .unwrap_or(def.expires_seconds)
            .max(0);
        match kind {
            "GRANT_XP_BOOST" | "GRANT_MONEY_BOOST" => {
                if value <= 0.0 || value > 100.0 {
                    return Err("Nieprawidłowa wartość efektu.".into());
                }
                let expires = if duration > 0 { now + duration } else { 0 };
                let existing: Option<(String, f64, i64)> = tx.query_row("SELECT id,value,expires_at FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND effect_type=?3 ORDER BY expires_at DESC LIMIT 1", params![guild, user, kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok().flatten();
                let max_expires = if rules.max_duration_seconds > 0 {
                    now + rules.max_duration_seconds
                } else {
                    expires
                };
                match rules.merge_mode.as_str() {
                    "reject" if existing.as_ref().is_some_and(|(_, _, e)| *e > now) => {
                        return Err("Masz już aktywny taki sam efekt. Poczekaj aż wygaśnie.".into());
                    }
                    _ => {}
                }
                if let Some((id, old_value, old_expires)) = existing {
                    let active = old_expires == 0 || old_expires > now;
                    let (new_value, new_expires, new_started) = match rules.merge_mode.as_str() {
                        "replace" => (value.min(rules.max_bonus), expires.min(max_expires), now),
                        "max" => (
                            (old_value.max(value)).min(rules.max_bonus),
                            old_expires.max(expires).min(max_expires),
                            if old_expires > now { now } else { now },
                        ),
                        _ => {
                            if active && old_value > value {
                                (
                                    old_value.min(rules.max_bonus),
                                    old_expires.max(expires).min(max_expires),
                                    now,
                                )
                            } else if active && (old_value - value).abs() < f64::EPSILON {
                                (
                                    old_value.min(rules.max_bonus),
                                    old_expires.max(expires).min(max_expires),
                                    now,
                                )
                            } else {
                                (value.min(rules.max_bonus), expires.min(max_expires), now)
                            }
                        }
                    };
                    tx.execute("UPDATE active_effects SET value=?2, started_at=?3, expires_at=?4, source=?5 WHERE id=?1", params![id, new_value, new_started, new_expires, def.name]).map_err(|e| e.to_string())?;
                } else {
                    tx.execute("INSERT INTO active_effects(id,guild_id,user_id,effect_type,value,source,item_id,started_at,expires_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![nid(), guild, user, kind, value.min(rules.max_bonus), def.name, def.id, now, expires.min(max_expires)]).map_err(|e| e.to_string())?;
                }
            }
            "GRANT_EXTRA_ROLLS" => {
                let amount = value as i64;
                if amount <= 0 {
                    return Err("Nieprawidłowa liczba losowań.".into());
                }
                tx.execute("INSERT INTO user_roll_limits(guild_id,user_id,hour_key,rolls_used,bonus_rolls,last_roll_at,cooldown_until) VALUES (?1,?2,'',0,?3,0,0) ON CONFLICT(guild_id,user_id) DO UPDATE SET bonus_rolls=bonus_rolls+?3", params![guild, user, amount.min(100)]).map_err(|e| e.to_string())?;
            }
            "GRANT_QUEST_REROLL" => {
                let today = warsaw_day(now);
                if rules.allow_reroll_stacking {
                    tx.execute("INSERT INTO quest_rerolls(guild_id,user_id,day_key,free_used,extra_tickets) VALUES (?1,?2,?3,0,?4) ON CONFLICT(guild_id,user_id,day_key) DO UPDATE SET extra_tickets=extra_tickets+?4", params![guild, user, today, (value as i64).max(1).min(20)]).map_err(|e| e.to_string())?;
                } else {
                    tx.execute("INSERT INTO quest_rerolls(guild_id,user_id,day_key,free_used,extra_tickets) VALUES (?1,?2,?3,0,1) ON CONFLICT(guild_id,user_id,day_key) DO UPDATE SET extra_tickets=MAX(extra_tickets,1)", params![guild, user, today]).map_err(|e| e.to_string())?;
                }
            }
            "GRANT_AUCTION_SLOT" => {
                tx.execute("INSERT INTO active_effects(id,guild_id,user_id,effect_type,value,source,item_id,started_at,expires_at) VALUES (?1,?2,?3,'AUCTION_SLOT',?4,?5,?6,?7,0)", params![nid(), guild, user, value.max(1.0).min(10.0), def.name, def.id, now]).map_err(|e| e.to_string())?;
            }
            "EQUIP_PROFILE_FRAME" => {
                tx.execute("DELETE FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND effect_type='PROFILE_FRAME'", params![guild, user]).ok();
                tx.execute("INSERT INTO active_effects(id,guild_id,user_id,effect_type,value,source,item_id,started_at,expires_at) VALUES (?1,?2,?3,'PROFILE_FRAME',1,?4,?5,?6,0)", params![nid(), guild, user, def.name, def.id, now]).map_err(|e| e.to_string())?;
            }
            "EQUIP_PROFILE_BACKGROUND" => {
                tx.execute("DELETE FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND effect_type='PROFILE_BACKGROUND'", params![guild, user]).ok();
                tx.execute("INSERT INTO active_effects(id,guild_id,user_id,effect_type,value,source,item_id,started_at,expires_at) VALUES (?1,?2,?3,'PROFILE_BACKGROUND',1,?4,?5,?6,0)", params![nid(), guild, user, def.name, def.id, now]).map_err(|e| e.to_string())?;
            }
            "GRANT_CURRENCY" => {
                let amount = (value.max(0.0).round() as i64).min(1_000_000_000);
                if amount > 0 {
                    eco::credit_tx(
                        tx,
                        guild,
                        user,
                        amount,
                        eco::KIND_ACHIEVEMENT,
                        "item",
                        &format!("Efekt przedmiotu {}", def.name),
                        &format!("item_effect_currency:{}:{}:{}:{}", guild, user, def.id, now),
                        now,
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            "GRANT_XP" => {
                let amount = (value.max(0.0).round() as i64).min(10_000_000) as i32;
                if amount > 0
                    && let Some(state) = crate::state::try_state()
                {
                    let key = user.to_string();
                    let old = state.levels.entry(&key).text_level;
                    let new = state.levels.add_xp(&key, true, amount as i64);
                    if new > old {
                        let _ = eco::reward_level_up_tx(tx, guild, user, old, new, "item", now);
                    }
                }
            }
            "GRANT_ITEM" => {
                let target = effect.get("item").and_then(Value::as_str).unwrap_or("");
                let qty = effect
                    .get("quantity")
                    .and_then(Value::as_i64)
                    .unwrap_or(1)
                    .clamp(1, 100);
                if target.is_empty() {
                    return Err("Brak przedmiotu w efekcie GRANT_ITEM.".into());
                }
                let Some(gift) = definition_tx(tx, guild, target) else {
                    return Err(format!("Nieznany przedmiot: {target}"));
                };
                if gift.max_stack > 1 {
                    tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,?4,0,?5) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+?4, updated_at=?5", params![guild, user, target, qty, now]).map_err(|e| e.to_string())?;
                } else {
                    for _ in 0..qty {
                        let expires = if gift.expires_seconds > 0 {
                            now + gift.expires_seconds
                        } else {
                            0
                        };
                        tx.execute("INSERT INTO item_instances(id,guild_id,user_id,definition_id,equipped,expires_at,metadata_json,created_at) VALUES (?1,?2,?3,?4,0,?5,'{}',?6)", params![nid(), guild, user, target, expires, now]).map_err(|e| e.to_string())?;
                    }
                    tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,?4,0,?5) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+?4, updated_at=?5", params![guild, user, target, qty, now]).map_err(|e| e.to_string())?;
                }
                item_tx_log(
                    tx,
                    guild,
                    user,
                    target,
                    qty,
                    "GRANT",
                    "item",
                    &format!("Efekt {}", def.name),
                    &def.id,
                    now,
                )?;
            }
            _ => return Err(format!("Efekt {kind} nie jest obsługiwany.")),
        }
    }
    Ok(())
}

pub fn use_item(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    now: i64,
) -> Result<String, String> {
    if quantity <= 0 {
        return Err("Ilość musi być dodatnia.".into());
    }
    let Some(def) = definition(guild, def_id) else {
        return Err("Nieznany przedmiot.".into());
    };
    let rules = effect_settings(guild);
    if !def.usable {
        return Err("Tego przedmiotu nie można użyć.".into());
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let qty: i64 = tx.query_row("SELECT quantity-reserved FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
    if qty < quantity {
        return Err("Nie masz wystarczającej ilości przedmiotu.".into());
    }
    for _ in 0..quantity {
        apply_effects_tx(&tx, guild, user, &def, &rules, now)?;
    }
    tx.execute("UPDATE inventory_entries SET quantity=quantity-?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id, quantity, now]).map_err(|e| e.to_string())?;
    if def.max_stack <= 1 {
        let ids: Vec<String> = {
            let mut s = tx.prepare("SELECT id FROM item_instances WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3 AND equipped=0 LIMIT ?4").map_err(|e| e.to_string())?;
            s.query_map(params![guild, user, def_id, quantity], |r| r.get(0))
                .map(|r| r.flatten().collect())
                .unwrap_or_default()
        };
        for id in ids {
            tx.execute("DELETE FROM item_instances WHERE id=?1", params![id])
                .ok();
        }
    }
    item_tx_log(
        &tx,
        guild,
        user,
        def_id,
        -quantity,
        "USE",
        "inventory",
        "Użycie przedmiotu",
        def_id,
        now,
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    let _ = record_event(
        guild,
        user,
        "ITEM_USED",
        1.0,
        &format!("item:{guild}:{user}:{def_id}:{now}"),
        now,
    );
    Ok(format!("Użyto **{}** x{}.", def.name, quantity))
}

pub fn equip_item(
    guild: &str,
    user: &str,
    def_id: &str,
    equip: bool,
    now: i64,
) -> Result<String, String> {
    let Some(def) = definition(guild, def_id) else {
        return Err("Nieznany przedmiot.".into());
    };
    if !def.equippable {
        return Err("Tego przedmiotu nie można wyposażyć.".into());
    }
    let rules = effect_settings(guild);
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let qty: i64 = tx.query_row("SELECT quantity-reserved FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
    if qty < 1 {
        return Err("Nie posiadasz tego przedmiotu.".into());
    }
    if equip {
        if !def.usable {
            return Err("Brak efektu wyposażenia.".into());
        }
        apply_effects_tx(&tx, guild, user, &def, &rules, now)?;
    } else {
        tx.execute(
            "DELETE FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND item_id=?3",
            params![guild, user, def_id],
        )
        .ok();
    }
    tx.execute("UPDATE item_instances SET equipped=?3 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?4", params![guild, user, equip as i64, def_id]).ok();
    tx.commit().map_err(|e| e.to_string())?;
    Ok(format!(
        "{} **{}**.",
        if equip { "Wyposażono" } else { "Zdjęto" },
        def.name
    ))
}

pub fn reserve_items(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    kind: &str,
    ref_id: &str,
    expires_at: i64,
    now: i64,
) -> Result<String, String> {
    if quantity <= 0 {
        return Err("Ilość musi być dodatnia.".into());
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let available: i64 = tx.query_row("SELECT quantity-reserved FROM inventory_entries WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
    if available < quantity {
        return Err("Za mało dostępnych przedmiotów do rezerwacji.".into());
    }
    let id = nid();
    tx.execute("UPDATE inventory_entries SET reserved=reserved+?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id, quantity, now]).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO inventory_reservations(id,guild_id,user_id,definition_id,quantity,kind,ref_id,status,expires_at,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,'active',?8,?9)", params![id, guild, user, def_id, quantity, kind, ref_id, expires_at, now]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

pub fn release_item_reservation(reservation_id: &str, now: i64) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let row: Option<(String,String,String,i64,String)> = tx.query_row("SELECT guild_id,user_id,definition_id,quantity,status FROM inventory_reservations WHERE id=?1", params![reservation_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().ok().flatten();
    let Some((guild, user, def_id, qty, status)) = row else {
        return Err("Nie znaleziono rezerwacji.".into());
    };
    if status != "active" {
        return Ok(());
    }
    tx.execute("UPDATE inventory_entries SET reserved=MAX(0,reserved-?4), updated_at=?5 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def_id, qty, now]).ok();
    tx.execute(
        "UPDATE inventory_reservations SET status='released' WHERE id=?1",
        params![reservation_id],
    )
    .ok();
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn transfer_item(
    guild: &str,
    from: &str,
    to: &str,
    def_id: &str,
    quantity: i64,
    now: i64,
) -> Result<String, String> {
    let Some(def) = definition(guild, def_id) else {
        return Err("Nieznany przedmiot.".into());
    };
    if !def.tradeable {
        return Err("Tego przedmiotu nie można przekazać.".into());
    }
    if from == to {
        return Err("Nie możesz przekazać przedmiotu samemu sobie.".into());
    }
    remove_item(
        guild,
        from,
        def_id,
        quantity,
        "inventory",
        "Przekazanie",
        to,
        now,
    )?;
    match grant_item(
        guild,
        to,
        def_id,
        quantity,
        "inventory",
        "Otrzymanie",
        from,
        now,
    ) {
        Ok(_) => Ok(format!(
            "Przekazano **{}** x{} dla <@{to}>.",
            def.name, quantity
        )),
        Err(err) => {
            let _ = grant_item(
                guild,
                from,
                def_id,
                quantity,
                "inventory",
                "Zwrot po błędzie",
                to,
                now,
            );
            Err(err)
        }
    }
}

pub fn sell_item(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    now: i64,
) -> Result<(String, i64), String> {
    let Some(def) = definition(guild, def_id) else {
        return Err("Nieznany przedmiot.".into());
    };
    if !def.sellable {
        return Err("Tego przedmiotu nie można sprzedać.".into());
    }
    let price = def.base_price.max(1) * quantity / 2;
    remove_item(
        guild,
        user,
        def_id,
        quantity,
        "inventory",
        "Sprzedaż systemowi",
        "sell",
        now,
    )?;
    eco::deposit(
        guild,
        user,
        price,
        eco::KIND_SALE,
        "inventory",
        &format!("Sprzedaż {}", def.name),
        &format!("item_sell:{}:{}:{}", user, def_id, now),
        json!({"definitionId":def_id,"quantity":quantity}),
    )
    .map_err(|e| e.to_string())?;
    let _ = record_event(
        guild,
        user,
        "ITEM_SOLD",
        quantity as f64,
        &format!("sell:{guild}:{user}:{def_id}:{now}"),
        now,
    );
    Ok((def.name, price))
}

// ------------------------------------------------------------------ auctions

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuctionView {
    pub id: String,
    pub seller_id: String,
    pub source_type: String,
    pub source_id: String,
    pub quantity: i64,
    pub item_name: String,
    pub rarity: String,
    pub image: String,
    pub starting_price: i64,
    pub current_price: i64,
    pub buy_now: i64,
    pub min_increment: i64,
    pub status: String,
    pub current_bidder_id: Option<String>,
    pub bid_count: i64,
    pub ends_at: i64,
    pub created_at: i64,
    pub extended_seconds: i64,
    pub anti_sniping: bool,
    pub auto_bid_enabled: bool,
}

fn row_auction(r: &rusqlite::Row<'_>) -> rusqlite::Result<AuctionView> {
    Ok(AuctionView {
        id: r.get(0)?,
        seller_id: r.get(1)?,
        source_type: r.get(2)?,
        source_id: r.get(3)?,
        quantity: r.get(4)?,
        item_name: r.get(5)?,
        rarity: r.get(6)?,
        image: r.get(7)?,
        starting_price: r.get(8)?,
        current_price: r.get(9)?,
        buy_now: r.get(10)?,
        min_increment: r.get(11)?,
        status: r.get(12)?,
        current_bidder_id: r.get(13)?,
        bid_count: r.get(14)?,
        created_at: r.get(15)?,
        ends_at: r.get(16)?,
        extended_seconds: r.get(17)?,
        anti_sniping: r.get::<_, i64>(18)? != 0,
        auto_bid_enabled: r.get::<_, i64>(19)? != 0,
    })
}
const AUC_COLS: &str = "id,seller_id,source_type,source_id,quantity,item_name,rarity,image,starting_price,current_price,buy_now,min_increment,status,current_bidder_id,bid_count,created_at,ends_at,extended_seconds,anti_sniping,auto_bid_enabled";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AuctionSettings {
    pub enabled: bool,
    pub max_active_per_user: i64,
    pub min_duration_minutes: i64,
    pub max_duration_minutes: i64,
    pub fee_percent: f64,
    pub min_increment_percent: f64,
    pub min_increment_flat: i64,
    pub listing_fee: i64,
    pub anti_sniping: bool,
    pub anti_sniping_seconds: i64,
    pub anti_sniping_extend_seconds: i64,
    pub max_extension_seconds: i64,
    pub auto_bid_enabled: bool,
    pub buy_now_enabled: bool,
    pub min_price: i64,
    pub max_price: i64,
    pub allowed_item_types: Vec<String>,
    pub allowed_channels: Vec<String>,
    pub excluded_roles: Vec<String>,
    pub notifications_enabled: bool,
    pub notification_channel: String,
    pub dm_notifications: bool,
    pub allow_cancel_before_bid: bool,
    pub history_retention_days: i64,
}
impl Default for AuctionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_active_per_user: 3,
            min_duration_minutes: 60,
            max_duration_minutes: 10080,
            fee_percent: 5.0,
            min_increment_percent: 5.0,
            min_increment_flat: 10,
            listing_fee: 0,
            anti_sniping: true,
            anti_sniping_seconds: 60,
            anti_sniping_extend_seconds: 120,
            max_extension_seconds: 1800,
            auto_bid_enabled: true,
            buy_now_enabled: true,
            min_price: 1,
            max_price: 1_000_000_000,
            allowed_item_types: vec![
                "booster".into(),
                "cosmetic".into(),
                "material".into(),
                "ticket".into(),
                "equipment".into(),
                "collectible".into(),
                "character".into(),
                "custom".into(),
            ],
            allowed_channels: Vec::new(),
            excluded_roles: Vec::new(),
            notifications_enabled: true,
            notification_channel: String::new(),
            dm_notifications: true,
            allow_cancel_before_bid: true,
            history_retention_days: 90,
        }
    }
}

pub fn auction_settings(guild: &str) -> AuctionSettings {
    let Some(conn) = conn() else {
        return AuctionSettings::default();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let base: AuctionSettings = guard
        .query_row(
            "SELECT value_json FROM progression_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("auction").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    base
}
fn auction_settings_tx(tx: &Transaction<'_>, guild: &str) -> AuctionSettings {
    tx.query_row(
        "SELECT value_json FROM progression_settings WHERE guild_id=?1",
        params![guild],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    .and_then(|v| v.get("auction").cloned())
    .and_then(|v| serde_json::from_value(v).ok())
    .unwrap_or_default()
}

pub fn save_auction_settings(guild: &str, s: &AuctionSettings) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut root: Value = guard
        .query_row(
            "SELECT value_json FROM progression_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(json!({}));
    if !root.is_object() {
        root = json!({});
    }
    root["auction"] = serde_json::to_value(s).unwrap_or(json!({}));
    guard.execute("INSERT INTO progression_settings(guild_id,value_json) VALUES (?1,?2) ON CONFLICT(guild_id) DO UPDATE SET value_json=excluded.value_json", params![guild, root.to_string()]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn auction_get(id: &str) -> Option<AuctionView> {
    let conn = conn()?;
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .query_row(
            &format!("SELECT {AUC_COLS} FROM auctions WHERE id=?1"),
            params![id],
            row_auction,
        )
        .optional()
        .ok()
        .flatten()
}

pub fn auctions_list(
    guild: &str,
    tab: &str,
    rarity: &str,
    search: &str,
    sort: &str,
    user: Option<&str>,
) -> Vec<AuctionView> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: Vec<AuctionView> = {
        let Ok(mut stmt) = guard.prepare(&format!(
            "SELECT {AUC_COLS} FROM auctions WHERE guild_id=?1"
        )) else {
            return Vec::new();
        };
        stmt.query_map(params![guild], row_auction)
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    };
    let now = now();
    all.retain(|a| {
        let tab_ok = match tab {
            "characters" => a.source_type == "character",
            "items" => a.source_type == "item",
            "mine" => user.is_some_and(|u| a.seller_id == u),
            "bids" => user.is_some_and(|u| a.current_bidder_id.as_deref() == Some(u) || guard.query_row("SELECT COUNT(*) FROM auction_bids WHERE auction_id=?1 AND user_id=?2", params![a.id, u], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0),
            "watchlist" => user.is_some_and(|u| { guard.query_row("SELECT COUNT(*) FROM auction_watchlists WHERE guild_id=?1 AND user_id=?2 AND auction_id=?3", params![guild, u, a.id], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0 }),
            "history" => a.status != "ACTIVE",
            _ => a.status == "ACTIVE",
        };
        tab_ok && (rarity.is_empty() || a.rarity == rarity) && (search.trim().is_empty() || a.item_name.to_lowercase().contains(&search.to_lowercase()))
    });
    match sort {
        "ending" => all.sort_by_key(|a| a.ends_at),
        "cheap" => all.sort_by_key(|a| a.current_price),
        "expensive" => all.sort_by(|a, b| b.current_price.cmp(&a.current_price)),
        "bids" => all.sort_by(|a, b| b.bid_count.cmp(&a.bid_count)),
        _ => all.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
    }
    let _ = now;
    all.truncate(25);
    all
}

pub fn create_auction_item(
    guild: &str,
    seller: &str,
    def_id: &str,
    quantity: i64,
    start: i64,
    reserve: i64,
    buy_now: i64,
    duration_minutes: i64,
    now: i64,
) -> Result<AuctionView, String> {
    let Some(def) = definition(guild, def_id) else {
        return Err("Nieznany przedmiot.".into());
    };
    if !def.auctionable {
        return Err("Tego przedmiotu nie można wystawić na aukcję.".into());
    }
    let settings = auction_settings(guild);
    if !settings.allowed_item_types.is_empty()
        && !settings
            .allowed_item_types
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&def.item_type))
    {
        return Err("Ten typ przedmiotu nie może być wystawiony na aukcję.".into());
    }
    if quantity <= 0 || quantity > available_quantity(guild, seller, def_id) {
        return Err("Nie masz wystarczającej ilości przedmiotu.".into());
    }
    if def.max_stack <= 1 && quantity > 1 {
        return Err("Przedmiot unikalny można wystawić tylko pojedynczo.".into());
    }
    let view = create_auction_common(
        guild,
        seller,
        "item",
        def_id,
        quantity,
        &def.name,
        &def.rarity,
        &def.image,
        start,
        reserve,
        buy_now,
        duration_minutes,
        now,
    )?;
    let reservation = match reserve_items(
        guild,
        seller,
        def_id,
        quantity,
        "auction",
        &view.id,
        view.ends_at + 3600,
        now,
    ) {
        Ok(id) => id,
        Err(err) => {
            let _ = cancel_auction(
                &view.id,
                seller,
                true,
                "Nie udało się zarezerwować przedmiotu",
                now,
            );
            return Err(err);
        }
    };
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let _ = guard.execute(
        "UPDATE auctions SET source_id=?2 WHERE id=?1",
        params![view.id, format!("{def_id}|{reservation}")],
    );
    drop(guard);
    let mut updated = view;
    updated.source_id = format!("{def_id}|{reservation}");
    Ok(updated)
}

pub fn create_auction_character(
    guild: &str,
    seller: &str,
    character_id: i64,
    start: i64,
    reserve: i64,
    buy_now: i64,
    duration_minutes: i64,
    now: i64,
) -> Result<AuctionView, String> {
    let Some(ch) = crate::storage::collection::get_character(character_id) else {
        return Err("Nie znaleziono postaci.".into());
    };
    let Some((owner, _, _, _)) = crate::storage::collection::owner_of(guild, character_id) else {
        return Err("Postać nie ma właściciela.".into());
    };
    if owner != seller {
        return Err("Nie posiadasz tej postaci.".into());
    }
    let price = eco::character_price(guild, &ch).0;
    let _ = price;
    create_auction_common(
        guild,
        seller,
        "character",
        &character_id.to_string(),
        1,
        &ch.name,
        &ch.rarity,
        &ch.image,
        start,
        reserve,
        buy_now,
        duration_minutes,
        now,
    )
}

fn create_auction_common(
    guild: &str,
    seller: &str,
    source_type: &str,
    source_id: &str,
    quantity: i64,
    name: &str,
    rarity: &str,
    image: &str,
    start: i64,
    reserve: i64,
    buy_now: i64,
    duration_minutes: i64,
    now: i64,
) -> Result<AuctionView, String> {
    let settings = auction_settings(guild);
    if !settings.enabled {
        return Err("Aukcje są wyłączone.".into());
    }
    if start < settings.min_price || start > settings.max_price || start <= 0 {
        return Err("Nieprawidłowa cena początkowa.".into());
    }
    if reserve > 0 && reserve < start {
        return Err("Cena minimalna nie może być niższa od ceny początkowej.".into());
    }
    if buy_now > 0 && (buy_now < start || (reserve > 0 && buy_now < reserve)) {
        return Err("Cena Kup teraz musi być wyższa od ceny początkowej i minimalnej.".into());
    }
    if duration_minutes < settings.min_duration_minutes
        || duration_minutes > settings.max_duration_minutes
    {
        return Err(format!(
            "Czas trwania musi wynosić {}–{} minut.",
            settings.min_duration_minutes, settings.max_duration_minutes
        ));
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let active_count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM auctions WHERE guild_id=?1 AND seller_id=?2 AND status='ACTIVE'",
            params![guild, seller],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let bonus_slots: i64 = tx.query_row("SELECT COALESCE(SUM(value),0) FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND effect_type='AUCTION_SLOT'", params![guild, seller], |r| r.get::<_, f64>(0)).unwrap_or(0.0) as i64;
    let max_limit = settings.max_active_per_user + bonus_slots;
    let mut used_ticket = false;
    if active_count >= settings.max_active_per_user {
        if active_count < max_limit && bonus_slots > 0 {
            if let Some((id, _)) = tx.query_row("SELECT id, value FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND effect_type='AUCTION_SLOT' LIMIT 1", params![guild, seller], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))).optional().ok().flatten() {
                let _ = tx.execute("DELETE FROM active_effects WHERE id=?1", params![id]);
                used_ticket = true;
            }
        }
        if !used_ticket {
            return Err(format!(
                "Limit aktywnych aukcji to {}.",
                settings.max_active_per_user
            ));
        }
    }
    let id = nid();
    if settings.listing_fee > 0 {
        let fee = settings.listing_fee;
        eco::reserve_tx(
            &tx,
            guild,
            seller,
            fee,
            "auction",
            "Opłata za wystawienie aukcji",
            &format!("auction_listing_reserve:{id}"),
            now,
        )
        .map_err(|e| e.to_string())?;
        eco::capture_reserved_tx(
            &tx,
            guild,
            seller,
            fee,
            None,
            "auction",
            &format!("Opłata za wystawienie aukcji #{id}"),
            &format!("auction_listing_fee:{id}"),
            now,
        )
        .map_err(|e| e.to_string())?;
    }
    let min_inc = (start as f64 * settings.min_increment_percent / 100.0)
        .ceil()
        .max(settings.min_increment_flat as f64) as i64;
    let fee = settings.fee_percent;
    let ends = now + duration_minutes * 60;
    tx.execute("INSERT INTO auctions(id,guild_id,seller_id,source_type,source_id,quantity,item_name,rarity,image,starting_price,current_price,min_price,buy_now,min_increment,fee_percent,status,created_at,ends_at,original_ends_at,anti_sniping,auto_bid_enabled,max_extension_seconds) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10,?11,?12,?13,?14,'ACTIVE',?15,?16,?16,?17,?18,?19)", params![id, guild, seller, source_type, source_id, quantity, name, rarity, image, start, reserve, buy_now, min_inc, fee, now, ends, settings.anti_sniping as i64, settings.auto_bid_enabled as i64, settings.max_extension_seconds]).map_err(|e| e.to_string())?;
    log_auction_status(&tx, &id, guild, "", "ACTIVE", "Wystawienie aukcji", now);
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    let _ = record_event(
        guild,
        seller,
        "AUCTIONS_CREATED",
        1.0,
        &format!("auction_create:{id}"),
        now,
    );
    auction_get(&id).ok_or_else(|| "Nie udało się utworzyć aukcji.".into())
}

fn log_auction_status(
    tx: &Transaction<'_>,
    auction_id: &str,
    guild: &str,
    from: &str,
    to: &str,
    reason: &str,
    now: i64,
) {
    let _ = tx.execute("INSERT INTO auction_status_history(auction_id,guild_id,from_status,to_status,reason,created_at) VALUES (?1,?2,?3,?4,?5,?6)", params![auction_id, guild, from, to, reason, now]);
}

#[derive(Debug, Clone, Serialize)]
pub enum BidOutcome {
    Placed {
        price: i64,
        leader: String,
        auto_countered: bool,
    },
    BoughtNow {
        price: i64,
    },
    Error(String),
}

pub fn place_bid(
    auction_id: &str,
    bidder: &str,
    amount: i64,
    auto_max: i64,
    now: i64,
) -> BidOutcome {
    let Some(conn) = conn() else {
        return BidOutcome::Error("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = guard.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return BidOutcome::Error("Błąd transakcji.".into());
    };
    let row: Option<(String, String, String, String, i64, i64, i64, f64, i64, Option<String>, i64, i64)> = tx
        .query_row(
            "SELECT guild_id,seller_id,source_type,status,current_price,buy_now,min_increment,fee_percent,ends_at,current_bidder_id,extended_seconds,max_extension_seconds FROM auctions WHERE id=?1",
            params![auction_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?)),
        )
        .optional()
        .ok()
        .flatten();
    let Some((
        guild,
        seller,
        _source,
        status,
        current,
        buy_now,
        min_inc,
        _fee,
        ends,
        current_bidder,
        extended,
        max_ext,
    )) = row
    else {
        return BidOutcome::Error("Nie znaleziono aukcji.".into());
    };
    if status != "ACTIVE" {
        return BidOutcome::Error("Aukcja nie jest aktywna.".into());
    }
    if ends <= now {
        return BidOutcome::Error("Aukcja już się zakończyła.".into());
    }
    if bidder == seller {
        return BidOutcome::Error("Nie możesz licytować własnej aukcji.".into());
    }
    let settings = auction_settings_tx(&tx, &guild);
    let auto_max = if settings.auto_bid_enabled {
        auto_max
    } else {
        0
    };
    if amount <= 0 {
        return BidOutcome::Error("Podaj kwotę oferty.".into());
    }
    if amount > settings.max_price {
        return BidOutcome::Error("Oferta przekracza maksymalną cenę aukcji.".into());
    }
    if auto_max > 0 && auto_max < amount {
        return BidOutcome::Error(
            "Maksymalna kwota automatycznej licytacji jest niższa od oferty.".into(),
        );
    }
    let required = if current_bidder.is_none() {
        current
    } else {
        match current.checked_add(min_inc) {
            Some(v) => v,
            None => {
                return BidOutcome::Error("Cena aukcji przekroczyła dopuszczalny zakres.".into());
            }
        }
    };
    let real_amount = amount.max(required);
    if real_amount > settings.max_price {
        return BidOutcome::Error("Oferta przekracza maksymalną cenę aukcji.".into());
    }
    if real_amount > buy_now && buy_now > 0 {
        return BidOutcome::Error("Oferta przekracza cenę Kup teraz.".into());
    }
    let wallet = match eco::wallet_tx(&tx, &guild, bidder, now) {
        Ok(w) => w,
        Err(err) => return BidOutcome::Error(err.to_string()),
    };
    let previous_holder = current_bidder.clone();
    let additional = if previous_holder.as_deref() == Some(bidder) {
        real_amount - current
    } else {
        real_amount
    };
    if additional <= 0 {
        return BidOutcome::Error("Oferta musi być wyższa od aktualnej.".into());
    }
    if wallet.cash < additional {
        return BidOutcome::Error(format!(
            "Brak środków: potrzebujesz dodatkowo {additional}."
        ));
    }
    let idem = format!("auction_bid:{auction_id}:{bidder}:{}", now);
    if let Err(err) = eco::reserve_tx(
        &tx,
        &guild,
        bidder,
        additional,
        "auction",
        "Rezerwacja oferty aukcyjnej",
        &idem,
        now,
    ) {
        return BidOutcome::Error(err.to_string());
    }
    if let Some(prev) = &previous_holder {
        if prev != bidder {
            let prev_idem = format!("auction_bid_release:{auction_id}:{prev}:{}", now);
            let _ = eco::release_reserved_tx(
                &tx,
                &guild,
                prev,
                current,
                "auction",
                "Zwolnienie rezerwacji poprzedniego prowadzącego",
                &prev_idem,
                now,
            );
        }
    }
    let _ = tx.execute(
        "INSERT INTO auction_bids(auction_id,user_id,amount,max_auto,created_at) VALUES (?1,?2,?3,?4,?5)",
        params![auction_id, bidder, real_amount, auto_max.max(real_amount), now],
    );
    let mut new_ends = ends;
    let mut new_extended = extended;
    if settings.anti_sniping
        && ends - now <= settings.anti_sniping_seconds
        && max_ext - extended >= settings.anti_sniping_extend_seconds
    {
        new_ends = ends + settings.anti_sniping_extend_seconds;
        new_extended = extended + settings.anti_sniping_extend_seconds;
    }
    if tx.execute(
        "UPDATE auctions SET current_price=?2, current_bidder_id=?3, bid_count=bid_count+1, ends_at=?4, extended_seconds=?5 WHERE id=?1 AND status='ACTIVE'",
        params![auction_id, real_amount, bidder, new_ends, new_extended],
    ).is_err() {
        return BidOutcome::Error("Nie udało się zapisać oferty.".into());
    }
    if auto_max > real_amount {
        let _ = tx.execute(
            "INSERT INTO auction_auto_bids(auction_id,user_id,max_amount,created_at) VALUES (?1,?2,?3,?4) ON CONFLICT(auction_id,user_id) DO UPDATE SET max_amount=MAX(max_amount,excluded.max_amount), created_at=excluded.created_at",
            params![auction_id, bidder, auto_max, now],
        );
    }
    let mut leader = bidder.to_string();
    let mut final_price = real_amount;
    let mut auto_countered = false;
    let mut blocked: Vec<String> = Vec::new();
    for iter in 0..100 {
        if !settings.auto_bid_enabled {
            break;
        }
        let wanted = match final_price.checked_add(min_inc) {
            Some(v) => v,
            None => break,
        };
        if wanted > settings.max_price {
            break;
        }
        let candidates: Vec<(String, i64)> = {
            let mut stmt = match tx.prepare("SELECT user_id,max_amount FROM auction_auto_bids WHERE auction_id=?1 AND user_id<>?2 AND max_amount>=?3 ORDER BY max_amount DESC, created_at ASC LIMIT 20") {
                Ok(s) => s,
                Err(_) => break,
            };
            stmt.query_map(params![auction_id, leader, wanted], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
        };
        let Some((challenger, challenger_max)) =
            candidates.into_iter().find(|(u, _)| !blocked.contains(u))
        else {
            break;
        };
        let next_bid = wanted.min(challenger_max);
        if next_bid <= final_price {
            break;
        }
        let challenger_wallet = match eco::wallet_tx(&tx, &guild, &challenger, now) {
            Ok(w) => w,
            Err(_) => {
                blocked.push(challenger);
                continue;
            }
        };
        if challenger_wallet.cash < next_bid {
            blocked.push(challenger);
            continue;
        }
        let cidem = format!("auction_auto:{auction_id}:{challenger}:{now}:{iter}:{next_bid}");
        if eco::reserve_tx(
            &tx,
            &guild,
            &challenger,
            next_bid,
            "auction",
            "Automatyczna licytacja",
            &cidem,
            now,
        )
        .is_err()
        {
            blocked.push(challenger);
            continue;
        }
        let _ = eco::release_reserved_tx(
            &tx,
            &guild,
            &leader,
            final_price,
            "auction",
            "Zwolnienie rezerwacji po automatycznej licytacji",
            &format!("{cidem}:rel"),
            now,
        );
        let _ = tx.execute(
            "INSERT INTO auction_bids(auction_id,user_id,amount,max_auto,created_at) VALUES (?1,?2,?3,?4,?5)",
            params![auction_id, challenger, next_bid, challenger_max, now],
        );
        let _ = tx.execute(
            "UPDATE auctions SET current_price=?2, current_bidder_id=?3, bid_count=bid_count+1 WHERE id=?1",
            params![auction_id, next_bid, challenger],
        );
        final_price = next_bid;
        leader = challenger;
        auto_countered = true;
    }
    if tx.commit().is_err() {
        return BidOutcome::Error("Nie udało się zatwierdzić oferty.".into());
    }
    drop(guard);
    let _ = record_event(
        &guild,
        bidder,
        "AUCTION_BID",
        1.0,
        &format!("bid:{auction_id}:{bidder}:{now}"),
        now,
    );
    if let Some(prev) = &previous_holder {
        if prev != bidder && prev != &leader {
            push_notification(
                &guild,
                prev,
                "auction_outbid",
                "Przebito Twoją ofertę",
                &format!(
                    "Twoja oferta na aukcji `{auction_id}` została przebita. Aktualna cena: **{final_price}**. Możesz licytować dalej w `/aukcje`."
                ),
                json!({"auctionId":auction_id,"price":final_price}),
                now,
            );
        }
    }
    notify_watchers(
        &guild,
        auction_id,
        &[seller.clone(), bidder.to_string(), leader.clone()],
        "auction_price",
        "Zmiana ceny obserwowanej aukcji",
        &format!("Cena aukcji `{auction_id}` zmieniła się na **{final_price}**."),
        json!({"auctionId":auction_id,"price":final_price}),
        now,
    );
    BidOutcome::Placed {
        price: final_price,
        leader,
        auto_countered,
    }
}

pub fn buy_now(auction_id: &str, buyer: &str, now: i64) -> Result<(String, i64, i64), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let row: Option<(String,String,String,i64,i64,i64,Option<String>,String,String)> = tx.query_row("SELECT guild_id,seller_id,status,buy_now,ends_at,current_price,current_bidder_id,source_type,source_id FROM auctions WHERE id=?1", params![auction_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?))).optional().ok().flatten();
    let Some((
        guild,
        seller,
        status,
        buy_price,
        ends,
        current_price,
        current_bidder,
        source_type,
        source_id,
    )) = row
    else {
        return Err("Nie znaleziono aukcji.".into());
    };
    if status != "ACTIVE" || buy_price <= 0 {
        return Err("Kup teraz jest niedostępne.".into());
    }
    if ends <= now {
        return Err("Aukcja już się zakończyła.".into());
    }
    if buyer == seller {
        return Err("Nie możesz kupić własnej aukcji.".into());
    }
    let settings = auction_settings_tx(&tx, &guild);
    if !settings.buy_now_enabled {
        return Err("Kup teraz jest wyłączone.".into());
    }
    let fee_percent: f64 = tx
        .query_row(
            "SELECT fee_percent FROM auctions WHERE id=?1",
            params![auction_id],
            |r| r.get(0),
        )
        .unwrap_or(settings.fee_percent);
    let fee = ((buy_price as f64) * fee_percent / 100.0).floor() as i64;
    let seller_amount = buy_price - fee;
    let wallet = eco::wallet_tx(&tx, &guild, buyer, now).map_err(|e| e.to_string())?;
    if wallet.cash < buy_price {
        return Err(format!("Brak środków: potrzebujesz {buy_price}."));
    }
    eco::reserve_tx(
        &tx,
        &guild,
        buyer,
        buy_price,
        "auction",
        "Zakup Kup teraz",
        &format!("auction_buy_reserve:{auction_id}"),
        now,
    )
    .map_err(|e| e.to_string())?;
    eco::capture_reserved_tx(
        &tx,
        &guild,
        buyer,
        buy_price,
        Some(&seller),
        "auction",
        &format!("Zakup aukcyjny #{auction_id}"),
        &format!("auction_buy_capture:{auction_id}"),
        now,
    )
    .map_err(|e| e.to_string())?;
    eco::credit_sale_tx(
        &tx,
        &guild,
        &seller,
        seller_amount,
        Some(buyer),
        "auction",
        &format!("Sprzedaż aukcyjna #{auction_id}"),
        &format!("auction_sale:{auction_id}"),
        now,
    )
    .map_err(|e| e.to_string())?;
    if let Some(prev) = &current_bidder {
        if prev != buyer {
            let _ = eco::release_reserved_tx(
                &tx,
                &guild,
                prev,
                current_price,
                "auction",
                "Zwolnienie rezerwacji po Kup teraz",
                &format!("auction_buy_release:{auction_id}:{prev}"),
                now,
            );
        }
    }
    deliver_auction_asset(&tx, &guild, &seller, buyer, &source_type, &source_id, now)?;
    tx.execute("UPDATE auctions SET status='SOLD', current_price=?2, current_bidder_id=?3, settled_at=?4 WHERE id=?1 AND status='ACTIVE'", params![auction_id, buy_price, buyer, now]).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO auction_settlements(auction_id,guild_id,seller_id,winner_id,final_price,fee,seller_amount,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,'SOLD',?8)", params![auction_id, guild, seller, buyer, buy_price, fee, seller_amount, now]).ok();
    log_auction_status(&tx, auction_id, &guild, "ACTIVE", "SOLD", "Kup teraz", now);
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    let _ = record_event(
        &guild,
        buyer,
        "AUCTIONS_WON",
        1.0,
        &format!("auction_buy:{auction_id}"),
        now,
    );
    let _ = record_event(
        &guild,
        &seller,
        "AUCTIONS_SOLD",
        1.0,
        &format!("auction_buy:{auction_id}"),
        now,
    );
    if source_type == "character" {
        let _ = record_event(
            &guild,
            buyer,
            "CHARACTER_PURCHASES",
            1.0,
            &format!("auction_buy_char:{auction_id}"),
            now,
        );
        let _ = record_event(
            &guild,
            &seller,
            "CHARACTER_SALES",
            1.0,
            &format!("auction_buy_char:{auction_id}"),
            now,
        );
    } else {
        let _ = record_event(
            &guild,
            buyer,
            "ITEMS_PURCHASED",
            1.0,
            &format!("auction_buy_item:{auction_id}"),
            now,
        );
    }
    push_notification(
        &guild,
        buyer,
        "auction_won",
        "Wygrano aukcję",
        &format!(
            "Kupiłeś przedmiot z aukcji `{auction_id}` za **{buy_price}**. Przedmiot został przekazany do ekwipunku/kolekcji."
        ),
        json!({"auctionId":auction_id,"price":buy_price}),
        now,
    );
    push_notification(
        &guild,
        &seller,
        "auction_sold",
        "Sprzedano przedmiot",
        &format!(
            "Twoja aukcja `{auction_id}` została sprzedana za **{buy_price}**. Otrzymałeś **{seller_amount}** po prowizji **{fee}**."
        ),
        json!({"auctionId":auction_id,"price":buy_price,"fee":fee}),
        now,
    );
    if let Some(prev) = &current_bidder {
        if prev != buyer {
            push_notification(
                &guild,
                prev,
                "auction_lost",
                "Przegrano aukcję",
                &format!(
                    "Aukcja `{auction_id}` została zakończona przez Kup teraz. Zarezerwowane środki zostały zwolnione."
                ),
                json!({"auctionId":auction_id}),
                now,
            );
        }
    }
    notify_watchers(
        &guild,
        auction_id,
        &[seller.clone(), buyer.to_string()],
        "auction_ended",
        "Obserwowana aukcja zakończona",
        &format!("Aukcja `{auction_id}` zakończyła się sprzedażą za **{buy_price}**."),
        json!({"auctionId":auction_id}),
        now,
    );
    let _ = settings;
    Ok((seller, buy_price, seller_amount))
}

fn deliver_auction_asset(
    tx: &Transaction<'_>,
    guild: &str,
    seller: &str,
    buyer: &str,
    source_type: &str,
    source_id: &str,
    now: i64,
) -> Result<(), String> {
    match source_type {
        "character" => {
            let char_id: i64 = source_id
                .parse()
                .map_err(|_| "Nieprawidłowa postać.".to_string())?;
            tx.execute(
                "DELETE FROM ownership WHERE guild_id=?1 AND character_id=?2 AND user_id=?3",
                params![guild, char_id, seller],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO ownership(guild_id,character_id,user_id,claimed_at,favorite,tradeable) VALUES (?1,?2,?3,?4,0,1) ON CONFLICT(guild_id,character_id) DO UPDATE SET user_id=excluded.user_id, claimed_at=excluded.claimed_at", params![guild, char_id, buyer, now]).map_err(|e| e.to_string())?;
            tx.execute("INSERT OR IGNORE INTO character_bonds(guild_id,user_id,character_id,bond_xp,last_bond_at) VALUES (?1,?2,?3,0,0)", params![guild, buyer, char_id]).ok();
            tx.execute("INSERT INTO ownership_history(guild_id,character_id,user_id,from_user_id,action,created_at) VALUES (?1,?2,?3,?4,'auction',?5)", params![guild, char_id, buyer, seller, now]).ok();
        }
        "item" => {
            let (def_id, res_id) = source_id.split_once('|').unwrap_or((source_id, ""));
            let (qty, reserved_id): (i64, Option<(String, i64)>) = {
                let q: i64 = tx
                    .query_row(
                        "SELECT quantity FROM auctions WHERE source_id=?1",
                        params![source_id],
                        |r| r.get(0),
                    )
                    .unwrap_or(1);
                let res: Option<(String, i64)> = tx
                    .query_row(
                        "SELECT id, quantity FROM inventory_reservations WHERE id=?1",
                        params![res_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .ok()
                    .flatten();
                (q, res)
            };
            let qty = reserved_id.as_ref().map(|(_, q)| *q).unwrap_or(qty);
            if !res_id.is_empty() {
                tx.execute(
                    "UPDATE inventory_reservations SET status='settled' WHERE id=?1",
                    params![res_id],
                )
                .ok();
            }
            tx.execute("UPDATE inventory_entries SET quantity=quantity-?4, reserved=MAX(0,reserved-?4), updated_at=?5 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, seller, def_id, qty, now]).map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,?4,0,?5) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+?4, updated_at=?5", params![guild, buyer, def_id, qty, now]).map_err(|e| e.to_string())?;
            let stackable = definition_tx(tx, guild, def_id)
                .map(|d| d.max_stack > 1)
                .unwrap_or(true);
            if !stackable {
                let instance: Option<String> = tx.query_row("SELECT id FROM item_instances WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3 AND equipped=0 ORDER BY created_at ASC LIMIT 1", params![guild, seller, def_id], |r| r.get(0)).optional().ok().flatten();
                if let Some(instance_id) = instance {
                    tx.execute("UPDATE item_instances SET user_id=?4, guild_id=?1, equipped=0 WHERE id=?2 AND user_id=?3", params![guild, instance_id, seller, buyer]).map_err(|e| e.to_string())?;
                } else {
                    let expires: i64 = definition_tx(tx, guild, def_id)
                        .map(|d| {
                            if d.expires_seconds > 0 {
                                now + d.expires_seconds
                            } else {
                                0
                            }
                        })
                        .unwrap_or(0);
                    tx.execute("INSERT INTO item_instances(id,guild_id,user_id,definition_id,equipped,expires_at,metadata_json,created_at) VALUES (?1,?2,?3,?4,0,?5,'{}',?6)", params![nid(), guild, buyer, def_id, expires, now]).map_err(|e| e.to_string())?;
                }
            }
            tx.execute("INSERT INTO inventory_transactions(guild_id,user_id,definition_id,amount,kind,module,reason,ref,created_at) VALUES (?1,?2,?3,?4,'AUCTION_TRANSFER','auction','Przekazanie aukcyjne',?5,?6)", params![guild, buyer, def_id, qty, source_id, now]).ok();
            tx.execute("INSERT INTO inventory_transactions(guild_id,user_id,definition_id,amount,kind,module,reason,ref,created_at) VALUES (?1,?2,?3,?4,'AUCTION_SOLD','auction','Sprzedaż aukcyjna',?5,?6)", params![guild, seller, def_id, -qty, source_id, now]).ok();
        }
        _ => return Err("Nieobsługiwany typ aukcji.".into()),
    }
    Ok(())
}

pub fn cancel_auction(
    auction_id: &str,
    actor: &str,
    admin: bool,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let row: Option<(String,String,String,i64,Option<String>,i64,String,String)> = tx.query_row("SELECT guild_id,seller_id,status,bid_count,current_bidder_id,current_price,source_type,source_id FROM auctions WHERE id=?1", params![auction_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).optional().ok().flatten();
    let Some((guild, seller, status, bid_count, bidder, price, source_type, source_id)) = row
    else {
        return Err("Nie znaleziono aukcji.".into());
    };
    if status != "ACTIVE" {
        return Err("Aukcja nie jest aktywna.".into());
    }
    if !admin && seller != actor {
        return Err("To nie Twoja aukcja.".into());
    }
    if !admin && bid_count > 0 {
        return Err("Nie można anulować aukcji z ofertami.".into());
    }
    if let Some(bidder) = &bidder {
        let _ = eco::release_reserved_tx(
            &tx,
            &guild,
            bidder,
            price,
            "auction",
            "Anulowanie aukcji",
            &format!("auction_cancel_release:{auction_id}"),
            now,
        );
    }
    if source_type == "item" {
        if let Some((_, res_id)) = source_id.split_once('|') {
            if !res_id.is_empty() {
                tx.execute(
                    "UPDATE inventory_reservations SET status='released' WHERE id=?1",
                    params![res_id],
                )
                .ok();
                tx.execute("UPDATE inventory_entries SET reserved=MAX(0,reserved-(SELECT quantity FROM inventory_reservations WHERE id=?1)), updated_at=?2 WHERE guild_id=?3 AND user_id=?4 AND definition_id=(SELECT definition_id FROM inventory_reservations WHERE id=?1)", params![res_id, now, guild, seller]).ok();
            }
        }
    }
    tx.execute(
        "UPDATE auctions SET status='CANCELLED', cancelled_reason=?2, settled_at=?3 WHERE id=?1",
        params![auction_id, reason, now],
    )
    .map_err(|e| e.to_string())?;
    log_auction_status(&tx, auction_id, &guild, "ACTIVE", "CANCELLED", reason, now);
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    if admin {
        eco::audit(
            &guild,
            actor,
            "cancel_auction",
            auction_id,
            reason,
            &format!("admin={admin}"),
            now,
        );
    }
    push_notification(
        &guild,
        &seller,
        "auction_cancelled",
        "Aukcja została anulowana",
        &format!(
            "Aukcja `{auction_id}` została anulowana. Powód: {reason}. Rezerwacje zostały zwolnione."
        ),
        json!({"auctionId":auction_id}),
        now,
    );
    if let Some(prev) = &bidder {
        if prev != &seller {
            push_notification(
                &guild,
                prev,
                "auction_cancelled",
                "Aukcja została anulowana",
                &format!(
                    "Aukcja `{auction_id}`, w której licytowałeś, została anulowana. Zarezerwowane środki zostały zwolnione."
                ),
                json!({"auctionId":auction_id}),
                now,
            );
        }
    }
    notify_watchers(
        &guild,
        auction_id,
        &[seller.clone()],
        "auction_cancelled",
        "Anulowano obserwowaną aukcję",
        &format!("Aukcja `{auction_id}` została anulowana."),
        json!({"auctionId":auction_id}),
        now,
    );
    Ok(())
}

pub fn settle_due_auctions(now: i64) -> usize {
    let Some(conn) = conn() else { return 0 };
    let due_ids: Vec<String> = {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut stmt) = guard.prepare("SELECT id FROM auctions WHERE status='ACTIVE' AND ends_at<=?1 ORDER BY ends_at LIMIT 50") else { return 0 };
        stmt.query_map(params![now], |r| r.get(0))
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
    };
    let mut count = 0;
    for id in due_ids {
        if settle_one(&id, now) {
            count += 1;
        }
    }
    count
}

fn settle_one(id: &str, now: i64) -> bool {
    let Some(conn) = conn() else { return false };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = guard.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return false;
    };
    let row: Option<(String,String,String,i64,Option<String>,i64,f64,String,String)> = tx.query_row("SELECT guild_id,seller_id,status,current_price,current_bidder_id,min_price,fee_percent,source_type,source_id FROM auctions WHERE id=?1", params![id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?))).optional().ok().flatten();
    let Some((
        guild,
        seller,
        status,
        price,
        bidder,
        min_price,
        fee_percent,
        source_type,
        source_id,
    )) = row
    else {
        return false;
    };
    if status != "ACTIVE" {
        return true;
    }
    let sold = bidder.is_some() && price >= min_price && price > 0;
    if sold {
        let Some(buyer) = bidder else { return false };
        let fee = ((price as f64) * fee_percent / 100.0).floor() as i64;
        let seller_amount = price - fee;
        if eco::capture_reserved_tx(
            &tx,
            &guild,
            &buyer,
            price,
            Some(&seller),
            "auction",
            &format!("Rozliczenie aukcji #{id}"),
            &format!("auction_settle_capture:{id}"),
            now,
        )
        .is_err()
        {
            return false;
        }
        if eco::credit_sale_tx(
            &tx,
            &guild,
            &seller,
            seller_amount,
            Some(&buyer),
            "auction",
            &format!("Sprzedaż aukcyjna #{id}"),
            &format!("auction_settle_sale:{id}"),
            now,
        )
        .is_err()
        {
            return false;
        }
        if deliver_auction_asset(&tx, &guild, &seller, &buyer, &source_type, &source_id, now)
            .is_err()
        {
            return false;
        }
        tx.execute(
            "UPDATE auctions SET status='SOLD', settled_at=?2 WHERE id=?1 AND status='ACTIVE'",
            params![id, now],
        )
        .ok();
        tx.execute("INSERT OR IGNORE INTO auction_settlements(auction_id,guild_id,seller_id,winner_id,final_price,fee,seller_amount,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,'SOLD',?8)", params![id, guild, seller, buyer, price, fee, seller_amount, now]).ok();
        log_auction_status(&tx, id, &guild, "ACTIVE", "SOLD", "Rozliczenie aukcji", now);
        tx.commit().ok();
        drop(guard);
        let _ = record_event(
            &guild,
            &buyer,
            "AUCTIONS_WON",
            1.0,
            &format!("auction_settle:{id}"),
            now,
        );
        let _ = record_event(
            &guild,
            &seller,
            "AUCTIONS_SOLD",
            1.0,
            &format!("auction_settle:{id}"),
            now,
        );
        if source_type == "character" {
            let _ = record_event(
                &guild,
                &buyer,
                "CHARACTER_PURCHASES",
                1.0,
                &format!("auction_settle_char:{id}"),
                now,
            );
            let _ = record_event(
                &guild,
                &seller,
                "CHARACTER_SALES",
                1.0,
                &format!("auction_settle_char:{id}"),
                now,
            );
        } else {
            let _ = record_event(
                &guild,
                &buyer,
                "ITEMS_PURCHASED",
                1.0,
                &format!("auction_settle_item:{id}"),
                now,
            );
        }
        push_notification(
            &guild,
            &buyer,
            "auction_won",
            "Wygrano aukcję",
            &format!(
                "Wygrałeś aukcję `{id}` za **{price}**. Przedmiot został przekazany do Twojego ekwipunku/kolekcji."
            ),
            json!({"auctionId":id,"price":price}),
            now,
        );
        push_notification(
            &guild,
            &seller,
            "auction_sold",
            "Sprzedano przedmiot",
            &format!(
                "Twoja aukcja `{id}` została sprzedana za **{price}**. Otrzymałeś **{seller_amount}** po prowizji **{fee}**."
            ),
            json!({"auctionId":id,"price":price,"fee":fee}),
            now,
        );
        notify_watchers(
            &guild,
            id,
            &[seller.clone(), buyer.to_string()],
            "auction_ended",
            "Obserwowana aukcja zakończona",
            &format!("Aukcja `{id}` zakończyła się sprzedażą za **{price}**."),
            json!({"auctionId":id}),
            now,
        );
        true
    } else {
        if let Some(bidder) = &bidder {
            let _ = eco::release_reserved_tx(
                &tx,
                &guild,
                bidder,
                price,
                "auction",
                "Aukcja bez sprzedaży",
                &format!("auction_settle_release:{id}"),
                now,
            );
        }
        if source_type == "item" {
            if let Some((_, res_id)) = source_id.split_once('|') {
                if !res_id.is_empty() {
                    tx.execute(
                        "UPDATE inventory_reservations SET status='expired' WHERE id=?1",
                        params![res_id],
                    )
                    .ok();
                    tx.execute("UPDATE inventory_entries SET reserved=MAX(0,reserved-(SELECT quantity FROM inventory_reservations WHERE id=?1)), updated_at=?2 WHERE guild_id=?3 AND user_id=?4 AND definition_id=(SELECT definition_id FROM inventory_reservations WHERE id=?1)", params![res_id, now, guild, seller]).ok();
                }
            }
        }
        tx.execute(
            "UPDATE auctions SET status='EXPIRED', settled_at=?2 WHERE id=?1 AND status='ACTIVE'",
            params![id, now],
        )
        .ok();
        tx.execute("INSERT OR IGNORE INTO auction_settlements(auction_id,guild_id,seller_id,winner_id,final_price,fee,seller_amount,status,created_at) VALUES (?1,?2,?3,NULL,0,0,0,'EXPIRED',?4)", params![id, guild, seller, now]).ok();
        log_auction_status(
            &tx,
            id,
            &guild,
            "ACTIVE",
            "EXPIRED",
            if bidder.is_some() {
                "Cena minimalna nie została osiągnięta"
            } else {
                "Brak ofert"
            },
            now,
        );
        tx.commit().ok();
        drop(guard);
        push_notification(
            &guild,
            &seller,
            "auction_expired",
            "Aukcja zakończyła się bez sprzedaży",
            &format!(
                "Aukcja `{id}` zakończyła się bez sprzedaży. Przedmiot został zwrócony, a rezerwacje zwolnione."
            ),
            json!({"auctionId":id}),
            now,
        );
        if let Some(bidder) = &bidder {
            push_notification(
                &guild,
                bidder,
                "auction_lost",
                "Przegrano aukcję",
                &format!(
                    "Aukcja `{id}` zakończyła się bez sprzedaży. Zarezerwowane środki zostały zwolnione."
                ),
                json!({"auctionId":id}),
                now,
            );
        }
        notify_watchers(
            &guild,
            id,
            &[seller.clone()],
            "auction_ended",
            "Obserwowana aukcja zakończona",
            &format!("Aukcja `{id}` zakończyła się bez sprzedaży."),
            json!({"auctionId":id}),
            now,
        );
        true
    }
}

pub fn watch_auction(guild: &str, user: &str, auction_id: &str, now: i64) -> bool {
    let Some(conn) = conn() else { return false };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let exists: i64 = guard.query_row("SELECT COUNT(*) FROM auction_watchlists WHERE guild_id=?1 AND user_id=?2 AND auction_id=?3", params![guild,user,auction_id], |r| r.get(0)).unwrap_or(0);
    if exists > 0 {
        let _ = guard.execute(
            "DELETE FROM auction_watchlists WHERE guild_id=?1 AND user_id=?2 AND auction_id=?3",
            params![guild, user, auction_id],
        );
        false
    } else {
        let _ = guard.execute("INSERT OR IGNORE INTO auction_watchlists(guild_id,user_id,auction_id,created_at) VALUES (?1,?2,?3,?4)", params![guild,user,auction_id,now]);
        true
    }
}

pub fn auction_bids(auction_id: &str) -> Vec<(String, i64, i64)> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT user_id, amount, created_at FROM auction_bids WHERE auction_id=?1 ORDER BY id DESC LIMIT 20") else { return Vec::new() };
    stmt.query_map(params![auction_id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .map(|r| r.flatten().collect())
    .unwrap_or_default()
}

pub fn notification_preferences(guild: &str, user: &str) -> Value {
    let Some(conn) = conn() else {
        return json!({"dmEnabled":true,"watchlistEnabled":true,"priceAlerts":true});
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.query_row("SELECT dm_enabled,watchlist_enabled,price_alerts FROM progression_notification_preferences WHERE guild_id=?1 AND user_id=?2", params![guild,user], |r| Ok(json!({"dmEnabled":r.get::<_,i64>(0)?!=0,"watchlistEnabled":r.get::<_,i64>(1)?!=0,"priceAlerts":r.get::<_,i64>(2)?!=0}))).unwrap_or_else(|_| json!({"dmEnabled":true,"watchlistEnabled":true,"priceAlerts":true}))
}

pub fn save_notification_preferences(
    guild: &str,
    user: &str,
    prefs: &Value,
    now: i64,
) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let dm = prefs
        .get("dmEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(true) as i64;
    let wl = prefs
        .get("watchlistEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(true) as i64;
    let pa = prefs
        .get("priceAlerts")
        .and_then(Value::as_bool)
        .unwrap_or(true) as i64;
    guard.execute("INSERT INTO progression_notification_preferences(guild_id,user_id,dm_enabled,watchlist_enabled,price_alerts,updated_at) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(guild_id,user_id) DO UPDATE SET dm_enabled=excluded.dm_enabled, watchlist_enabled=excluded.watchlist_enabled, price_alerts=excluded.price_alerts, updated_at=excluded.updated_at", params![guild,user,dm,wl,pa,now]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn push_notification(
    guild: &str,
    user: &str,
    kind: &str,
    title: &str,
    body: &str,
    data: Value,
    now: i64,
) {
    let Some(conn) = conn() else { return };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let _ = guard.execute("INSERT INTO progression_notifications(guild_id,user_id,kind,title,body,data_json,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![guild, user, kind, title, body, data.to_string(), now]);
    let _ = guard.execute(
        "DELETE FROM progression_notifications WHERE guild_id=?1 AND created_at < ?2",
        params![guild, now - 60 * 86_400],
    );
}

fn notify_watchers(
    guild: &str,
    auction_id: &str,
    exclude: &[String],
    kind: &str,
    title: &str,
    body: &str,
    data: Value,
    now: i64,
) {
    let watchers: Vec<String> = {
        let Some(conn) = conn() else { return };
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        guard.prepare("SELECT user_id FROM auction_watchlists WHERE guild_id=?1 AND auction_id=?2 LIMIT 100").ok().and_then(|mut s| s.query_map(params![guild, auction_id], |r| r.get::<_, String>(0)).ok().map(|r| r.flatten().collect())).unwrap_or_default()
    };
    let mut notified = Vec::new();
    for watcher in watchers {
        if exclude.contains(&watcher) || notified.contains(&watcher) {
            continue;
        }
        notified.push(watcher.clone());
        push_notification(guild, &watcher, kind, title, body, data.clone(), now);
    }
}

pub fn notifications_list(guild: &str, user: &str, limit: usize) -> Vec<Value> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT id,kind,title,body,data_json,read_at,created_at FROM progression_notifications WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT ?3") else { return Vec::new() };
    stmt.query_map(params![guild, user, limit as i64], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"kind":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"body":r.get::<_,String>(3)?,"data":serde_json::from_str::<Value>(&r.get::<_,String>(4)?).unwrap_or(json!({})),"readAt":r.get::<_,i64>(5)?,"createdAt":r.get::<_,i64>(6)?}))).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn mark_notification_read(guild: &str, user: &str, id: i64, now: i64) {
    let Some(conn) = conn() else { return };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let _ = guard.execute("UPDATE progression_notifications SET read_at=?4 WHERE guild_id=?1 AND user_id=?2 AND id=?3", params![guild, user, id, now]);
}

pub fn pending_dm_notifications(limit: usize) -> Vec<(i64, String, String, String, String)> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare(
        "SELECT n.id,n.guild_id,n.user_id,n.title,n.body FROM progression_notifications n
         LEFT JOIN progression_notification_preferences p ON p.guild_id=n.guild_id AND p.user_id=n.user_id
         WHERE n.delivered_at=0 AND COALESCE(p.dm_enabled,1)=1 ORDER BY n.id ASC LIMIT ?1",
    ) else { return Vec::new() };
    stmt.query_map(params![limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .map(|r| r.flatten().collect())
    .unwrap_or_default()
}

pub fn mark_notification_delivered(id: i64, now: i64) {
    let Some(conn) = conn() else { return };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let _ = guard.execute(
        "UPDATE progression_notifications SET delivered_at=?2 WHERE id=?1",
        params![id, now],
    );
}

pub fn auction_details(auction_id: &str) -> Value {
    let Some(conn) = conn() else {
        return Value::Null;
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let item: Option<Value> = guard
        .query_row(
            &format!("SELECT {AUC_COLS} FROM auctions WHERE id=?1"),
            params![auction_id],
            row_auction,
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|a| serde_json::to_value(a).ok());
    let Some(mut item) = item else {
        return Value::Null;
    };
    let mut bids = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT user_id,amount,max_auto,created_at FROM auction_bids WHERE auction_id=?1 ORDER BY id DESC LIMIT 50") {
        if let Ok(rows) = stmt.query_map(params![auction_id], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"amount":r.get::<_,i64>(1)?,"maxAuto":r.get::<_,i64>(2)?,"createdAt":r.get::<_,i64>(3)?}))) { bids.extend(rows.flatten()); }
    }
    let mut history = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT from_status,to_status,reason,created_at FROM auction_status_history WHERE auction_id=?1 ORDER BY id ASC") {
        if let Ok(rows) = stmt.query_map(params![auction_id], |r| Ok(json!({"from":r.get::<_,String>(0)?,"to":r.get::<_,String>(1)?,"reason":r.get::<_,String>(2)?,"createdAt":r.get::<_,i64>(3)?}))) { history.extend(rows.flatten()); }
    }
    let mut reservations = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT user_id,definition_id,quantity,kind,status,expires_at,created_at FROM inventory_reservations WHERE ref_id=?1") {
        if let Ok(rows) = stmt.query_map(params![auction_id], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"definitionId":r.get::<_,String>(1)?,"quantity":r.get::<_,i64>(2)?,"kind":r.get::<_,String>(3)?,"status":r.get::<_,String>(4)?,"expiresAt":r.get::<_,i64>(5)?,"createdAt":r.get::<_,i64>(6)?}))) { reservations.extend(rows.flatten()); }
    }
    let settlement: Option<Value> = guard.query_row("SELECT seller_id,winner_id,final_price,fee,seller_amount,status,created_at FROM auction_settlements WHERE auction_id=?1", params![auction_id], |r| Ok(json!({"sellerId":r.get::<_,String>(0)?,"winnerId":r.get::<_,Option<String>>(1)?,"finalPrice":r.get::<_,i64>(2)?,"fee":r.get::<_,i64>(3)?,"sellerAmount":r.get::<_,i64>(4)?,"status":r.get::<_,String>(5)?,"createdAt":r.get::<_,i64>(6)?}))).optional().ok().flatten();
    let watched: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM auction_watchlists WHERE auction_id=?1",
            params![auction_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    item["bids"] = json!(bids);
    item["statusHistory"] = json!(history);
    item["reservations"] = json!(reservations);
    item["settlement"] = settlement.unwrap_or(Value::Null);
    item["watchers"] = json!(watched);
    item
}

pub fn watchlist_auctions(guild: &str, user: &str) -> Vec<AuctionView> {
    auctions_list(guild, "watchlist", "", "", "ending", Some(user))
}

pub fn auction_history(guild: &str) -> Vec<Value> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT s.auction_id,s.seller_id,s.winner_id,s.final_price,s.fee,s.seller_amount,s.status,s.created_at,a.item_name,a.rarity,a.source_type FROM auction_settlements s LEFT JOIN auctions a ON a.id=s.auction_id WHERE s.guild_id=?1 ORDER BY s.id DESC LIMIT 200") else { return Vec::new() };
    stmt.query_map(params![guild], |r| Ok(json!({"auctionId":r.get::<_,String>(0)?,"sellerId":r.get::<_,String>(1)?,"winnerId":r.get::<_,Option<String>>(2)?,"finalPrice":r.get::<_,i64>(3)?,"fee":r.get::<_,i64>(4)?,"sellerAmount":r.get::<_,i64>(5)?,"status":r.get::<_,String>(6)?,"createdAt":r.get::<_,i64>(7)?,"itemName":r.get::<_,Option<String>>(8)?,"rarity":r.get::<_,Option<String>>(9)?,"sourceType":r.get::<_,Option<String>>(10)?}))).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn auctions_query(guild: &str, filter: &Value, user: Option<&str>) -> Vec<AuctionView> {
    let tab = filter.get("tab").and_then(Value::as_str).unwrap_or("all");
    let rarity = filter.get("rarity").and_then(Value::as_str).unwrap_or("");
    let search = filter.get("search").and_then(Value::as_str).unwrap_or("");
    let sort = filter
        .get("sort")
        .and_then(Value::as_str)
        .unwrap_or("newest");
    let mut list = auctions_list_raw(guild, tab, rarity, search, sort, user);
    let min_price = filter.get("minPrice").and_then(Value::as_i64).unwrap_or(0);
    let max_price = filter.get("maxPrice").and_then(Value::as_i64).unwrap_or(0);
    let source_type = filter
        .get("sourceType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let seller = filter.get("sellerId").and_then(Value::as_str).unwrap_or("");
    let ending_within = filter
        .get("endingWithin")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let series = filter.get("series").and_then(Value::as_str).unwrap_or("");
    let now = now();
    list.retain(|a| {
        (min_price <= 0 || a.current_price >= min_price)
            && (max_price <= 0 || a.current_price <= max_price)
            && (source_type.is_empty() || a.source_type == source_type)
            && (seller.is_empty() || a.seller_id == seller)
            && (ending_within <= 0 || (a.ends_at - now) <= ending_within)
            && (series.is_empty()
                || crate::storage::collection::get_character(
                    a.source_id.parse::<i64>().unwrap_or(0),
                )
                .is_some_and(|c| c.series.eq_ignore_ascii_case(series))
                || a.item_name.to_lowercase().contains(&series.to_lowercase()))
    });
    list.truncate(100);
    list
}

fn auctions_list_raw(
    guild: &str,
    tab: &str,
    rarity: &str,
    search: &str,
    sort: &str,
    user: Option<&str>,
) -> Vec<AuctionView> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: Vec<AuctionView> = {
        let Ok(mut stmt) = guard.prepare(&format!(
            "SELECT {AUC_COLS} FROM auctions WHERE guild_id=?1"
        )) else {
            return Vec::new();
        };
        stmt.query_map(params![guild], row_auction)
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    };
    all.retain(|a| {
        let tab_ok = match tab {
            "characters" => a.source_type == "character",
            "items" => a.source_type == "item",
            "mine" => user.is_some_and(|u| a.seller_id == u),
            "bids" => user.is_some_and(|u| a.current_bidder_id.as_deref() == Some(u) || guard.query_row("SELECT COUNT(*) FROM auction_bids WHERE auction_id=?1 AND user_id=?2", params![a.id, u], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0),
            "watchlist" => user.is_some_and(|u| guard.query_row("SELECT COUNT(*) FROM auction_watchlists WHERE guild_id=?1 AND user_id=?2 AND auction_id=?3", params![guild, u, a.id], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0),
            "history" => a.status != "ACTIVE",
            _ => true,
        };
        tab_ok && (rarity.is_empty() || a.rarity == rarity) && (search.trim().is_empty() || a.item_name.to_lowercase().contains(&search.to_lowercase()))
    });
    match sort {
        "ending" => all.sort_by_key(|a| a.ends_at),
        "cheap" => all.sort_by_key(|a| a.current_price),
        "expensive" => all.sort_by(|a, b| b.current_price.cmp(&a.current_price)),
        "bids" => all.sort_by(|a, b| b.bid_count.cmp(&a.bid_count)),
        _ => all.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
    }
    all
}

// ------------------------------------------------------------------ quests

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QuestSettings {
    pub enabled: bool,
    pub timezone: String,
    pub reset_hour: i64,
    pub reset_minute: i64,
    pub easy_count: i64,
    pub medium_count: i64,
    pub hard_count: i64,
    pub mode: String,
    pub claim_window_hours: i64,
    pub free_rerolls_per_day: i64,
    pub completion_bonus: Vec<Value>,
    pub streak_milestones: Vec<(i64, Vec<Value>)>,
}
impl Default for QuestSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            timezone: "Europe/Warsaw".into(),
            reset_hour: 0,
            reset_minute: 0,
            easy_count: 2,
            medium_count: 2,
            hard_count: 1,
            mode: "individual".into(),
            claim_window_hours: 24,
            free_rerolls_per_day: 1,
            completion_bonus: vec![
                json!({"type":"coins","amount":300}),
                json!({"type":"xp","amount":100}),
            ],
            streak_milestones: vec![
                (3, vec![json!({"type":"coins","amount":100})]),
                (7, vec![json!({"type":"coins","amount":250})]),
                (14, vec![json!({"type":"coins","amount":500})]),
                (30, vec![json!({"type":"coins","amount":1000})]),
            ],
        }
    }
}

pub fn quest_settings(guild: &str) -> QuestSettings {
    let Some(conn) = conn() else {
        return QuestSettings::default();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .query_row(
            "SELECT value_json FROM quest_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}
pub fn save_quest_settings(guild: &str, s: &QuestSettings) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let text = serde_json::to_string(s).map_err(|e| e.to_string())?;
    guard.execute("INSERT INTO quest_settings(guild_id,value_json) VALUES (?1,?2) ON CONFLICT(guild_id) DO UPDATE SET value_json=excluded.value_json", params![guild, text]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn quest_period_key(settings: &QuestSettings, now: i64) -> String {
    let tz: chrono_tz::Tz = settings.timezone.parse().unwrap_or(Warsaw);
    let dt = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&tz);
    let shifted = dt - chrono::Duration::minutes(settings.reset_hour * 60 + settings.reset_minute);
    format!(
        "{:04}-{:02}-{:02}",
        shifted.year(),
        shifted.month(),
        shifted.day()
    )
}

pub fn assign_daily_quests(guild: &str, user: &str, now: i64) -> Result<Vec<Value>, String> {
    let settings = quest_settings(guild);
    if !settings.enabled {
        return Err("Zadania są wyłączone.".into());
    }
    let period = quest_period_key(&settings, now);
    let conn_ref = conn().ok_or("Brak bazy.")?;
    let mut guard = conn_ref.lock().unwrap_or_else(|e| e.into_inner());
    let existing: Vec<Value> = {
        let mut stmt = guard.prepare("SELECT id,definition_id,difficulty,status,objectives_json,rewards_json,progress_json,assigned_at,completed_at,claimed_at,mandatory FROM quest_assignments WHERE guild_id=?1 AND user_id=?2 AND period_key=?3 ORDER BY rowid").map_err(|e| e.to_string())?;
        stmt.query_map(params![guild, user, period], |r| Ok(json!({
            "id": r.get::<_,String>(0)?, "definitionId": r.get::<_,String>(1)?, "difficulty": r.get::<_,String>(2)?,
            "status": r.get::<_,String>(3)?, "objectives": serde_json::from_str::<Value>(&r.get::<_,String>(4)?).unwrap_or(json!([])),
            "rewards": serde_json::from_str::<Value>(&r.get::<_,String>(5)?).unwrap_or(json!([])),
            "progress": serde_json::from_str::<Value>(&r.get::<_,String>(6)?).unwrap_or(json!({})),
            "assignedAt": r.get::<_,i64>(7)?, "completedAt": r.get::<_,i64>(8)?, "claimedAt": r.get::<_,i64>(9)?,
            "mandatory": r.get::<_,i64>(10)? != 0
        }))).map(|r| r.flatten().collect()).unwrap_or_default()
    };
    if !existing.is_empty() {
        drop(guard);
        return Ok(load_assignments(guild, user, &period));
    }
    // (id, difficulty, name, icon, objectives_json, rewards_json, weight, optional, version)
    let defs: Vec<(String, String, String, String, Value, String, i64, i64, i64)> = {
        let mut stmt = guard.prepare("SELECT id,difficulty,name,icon,objectives_json,rewards_json,weight,optional,version FROM quest_definitions WHERE active=1 AND (guild_id='' OR guild_id=?1) AND (starts_at=0 OR starts_at<=?2) AND (ends_at=0 OR ends_at>=?2) ORDER BY difficulty, id").map_err(|e| e.to_string())?;
        stmt.query_map(params![guild, now], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or(json!([])),
                r.get::<_, String>(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        })
        .map(|r| r.flatten().collect())
        .unwrap_or_default()
    };
    let manual_set: Vec<String> = guard
        .query_row(
            "SELECT set_json FROM quest_schedules WHERE guild_id=?1 AND day_key=?2",
            params![guild, period],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default();
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let mut used: Vec<String> = Vec::new();
    let expires = now + 86_400 + settings.claim_window_hours * 3600;
    let insert_assignment = |used: &mut Vec<String>,
                             definition: &(
        String,
        String,
        String,
        String,
        Value,
        String,
        i64,
        i64,
        i64,
    )|
     -> Result<(), String> {
        if used.contains(&definition.0) {
            return Ok(());
        }
        used.push(definition.0.clone());
        let id = nid();
        tx.execute(
            "INSERT INTO quest_assignments(id,guild_id,user_id,period_key,definition_id,definition_version,difficulty,mandatory,objectives_json,rewards_json,status,assigned_at,reward_expires_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'active',?11,?12)",
            params![id, guild, user, period, definition.0, definition.8, definition.1, if definition.7 != 0 { 0 } else { 1 }, definition.4.to_string(), definition.5, now, expires],
        ).map_err(|e| e.to_string())?;
        Ok(())
    };
    if manual_set.is_empty() {
        let want = [
            ("easy", settings.easy_count),
            ("medium", settings.medium_count),
            ("hard", settings.hard_count),
        ];
        for (difficulty, count) in want {
            for i in 0..count.max(0) {
                let pool: Vec<&(String, String, String, String, Value, String, i64, i64, i64)> =
                    defs.iter()
                        .filter(|d| d.1 == difficulty && d.7 == 0 && !used.contains(&d.0))
                        .collect();
                if pool.is_empty() {
                    break;
                }
                let idx = if settings.mode == "same_all" {
                    (i as usize) % pool.len()
                } else {
                    let total: i64 = pool.iter().map(|d| d.6.max(1)).sum();
                    let mut roll = rand::random_range(0..total.max(1));
                    let mut chosen = 0usize;
                    for (idx, d) in pool.iter().enumerate() {
                        roll -= d.6.max(1);
                        if roll < 0 {
                            chosen = idx;
                            break;
                        }
                    }
                    chosen
                };
                insert_assignment(&mut used, pool[idx])?;
            }
        }
    } else {
        for wanted in &manual_set {
            if let Some(def) = defs.iter().find(|d| &d.0 == wanted) {
                insert_assignment(&mut used, def)?;
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    Ok(load_assignments(guild, user, &period))
}

fn load_assignments(guild: &str, user: &str, period: &str) -> Vec<Value> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT a.id,a.definition_id,d.name,d.description,d.icon,a.difficulty,a.status,a.objectives_json,a.rewards_json,a.progress_json,a.assigned_at,a.completed_at,a.claimed_at,a.reward_expires_at,a.mandatory,d.rerollable,a.definition_version,v.snapshot_json FROM quest_assignments a LEFT JOIN quest_definitions d ON d.id=a.definition_id LEFT JOIN quest_definition_versions v ON v.definition_id=a.definition_id AND v.version=a.definition_version WHERE a.guild_id=?1 AND a.user_id=?2 AND a.period_key=?3 ORDER BY a.difficulty, a.id") else { return Vec::new() };
    stmt.query_map(params![guild, user, period], |r| {
        let snapshot: Value = r.get::<_, Option<String>>(17)?.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or(Value::Null);
        let name = snapshot.get("name").and_then(Value::as_str).map(str::to_string).or_else(|| r.get::<_, Option<String>>(2).ok().flatten()).unwrap_or_else(|| "Zadanie".into());
        let description = snapshot.get("description").and_then(Value::as_str).map(str::to_string).or_else(|| r.get::<_, Option<String>>(3).ok().flatten()).unwrap_or_default();
        let icon = snapshot.get("icon").and_then(Value::as_str).map(str::to_string).or_else(|| r.get::<_, Option<String>>(4).ok().flatten()).unwrap_or_else(|| "📜".into());
        let rerollable = snapshot.get("rerollable").and_then(Value::as_bool).unwrap_or_else(|| r.get::<_, Option<i64>>(15).ok().flatten().unwrap_or(1) != 0);
        Ok(json!({
            "id": r.get::<_,String>(0)?, "definitionId": r.get::<_,String>(1)?, "name": name,
            "description": description, "icon": icon,
            "difficulty": r.get::<_,String>(5)?, "status": r.get::<_,String>(6)?, "objectives": serde_json::from_str::<Value>(&r.get::<_,String>(7)?).unwrap_or(json!([])),
            "rewards": serde_json::from_str::<Value>(&r.get::<_,String>(8)?).unwrap_or(json!([])), "progress": serde_json::from_str::<Value>(&r.get::<_,String>(9)?).unwrap_or(json!({})),
            "assignedAt": r.get::<_,i64>(10)?, "completedAt": r.get::<_,i64>(11)?, "claimedAt": r.get::<_,i64>(12)?, "rewardExpiresAt": r.get::<_,i64>(13)?,
            "mandatory": r.get::<_,i64>(14)?!=0, "rerollable": rerollable, "definitionVersion": r.get::<_,i64>(16)?,
        }))
    }).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn quest_panel_data(guild: &str, user: &str, now: i64) -> Value {
    let settings = quest_settings(guild);
    let period = quest_period_key(&settings, now);
    let list = assign_daily_quests(guild, user, now).unwrap_or_default();
    let rerolls: (i64, i64, i64) = {
        if let Some(conn) = conn() {
            let g = conn.lock().unwrap_or_else(|e| e.into_inner());
            g.query_row("SELECT free_used, extra_tickets, 0 FROM quest_rerolls WHERE guild_id=?1 AND user_id=?2 AND day_key=?3", params![guild,user,period], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap_or((0,0,0))
        } else {
            (0, 0, 0)
        }
    };
    let streak: (i64, i64, i64, String) = {
        if let Some(conn) = conn() {
            let g = conn.lock().unwrap_or_else(|e| e.into_inner());
            g.query_row("SELECT current_streak, longest_streak, total_days, last_completed_day FROM quest_streaks WHERE guild_id=?1 AND user_id=?2", params![guild,user], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap_or((0,0,0,String::new()))
        } else {
            (0, 0, 0, String::new())
        }
    };
    let reset_at = next_quest_reset(&settings, now);
    json!({"periodKey": period, "resetAt": reset_at, "assignments": list, "freeRerollsLeft": (settings.free_rerolls_per_day - rerolls.0).max(0), "extraRerolls": rerolls.1, "streak": streak.0, "longestStreak": streak.1, "totalDays": streak.2, "lastCompletedDay": streak.3})
}

fn next_quest_reset(settings: &QuestSettings, now: i64) -> i64 {
    let tz: chrono_tz::Tz = settings.timezone.parse().unwrap_or(Warsaw);
    let dt = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&tz);
    let today_reset = dt
        .date_naive()
        .and_hms_opt(
            settings.reset_hour.clamp(0, 23) as u32,
            settings.reset_minute.clamp(0, 59) as u32,
            0,
        )
        .unwrap();
    let reset = dt
        .timezone()
        .from_local_datetime(&today_reset)
        .single()
        .map(|d| d.timestamp())
        .unwrap_or(now);
    if reset > now { reset } else { reset + 86400 }
}

pub fn record_events(guild: &str, user: &str, events: &[(&str, f64, String)], now: i64) -> usize {
    let settings = quest_settings(guild);
    if !settings.enabled || events.is_empty() {
        return 0;
    }
    let period = quest_period_key(&settings, now);
    let _ = assign_daily_quests(guild, user, now);
    let Some(conn) = conn() else { return 0 };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = guard.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return 0;
    };
    let mut increments: HashMap<String, f64> = HashMap::new();
    for (kind, amount, event_id) in events {
        if tx.execute("INSERT OR IGNORE INTO processed_domain_events(guild_id,event_id,event_type,processed_at) VALUES (?1,?2,?3,?4)", params![guild, event_id, kind, now]).unwrap_or(0) > 0 {
            *increments.entry((*kind).to_string()).or_insert(0.0) += *amount;
            let _ = tx.execute("INSERT INTO quest_event_log(guild_id,user_id,event_type,amount,event_id,created_at) VALUES (?1,?2,?3,?4,?5,?6)", params![guild, user, kind, amount, event_id, now]);
        }
    }
    if increments.is_empty() {
        let _ = tx.commit();
        return 0;
    }
    let rows: Vec<(String, Value, String, String, String)> = {
        let Ok(mut stmt) = tx.prepare("SELECT a.id,a.objectives_json,a.progress_json,COALESCE(d.logic,'ALL'),d.name FROM quest_assignments a LEFT JOIN quest_definitions d ON d.id=a.definition_id WHERE a.guild_id=?1 AND a.user_id=?2 AND a.period_key=?3 AND a.status='active'") else {
            let _ = tx.commit();
            return 0;
        };
        stmt.query_map(params![guild, user, period], |r| {
            Ok((
                r.get(0)?,
                serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or(json!([])),
                r.get::<_, String>(2)?,
                r.get(3)?,
                r.get::<_, Option<String>>(4)?
                    .unwrap_or_else(|| "Zadanie".into()),
            ))
        })
        .map(|r| r.flatten().collect())
        .unwrap_or_default()
    };
    let mut completed_names = Vec::new();
    let mut completed = 0;
    for (assignment_id, objectives, progress_text, logic, name) in rows {
        let list = objectives.as_array().cloned().unwrap_or_default();
        let mut progress: Value = serde_json::from_str(&progress_text).unwrap_or(json!({}));
        let mut changed = false;
        let mut all_done = true;
        let mut any_done = false;
        for (i, obj) in list.iter().enumerate() {
            let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
            let target = obj.get("target").and_then(Value::as_f64).unwrap_or(1.0);
            let key = format!("{i}:{kind}");
            let current = progress.get(&key).and_then(Value::as_f64).unwrap_or(0.0);
            let mut value = current;
            if let Some(inc) = increments.get(kind) {
                value = (value + *inc).min(target);
                if value != current {
                    changed = true;
                }
            }
            if value >= target {
                any_done = true;
            } else {
                all_done = false;
            }
            if let Some(map) = progress.as_object_mut() {
                map.insert(key, json!(value));
            }
        }
        if changed {
            let done = if logic == "ANY" { any_done } else { all_done };
            tx.execute("UPDATE quest_assignments SET progress_json=?2, status=CASE WHEN ?3 AND status='active' THEN 'completed' ELSE status END, completed_at=CASE WHEN ?3 AND completed_at=0 THEN ?4 ELSE completed_at END WHERE id=?1", params![assignment_id, progress.to_string(), done as i64, now]).ok();
            if done {
                completed += 1;
                completed_names.push(name);
            }
        }
    }
    let _ = tx.commit();
    drop(guard);
    for name in completed_names {
        push_notification(
            guild,
            user,
            "quest_completed",
            "Zadanie ukończone",
            &format!("Ukończono zadanie **{name}**. Odbierz nagrodę w `/zadania`."),
            json!({}),
            now,
        );
    }
    completed
}

pub fn record_event(
    guild: &str,
    user: &str,
    event_type: &str,
    amount: f64,
    event_id: &str,
    now: i64,
) -> usize {
    record_events(
        guild,
        user,
        &[(event_type, amount, event_id.to_string())],
        now,
    )
}

fn grant_reward_list(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    rewards: &[Value],
    idem_prefix: &str,
    now: i64,
) -> Result<Vec<String>, String> {
    let mut given = Vec::new();
    for (i, reward) in rewards.iter().enumerate() {
        let kind = reward.get("type").and_then(Value::as_str).unwrap_or("");
        let amount = reward.get("amount").and_then(Value::as_i64).unwrap_or(0);
        let def_id = reward
            .get("item")
            .or_else(|| reward.get("definitionId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let quantity = reward.get("quantity").and_then(Value::as_i64).unwrap_or(1);
        match kind {
            "coins" | "currency" | "money" => {
                if amount > 0 {
                    eco::credit_tx(
                        tx,
                        guild,
                        user,
                        amount,
                        eco::KIND_ACHIEVEMENT,
                        "quests",
                        "Nagroda za zadanie",
                        &format!("{idem_prefix}:coins:{i}"),
                        now,
                    )
                    .map_err(|e| e.to_string())?;
                    given.push(format!("{amount} monet"));
                }
            }
            "xp" => {
                if amount > 0 {
                    if let Some(state) = crate::state::try_state() {
                        let key = user.to_string();
                        let old = state.levels.entry(&key).text_level;
                        let new = state.levels.add_xp(&key, true, amount);
                        if new > old {
                            let _ =
                                eco::reward_level_up_tx(tx, guild, user, old, new, "quest", now);
                        }
                        given.push(format!("{amount} XP"));
                    }
                }
            }
            "rolls" => {
                let q = amount.clamp(1, 100);
                tx.execute("INSERT INTO user_roll_limits(guild_id,user_id,hour_key,rolls_used,bonus_rolls,last_roll_at,cooldown_until) VALUES (?1,?2,'',0,?3,0,0) ON CONFLICT(guild_id,user_id) DO UPDATE SET bonus_rolls=bonus_rolls+?3", params![guild, user, q]).map_err(|e| e.to_string())?;
                given.push(format!("{q} dodatkowych losowań"));
            }
            "title" | "badge" => {
                let effect_type = if kind == "title" { "TITLE" } else { "BADGE" };
                let label = reward
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| reward.get("title").and_then(Value::as_str))
                    .unwrap_or(if kind == "title" { "Tytuł" } else { "Odznaka" });
                tx.execute("DELETE FROM active_effects WHERE guild_id=?1 AND user_id=?2 AND effect_type=?3 AND source=?4", params![guild, user, effect_type, label]).ok();
                tx.execute("INSERT INTO active_effects(id,guild_id,user_id,effect_type,value,source,item_id,started_at,expires_at) VALUES (?1,?2,?3,?4,1,?5,'',?6,0)", params![nid(), guild, user, effect_type, label, now]).map_err(|e| e.to_string())?;
                given.push(format!(
                    "{} **{}**",
                    if kind == "title" { "Tytuł" } else { "Odznaka" },
                    label
                ));
            }
            "item" | "booster" | "cosmetic" => {
                if def_id.is_empty() {
                    continue;
                }
                let q = quantity.min(100);
                let def = definition_tx(tx, guild, def_id)
                    .ok_or_else(|| format!("Nieznany przedmiot nagrody: {def_id}"))?;
                if def.max_stack > 1 {
                    tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,?4,0,?5) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+?4, updated_at=?5", params![guild,user,def_id,q,now]).map_err(|e| e.to_string())?;
                } else {
                    for _ in 0..q {
                        tx.execute("INSERT INTO item_instances(id,guild_id,user_id,definition_id,equipped,expires_at,metadata_json,created_at) VALUES (?1,?2,?3,?4,0,?5,'{}',?6)", params![nid(),guild,user,def_id,def.expires_seconds.max(0),now]).map_err(|e| e.to_string())?;
                    }
                    tx.execute("INSERT INTO inventory_entries(guild_id,user_id,definition_id,quantity,reserved,updated_at) VALUES (?1,?2,?3,?4,0,?5) ON CONFLICT(guild_id,user_id,definition_id) DO UPDATE SET quantity=quantity+?4, updated_at=?5", params![guild,user,def_id,q,now]).map_err(|e| e.to_string())?;
                }
                tx.execute("INSERT INTO inventory_transactions(guild_id,user_id,definition_id,amount,kind,module,reason,ref,created_at) VALUES (?1,?2,?3,?4,'GRANT','quests','Nagroda za zadanie',?5,?6)", params![guild,user,def_id,q,idem_prefix,now]).ok();
                given.push(format!("{} x{}", def.name, q));
            }
            _ => {}
        }
    }
    Ok(given)
}

pub fn claim_quest(
    guild: &str,
    user: &str,
    assignment_id: &str,
    now: i64,
) -> Result<String, String> {
    let settings = quest_settings(guild);
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let row: Option<(String,String,String,String,i64,String,Value)> = tx.query_row("SELECT period_key,status,rewards_json,definition_id,claimed_at,objectives_json,progress_json FROM quest_assignments WHERE id=?1 AND guild_id=?2 AND user_id=?3", params![assignment_id, guild, user], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,serde_json::from_str::<Value>(&r.get::<_,String>(6)?).unwrap_or(json!({})) ))).optional().ok().flatten();
    let Some((period, status, rewards_text, def_id, claimed_at, _objectives, _progress)) = row
    else {
        return Err("Nie znaleziono zadania.".into());
    };
    if claimed_at > 0 {
        return Err("Nagroda została już odebrana.".into());
    }
    if status != "completed" {
        return Err("Zadanie nie zostało jeszcze ukończone.".into());
    }
    let rewards: Vec<Value> = serde_json::from_str(&rewards_text).unwrap_or_default();
    let claim_id = format!("{assignment_id}");
    let changed = tx.execute("INSERT OR IGNORE INTO quest_reward_claims(guild_id,user_id,period_key,kind,ref,claimed_at) VALUES (?1,?2,?3,'task',?4,?5)", params![guild,user,period,claim_id,now]).map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Nagroda została już odebrana.".into());
    }
    let given = grant_reward_list(
        &tx,
        guild,
        user,
        &rewards,
        &format!("quest:{guild}:{user}:{assignment_id}"),
        now,
    )?;
    tx.execute("UPDATE quest_assignments SET claimed_at=?3, status='claimed' WHERE id=?1 AND guild_id=?2 AND user_id=?4 AND claimed_at=0", params![assignment_id, guild, now, user]).map_err(|e| e.to_string())?;
    // bonus za komplet obowiązkowych zadań
    let mandatory_total: i64 = tx.query_row("SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND user_id=?2 AND period_key=?3 AND mandatory=1 AND status<>'cancelled'", params![guild,user,period], |r| r.get(0)).unwrap_or(0);
    let mandatory_left: i64 = tx.query_row("SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND user_id=?2 AND period_key=?3 AND mandatory=1 AND status<>'cancelled' AND claimed_at=0", params![guild,user,period], |r| r.get(0)).unwrap_or(1);
    let mut extra = String::new();
    if mandatory_total > 0 && mandatory_left == 0 {
        let bonus_changed = tx.execute("INSERT OR IGNORE INTO quest_reward_claims(guild_id,user_id,period_key,kind,ref,claimed_at) VALUES (?1,?2,?3,'completion_bonus','all',?4)", params![guild,user,period,now]).unwrap_or(0);
        if bonus_changed > 0 {
            let _ = grant_reward_list(
                &tx,
                guild,
                user,
                &settings.completion_bonus,
                &format!("quest_bonus:{guild}:{user}:{period}"),
                now,
            );
            extra = " Otrzymano bonus za komplet zadań!".into();
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    let _ = update_quest_streak(guild, user, &period, now);
    let _ = def_id;
    Ok(format!(
        "Odebrano nagrodę: {}.{extra}",
        if given.is_empty() {
            "brak".into()
        } else {
            given.join(", ")
        }
    ))
}

fn update_quest_streak(guild: &str, user: &str, period: &str, now: i64) -> Result<(), String> {
    let settings = quest_settings(guild);
    let Some(conn) = conn() else { return Ok(()) };
    let streak = {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let last: String = guard
            .query_row(
                "SELECT last_completed_day FROM quest_streaks WHERE guild_id=?1 AND user_id=?2",
                params![guild, user],
                |r| r.get(0),
            )
            .unwrap_or_default();
        if last == period {
            return Ok(());
        }
        let yesterday = chrono::NaiveDate::parse_from_str(period, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.pred_opt())
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let prev_streak: i64 = guard
            .query_row(
                "SELECT current_streak FROM quest_streaks WHERE guild_id=?1 AND user_id=?2",
                params![guild, user],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let streak = if last == yesterday {
            prev_streak + 1
        } else {
            1
        };
        let longest: i64 = guard
            .query_row(
                "SELECT longest_streak FROM quest_streaks WHERE guild_id=?1 AND user_id=?2",
                params![guild, user],
                |r| r.get(0),
            )
            .unwrap_or(0);
        guard.execute("INSERT INTO quest_streaks(guild_id,user_id,current_streak,longest_streak,last_completed_day,total_days) VALUES (?1,?2,?3,?4,?5,1) ON CONFLICT(guild_id,user_id) DO UPDATE SET current_streak=?3, longest_streak=MAX(longest_streak,?4), last_completed_day=?5, total_days=total_days+1", params![guild, user, streak, streak.max(longest), period]).map_err(|e| e.to_string())?;
        streak
    };
    for (milestone, rewards) in &settings.streak_milestones {
        if streak >= *milestone {
            let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(tx) = guard.transaction_with_behavior(TransactionBehavior::Immediate) else {
                continue;
            };
            let changed = tx.execute("INSERT OR IGNORE INTO quest_reward_claims(guild_id,user_id,period_key,kind,ref,claimed_at) VALUES (?1,?2,?3,'streak',?4,?5)", params![guild, user, format!("milestone:{milestone}"), format!("milestone:{milestone}"), now]).unwrap_or(0);
            if changed > 0 {
                let _ = grant_reward_list(
                    &tx,
                    guild,
                    user,
                    rewards,
                    &format!("streak:{guild}:{user}:{milestone}"),
                    now,
                );
            }
            let _ = tx.commit();
        }
    }
    Ok(())
}

pub fn reroll_quest(
    guild: &str,
    user: &str,
    assignment_id: &str,
    now: i64,
) -> Result<String, String> {
    let settings = quest_settings(guild);
    let period = quest_period_key(&settings, now);
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let row: Option<(String,String,i64,String)> = tx.query_row("SELECT definition_id,difficulty,claimed_at,display_name FROM (SELECT a.definition_id,a.difficulty,a.claimed_at,d.name AS display_name FROM quest_assignments a LEFT JOIN quest_definitions d ON d.id=a.definition_id WHERE a.id=?1 AND a.guild_id=?2 AND a.user_id=?3)", params![assignment_id,guild,user], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().ok().flatten();
    let Some((old_def, difficulty, claimed_at, _name)) = row else {
        return Err("Nie znaleziono zadania.".into());
    };
    if claimed_at > 0 {
        return Err("Nie można wymienić odebranego zadania.".into());
    }
    let free_used: i64 = tx
        .query_row(
            "SELECT free_used FROM quest_rerolls WHERE guild_id=?1 AND user_id=?2 AND day_key=?3",
            params![guild, user, period],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or(0);
    let extra_tickets: i64 = tx.query_row("SELECT extra_tickets FROM quest_rerolls WHERE guild_id=?1 AND user_id=?2 AND day_key=?3", params![guild,user,period], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
    let use_free = free_used < settings.free_rerolls_per_day;
    if !use_free && extra_tickets <= 0 {
        return Err("Brak dostępnych wymian zadań. Użyj Quest Reroll Ticket.".into());
    }
    let used_ids: Vec<String> = {
        let mut stmt = tx.prepare("SELECT definition_id FROM quest_assignments WHERE guild_id=?1 AND user_id=?2 AND period_key=?3").map_err(|e| e.to_string())?;
        stmt.query_map(params![guild, user, period], |r| r.get(0))
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
    };
    let pool: Vec<(String, Value, Value)> = {
        let mut stmt = tx.prepare("SELECT id,objectives_json,rewards_json FROM quest_definitions WHERE active=1 AND optional=0 AND difficulty=?1 AND (guild_id='' OR guild_id=?2)").map_err(|e| e.to_string())?;
        stmt.query_map(params![difficulty, guild], |r| {
            Ok((
                r.get(0)?,
                serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or(json!([])),
                serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(json!([])),
            ))
        })
        .map(|r| r.flatten().collect())
        .unwrap_or_default()
    };
    let options: Vec<_> = pool
        .into_iter()
        .filter(|p| p.0 != old_def && !used_ids.contains(&p.0))
        .collect();
    if options.is_empty() {
        return Err("Brak alternatywnych zadań na tym poziomie trudności.".into());
    }
    let pick = &options[rand::random_range(0..options.len())];
    tx.execute("UPDATE quest_assignments SET definition_id=?2, objectives_json=?3, rewards_json=?4, progress_json='{}', status='active', completed_at=0 WHERE id=?1", params![assignment_id, pick.0, pick.1.to_string(), pick.2.to_string()]).map_err(|e| e.to_string())?;
    if use_free {
        tx.execute("INSERT INTO quest_rerolls(guild_id,user_id,day_key,free_used,extra_tickets) VALUES (?1,?2,?3,1,0) ON CONFLICT(guild_id,user_id,day_key) DO UPDATE SET free_used=free_used+1", params![guild,user,period]).ok();
    } else {
        tx.execute("UPDATE quest_rerolls SET extra_tickets=extra_tickets-1 WHERE guild_id=?1 AND user_id=?2 AND day_key=?3", params![guild,user,period]).ok();
    }
    tx.commit().map_err(|e| e.to_string())?;
    drop(guard);
    let _ = record_event(
        guild,
        user,
        "QUEST_REROLLED",
        1.0,
        &format!("reroll:{assignment_id}:{now}"),
        now,
    );
    Ok(format!("Zadanie wymieniono na **{}**.", pick.0))
}

pub fn quest_definitions(guild: &str) -> Vec<Value> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT id,name,description,icon,category,difficulty,period_type,logic,objectives_json,rewards_json,weight,optional,active,version FROM quest_definitions WHERE guild_id='' OR guild_id=?1 ORDER BY difficulty, name") else { return Vec::new() };
    stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"description":r.get::<_,String>(2)?,"icon":r.get::<_,String>(3)?,"category":r.get::<_,String>(4)?,"difficulty":r.get::<_,String>(5)?,"periodType":r.get::<_,String>(6)?,"logic":r.get::<_,String>(7)?,"objectives":serde_json::from_str::<Value>(&r.get::<_,String>(8)?).unwrap_or(json!([])),"rewards":serde_json::from_str::<Value>(&r.get::<_,String>(9)?).unwrap_or(json!([])),"weight":r.get::<_,i64>(10)?,"optional":r.get::<_,i64>(11)?!=0,"active":r.get::<_,i64>(12)?!=0,"version":r.get::<_,i64>(13)?}))).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn save_quest_definition(guild: &str, def: &Value, now: i64) -> Result<(), String> {
    let id = def.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return Err("Podaj ID zadania.".into());
    }
    let objectives = def.get("objectives").cloned().unwrap_or(json!([]));
    let valid_types = [
        "MESSAGE_COUNT",
        "VOICE_DURATION",
        "UNIQUE_TEXT_CHANNELS",
        "UNIQUE_VOICE_CHANNELS",
        "REACTIONS_ADDED",
        "UNIQUE_REACTION_AUTHORS",
        "XP_EARNED",
        "LEVELS_GAINED",
        "ANIME_ROLLS",
        "CHARACTER_PURCHASES",
        "CHARACTER_SALES",
        "AUCTIONS_CREATED",
        "AUCTIONS_WON",
        "AUCTIONS_SOLD",
        "ITEMS_USED",
        "ITEMS_PURCHASED",
        "ITEM_SOLD",
        "DAILY_REWARD_CLAIMED",
        "ANIME_SCHEDULE_VIEWED",
        "ACTIVE_HOURS",
        "EVENT_ATTENDANCE",
    ];
    if let Some(arr) = objectives.as_array() {
        if arr.is_empty() {
            return Err("Zadanie musi mieć co najmniej jeden cel.".into());
        }
        for o in arr {
            let t = o.get("type").and_then(Value::as_str).unwrap_or("");
            if !valid_types.contains(&t) {
                return Err(format!("Nieobsługiwany typ celu: {t}"));
            }
            if o.get("target").and_then(Value::as_f64).unwrap_or(0.0) <= 0.0 {
                return Err("Cel musi mieć dodatnią wartość docelową.".into());
            }
        }
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let existing_owner: Option<String> = guard
        .query_row(
            "SELECT guild_id FROM quest_definitions WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(owner) = existing_owner {
        if !owner.is_empty() && owner != guild {
            return Err("Nie możesz edytować zadania innego serwera.".into());
        }
    }
    let version: i64 = guard.query_row("SELECT COALESCE(MAX(version),0)+1 FROM quest_definition_versions WHERE definition_id=?1", params![id], |r| r.get(0)).unwrap_or(1);
    guard.execute("INSERT INTO quest_definition_versions(definition_id,version,snapshot_json,created_at) VALUES (?1,?2,?3,?4) ON CONFLICT(definition_id,version) DO UPDATE SET snapshot_json=excluded.snapshot_json", params![id, version, def.to_string(), now]).map_err(|e| e.to_string())?;
    guard.execute(
        "INSERT INTO quest_definitions(id,guild_id,name,description,icon,category,difficulty,period_type,logic,objectives_json,rewards_json,weight,requirements_json,required_modules_json,allowed_channels_json,excluded_channels_json,allowed_roles_json,excluded_roles_json,max_completions,rerollable,active,optional,starts_at,ends_at,version,created_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'{}','[]','[]','[]','[]','[]',?13,?14,?15,?16,?17,?18,?19,?20,?20)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name,description=excluded.description,icon=excluded.icon,category=excluded.category,difficulty=excluded.difficulty,period_type=excluded.period_type,logic=excluded.logic,objectives_json=excluded.objectives_json,rewards_json=excluded.rewards_json,weight=excluded.weight,max_completions=excluded.max_completions,rerollable=excluded.rerollable,active=excluded.active,optional=excluded.optional,starts_at=excluded.starts_at,ends_at=excluded.ends_at,version=excluded.version,updated_at=excluded.updated_at",
        params![id, guild, def.get("name").and_then(Value::as_str).unwrap_or("Zadanie"), def.get("description").and_then(Value::as_str).unwrap_or(""), def.get("icon").and_then(Value::as_str).unwrap_or("📜"), def.get("category").and_then(Value::as_str).unwrap_or("general"), def.get("difficulty").and_then(Value::as_str).unwrap_or("easy"), def.get("periodType").and_then(Value::as_str).unwrap_or("DAILY"), def.get("logic").and_then(Value::as_str).unwrap_or("ALL"), objectives.to_string(), def.get("rewards").cloned().unwrap_or(json!([])).to_string(), def.get("weight").and_then(Value::as_i64).unwrap_or(1), def.get("maxCompletions").and_then(Value::as_i64).unwrap_or(1), def.get("rerollable").and_then(Value::as_bool).unwrap_or(true) as i64, def.get("active").and_then(Value::as_bool).unwrap_or(true) as i64, def.get("optional").and_then(Value::as_bool).unwrap_or(false) as i64, def.get("startsAt").and_then(Value::as_i64).unwrap_or(0), def.get("endsAt").and_then(Value::as_i64).unwrap_or(0), version, now],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn quest_objective_registry() -> Value {
    json!([
        {"id":"MESSAGE_COUNT","name":"Liczba wiadomości","unit":"wiadomości","module":"activity"},
        {"id":"VOICE_DURATION","name":"Czas na VC","unit":"minuty","module":"voice"},
        {"id":"UNIQUE_TEXT_CHANNELS","name":"Unikalne kanały tekstowe","unit":"kanały","module":"activity"},
        {"id":"UNIQUE_VOICE_CHANNELS","name":"Unikalne kanały głosowe","unit":"kanały","module":"voice"},
        {"id":"REACTIONS_ADDED","name":"Dodane reakcje","unit":"reakcje","module":"activity"},
        {"id":"UNIQUE_REACTION_AUTHORS","name":"Unikalni autorzy reakcji","unit":"osoby","module":"activity"},
        {"id":"XP_EARNED","name":"Zdobyte XP","unit":"XP","module":"leveling"},
        {"id":"LEVELS_GAINED","name":"Zdobyte poziomy","unit":"poziomy","module":"leveling"},
        {"id":"ANIME_ROLLS","name":"Losowania anime","unit":"losowania","module":"anime_collection"},
        {"id":"CHARACTER_PURCHASES","name":"Zakupy postaci","unit":"postacie","module":"economy"},
        {"id":"CHARACTER_SALES","name":"Sprzedaże postaci","unit":"postacie","module":"economy"},
        {"id":"AUCTIONS_CREATED","name":"Utworzone aukcje","unit":"aukcje","module":"auction"},
        {"id":"AUCTIONS_WON","name":"Wygrane aukcje","unit":"aukcje","module":"auction"},
        {"id":"AUCTIONS_SOLD","name":"Sprzedane aukcje","unit":"aukcje","module":"auction"},
        {"id":"ITEMS_USED","name":"Użyte przedmioty","unit":"przedmioty","module":"inventory"},
        {"id":"ITEMS_PURCHASED","name":"Kupione przedmioty","unit":"przedmioty","module":"inventory"},
        {"id":"ITEM_SOLD","name":"Sprzedane przedmioty","unit":"przedmioty","module":"inventory"},
        {"id":"DAILY_REWARD_CLAIMED","name":"Odebrana nagroda dzienna","unit":"raz","module":"economy"},
        {"id":"ANIME_SCHEDULE_VIEWED","name":"Sprawdzenie harmonogramu anime","unit":"raz","module":"anime"},
        {"id":"ACTIVE_HOURS","name":"Aktywne godziny","unit":"godziny","module":"activity"},
        {"id":"EVENT_ATTENDANCE","name":"Udział w wydarzeniach","unit":"wydarzenia","module":"events"}
    ])
}

pub fn tick(now: i64) {
    let Some(conn) = conn() else { return };
    let ending_soon: Vec<(String, String, String, String, i64, i64)> = {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let _ = guard.execute(
            "DELETE FROM active_effects WHERE expires_at>0 AND expires_at<=?1",
            params![now],
        );
        let expired_reservations: Vec<(String, String, String, String, i64)> = {
            let mut stmt = match guard.prepare("SELECT id,guild_id,user_id,definition_id,quantity FROM inventory_reservations WHERE status='active' AND expires_at>0 AND expires_at<=?1") { Ok(s) => s, Err(_) => return };
            stmt.query_map(params![now], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
        };
        for (id, guild, user, def, qty) in expired_reservations {
            let _ = guard.execute("UPDATE inventory_entries SET reserved=MAX(0,reserved-?4), updated_at=?5 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def, qty, now]);
            let _ = guard.execute(
                "UPDATE inventory_reservations SET status='expired' WHERE id=?1",
                params![id],
            );
        }
        let expired_instances: Vec<(String, String, String, String)> = {
            let mut stmt = match guard.prepare("SELECT id,guild_id,user_id,definition_id FROM item_instances WHERE expires_at>0 AND expires_at<=?1") { Ok(s) => s, Err(_) => return };
            stmt.query_map(params![now], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map(|r| r.flatten().collect())
            .unwrap_or_default()
        };
        for (id, guild, user, def) in expired_instances {
            let _ = guard.execute("DELETE FROM item_instances WHERE id=?1", params![id]);
            let _ = guard.execute("UPDATE inventory_entries SET quantity=MAX(0,quantity-1), updated_at=?4 WHERE guild_id=?1 AND user_id=?2 AND definition_id=?3", params![guild, user, def, now]);
            let _ = guard.execute("INSERT INTO inventory_transactions(guild_id,user_id,definition_id,amount,kind,module,reason,ref,created_at) VALUES (?1,?2,?3,-1,'EXPIRE','inventory','Wygaszenie przedmiotu czasowego',?4,?5)", params![guild, user, def, id, now]);
        }
        let mut out = Vec::new();
        if let Ok(mut stmt) = guard.prepare("SELECT id,guild_id,item_name,rarity,current_price,ends_at FROM auctions WHERE status='ACTIVE' AND ends_at>?1 AND ends_at<=?2 LIMIT 200") {
            if let Ok(rows) = stmt.query_map(params![now, now + 600], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))) {
                out.extend(rows.flatten());
            }
        }
        out
    };
    for (id, guild, name, _rarity, price, ends) in ending_soon {
        let watchers: Vec<String> = {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            guard.prepare("SELECT user_id FROM auction_watchlists WHERE guild_id=?1 AND auction_id=?2 LIMIT 50").ok().and_then(|mut s| s.query_map(params![guild, id], |r| r.get::<_, String>(0)).ok().map(|r| r.flatten().collect())).unwrap_or_default()
        };
        for watcher in watchers {
            let prefs = notification_preferences(&guild, &watcher);
            if !prefs
                .get("watchlistEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(true)
            {
                continue;
            }
            let inserted = {
                let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
                guard.execute("INSERT OR IGNORE INTO auction_watch_notifications(auction_id,user_id,kind,created_at) VALUES (?1,?2,'ending',?3)", params![id, watcher, now]).unwrap_or(0)
            };
            if inserted > 0 {
                push_notification(
                    &guild,
                    &watcher,
                    "auction_ending",
                    "Obserwowana aukcja wkrótce się kończy",
                    &format!(
                        "Aukcja **{name}** (aktualna cena **{price}**) kończy się <t:{ends}:R>."
                    ),
                    json!({"auctionId":id,"endsAt":ends}),
                    now,
                );
            }
        }
    }
    let _ = settle_due_auctions(now);
}

pub fn grant_reward_bundle(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    bundle_id: &str,
    prefix: &str,
    now: i64,
) -> Result<Vec<String>, String> {
    let rewards_text: String = tx
        .query_row(
            "SELECT rewards_json FROM reward_bundles WHERE id=?1 AND (guild_id='' OR guild_id=?2)",
            params![bundle_id, guild],
            |r| r.get(0),
        )
        .map_err(|_| "Nie znaleziono zestawu nagród.".to_string())?;
    let rewards: Vec<Value> = serde_json::from_str(&rewards_text).unwrap_or_default();
    grant_reward_list(tx, guild, user, &rewards, prefix, now)
}

pub fn dashboard_data(guild: &str) -> Value {
    let auction_cfg = auction_settings(guild);
    let quest_cfg = quest_settings(guild);
    let Some(conn) = conn() else {
        return Value::Null;
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let defs: Vec<Value> = {
        let mut out = Vec::new();
        if let Ok(mut stmt) = guard.prepare(&format!("SELECT {DEF_COLS} FROM item_definitions WHERE guild_id='' OR guild_id=?1 ORDER BY rarity DESC, name LIMIT 200")) {
            if let Ok(rows) = stmt.query_map(params![guild], row_def) {
                out = rows.flatten().map(|d| json!({"id":d.id,"name":d.name,"description":d.description,"category":d.category,"itemType":d.item_type,"rarity":d.rarity,"emoji":d.emoji,"image":d.image,"maxStack":d.max_stack,"basePrice":d.base_price,"sellable":d.sellable,"tradeable":d.tradeable,"auctionable":d.auctionable,"usable":d.usable,"equippable":d.equippable,"removable":d.removable,"active":d.active,"version":d.version,"effects":d.effects})).collect();
            }
        }
        out
    };
    let mut inventories = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT e.user_id,e.definition_id,d.name,d.rarity,e.quantity,e.reserved FROM inventory_entries e JOIN item_definitions d ON d.id=e.definition_id WHERE e.guild_id=?1 ORDER BY e.updated_at DESC LIMIT 200") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"definitionId":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"rarity":r.get::<_,String>(3)?,"quantity":r.get::<_,i64>(4)?,"reserved":r.get::<_,i64>(5)?}))) { inventories.extend(rows.flatten()); }
    }
    let mut effects = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT user_id,effect_type,value,source,started_at,expires_at FROM active_effects WHERE guild_id=?1 ORDER BY started_at DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"effectType":r.get::<_,String>(1)?,"value":r.get::<_,f64>(2)?,"source":r.get::<_,String>(3)?,"startedAt":r.get::<_,i64>(4)?,"expiresAt":r.get::<_,i64>(5)?}))) { effects.extend(rows.flatten()); }
    }
    let mut inventory_transactions = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT user_id,definition_id,amount,kind,module,reason,created_at FROM inventory_transactions WHERE guild_id=?1 ORDER BY id DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"definitionId":r.get::<_,String>(1)?,"amount":r.get::<_,i64>(2)?,"kind":r.get::<_,String>(3)?,"module":r.get::<_,String>(4)?,"reason":r.get::<_,String>(5)?,"createdAt":r.get::<_,i64>(6)?}))) { inventory_transactions.extend(rows.flatten()); }
    }
    let mut auctions = Vec::new();
    if let Ok(mut stmt) = guard.prepare(&format!(
        "SELECT {AUC_COLS} FROM auctions WHERE guild_id=?1 ORDER BY created_at DESC LIMIT 100"
    )) {
        if let Ok(rows) = stmt.query_map(params![guild], row_auction) {
            auctions.extend(
                rows.flatten()
                    .map(|a| serde_json::to_value(a).unwrap_or(Value::Null)),
            );
        }
    }
    let mut auction_history = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT auction_id,seller_id,winner_id,final_price,fee,seller_amount,status,created_at FROM auction_settlements WHERE guild_id=?1 ORDER BY id DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"auctionId":r.get::<_,String>(0)?,"sellerId":r.get::<_,String>(1)?,"winnerId":r.get::<_,Option<String>>(2)?,"finalPrice":r.get::<_,i64>(3)?,"fee":r.get::<_,i64>(4)?,"sellerAmount":r.get::<_,i64>(5)?,"status":r.get::<_,String>(6)?,"createdAt":r.get::<_,i64>(7)?}))) { auction_history.extend(rows.flatten()); }
    }
    let mut assignments = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT a.user_id,a.period_key,a.definition_id,a.difficulty,a.status,a.mandatory,a.progress_json,a.objectives_json FROM quest_assignments a WHERE a.guild_id=?1 ORDER BY a.assigned_at DESC LIMIT 200") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"periodKey":r.get::<_,String>(1)?,"definitionId":r.get::<_,String>(2)?,"difficulty":r.get::<_,String>(3)?,"status":r.get::<_,String>(4)?,"mandatory":r.get::<_,i64>(5)?!=0,"progress":serde_json::from_str::<Value>(&r.get::<_,String>(6)?).unwrap_or(json!({})),"objectives":serde_json::from_str::<Value>(&r.get::<_,String>(7)?).unwrap_or(json!([]))}))) { assignments.extend(rows.flatten()); }
    }
    let mut quest_defs = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT id,name,description,icon,category,difficulty,period_type,logic,objectives_json,rewards_json,weight,optional,active,version FROM quest_definitions WHERE guild_id='' OR guild_id=?1 ORDER BY difficulty, name") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"description":r.get::<_,String>(2)?,"icon":r.get::<_,String>(3)?,"category":r.get::<_,String>(4)?,"difficulty":r.get::<_,String>(5)?,"periodType":r.get::<_,String>(6)?,"logic":r.get::<_,String>(7)?,"objectives":serde_json::from_str::<Value>(&r.get::<_,String>(8)?).unwrap_or(json!([])),"rewards":serde_json::from_str::<Value>(&r.get::<_,String>(9)?).unwrap_or(json!([])),"weight":r.get::<_,i64>(10)?,"optional":r.get::<_,i64>(11)?!=0,"active":r.get::<_,i64>(12)?!=0,"version":r.get::<_,i64>(13)?}))) { quest_defs.extend(rows.flatten()); }
    }
    let avg: f64 = guard.query_row("SELECT COALESCE(AVG(final_price),0) FROM auction_settlements WHERE guild_id=?1 AND status='SOLD'", params![guild], |r| r.get(0)).unwrap_or(0.0);
    let reserved_money: i64 = guard
        .query_row(
            "SELECT COALESCE(SUM(reserved),0) FROM economy_accounts WHERE guild_id=?1",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let root_settings: Value = guard
        .query_row(
            "SELECT value_json FROM progression_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(json!({}));
    let next_reset = next_quest_reset(&quest_cfg, now());
    drop(guard);
    let audit: Vec<Value> = eco::audit_list(guild, 100).into_iter().map(|(actor,action,target,reason,detail,created)| json!({"actorId":actor,"action":action,"target":target,"reason":reason,"detail":detail,"createdAt":created})).collect();
    json!({
        "inventory": {
            "stats": {
                "definitions": scalar_count(guild, "SELECT COUNT(*) FROM item_definitions WHERE active=1"),
                "itemsInCirculation": scalar_count(guild, "SELECT COALESCE(SUM(quantity),0) FROM inventory_entries WHERE guild_id=?1"),
                "reserved": scalar_count(guild, "SELECT COALESCE(SUM(reserved),0) FROM inventory_entries WHERE guild_id=?1"),
                "activeEffects": scalar_count(guild, "SELECT COUNT(*) FROM active_effects WHERE guild_id=?1 AND (expires_at=0 OR expires_at>strftime('%s','now'))"),
            },
            "definitions": defs,
            "inventories": inventories,
            "effects": effects,
            "transactions": inventory_transactions,
            "analytics": inventory_analytics(guild),
        },
        "auctions": {
            "stats": {
                "active": scalar_count(guild, "SELECT COUNT(*) FROM auctions WHERE guild_id=?1 AND status='ACTIVE'"),
                "sold": scalar_count(guild, "SELECT COUNT(*) FROM auction_settlements WHERE guild_id=?1 AND status='SOLD'"),
                "expired": scalar_count(guild, "SELECT COUNT(*) FROM auction_settlements WHERE guild_id=?1 AND status='EXPIRED'"),
                "volume": scalar_count(guild, "SELECT COALESCE(SUM(final_price),0) FROM auction_settlements WHERE guild_id=?1 AND status='SOLD'"),
                "fees": scalar_count(guild, "SELECT COALESCE(SUM(fee),0) FROM auction_settlements WHERE guild_id=?1 AND status='SOLD'"),
                "reserved": reserved_money,
                "avgPrice": (avg * 100.0).round() / 100.0,
                "bids": scalar_count(guild, "SELECT COUNT(*) FROM auction_bids b JOIN auctions a ON a.id=b.auction_id WHERE a.guild_id=?1"),
            },
            "settings": auction_cfg,
            "items": auctions,
            "history": auction_history,
            "analytics": auction_analytics(guild),
        },
        "quests": {
            "settings": quest_cfg,
            "definitions": quest_defs,
            "assignments": assignments,
            "stats": {
                "activeDefinitions": scalar_count(guild, "SELECT COUNT(*) FROM quest_definitions WHERE active=1"),
                "assignments": scalar_count(guild, "SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1"),
                "completed": scalar_count(guild, "SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND status IN ('completed','claimed')"),
                "claimed": scalar_count(guild, "SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND claimed_at>0"),
                "bonuses": scalar_count(guild, "SELECT COUNT(*) FROM quest_reward_claims WHERE guild_id=?1 AND kind='completion_bonus'"),
            },
            "objectiveRegistry": quest_objective_registry(),
            "nextReset": next_reset,
            "analytics": quest_analytics(guild),
            "schedules": quest_schedules(guild),
            "bundles": reward_bundles(guild),
        },
        "effectSettings": effect_settings(guild),
        "settings": root_settings,
        "audit": audit,
    })
}

fn scalar_count(guild: &str, sql: &str) -> i64 {
    let Some(conn) = conn() else { return 0 };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    if sql.contains("?1") {
        guard
            .query_row(sql, params![guild], |r| r.get(0))
            .unwrap_or(0)
    } else {
        guard.query_row(sql, [], |r| r.get(0)).unwrap_or(0)
    }
}

pub fn save_progression_settings(guild: &str, settings: &Value) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.execute("INSERT INTO progression_settings(guild_id,value_json) VALUES (?1,?2) ON CONFLICT(guild_id) DO UPDATE SET value_json=excluded.value_json", params![guild, settings.to_string()]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn validate_definition(def: &ItemDefinition) -> Result<(), String> {
    let id = def.id.trim();
    if id.is_empty()
        || id.len() > 48
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(
            "ID przedmiotu może zawierać tylko małe litery, cyfry, _ i - (maks. 48 znaków).".into(),
        );
    }
    if def.name.trim().is_empty() || def.name.chars().count() > 80 {
        return Err("Nazwa przedmiotu jest wymagana (maks. 80 znaków).".into());
    }
    if ![
        "common",
        "uncommon",
        "rare",
        "epic",
        "legendary",
        "mythic",
        "limited",
    ]
    .contains(&def.rarity.as_str())
    {
        return Err("Nieprawidłowa rzadkość przedmiotu.".into());
    }
    if ![
        "consumable",
        "cosmetic",
        "booster",
        "material",
        "ticket",
        "equipment",
        "collectible",
        "character",
        "custom",
    ]
    .contains(&def.item_type.as_str())
    {
        return Err("Nieprawidłowy typ przedmiotu.".into());
    }
    if def.max_stack < 1 || def.max_stack > 1_000_000 {
        return Err("Maksymalny stack musi wynosić 1–1000000.".into());
    }
    if def.base_price < 0 || def.base_price > 1_000_000_000 {
        return Err("Cena bazowa musi być w zakresie 0–1000000000.".into());
    }
    if def.expires_seconds < 0 || def.expires_seconds > 31_536_000 {
        return Err("Czas ważności musi być w zakresie 0–365 dni.".into());
    }
    let known = [
        "GRANT_XP_BOOST",
        "GRANT_MONEY_BOOST",
        "GRANT_EXTRA_ROLLS",
        "GRANT_QUEST_REROLL",
        "GRANT_AUCTION_SLOT",
        "EQUIP_PROFILE_FRAME",
        "EQUIP_PROFILE_BACKGROUND",
        "GRANT_CURRENCY",
        "GRANT_XP",
        "GRANT_ITEM",
    ];
    let effects = def.effects.as_array().cloned().unwrap_or_default();
    if !def.effects.is_array() && !def.effects.is_null() {
        return Err("Efekty muszą być listą.".into());
    }
    if effects.len() > 10 {
        return Err("Maksymalnie 10 efektów na przedmiot.".into());
    }
    for e in effects {
        let kind = e.get("type").and_then(Value::as_str).unwrap_or("");
        if !known.contains(&kind) {
            return Err(format!("Nieobsługiwany typ efektu: {kind}"));
        }
        let value = e.get("value").and_then(Value::as_f64).unwrap_or(0.0);
        if value < 0.0 || value > 10_000_000.0 {
            return Err("Wartość efektu poza zakresem.".into());
        }
        if let Some(duration) = e.get("duration").and_then(Value::as_i64)
            && (duration < 0 || duration > 31_536_000)
        {
            return Err("Czas trwania efektu poza zakresem.".into());
        }
        if kind == "GRANT_ITEM"
            && e.get("item")
                .and_then(Value::as_str)
                .unwrap_or("")
                .is_empty()
        {
            return Err("Efekt GRANT_ITEM wymaga wskazania przedmiotu.".into());
        }
    }
    Ok(())
}

pub fn archive_definition(guild: &str, id: &str, now: i64) -> Result<(), String> {
    let Some(mut def) = definition(guild, id) else {
        return Err("Nie znaleziono przedmiotu.".into());
    };
    def.active = false;
    save_definition(guild, &def, now).map(|_| ())
}

pub fn duplicate_definition(
    guild: &str,
    source_id: &str,
    new_id: &str,
    now: i64,
) -> Result<ItemDefinition, String> {
    let Some(mut def) = definition(guild, source_id) else {
        return Err("Nie znaleziono przedmiotu.".into());
    };
    if definition(guild, new_id).is_some() {
        return Err("Przedmiot o takim ID już istnieje.".into());
    }
    def.id = new_id.trim().to_string();
    def.name = format!("{} (kopia)", def.name);
    def.active = false;
    save_definition(guild, &def, now)
}

pub fn reward_bundles(guild: &str) -> Vec<Value> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT id,name,rewards_json,created_at FROM reward_bundles WHERE guild_id='' OR guild_id=?1 ORDER BY name") else { return Vec::new() };
    stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"rewards":serde_json::from_str::<Value>(&r.get::<_,String>(2)?).unwrap_or(json!([])),"createdAt":r.get::<_,i64>(3)?}))).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn save_reward_bundle(
    guild: &str,
    id: &str,
    name: &str,
    rewards: &Value,
    now: i64,
) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty()
        || id.len() > 48
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err("ID zestawu może zawierać małe litery, cyfry, _ i -.".into());
    }
    if name.trim().is_empty() {
        return Err("Nazwa zestawu jest wymagana.".into());
    }
    let arr = rewards.as_array().ok_or("Nagrody muszą być listą.")?;
    if arr.is_empty() {
        return Err("Zestaw musi mieć co najmniej jedną nagrodę.".into());
    }
    for r in arr {
        let kind = r.get("type").and_then(Value::as_str).unwrap_or("");
        if ![
            "coins", "currency", "money", "xp", "item", "rolls", "title", "badge",
        ]
        .contains(&kind)
        {
            return Err(format!("Nieobsługiwany typ nagrody: {kind}"));
        }
        if r.get("amount").and_then(Value::as_i64).unwrap_or(1) <= 0 {
            return Err("Kwota nagrody musi być dodatnia.".into());
        }
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let existing: Option<String> = guard
        .query_row(
            "SELECT guild_id FROM reward_bundles WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(owner) = existing {
        if !owner.is_empty() && owner != guild {
            return Err("Zestaw należy do innego serwera.".into());
        }
    }
    guard.execute("INSERT INTO reward_bundles(id,guild_id,name,rewards_json,created_at) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET name=excluded.name, rewards_json=excluded.rewards_json", params![id, guild, name, rewards.to_string(), now]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_reward_bundle(guild: &str, id: &str) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let changed = guard
        .execute(
            "DELETE FROM reward_bundles WHERE id=?1 AND guild_id=?2",
            params![id, guild],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Nie można usunąć globalnego zestawu lub nie istnieje.".into());
    }
    Ok(())
}

pub fn quest_schedules(guild: &str) -> Vec<Value> {
    let Some(conn) = conn() else {
        return Vec::new();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare(
        "SELECT day_key,mode,set_json FROM quest_schedules WHERE guild_id=?1 ORDER BY day_key",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![guild], |r| Ok(json!({"dayKey":r.get::<_,String>(0)?,"mode":r.get::<_,String>(1)?,"set":serde_json::from_str::<Value>(&r.get::<_,String>(2)?).unwrap_or(json!([]))}))).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn save_quest_schedule(
    guild: &str,
    day_key: &str,
    mode: &str,
    set: &[String],
) -> Result<(), String> {
    if chrono::NaiveDate::parse_from_str(day_key, "%Y-%m-%d").is_err() {
        return Err("Dzień musi mieć format RRRR-MM-DD.".into());
    }
    if !["individual", "same_all", "role_group", "manual"].contains(&mode) {
        return Err("Nieprawidłowy tryb przypisania.".into());
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.execute("INSERT INTO quest_schedules(guild_id,day_key,mode,set_json) VALUES (?1,?2,?3,?4) ON CONFLICT(guild_id,day_key) DO UPDATE SET mode=excluded.mode, set_json=excluded.set_json", params![guild, day_key, mode, serde_json::to_string(set).unwrap_or_else(|_| "[]".into())]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_quest_schedule(guild: &str, day_key: &str) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .execute(
            "DELETE FROM quest_schedules WHERE guild_id=?1 AND day_key=?2",
            params![guild, day_key],
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn admin_assign_quest(
    guild: &str,
    user: &str,
    definition_id: &str,
    now: i64,
) -> Result<String, String> {
    let settings = quest_settings(guild);
    let period = quest_period_key(&settings, now);
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let def: Option<(String, String, String, i64, i64)> = guard
        .query_row(
            "SELECT difficulty,objectives_json,rewards_json,version,optional FROM quest_definitions WHERE id=?1 AND (guild_id='' OR guild_id=?2)",
            params![definition_id, guild],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .ok()
        .flatten();
    let Some((difficulty, objectives_text, rewards_text, version, optional)) = def else {
        return Err("Nie znaleziono zadania.".into());
    };
    let objectives: Value = serde_json::from_str(&objectives_text).unwrap_or(json!([]));
    let rewards: Value = serde_json::from_str(&rewards_text).unwrap_or(json!([]));
    let id = nid();
    guard
        .execute(
            "INSERT INTO quest_assignments(id,guild_id,user_id,period_key,definition_id,definition_version,difficulty,mandatory,objectives_json,rewards_json,status,assigned_at,reward_expires_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'active',?11,?12)",
            params![id, guild, user, period, definition_id, version, difficulty, if optional != 0 { 0 } else { 1 }, objectives.to_string(), rewards.to_string(), now, now + 86_400 + settings.claim_window_hours * 3600],
        )
        .map_err(|e| if e.to_string().contains("UNIQUE") { "To zadanie jest już przypisane użytkownikowi w tym okresie.".to_string() } else { e.to_string() })?;
    Ok(id)
}

pub fn admin_set_quest_progress(
    guild: &str,
    user: &str,
    assignment_id: &str,
    progress: &Value,
    now: i64,
) -> Result<String, String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let row: Option<(String,String,i64)> = guard.query_row("SELECT a.objectives_json,COALESCE(d.logic,'ALL'),a.claimed_at FROM quest_assignments a LEFT JOIN quest_definitions d ON d.id=a.definition_id WHERE a.id=?1 AND a.guild_id=?2 AND a.user_id=?3", params![assignment_id, guild, user], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok().flatten();
    let Some((objectives_text, logic, claimed_at)) = row else {
        return Err("Nie znaleziono zadania użytkownika.".into());
    };
    if claimed_at > 0 {
        return Err("Nie można zmieniać postępu odebranego zadania.".into());
    }
    let objectives: Vec<Value> = serde_json::from_str(&objectives_text).unwrap_or_default();
    let mut cleaned = serde_json::Map::new();
    let mut all = true;
    let mut any = false;
    for (i, obj) in objectives.iter().enumerate() {
        let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
        let target = obj.get("target").and_then(Value::as_f64).unwrap_or(1.0);
        let key = format!("{i}:{kind}");
        let raw = progress
            .get(&key)
            .and_then(Value::as_f64)
            .or_else(|| progress.get(kind).and_then(Value::as_f64))
            .unwrap_or(0.0)
            .max(0.0);
        let value = raw.min(target);
        if value >= target {
            any = true;
        } else {
            all = false;
        }
        cleaned.insert(key, json!(value));
    }
    let done = if logic == "ANY" { any } else { all };
    guard.execute("UPDATE quest_assignments SET progress_json=?2, status=CASE WHEN ?3 THEN 'completed' ELSE 'active' END, completed_at=CASE WHEN ?3 THEN ?4 ELSE 0 END WHERE id=?1", params![assignment_id, Value::Object(cleaned).to_string(), done as i64, now]).map_err(|e| e.to_string())?;
    Ok(if done {
        "Postęp zapisany — zadanie ukończone.".into()
    } else {
        "Postęp zapisany.".into()
    })
}

pub fn admin_complete_quest(
    guild: &str,
    user: &str,
    assignment_id: &str,
    now: i64,
) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let objectives_text: Option<String> = guard.query_row("SELECT objectives_json FROM quest_assignments WHERE id=?1 AND guild_id=?2 AND user_id=?3", params![assignment_id, guild, user], |r| r.get(0)).optional().ok().flatten();
    let Some(objectives_text) = objectives_text else {
        return Err("Nie znaleziono zadania.".into());
    };
    let objectives: Vec<Value> = serde_json::from_str(&objectives_text).unwrap_or_default();
    let mut progress = serde_json::Map::new();
    for (i, obj) in objectives.iter().enumerate() {
        let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
        let target = obj.get("target").and_then(Value::as_f64).unwrap_or(1.0);
        progress.insert(format!("{i}:{kind}"), json!(target));
    }
    let changed = guard.execute("UPDATE quest_assignments SET progress_json=?2, status='completed', completed_at=?3 WHERE id=?1 AND claimed_at=0", params![assignment_id, Value::Object(progress).to_string(), now]).map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Zadanie zostało już odebrane.".into());
    }
    Ok(())
}

pub fn admin_reset_quest(guild: &str, user: &str, assignment_id: &str) -> Result<(), String> {
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let claimed: Option<i64> = guard
        .query_row(
            "SELECT claimed_at FROM quest_assignments WHERE id=?1 AND guild_id=?2 AND user_id=?3",
            params![assignment_id, guild, user],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(claimed) = claimed else {
        return Err("Nie znaleziono zadania.".into());
    };
    if claimed > 0 {
        return Err("Nie można zresetować zadania z odebraną nagrodą.".into());
    }
    guard.execute("UPDATE quest_assignments SET progress_json='{}', status='active', completed_at=0 WHERE id=?1", params![assignment_id]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn admin_grant_reroll(guild: &str, user: &str, now: i64) -> Result<(), String> {
    let settings = quest_settings(guild);
    let period = quest_period_key(&settings, now);
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.execute("INSERT INTO quest_rerolls(guild_id,user_id,day_key,free_used,extra_tickets) VALUES (?1,?2,?3,0,1) ON CONFLICT(guild_id,user_id,day_key) DO UPDATE SET extra_tickets=extra_tickets+1", params![guild, user, period]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn admin_cancel_assignment(
    guild: &str,
    user: &str,
    assignment_id: &str,
    actor: &str,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    if reason.trim().is_empty() {
        return Err("Podaj powód anulowania.".into());
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let claimed: Option<i64> = guard
        .query_row(
            "SELECT claimed_at FROM quest_assignments WHERE id=?1 AND guild_id=?2 AND user_id=?3",
            params![assignment_id, guild, user],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(claimed) = claimed else {
        return Err("Nie znaleziono zadania.".into());
    };
    if claimed > 0 {
        return Err("Nie można anulować zadania z odebraną nagrodą.".into());
    }
    guard
        .execute(
            "UPDATE quest_assignments SET status='cancelled' WHERE id=?1",
            params![assignment_id],
        )
        .map_err(|e| e.to_string())?;
    drop(guard);
    eco::audit(
        guild,
        actor,
        "quest_cancel",
        assignment_id,
        reason,
        &format!("user={user}"),
        now,
    );
    Ok(())
}

pub fn admin_cancel_effect(
    guild: &str,
    user: &str,
    effect_id: &str,
    actor: &str,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    if reason.trim().is_empty() {
        return Err("Podaj powód.".into());
    }
    let Some(conn) = conn() else {
        return Err("Brak bazy.".into());
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let changed = guard
        .execute(
            "DELETE FROM active_effects WHERE id=?1 AND guild_id=?2 AND user_id=?3",
            params![effect_id, guild, user],
        )
        .map_err(|e| e.to_string())?;
    drop(guard);
    if changed == 0 {
        return Err("Nie znaleziono aktywnego efektu.".into());
    }
    eco::audit(
        guild,
        actor,
        "effect_cancel",
        effect_id,
        reason,
        &format!("user={user}"),
        now,
    );
    Ok(())
}

pub fn admin_grant_item(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    actor: &str,
    reason: &str,
    now: i64,
) -> Result<String, String> {
    if reason.trim().is_empty() {
        return Err("Podaj powód.".into());
    }
    let total = grant_item(
        guild,
        user,
        def_id,
        quantity,
        "admin",
        reason,
        &format!("admin:{actor}"),
        now,
    )?;
    eco::audit(
        guild,
        actor,
        "item_grant",
        &format!("{user}:{def_id}"),
        reason,
        &format!("qty={quantity};total={total}"),
        now,
    );
    Ok(format!(
        "Przyznano **{def_id}** x{quantity}. Łącznie posiada: {total}."
    ))
}

pub fn admin_remove_item(
    guild: &str,
    user: &str,
    def_id: &str,
    quantity: i64,
    actor: &str,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    if reason.trim().is_empty() {
        return Err("Podaj powód.".into());
    }
    remove_item(
        guild,
        user,
        def_id,
        quantity,
        "admin",
        reason,
        &format!("admin:{actor}"),
        now,
    )?;
    eco::audit(
        guild,
        actor,
        "item_remove",
        &format!("{user}:{def_id}"),
        reason,
        &format!("qty={quantity}"),
        now,
    );
    Ok(())
}

pub fn user_progression_data(guild: &str, user: &str) -> Value {
    let settings = quest_settings(guild);
    let period = quest_period_key(&settings, now());
    let inv = inventory(guild, user);
    let effects = active_effects(guild, user);
    let reservations: Vec<Value> = {
        if let Some(conn) = conn() {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            guard.prepare("SELECT id,definition_id,quantity,kind,ref_id,status,expires_at,created_at FROM inventory_reservations WHERE guild_id=?1 AND user_id=?2 ORDER BY created_at DESC LIMIT 100").ok().and_then(|mut s| s.query_map(params![guild, user], |r| Ok(json!({"id":r.get::<_,String>(0)?,"definitionId":r.get::<_,String>(1)?,"quantity":r.get::<_,i64>(2)?,"kind":r.get::<_,String>(3)?,"refId":r.get::<_,String>(4)?,"status":r.get::<_,String>(5)?,"expiresAt":r.get::<_,i64>(6)?,"createdAt":r.get::<_,i64>(7)?}))).ok().map(|r| r.flatten().collect())).unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    let transactions: Vec<Value> = {
        if let Some(conn) = conn() {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            guard.prepare("SELECT definition_id,amount,kind,module,reason,created_at FROM inventory_transactions WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT 100").ok().and_then(|mut s| s.query_map(params![guild, user], |r| Ok(json!({"definitionId":r.get::<_,String>(0)?,"amount":r.get::<_,i64>(1)?,"kind":r.get::<_,String>(2)?,"module":r.get::<_,String>(3)?,"reason":r.get::<_,String>(4)?,"createdAt":r.get::<_,i64>(5)?}))).ok().map(|r| r.flatten().collect())).unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    let mut assignments: Vec<Value> = Vec::new();
    let mut history: Vec<Value> = Vec::new();
    let streak: Value;
    let rerolls: Value;
    {
        let guard = conn().map(|c| c.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(guard) = guard.as_ref() {
            if let Ok(mut stmt) = guard.prepare("SELECT a.id,a.definition_id,d.name,d.icon,a.period_key,a.difficulty,a.status,a.mandatory,a.objectives_json,a.rewards_json,a.progress_json,a.assigned_at,a.completed_at,a.claimed_at,a.reward_expires_at,d.version FROM quest_assignments a LEFT JOIN quest_definitions d ON d.id=a.definition_id WHERE a.guild_id=?1 AND a.user_id=?2 ORDER BY a.assigned_at DESC LIMIT 200") {
                if let Ok(rows) = stmt.query_map(params![guild, user], |r| Ok(json!({"id":r.get::<_,String>(0)?,"definitionId":r.get::<_,String>(1)?,"name":r.get::<_,Option<String>>(2)?.unwrap_or_else(|| "Zadanie".into()),"icon":r.get::<_,Option<String>>(3)?.unwrap_or_else(|| "📜".into()),"periodKey":r.get::<_,String>(4)?,"difficulty":r.get::<_,String>(5)?,"status":r.get::<_,String>(6)?,"mandatory":r.get::<_,i64>(7)?!=0,"objectives":serde_json::from_str::<Value>(&r.get::<_,String>(8)?).unwrap_or(json!([])),"rewards":serde_json::from_str::<Value>(&r.get::<_,String>(9)?).unwrap_or(json!([])),"progress":serde_json::from_str::<Value>(&r.get::<_,String>(10)?).unwrap_or(json!({})),"assignedAt":r.get::<_,i64>(11)?,"completedAt":r.get::<_,i64>(12)?,"claimedAt":r.get::<_,i64>(13)?,"rewardExpiresAt":r.get::<_,i64>(14)?,"version":r.get::<_,Option<i64>>(15)?.unwrap_or(1)}))) {
                    for row in rows.flatten() {
                        if row.get("periodKey").and_then(Value::as_str) == Some(period.as_str()) && !matches!(row.get("status").and_then(Value::as_str), Some("cancelled")) { assignments.push(row); } else { history.push(row); }
                    }
                }
            }
            streak = guard.query_row("SELECT current_streak,longest_streak,total_days,last_completed_day FROM quest_streaks WHERE guild_id=?1 AND user_id=?2", params![guild,user], |r| Ok(json!({"current":r.get::<_,i64>(0)?,"longest":r.get::<_,i64>(1)?,"totalDays":r.get::<_,i64>(2)?,"lastDay":r.get::<_,String>(3)?}))).unwrap_or_else(|_| json!({"current":0,"longest":0,"totalDays":0,"lastDay":""}));
            rerolls = guard.query_row("SELECT free_used,extra_tickets FROM quest_rerolls WHERE guild_id=?1 AND user_id=?2 AND day_key=?3", params![guild,user,period], |r| Ok(json!({"freeUsed":r.get::<_,i64>(0)?,"freeLeft":(settings.free_rerolls_per_day - r.get::<_,i64>(0)?).max(0),"extraTickets":r.get::<_,i64>(1)?}))).unwrap_or_else(|_| json!({"freeUsed":0,"freeLeft":settings.free_rerolls_per_day,"extraTickets":0}));
        } else {
            streak = json!({});
            rerolls = json!({});
        }
    }
    let events: Vec<Value> = {
        if let Some(conn) = conn() {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            guard.prepare("SELECT event_type,amount,event_id,created_at FROM quest_event_log WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT 100").ok().and_then(|mut s| s.query_map(params![guild,user], |r| Ok(json!({"eventType":r.get::<_,String>(0)?,"amount":r.get::<_,f64>(1)?,"eventId":r.get::<_,String>(2)?,"createdAt":r.get::<_,i64>(3)?}))).ok().map(|r| r.flatten().collect())).unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    json!({
        "userId": user, "periodKey": period, "inventory": inv, "effects": effects, "reservations": reservations,
        "transactions": transactions, "assignments": assignments, "history": history, "streak": streak,
        "rerolls": rerolls, "events": events, "notifications": notifications_list(guild, user, 50),
        "preferences": notification_preferences(guild, user),
    })
}

pub fn quest_analytics(guild: &str) -> Value {
    let Some(conn) = conn() else { return json!({}) };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let assignments: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let completed: i64 = guard.query_row("SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND status IN ('completed','claimed')", params![guild], |r| r.get(0)).unwrap_or(0);
    let claimed: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND claimed_at>0",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let avg_seconds: f64 = guard.query_row("SELECT COALESCE(AVG(completed_at - assigned_at),0) FROM quest_assignments WHERE guild_id=?1 AND completed_at>0", params![guild], |r| r.get(0)).unwrap_or(0.0);
    let reward_value: i64 = guard.query_row("SELECT COALESCE(SUM(CAST(json_extract(rewards_json,'$[0].amount') AS INTEGER)),0) FROM quest_assignments WHERE guild_id=?1 AND claimed_at>0", params![guild], |r| r.get(0)).unwrap_or(0);
    let rerolls: i64 = guard
        .query_row(
            "SELECT COALESCE(SUM(free_used+extra_tickets),0) FROM quest_rerolls WHERE guild_id=?1",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut by_definition = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT a.definition_id,d.name,COUNT(*) AS total,SUM(CASE WHEN a.status IN ('completed','claimed') THEN 1 ELSE 0 END) AS done FROM quest_assignments a LEFT JOIN quest_definitions d ON d.id=a.definition_id WHERE a.guild_id=?1 GROUP BY a.definition_id ORDER BY total DESC LIMIT 50") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"definitionId":r.get::<_,String>(0)?,"name":r.get::<_,Option<String>>(1)?.unwrap_or_default(),"assigned":r.get::<_,i64>(2)?,"completed":r.get::<_,i64>(3)?}))) { by_definition.extend(rows.flatten()); }
    }
    let mut by_difficulty = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT difficulty,COUNT(*),SUM(CASE WHEN status IN ('completed','claimed') THEN 1 ELSE 0 END) FROM quest_assignments WHERE guild_id=?1 GROUP BY difficulty") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"difficulty":r.get::<_,String>(0)?,"assigned":r.get::<_,i64>(1)?,"completed":r.get::<_,i64>(2)?}))) { by_difficulty.extend(rows.flatten()); }
    }
    let mut completions_by_day = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT strftime('%Y-%m-%d', completed_at, 'unixepoch') AS day, COUNT(*) FROM quest_assignments WHERE guild_id=?1 AND completed_at>0 GROUP BY day ORDER BY day DESC LIMIT 30") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"day":r.get::<_,Option<String>>(0)?,"completed":r.get::<_,i64>(1)?}))) { completions_by_day.extend(rows.flatten()); }
    }
    let streaks: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM quest_streaks WHERE guild_id=?1 AND current_streak>0",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let max_streak: i64 = guard
        .query_row(
            "SELECT COALESCE(MAX(longest_streak),0) FROM quest_streaks WHERE guild_id=?1",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    json!({
        "participants": guard.query_row("SELECT COUNT(DISTINCT user_id) FROM quest_assignments WHERE guild_id=?1", params![guild], |r| r.get::<_, i64>(0)).unwrap_or(0),
        "assignments": assignments, "completed": completed, "claimed": claimed,
        "completionRate": if assignments > 0 { (completed as f64 / assignments as f64 * 100.0).round() / 100.0 } else { 0.0 },
        "rewardValue": reward_value, "avgCompletionSeconds": avg_seconds.round(), "rerolls": rerolls,
        "activeStreaks": streaks, "maxStreak": max_streak, "byDefinition": by_definition, "byDifficulty": by_difficulty,
        "completionsByDay": completions_by_day,
    })
}

pub fn inventory_analytics(guild: &str) -> Value {
    let Some(conn) = conn() else { return json!({}) };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut rarity = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT d.rarity,COUNT(*),COALESCE(SUM(e.quantity),0) FROM item_definitions d LEFT JOIN inventory_entries e ON e.definition_id=d.id AND e.guild_id=?1 GROUP BY d.rarity") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"rarity":r.get::<_,String>(0)?,"definitions":r.get::<_,i64>(1)?,"quantity":r.get::<_,i64>(2)?}))) { rarity.extend(rows.flatten()); }
    }
    let mut most_used = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT t.definition_id,d.name,COUNT(*),COALESCE(SUM(ABS(t.amount)),0) FROM inventory_transactions t LEFT JOIN item_definitions d ON d.id=t.definition_id WHERE t.guild_id=?1 AND t.kind='USE' GROUP BY t.definition_id ORDER BY 3 DESC LIMIT 20") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"definitionId":r.get::<_,String>(0)?,"name":r.get::<_,Option<String>>(1)?.unwrap_or_default(),"uses":r.get::<_,i64>(2)?,"quantity":r.get::<_,i64>(3)?}))) { most_used.extend(rows.flatten()); }
    }
    let mut transactions = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT t.user_id,t.definition_id,d.name,t.amount,t.kind,t.module,t.reason,t.created_at FROM inventory_transactions t LEFT JOIN item_definitions d ON d.id=t.definition_id WHERE t.guild_id=?1 ORDER BY t.id DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"definitionId":r.get::<_,String>(1)?,"name":r.get::<_,Option<String>>(2)?.unwrap_or_default(),"amount":r.get::<_,i64>(3)?,"kind":r.get::<_,String>(4)?,"module":r.get::<_,Option<String>>(5)?.unwrap_or_default(),"reason":r.get::<_,Option<String>>(6)?.unwrap_or_default(),"createdAt":r.get::<_,i64>(7)?}))) { transactions.extend(rows.flatten()); }
    }
    json!({"rarityDistribution":rarity,"mostUsed":most_used,"transactions":transactions})
}

pub fn auction_analytics(guild: &str) -> Value {
    let Some(conn) = conn() else { return json!({}) };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut turnover_by_day = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT strftime('%Y-%m-%d', created_at, 'unixepoch'),COUNT(*),COALESCE(SUM(final_price),0),COALESCE(SUM(fee),0) FROM auction_settlements WHERE guild_id=?1 AND status='SOLD' GROUP BY 1 ORDER BY 1 DESC LIMIT 30") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"day":r.get::<_,Option<String>>(0)?,"sales":r.get::<_,i64>(1)?,"volume":r.get::<_,i64>(2)?,"fees":r.get::<_,i64>(3)?}))) { turnover_by_day.extend(rows.flatten()); }
    }
    let mut categories = Vec::new();
    if let Ok(mut stmt) = guard
        .prepare("SELECT source_type,COUNT(*) FROM auctions WHERE guild_id=?1 GROUP BY source_type")
    {
        if let Ok(rows) = stmt.query_map(params![guild], |r| {
            Ok(json!({"sourceType":r.get::<_,String>(0)?,"count":r.get::<_,i64>(1)?}))
        }) {
            categories.extend(rows.flatten());
        }
    }
    let avg_char: f64 = guard.query_row("SELECT COALESCE(AVG(s.final_price),0) FROM auction_settlements s JOIN auctions a ON a.id=s.auction_id WHERE s.guild_id=?1 AND s.status='SOLD' AND a.source_type='character'", params![guild], |r| r.get(0)).unwrap_or(0.0);
    let mut bids_by_day = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT strftime('%Y-%m-%d', b.created_at, 'unixepoch'),COUNT(*) FROM auction_bids b JOIN auctions a ON a.id=b.auction_id WHERE a.guild_id=?1 GROUP BY 1 ORDER BY 1 DESC LIMIT 30") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"day":r.get::<_,Option<String>>(0)?,"bids":r.get::<_,i64>(1)?}))) { bids_by_day.extend(rows.flatten()); }
    }
    json!({"turnoverByDay":turnover_by_day,"categories":categories,"avgCharacterPrice":(avg_char*100.0).round()/100.0,"bidsByDay":bids_by_day})
}

pub fn simulation_preview(
    guild: &str,
    definition_id: &str,
    events: &[(String, f64)],
) -> Result<Value, String> {
    let def = quest_definitions(guild)
        .into_iter()
        .find(|d| d.get("id").and_then(Value::as_str) == Some(definition_id))
        .ok_or("Nie znaleziono zadania.".to_string())?;
    let objectives = def
        .get("objectives")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut progress = HashMap::new();
    for o in &objectives {
        let kind = o.get("type").and_then(Value::as_str).unwrap_or("");
        let target = o.get("target").and_then(Value::as_f64).unwrap_or(1.0);
        progress.insert(kind.to_string(), 0.0f64.min(target));
        let _ = target;
    }
    for (kind, amount) in events {
        if let Some(v) = progress.get_mut(kind) {
            *v += *amount;
        }
    }
    let mut all = true;
    let mut any = false;
    let mut list = Vec::new();
    for o in &objectives {
        let kind = o.get("type").and_then(Value::as_str).unwrap_or("");
        let target = o.get("target").and_then(Value::as_f64).unwrap_or(1.0);
        let current = progress.get(kind).copied().unwrap_or(0.0).min(target);
        if current >= target {
            any = true;
        } else {
            all = false;
        }
        list.push(json!({"type":kind,"current":current,"target":target}));
    }
    let logic = def.get("logic").and_then(Value::as_str).unwrap_or("ALL");
    Ok(
        json!({"definitionId":definition_id,"progress":list,"completed":if logic=="ANY" { any } else { all },"rewards":def.get("rewards").cloned().unwrap_or(json!([]))}),
    )
}
