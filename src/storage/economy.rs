#![allow(
    clippy::collapsible_if,
    clippy::needless_borrow,
    clippy::large_enum_variant,
    clippy::collapsible_str_replace
)]
use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Duration, Utc};
use chrono_tz::Europe::Warsaw;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const KIND_TEXT: &str = "TEXT_REWARD";
pub const KIND_VOICE: &str = "VOICE_REWARD";
pub const KIND_DAILY: &str = "DAILY_REWARD";
pub const KIND_LEVEL: &str = "LEVEL_REWARD";
pub const KIND_ACHIEVEMENT: &str = "ACHIEVEMENT_REWARD";
pub const KIND_TRANSFER: &str = "TRANSFER";
pub const KIND_DEPOSIT: &str = "BANK_DEPOSIT";
pub const KIND_WITHDRAWAL: &str = "BANK_WITHDRAWAL";
pub const KIND_PURCHASE: &str = "PURCHASE";
pub const KIND_SALE: &str = "SALE";
pub const KIND_REFUND: &str = "REFUND";
pub const KIND_ADMIN_GRANT: &str = "ADMIN_GRANT";
pub const KIND_ADMIN_REMOVE: &str = "ADMIN_REMOVE";
pub const KIND_RESERVATION: &str = "RESERVATION";
pub const KIND_RESERVATION_RELEASE: &str = "RESERVATION_RELEASE";

pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn warsaw_day(now: i64) -> String {
    let dt = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&Warsaw);
    format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day())
}

pub fn previous_warsaw_day(day: &str) -> Option<String> {
    let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let prev = date - Duration::days(1);
    Some(prev.format("%Y-%m-%d").to_string())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EconomySettings {
    pub currency_name: String,
    pub currency_name_plural: String,
    pub currency_symbol: String,
    pub currency_emoji: String,
    pub starting_balance: i64,
    pub max_balance: i64,
    pub text_enabled: bool,
    pub text_min: i64,
    pub text_max: i64,
    pub text_cooldown_seconds: i64,
    pub text_min_length: i64,
    pub text_daily_cap: i64,
    pub voice_enabled: bool,
    pub voice_reward: i64,
    pub voice_interval_minutes: i64,
    pub voice_min_members: i64,
    pub voice_daily_cap: i64,
    pub voice_require_unmuted: bool,
    pub voice_require_undeafened: bool,
    pub daily_enabled: bool,
    pub daily_rewards: Vec<i64>,
    pub level_base_reward: i64,
    pub level_milestones: Vec<i64>,
    pub multiplier_max: f64,
    pub excluded_channels: Vec<String>,
    pub excluded_roles: Vec<String>,
    pub bank_enabled: bool,
    pub transfers_enabled: bool,
    pub transfer_min: i64,
    pub transfer_max: i64,
    pub transfer_min_account_age_days: i64,
    pub transfer_min_guild_age_days: i64,
    pub marketplace_enabled: bool,
    pub marketplace_fee_percent: f64,
    pub buyback_enabled: bool,
    pub buyback_percent: f64,
    pub purchase_limit_hours: i64,
    pub price_version: i64,
    pub price_common_min: i64,
    pub price_common_max: i64,
    pub price_uncommon_min: i64,
    pub price_uncommon_max: i64,
    pub price_rare_min: i64,
    pub price_rare_max: i64,
    pub price_epic_min: i64,
    pub price_epic_max: i64,
    pub price_legendary_min: i64,
    pub price_legendary_max: i64,
}

impl Default for EconomySettings {
    fn default() -> Self {
        Self {
            currency_name: "moneta".into(),
            currency_name_plural: "monety".into(),
            currency_symbol: "🪙".into(),
            currency_emoji: "🪙".into(),
            starting_balance: 100,
            max_balance: 100_000_000,
            text_enabled: true,
            text_min: 2,
            text_max: 5,
            text_cooldown_seconds: 60,
            text_min_length: 5,
            text_daily_cap: 300,
            voice_enabled: true,
            voice_reward: 10,
            voice_interval_minutes: 5,
            voice_min_members: 2,
            voice_daily_cap: 500,
            voice_require_unmuted: true,
            voice_require_undeafened: true,
            daily_enabled: true,
            daily_rewards: vec![100, 110, 120, 130, 140, 150, 200],
            level_base_reward: 50,
            level_milestones: vec![10, 25, 50, 100],
            multiplier_max: 5.0,
            excluded_channels: Vec::new(),
            excluded_roles: Vec::new(),
            bank_enabled: true,
            transfers_enabled: true,
            transfer_min: 1,
            transfer_max: 1_000_000,
            transfer_min_account_age_days: 0,
            transfer_min_guild_age_days: 0,
            marketplace_enabled: true,
            marketplace_fee_percent: 5.0,
            buyback_enabled: true,
            buyback_percent: 25.0,
            purchase_limit_hours: 3,
            price_version: 1,
            price_common_min: 100,
            price_common_max: 250,
            price_uncommon_min: 250,
            price_uncommon_max: 600,
            price_rare_min: 600,
            price_rare_max: 1500,
            price_epic_min: 1500,
            price_epic_max: 4000,
            price_legendary_min: 4000,
            price_legendary_max: 10000,
        }
    }
}

impl EconomySettings {
    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        if self.currency_name.trim().is_empty() || self.currency_name_plural.trim().is_empty() {
            issues.push("Nazwa waluty i liczba mnoga nie mogą być puste.".into());
        }
        if self.starting_balance < 0 || self.max_balance < self.starting_balance {
            issues.push("Nieprawidłowe saldo początkowe/maksymalne.".into());
        }
        if self.text_min < 1 || self.text_max < self.text_min || self.text_daily_cap < 0 {
            issues.push("Nieprawidłowe nagrody tekstowe.".into());
        }
        if self.voice_reward < 1 || self.voice_interval_minutes < 1 || self.voice_min_members < 1 {
            issues.push("Nieprawidłowe nagrody głosowe.".into());
        }
        if self.daily_rewards.is_empty() || self.daily_rewards.iter().any(|v| *v < 0) {
            issues.push("Lista nagród dziennych musi zawierać nieujemne wartości.".into());
        }
        if self.marketplace_fee_percent < 0.0 || self.marketplace_fee_percent > 50.0 {
            issues.push("Prowizja rynku musi mieścić się w zakresie 0-50%.".into());
        }
        if self.buyback_percent < 0.0 || self.buyback_percent > 100.0 {
            issues.push("Odkup musi mieścić się w zakresie 0-100%.".into());
        }
        for (name, min, max) in [
            ("common", self.price_common_min, self.price_common_max),
            ("uncommon", self.price_uncommon_min, self.price_uncommon_max),
            ("rare", self.price_rare_min, self.price_rare_max),
            ("epic", self.price_epic_min, self.price_epic_max),
            (
                "legendary",
                self.price_legendary_min,
                self.price_legendary_max,
            ),
        ] {
            if min < 1 || max < min {
                issues.push(format!("Nieprawidłowy przedział cen dla rzadkości {name}."));
            }
        }
        issues
    }
    pub fn format_money(&self, amount: i64) -> String {
        format!(
            "{} {} {}",
            amount, self.currency_emoji, self.currency_name_plural
        )
    }
    pub fn price_range(&self, rarity: &str) -> (i64, i64) {
        match rarity {
            "legendary" => (self.price_legendary_min, self.price_legendary_max),
            "epic" => (self.price_epic_min, self.price_epic_max),
            "rare" => (self.price_rare_min, self.price_rare_max),
            "uncommon" => (self.price_uncommon_min, self.price_uncommon_max),
            _ => (self.price_common_min, self.price_common_max),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Wallet {
    pub guild_id: String,
    pub user_id: String,
    pub cash: i64,
    pub bank: i64,
    pub reserved: i64,
    pub net_worth: i64,
    pub total_earned: i64,
    pub total_spent: i64,
    pub frozen: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct TransactionRow {
    pub id: String,
    pub guild_id: String,
    pub user_id: String,
    pub counterparty_id: Option<String>,
    pub amount: i64,
    pub kind: String,
    pub balance_before: i64,
    pub balance_after: i64,
    pub module: String,
    pub reason: String,
    pub idempotency_key: String,
    pub purchase_id: Option<String>,
    pub metadata: Value,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub enum EconomyError {
    InsufficientFunds { balance: i64, required: i64 },
    InvalidAmount,
    AccountNotFound,
    TransactionAlreadyProcessed,
    LimitExceeded(String),
    EconomyDisabled(String),
    Frozen,
    StorageError(String),
    NotFound(String),
}

impl fmt::Display for EconomyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EconomyError::InsufficientFunds { balance, required } => {
                write!(f, "Brak środków: masz {balance}, potrzeba {required}.")
            }
            EconomyError::InvalidAmount => write!(f, "Nieprawidłowa kwota transakcji."),
            EconomyError::AccountNotFound => write!(f, "Nie znaleziono konta ekonomicznego."),
            EconomyError::TransactionAlreadyProcessed => {
                write!(f, "Transakcja została już przetworzona.")
            }
            EconomyError::LimitExceeded(message) => write!(f, "Przekroczono limit: {message}"),
            EconomyError::EconomyDisabled(message) => write!(f, "Funkcja wyłączona: {message}"),
            EconomyError::Frozen => write!(f, "Konto ekonomiczne jest zamrożone."),
            EconomyError::StorageError(message) => write!(f, "Błąd magazynu ekonomii: {message}"),
            EconomyError::NotFound(message) => write!(f, "Nie znaleziono: {message}"),
        }
    }
}
impl std::error::Error for EconomyError {}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS economy_accounts (
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    cash INTEGER NOT NULL DEFAULT 0 CHECK (cash >= 0),
    bank INTEGER NOT NULL DEFAULT 0 CHECK (bank >= 0),
    reserved INTEGER NOT NULL DEFAULT 0 CHECK (reserved >= 0),
    total_earned INTEGER NOT NULL DEFAULT 0,
    total_spent INTEGER NOT NULL DEFAULT 0,
    frozen INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS economy_transactions (
    id TEXT PRIMARY KEY,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    counterparty_id TEXT,
    amount INTEGER NOT NULL,
    kind TEXT NOT NULL,
    balance_before INTEGER NOT NULL,
    balance_after INTEGER NOT NULL,
    module TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    idempotency_key TEXT NOT NULL,
    purchase_id TEXT,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_economy_tx_idem ON economy_transactions(guild_id, idempotency_key);
CREATE INDEX IF NOT EXISTS idx_economy_tx_user ON economy_transactions(guild_id, user_id, created_at);
CREATE INDEX IF NOT EXISTS idx_economy_tx_kind ON economy_transactions(guild_id, kind, created_at);
CREATE TRIGGER IF NOT EXISTS economy_tx_no_update BEFORE UPDATE ON economy_transactions BEGIN SELECT RAISE(ABORT, 'append-only ledger'); END;
CREATE TRIGGER IF NOT EXISTS economy_tx_no_delete BEFORE DELETE ON economy_transactions BEGIN SELECT RAISE(ABORT, 'append-only ledger'); END;
CREATE TABLE IF NOT EXISTS economy_settings (guild_id TEXT PRIMARY KEY, value_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS reward_cooldowns (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, reward_type TEXT NOT NULL,
    last_at INTEGER NOT NULL DEFAULT 0, last_hash TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (guild_id, user_id, reward_type)
);
CREATE TABLE IF NOT EXISTS activity_reward_counters (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, kind TEXT NOT NULL, day_key TEXT NOT NULL,
    total INTEGER NOT NULL DEFAULT 0, progress INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (guild_id, user_id, kind, day_key)
);
CREATE TABLE IF NOT EXISTS daily_reward_streaks (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, last_claim_day TEXT NOT NULL, streak INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS reward_multipliers (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, scope TEXT NOT NULL, target TEXT NOT NULL,
    multiplier REAL NOT NULL DEFAULT 1.0, expires_at INTEGER NOT NULL DEFAULT 0,
    module TEXT NOT NULL DEFAULT '', reason TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS economy_reservations (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, amount INTEGER NOT NULL,
    module TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'active', created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS products (
    id TEXT PRIMARY KEY, product_type TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
    price INTEGER NOT NULL, image TEXT NOT NULL DEFAULT '', rarity TEXT NOT NULL DEFAULT 'common',
    available INTEGER NOT NULL DEFAULT 1, limit_per_user INTEGER NOT NULL DEFAULT 0, stock INTEGER NOT NULL DEFAULT -1,
    requirements_json TEXT NOT NULL DEFAULT '{}', metadata_json TEXT NOT NULL DEFAULT '{}', module TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS purchases (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, product_id TEXT NOT NULL,
    amount INTEGER NOT NULL, idempotency_key TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'completed', created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS marketplace_listings (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, seller_id TEXT NOT NULL, character_id INTEGER NOT NULL,
    price INTEGER NOT NULL CHECK (price > 0), status TEXT NOT NULL DEFAULT 'active', fee INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL, sold_to TEXT, sold_at INTEGER
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_market_active_char ON marketplace_listings(guild_id, character_id) WHERE status='active';
CREATE TABLE IF NOT EXISTS inventory_items (
    id TEXT PRIMARY KEY, guild_id TEXT NOT NULL, user_id TEXT NOT NULL, product_id TEXT NOT NULL,
    item_type TEXT NOT NULL, quantity INTEGER NOT NULL DEFAULT 1, unique_item INTEGER NOT NULL DEFAULT 0,
    expires_at INTEGER NOT NULL DEFAULT 0, equipped INTEGER NOT NULL DEFAULT 0, metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_inventory_user ON inventory_items(guild_id, user_id);
CREATE TABLE IF NOT EXISTS economy_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT, guild_id TEXT NOT NULL, event_type TEXT NOT NULL,
    payload_json TEXT NOT NULL, created_at INTEGER NOT NULL, processed_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS economy_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT, guild_id TEXT NOT NULL, actor_id TEXT NOT NULL,
    action TEXT NOT NULL, target TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS character_price_overrides (
    character_id INTEGER PRIMARY KEY, price INTEGER NOT NULL CHECK (price > 0), updated_at INTEGER NOT NULL
);
"#;

fn conn() -> Result<&'static Mutex<Connection>, EconomyError> {
    crate::storage::collection::shared_connection()
        .ok_or_else(|| EconomyError::StorageError("Brak wspólnego połączenia SQLite.".into()))
}

pub fn init() -> Result<(), EconomyError> {
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .execute_batch(SCHEMA)
        .map_err(|err| EconomyError::StorageError(err.to_string()))?;
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| EconomyError::StorageError(err.to_string()))?;
    if let Ok(mut stmt) =
        tx.prepare("SELECT guild_id, user_id, balance FROM crystal_wallets WHERE balance > 0")
    {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        }) {
            for row in rows.flatten() {
                let (guild, user, balance) = row;
                let idem = format!("migrate_crystals:{guild}:{user}");
                let exists: i64 = tx.query_row("SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1 AND idempotency_key=?2", params![guild, idem], |r| r.get(0)).unwrap_or(0);
                if exists == 0 {
                    ensure_account_tx(&tx, &guild, &user, now_epoch()).ok();
                    let before: i64 = tx.query_row("SELECT cash+bank+reserved FROM economy_accounts WHERE guild_id=?1 AND user_id=?2", params![guild, user], |r| r.get(0)).unwrap_or(0);
                    tx.execute("UPDATE economy_accounts SET cash=cash+?3, total_earned=total_earned+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, balance, now_epoch()]).ok();
                    insert_ledger_tx(
                        &tx,
                        &guild,
                        &user,
                        None,
                        balance,
                        KIND_ADMIN_GRANT,
                        before,
                        before + balance,
                        "anime_collection",
                        "Migracja kryształów na monety",
                        &idem,
                        None,
                        &json!({"migratedFrom":"crystals"}),
                        now_epoch(),
                    )
                    .ok();
                }
            }
        }
    }
    tx.commit()
        .map_err(|err| EconomyError::StorageError(err.to_string()))?;
    Ok(())
}

pub fn get_settings(guild_id: &str) -> EconomySettings {
    let Ok(conn) = conn() else {
        return EconomySettings::default();
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .query_row(
            "SELECT value_json FROM economy_settings WHERE guild_id=?1",
            params![guild_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_settings(guild_id: &str, settings: &EconomySettings) -> Result<(), EconomyError> {
    let issues = settings.validate();
    if !issues.is_empty() {
        return Err(EconomyError::LimitExceeded(issues.join(" ")));
    }
    let conn = conn()?;
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let text =
        serde_json::to_string(settings).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    guard.execute("INSERT INTO economy_settings(guild_id,value_json) VALUES (?1,?2) ON CONFLICT(guild_id) DO UPDATE SET value_json=excluded.value_json", params![guild_id, text]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(())
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn ensure_idem(idem: &str) -> String {
    if idem.trim().is_empty() {
        new_id()
    } else {
        idem.trim().to_string()
    }
}

fn net(conn: &Connection, guild: &str, user: &str) -> i64 {
    conn.query_row(
        "SELECT cash+bank+reserved FROM economy_accounts WHERE guild_id=?1 AND user_id=?2",
        params![guild, user],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

fn ensure_account_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    now: i64,
) -> Result<(), EconomyError> {
    let exists: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM economy_accounts WHERE guild_id=?1 AND user_id=?2",
            params![guild, user],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists > 0 {
        return Ok(());
    }
    let text: Option<String> = tx
        .query_row(
            "SELECT value_json FROM economy_settings WHERE guild_id=?1",
            params![guild],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let start = text
        .and_then(|t| serde_json::from_str::<EconomySettings>(&t).ok())
        .unwrap_or_default()
        .starting_balance;
    tx.execute("INSERT INTO economy_accounts(guild_id,user_id,cash,bank,reserved,total_earned,total_spent,frozen,updated_at) VALUES (?1,?2,?3,0,0,?3,0,0,?4)", params![guild, user, start, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let idem = format!("starting:{guild}:{user}");
    insert_ledger_tx(
        tx,
        guild,
        user,
        None,
        start,
        KIND_ADMIN_GRANT,
        0,
        start,
        "economy",
        "Saldo początkowe",
        &idem,
        None,
        &json!({}),
        now,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_ledger_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    counterparty: Option<&str>,
    amount: i64,
    kind: &str,
    before: i64,
    after: i64,
    module: &str,
    reason: &str,
    idem: &str,
    purchase_id: Option<&str>,
    metadata: &Value,
    now: i64,
) -> Result<String, EconomyError> {
    let id = new_id();
    tx.execute(
        "INSERT INTO economy_transactions(id,guild_id,user_id,counterparty_id,amount,kind,balance_before,balance_after,module,reason,idempotency_key,purchase_id,metadata_json,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![id, guild, user, counterparty, amount, kind, before, after, module, reason, idem, purchase_id, metadata.to_string(), now],
    ).map_err(|e| match e {
        rusqlite::Error::SqliteFailure(_, ref msg) if msg.as_deref().unwrap_or("").contains("UNIQUE") => EconomyError::TransactionAlreadyProcessed,
        other => EconomyError::StorageError(other.to_string()),
    })?;
    outbox_tx(
        tx,
        guild,
        "TransactionCompleted",
        &json!({"id": id, "userId": user, "amount": amount, "kind": kind, "balanceBefore": before, "balanceAfter": after}),
        now,
    )?;
    Ok(id)
}

fn outbox_tx(
    tx: &Transaction<'_>,
    guild: &str,
    event_type: &str,
    payload: &Value,
    now: i64,
) -> Result<(), EconomyError> {
    tx.execute("INSERT INTO economy_outbox(guild_id,event_type,payload_json,created_at) VALUES (?1,?2,?3,?4)", params![guild, event_type, payload.to_string(), now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(())
}

fn row_to_wallet(row: &rusqlite::Row<'_>) -> rusqlite::Result<Wallet> {
    let cash: i64 = row.get(2)?;
    let bank: i64 = row.get(3)?;
    let reserved: i64 = row.get(4)?;
    Ok(Wallet {
        guild_id: row.get(0)?,
        user_id: row.get(1)?,
        cash,
        bank,
        reserved,
        net_worth: cash + bank + reserved,
        total_earned: row.get(5)?,
        total_spent: row.get(6)?,
        frozen: row.get::<_, i64>(7)? != 0,
    })
}

pub(crate) fn wallet_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    now: i64,
) -> Result<Wallet, EconomyError> {
    ensure_account_tx(tx, guild, user, now)?;
    tx.query_row("SELECT guild_id,user_id,cash,bank,reserved,total_earned,total_spent,frozen FROM economy_accounts WHERE guild_id=?1 AND user_id=?2", params![guild, user], row_to_wallet).map_err(|e| EconomyError::StorageError(e.to_string()))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn reserve_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    amount: i64,
    module: &str,
    reason: &str,
    idem: &str,
    now: i64,
) -> Result<(), EconomyError> {
    check_amount(amount)?;
    let w = wallet_tx(tx, guild, user, now)?;
    if w.frozen {
        return Err(EconomyError::Frozen);
    }
    if w.cash < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: w.cash,
            required: amount,
        });
    }
    tx.execute("UPDATE economy_accounts SET cash=cash-?3, reserved=reserved+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        tx,
        guild,
        user,
        None,
        amount,
        KIND_RESERVATION,
        w.net_worth,
        w.net_worth,
        module,
        reason,
        &ensure_idem(idem),
        None,
        &json!({}),
        now,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn release_reserved_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    amount: i64,
    module: &str,
    reason: &str,
    idem: &str,
    now: i64,
) -> Result<(), EconomyError> {
    check_amount(amount)?;
    let w = wallet_tx(tx, guild, user, now)?;
    if w.reserved < amount {
        return Err(EconomyError::StorageError(
            "Brak rezerwacji do zwolnienia.".into(),
        ));
    }
    tx.execute("UPDATE economy_accounts SET cash=cash+?3, reserved=reserved-?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        tx,
        guild,
        user,
        None,
        amount,
        KIND_RESERVATION_RELEASE,
        w.net_worth,
        w.net_worth,
        module,
        reason,
        &ensure_idem(idem),
        None,
        &json!({}),
        now,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn capture_reserved_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    amount: i64,
    counterparty: Option<&str>,
    module: &str,
    reason: &str,
    idem: &str,
    now: i64,
) -> Result<(), EconomyError> {
    check_amount(amount)?;
    let w = wallet_tx(tx, guild, user, now)?;
    if w.reserved < amount {
        return Err(EconomyError::StorageError(
            "Brak rezerwacji środków.".into(),
        ));
    }
    tx.execute("UPDATE economy_accounts SET reserved=reserved-?3, total_spent=total_spent+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        tx,
        guild,
        user,
        counterparty,
        -amount,
        KIND_PURCHASE,
        w.net_worth,
        w.net_worth - amount,
        module,
        reason,
        &ensure_idem(idem),
        None,
        &json!({}),
        now,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn credit_sale_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    amount: i64,
    counterparty: Option<&str>,
    module: &str,
    reason: &str,
    idem: &str,
    now: i64,
) -> Result<(), EconomyError> {
    check_amount(amount)?;
    if amount <= 0 {
        return Ok(());
    }
    let w = wallet_tx(tx, guild, user, now)?;
    tx.execute("UPDATE economy_accounts SET cash=cash+?3, total_earned=total_earned+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        tx,
        guild,
        user,
        counterparty,
        amount,
        KIND_SALE,
        w.net_worth,
        w.net_worth + amount,
        module,
        reason,
        &ensure_idem(idem),
        None,
        &json!({}),
        now,
    )?;
    Ok(())
}

pub fn get_wallet(guild: &str, user: &str) -> Result<Wallet, EconomyError> {
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let wallet = wallet_tx(&tx, guild, user, now_epoch())?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(wallet)
}

pub fn get_balance(guild: &str, user: &str) -> i64 {
    get_wallet(guild, user).map(|w| w.cash).unwrap_or(0)
}

pub fn can_afford(guild: &str, user: &str, amount: i64) -> bool {
    amount >= 0 && get_balance(guild, user) >= amount
}

fn check_amount(amount: i64) -> Result<(), EconomyError> {
    if amount <= 0 {
        Err(EconomyError::InvalidAmount)
    } else {
        Ok(())
    }
}

fn earned_kind(kind: &str) -> bool {
    matches!(
        kind,
        KIND_TEXT
            | KIND_VOICE
            | KIND_DAILY
            | KIND_LEVEL
            | KIND_ACHIEVEMENT
            | KIND_ADMIN_GRANT
            | KIND_SALE
    )
}

fn spent_kind(kind: &str) -> bool {
    matches!(kind, KIND_PURCHASE | KIND_WITHDRAWAL | KIND_ADMIN_REMOVE)
}

#[allow(clippy::too_many_arguments)]
pub fn deposit(
    guild: &str,
    user: &str,
    amount: i64,
    kind: &str,
    module: &str,
    reason: &str,
    idempotency_key: &str,
    metadata: Value,
) -> Result<TransactionRow, EconomyError> {
    check_amount(amount)?;
    let idem = ensure_idem(idempotency_key);
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let existing: Option<(String, i64, i64)> = tx.query_row("SELECT id, balance_before, balance_after FROM economy_transactions WHERE guild_id=?1 AND idempotency_key=?2", params![guild, idem], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok().flatten();
    if existing.is_some() {
        return Err(EconomyError::TransactionAlreadyProcessed);
    }
    let wallet = wallet_tx(&tx, guild, user, now)?;
    if wallet.frozen {
        return Err(EconomyError::Frozen);
    }
    let settings = get_settings_in_tx(&tx, guild);
    let after = wallet
        .cash
        .checked_add(amount)
        .ok_or(EconomyError::LimitExceeded(
            "przekroczono zakres salda".into(),
        ))?;
    if after > settings.max_balance {
        return Err(EconomyError::LimitExceeded(format!(
            "maksymalne saldo to {}",
            settings.max_balance
        )));
    }
    let before_net = wallet.net_worth;
    let earned = if earned_kind(kind) { amount } else { 0 };
    tx.execute("UPDATE economy_accounts SET cash=?3, total_earned=total_earned+?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2", params![guild, user, after, earned, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let tx_id = insert_ledger_tx(
        &tx,
        guild,
        user,
        None,
        amount,
        kind,
        before_net,
        before_net + amount,
        module,
        reason,
        &idem,
        None,
        &metadata,
        now,
    )?;
    outbox_tx(
        &tx,
        guild,
        "RewardGranted",
        &json!({"transactionId": tx_id, "userId": user, "amount": amount, "kind": kind}),
        now,
    )?;
    let row = tx_row(&tx, &tx_id)?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(row)
}

pub(crate) fn get_settings_in_tx(tx: &Transaction<'_>, guild: &str) -> EconomySettings {
    tx.query_row(
        "SELECT value_json FROM economy_settings WHERE guild_id=?1",
        params![guild],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|t| serde_json::from_str(&t).ok())
    .unwrap_or_default()
}

fn tx_row(tx: &Transaction<'_>, id: &str) -> Result<TransactionRow, EconomyError> {
    tx.query_row("SELECT id,guild_id,user_id,counterparty_id,amount,kind,balance_before,balance_after,module,reason,idempotency_key,purchase_id,metadata_json,created_at FROM economy_transactions WHERE id=?1", params![id], |row| {
        let meta: String = row.get(12)?;
        Ok(TransactionRow { id: row.get(0)?, guild_id: row.get(1)?, user_id: row.get(2)?, counterparty_id: row.get(3)?, amount: row.get(4)?, kind: row.get(5)?, balance_before: row.get(6)?, balance_after: row.get(7)?, module: row.get(8)?, reason: row.get(9)?, idempotency_key: row.get(10)?, purchase_id: row.get(11)?, metadata: serde_json::from_str(&meta).unwrap_or(Value::Null), created_at: row.get(13)? })
    }).map_err(|e| EconomyError::StorageError(e.to_string()))
}

#[allow(clippy::too_many_arguments)]
pub fn withdraw(
    guild: &str,
    user: &str,
    amount: i64,
    kind: &str,
    module: &str,
    reason: &str,
    idempotency_key: &str,
    metadata: Value,
) -> Result<TransactionRow, EconomyError> {
    check_amount(amount)?;
    let idem = ensure_idem(idempotency_key);
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let existing: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1 AND idempotency_key=?2",
            params![guild, idem],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if existing > 0 {
        return Err(EconomyError::TransactionAlreadyProcessed);
    }
    let wallet = wallet_tx(&tx, guild, user, now)?;
    if wallet.frozen {
        return Err(EconomyError::Frozen);
    }
    if wallet.cash < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: wallet.cash,
            required: amount,
        });
    }
    let spent = if spent_kind(kind) { amount } else { 0 };
    tx.execute("UPDATE economy_accounts SET cash=cash-?3, total_spent=total_spent+?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, spent, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let tx_id = insert_ledger_tx(
        &tx,
        guild,
        &user,
        None,
        -amount,
        kind,
        wallet.net_worth,
        wallet.net_worth - amount,
        module,
        reason,
        &idem,
        None,
        &metadata,
        now,
    )?;
    let row = tx_row(&tx, &tx_id)?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(row)
}

#[allow(clippy::too_many_arguments)]
pub fn transfer(
    guild: &str,
    from: &str,
    to: &str,
    amount: i64,
    module: &str,
    reason: &str,
    idempotency_key: &str,
) -> Result<TransactionRow, EconomyError> {
    check_amount(amount)?;
    if from == to {
        return Err(EconomyError::InvalidAmount);
    }
    let settings = get_settings(guild);
    if !settings.transfers_enabled {
        return Err(EconomyError::EconomyDisabled("przelewy".into()));
    }
    if amount < settings.transfer_min || amount > settings.transfer_max {
        return Err(EconomyError::LimitExceeded(format!(
            "przelew musi mieścić się w zakresie {} - {}",
            settings.transfer_min, settings.transfer_max
        )));
    }
    let idem = ensure_idem(idempotency_key);
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let existing: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1 AND idempotency_key=?2",
            params![guild, idem],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if existing > 0 {
        return Err(EconomyError::TransactionAlreadyProcessed);
    }
    let sender = wallet_tx(&tx, guild, from, now)?;
    if sender.frozen {
        return Err(EconomyError::Frozen);
    }
    if sender.cash < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: sender.cash,
            required: amount,
        });
    }
    let receiver = wallet_tx(&tx, guild, to, now)?;
    let max = get_settings_in_tx(&tx, guild).max_balance;
    if receiver.cash.checked_add(amount).unwrap_or(i64::MAX) > max {
        return Err(EconomyError::LimitExceeded(
            "saldo odbiorcy przekroczy limit".into(),
        ));
    }
    tx.execute("UPDATE economy_accounts SET cash=cash-?3, total_spent=total_spent, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, from, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute(
        "UPDATE economy_accounts SET cash=cash+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2",
        params![guild, to, amount, now],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let tx_id = insert_ledger_tx(
        &tx,
        guild,
        from,
        Some(to),
        -amount,
        KIND_TRANSFER,
        sender.net_worth,
        sender.net_worth - amount,
        module,
        reason,
        &idem,
        None,
        &json!({"direction":"out","to":to}),
        now,
    )?;
    let out_idem = format!("{idem}:in");
    insert_ledger_tx(
        &tx,
        guild,
        to,
        Some(from),
        amount,
        KIND_TRANSFER,
        receiver.net_worth,
        receiver.net_worth + amount,
        module,
        reason,
        &out_idem,
        None,
        &json!({"direction":"in","from":from}),
        now,
    )?;
    outbox_tx(
        &tx,
        guild,
        "TransferCompleted",
        &json!({"from":from,"to":to,"amount":amount,"transactionId":tx_id}),
        now,
    )?;
    let row = tx_row(&tx, &tx_id)?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(row)
}

pub fn bank_deposit(
    guild: &str,
    user: &str,
    amount: i64,
    idempotency_key: &str,
) -> Result<Wallet, EconomyError> {
    check_amount(amount)?;
    let settings = get_settings(guild);
    if !settings.bank_enabled {
        return Err(EconomyError::EconomyDisabled("bank".into()));
    }
    let idem = ensure_idem(idempotency_key);
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let wallet = wallet_tx(&tx, guild, user, now)?;
    if wallet.frozen {
        return Err(EconomyError::Frozen);
    }
    if wallet.cash < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: wallet.cash,
            required: amount,
        });
    }
    let existing: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1 AND idempotency_key=?2",
            params![guild, idem],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if existing > 0 {
        return Err(EconomyError::TransactionAlreadyProcessed);
    }
    tx.execute("UPDATE economy_accounts SET cash=cash-?3, bank=bank+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        &tx,
        guild,
        user,
        None,
        amount,
        KIND_DEPOSIT,
        wallet.net_worth,
        wallet.net_worth,
        "bank",
        "Wpłata do banku",
        &idem,
        None,
        &json!({}),
        now,
    )?;
    let w = wallet_tx(&tx, guild, user, now)?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(w)
}

pub fn bank_withdraw(
    guild: &str,
    user: &str,
    amount: i64,
    idempotency_key: &str,
) -> Result<Wallet, EconomyError> {
    check_amount(amount)?;
    let settings = get_settings(guild);
    if !settings.bank_enabled {
        return Err(EconomyError::EconomyDisabled("bank".into()));
    }
    let idem = ensure_idem(idempotency_key);
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let existing: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1 AND idempotency_key=?2",
            params![guild, idem],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if existing > 0 {
        return Err(EconomyError::TransactionAlreadyProcessed);
    }
    let wallet = wallet_tx(&tx, guild, user, now)?;
    if wallet.frozen {
        return Err(EconomyError::Frozen);
    }
    if wallet.bank < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: wallet.bank,
            required: amount,
        });
    }
    tx.execute("UPDATE economy_accounts SET cash=cash+?3, bank=bank-?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        &tx,
        guild,
        &user,
        None,
        -amount,
        KIND_WITHDRAWAL,
        wallet.net_worth,
        wallet.net_worth,
        "bank",
        "Wypłata z banku",
        &idem,
        None,
        &json!({}),
        now,
    )?;
    let w = wallet_tx(&tx, guild, user, now)?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(w)
}

pub fn reserve(
    guild: &str,
    user: &str,
    amount: i64,
    module: &str,
    reason: &str,
    idem: &str,
) -> Result<String, EconomyError> {
    check_amount(amount)?;
    let idem = ensure_idem(idem);
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let w = wallet_tx(&tx, guild, user, now)?;
    if w.frozen {
        return Err(EconomyError::Frozen);
    }
    if w.cash < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: w.cash,
            required: amount,
        });
    }
    let id = new_id();
    tx.execute("UPDATE economy_accounts SET cash=cash-?3, reserved=reserved+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute("INSERT INTO economy_reservations(id,guild_id,user_id,amount,module,reason,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,'active',?7)", params![id, guild, user, amount, module, reason, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        &tx,
        guild,
        user,
        None,
        amount,
        KIND_RESERVATION,
        w.net_worth,
        w.net_worth,
        module,
        reason,
        &idem,
        None,
        &json!({"reservationId":id}),
        now,
    )?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(id)
}

pub fn release_reservation(
    guild: &str,
    reservation_id: &str,
    idem: &str,
) -> Result<(), EconomyError> {
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let row: Option<(String, String, i64, String, String)> = tx
        .query_row(
            "SELECT guild_id,user_id,amount,status,reason FROM economy_reservations WHERE id=?1",
            params![reservation_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .ok()
        .flatten();
    let Some((row_guild, user, amount, status, reason)) = row else {
        return Err(EconomyError::NotFound("rezerwacja".into()));
    };
    if row_guild != guild {
        return Err(EconomyError::StorageError("guild mismatch".into()));
    }
    let guild = row_guild.as_str();
    if status != "active" {
        return Err(EconomyError::NotFound("aktywna rezerwacja".into()));
    }
    tx.execute("UPDATE economy_accounts SET cash=cash+?3, reserved=reserved-?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute(
        "UPDATE economy_reservations SET status='released' WHERE id=?1",
        params![reservation_id],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let before = net(&tx, &guild, &user) + amount;
    insert_ledger_tx(
        &tx,
        &guild,
        &user,
        None,
        amount,
        KIND_RESERVATION_RELEASE,
        before,
        before,
        "economy",
        &reason,
        &ensure_idem(idem),
        None,
        &json!({"reservationId":reservation_id}),
        now,
    )?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(())
}

pub fn commit_reservation(
    guild: &str,
    reservation_id: &str,
    reason: &str,
    idem: &str,
) -> Result<(), EconomyError> {
    let now = now_epoch();
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let row: Option<(String, String, i64, String)> = tx
        .query_row(
            "SELECT guild_id,user_id,amount,status FROM economy_reservations WHERE id=?1",
            params![reservation_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .ok()
        .flatten();
    let Some((g, user, amount, status)) = row else {
        return Err(EconomyError::NotFound("rezerwacja".into()));
    };
    if g != guild {
        return Err(EconomyError::NotFound("rezerwacja".into()));
    }
    if status != "active" {
        return Err(EconomyError::NotFound("aktywna rezerwacja".into()));
    }
    let before = net(&tx, &guild, &user);
    tx.execute("UPDATE economy_accounts SET reserved=reserved-?3, total_spent=total_spent+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute(
        "UPDATE economy_reservations SET status='committed' WHERE id=?1",
        params![reservation_id],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        &tx,
        guild,
        &user,
        None,
        -amount,
        KIND_PURCHASE,
        before,
        before - amount,
        "economy",
        reason,
        &ensure_idem(idem),
        None,
        &json!({"reservationId":reservation_id}),
        now,
    )?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(())
}

pub fn get_transactions(guild: &str, user: &str, limit: usize) -> Vec<TransactionRow> {
    let Ok(conn) = conn() else { return Vec::new() };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT id,guild_id,user_id,counterparty_id,amount,kind,balance_before,balance_after,module,reason,idempotency_key,purchase_id,metadata_json,created_at FROM economy_transactions WHERE guild_id=?1 AND user_id=?2 ORDER BY created_at DESC, rowid DESC LIMIT ?3") else { return Vec::new() };
    stmt.query_map(params![guild, user, limit as i64], |row| {
        let meta: String = row.get(12)?;
        Ok(TransactionRow {
            id: row.get(0)?,
            guild_id: row.get(1)?,
            user_id: row.get(2)?,
            counterparty_id: row.get(3)?,
            amount: row.get(4)?,
            kind: row.get(5)?,
            balance_before: row.get(6)?,
            balance_after: row.get(7)?,
            module: row.get(8)?,
            reason: row.get(9)?,
            idempotency_key: row.get(10)?,
            purchase_id: row.get(11)?,
            metadata: serde_json::from_str(&meta).unwrap_or(Value::Null),
            created_at: row.get(13)?,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

/// Central helper used by other modules inside their own SQLite transaction.
#[allow(clippy::too_many_arguments)]
pub(crate) fn transfer_tx(
    tx: &Transaction<'_>,
    guild: &str,
    from: &str,
    to: &str,
    amount: i64,
    module: &str,
    reason: &str,
    idem: &str,
    now: i64,
) -> Result<(), EconomyError> {
    check_amount(amount)?;
    let a = wallet_tx(tx, guild, from, now)?;
    let b = wallet_tx(tx, guild, to, now)?;
    if a.cash < amount {
        return Err(EconomyError::InsufficientFunds {
            balance: a.cash,
            required: amount,
        });
    }
    tx.execute(
        "UPDATE economy_accounts SET cash=cash-?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2",
        params![guild, from, amount, now],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute(
        "UPDATE economy_accounts SET cash=cash+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2",
        params![guild, to, amount, now],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        tx,
        guild,
        from,
        Some(to),
        -amount,
        KIND_TRANSFER,
        a.net_worth,
        a.net_worth - amount,
        module,
        reason,
        idem,
        None,
        &json!({"to":to}),
        now,
    )?;
    insert_ledger_tx(
        tx,
        guild,
        to,
        Some(from),
        amount,
        KIND_TRANSFER,
        b.net_worth,
        b.net_worth + amount,
        module,
        reason,
        &format!("{idem}:in"),
        None,
        &json!({"from":from}),
        now,
    )?;
    Ok(())
}

/// Credit a reward inside an existing transaction (used by achievements/release).
#[allow(clippy::too_many_arguments)]
pub(crate) fn credit_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    amount: i64,
    kind: &str,
    module: &str,
    reason: &str,
    idem: &str,
    now: i64,
) -> Result<i64, EconomyError> {
    check_amount(amount)?;
    let w = wallet_tx(tx, guild, user, now)?;
    if w.frozen {
        return Err(EconomyError::Frozen);
    }
    let settings = get_settings_in_tx(tx, guild);
    if w.cash.saturating_add(amount) > settings.max_balance {
        return Err(EconomyError::LimitExceeded("maksymalne saldo".into()));
    }
    let earned = if earned_kind(kind) { amount } else { 0 };
    tx.execute("UPDATE economy_accounts SET cash=cash+?3, total_earned=total_earned+?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2", params![guild, user, amount, earned, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        tx,
        guild,
        user,
        None,
        amount,
        kind,
        w.net_worth,
        w.net_worth + amount,
        module,
        reason,
        &ensure_idem(idem),
        None,
        &json!({}),
        now,
    )?;
    Ok(amount)
}

fn compute_character_price(
    settings: &EconomySettings,
    character: &crate::storage::collection::CharacterRow,
) -> i64 {
    let (min, max) = settings.price_range(&character.rarity);
    let (low, high) = match character.rarity.as_str() {
        "legendary" => (settings.price_epic_max, settings.price_epic_max.max(80_000)),
        "epic" => (settings.price_rare_max, settings.price_epic_max),
        "rare" => (settings.price_uncommon_max, settings.price_rare_max),
        "uncommon" => (settings.price_common_max, settings.price_uncommon_max),
        _ => (0, settings.price_common_max),
    };
    let factor = if high > low {
        ((character.favourites - low) as f64 / (high - low) as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let price = (min as f64 + (max - min) as f64 * factor).round() as i64;
    price.clamp(min, max)
}

fn character_price_with_override<F>(
    settings: &EconomySettings,
    character: &crate::storage::collection::CharacterRow,
    override_price: F,
) -> (i64, i64)
where
    F: FnOnce() -> Option<i64>,
{
    if let Some(price) = override_price() {
        if price > 0 {
            return (price, settings.price_version);
        }
    }
    (
        compute_character_price(settings, character),
        settings.price_version,
    )
}

pub fn character_price(
    guild_id: &str,
    character: &crate::storage::collection::CharacterRow,
) -> (i64, i64) {
    let settings = get_settings(guild_id);
    let override_price = || -> Option<i64> {
        let conn = conn().ok()?;
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .query_row(
                "SELECT price FROM character_price_overrides WHERE character_id=?1",
                params![character.character_id],
                |r| r.get::<_, i64>(0),
            )
            .ok()
    };
    character_price_with_override(&settings, character, override_price)
}

fn character_price_tx(
    tx: &rusqlite::Transaction<'_>,
    settings: &EconomySettings,
    character: &crate::storage::collection::CharacterRow,
) -> (i64, i64) {
    let override_price = || -> Option<i64> {
        tx.query_row(
            "SELECT price FROM character_price_overrides WHERE character_id=?1",
            params![character.character_id],
            |r| r.get::<_, i64>(0),
        )
        .ok()
    };
    character_price_with_override(settings, character, override_price)
}

#[derive(Clone, Debug)]
pub enum CharacterPurchaseOutcome {
    Bought {
        character: crate::storage::collection::CharacterRow,
        price: i64,
        balance_after: i64,
    },
    AlreadyOwned {
        owner_id: String,
    },
    InsufficientFunds {
        balance: i64,
        price: i64,
        missing: i64,
    },
    Expired,
    AlreadyClaimed,
    PriorityLocked {
        until: i64,
    },
    RollerOnly,
    LimitCooldown {
        next_at: i64,
    },
    Blocked,
    Error(String),
}

pub fn purchase_character_offer(
    guild: &str,
    user: &str,
    roll_id: &str,
    now: i64,
) -> CharacterPurchaseOutcome {
    use crate::storage::collection::{
        ROLL_STATUS_ACTIVE, ROLL_STATUS_CANCELLED, ROLL_STATUS_EXPIRED, ROLL_STATUS_PURCHASED,
    };
    let Ok(conn) = conn() else {
        return CharacterPurchaseOutcome::Error("Brak bazy ekonomii.".into());
    };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(tx) = guard.transaction_with_behavior(TransactionBehavior::Immediate) else {
        return CharacterPurchaseOutcome::Error("Błąd transakcji.".into());
    };
    let roll = crate::storage::collection::get_active_roll_in_tx(&tx, roll_id);
    let Some(roll) = roll else {
        return CharacterPurchaseOutcome::Expired;
    };
    if roll.guild_id != guild {
        return CharacterPurchaseOutcome::Expired;
    }
    if roll.expires_at <= now || roll.status == ROLL_STATUS_EXPIRED {
        if roll.status == ROLL_STATUS_ACTIVE {
            let _ = tx.execute(
                "UPDATE active_rolls SET status=?2 WHERE roll_id=?1 AND status=?3",
                params![roll_id, ROLL_STATUS_EXPIRED, ROLL_STATUS_ACTIVE],
            );
            let _ = tx.commit();
        }
        return CharacterPurchaseOutcome::Expired;
    }
    let col_settings = crate::storage::collection::get_settings_in_tx(&tx, guild);
    // Sprawdzenie właściciela odbywa się przed statusem oferty, żeby np.
    // anulowana oferta po zakupie innej karty zwracała jasny komunikat
    // "postać posiada właściciela".
    let owned: Option<String> = tx
        .query_row(
            "SELECT user_id FROM ownership WHERE guild_id=?1 AND character_id=?2",
            params![guild, roll.character_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(owner) = owned {
        return CharacterPurchaseOutcome::AlreadyOwned { owner_id: owner };
    }
    if matches!(
        roll.status.as_str(),
        ROLL_STATUS_PURCHASED | ROLL_STATUS_CANCELLED
    ) {
        return CharacterPurchaseOutcome::AlreadyClaimed;
    }
    if roll.status != ROLL_STATUS_ACTIVE {
        return CharacterPurchaseOutcome::Expired;
    }
    if col_settings.claim_mode == "roller_only" && roll.user_id != user {
        return CharacterPurchaseOutcome::RollerOnly;
    }
    if col_settings.claim_mode == "priority" && roll.user_id != user && now < roll.priority_until {
        return CharacterPurchaseOutcome::PriorityLocked {
            until: roll.priority_until,
        };
    }
    let blocked: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM blocked_users WHERE guild_id=?1 AND user_id=?2",
            params![guild, user],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if blocked > 0 {
        return CharacterPurchaseOutcome::Blocked;
    }
    // Limit zakupów postaci jest konfigurowany w Anime Collection
    // (`claimLimitHours`); 0 oznacza brak limitu.
    let limit_hours = col_settings.claim_limit_hours;
    if limit_hours > 0 {
        let last: i64 = tx
            .query_row(
                "SELECT COALESCE(last_claim_at,0) FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
                params![guild, user],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0);
        let next = last.saturating_add(limit_hours * 3600);
        if last > 0 && next > now {
            return CharacterPurchaseOutcome::LimitCooldown { next_at: next };
        }
    }
    let Some(character) = crate::storage::collection::get_character_in_tx(&tx, roll.character_id)
    else {
        return CharacterPurchaseOutcome::Error("Brak postaci.".into());
    };
    // Cena oferty jest ponownie odczytywana z aktualnego rekordu karty w tej
    // samej transakcji; przy braku zapisanej ceny liczona jest cena bieżąca.
    let settings = get_settings_in_tx(&tx, guild);
    let current_price = character_price_tx(&tx, &settings, &character).0;
    let price = if roll.price > 0 {
        roll.price
    } else if roll.price < 0 {
        return CharacterPurchaseOutcome::Error("Nieprawidłowa cena oferty.".into());
    } else {
        current_price
    };
    if price < 0 {
        return CharacterPurchaseOutcome::Error("Nieprawidłowa cena oferty.".into());
    }
    let wallet = match wallet_tx(&tx, guild, user, now) {
        Ok(w) => w,
        Err(err) => return CharacterPurchaseOutcome::Error(err.to_string()),
    };
    if wallet.frozen {
        return CharacterPurchaseOutcome::Error("Konto ekonomiczne jest zamrożone.".into());
    }
    if wallet.cash < price {
        return CharacterPurchaseOutcome::InsufficientFunds {
            balance: wallet.cash,
            price,
            missing: price - wallet.cash,
        };
    }
    // Atomowy zapis właściciela: PRIMARY KEY (guild_id, character_id) gwarantuje
    // dokładnie jednego właściciela nawet przy równoległych zakupach z różnych kart.
    let changed = tx
        .execute(
            "INSERT OR IGNORE INTO ownership(guild_id,character_id,user_id,claimed_at,favorite,tradeable) VALUES (?1,?2,?3,?4,0,1)",
            params![guild, roll.character_id, user, now],
        )
        .unwrap_or(0);
    if changed == 0 {
        let owner_id = tx
            .query_row(
                "SELECT user_id FROM ownership WHERE guild_id=?1 AND character_id=?2",
                params![guild, roll.character_id],
                |r| r.get(0),
            )
            .unwrap_or_default();
        return CharacterPurchaseOutcome::AlreadyOwned { owner_id };
    }
    let purchase_id = new_id();
    let idem = format!("character_purchase:{roll_id}");
    let debited = tx
        .execute(
            "UPDATE economy_accounts SET cash=cash-?3, total_spent=total_spent+?3, updated_at=?4
             WHERE guild_id=?1 AND user_id=?2 AND cash>=?3",
            params![guild, user, price, now],
        )
        .unwrap_or(0);
    if debited == 0 {
        return CharacterPurchaseOutcome::InsufficientFunds {
            balance: wallet.cash,
            price,
            missing: (price - wallet.cash).max(0),
        };
    }
    if let Err(err) = insert_ledger_tx(
        &tx,
        guild,
        user,
        None,
        -price,
        KIND_PURCHASE,
        wallet.net_worth,
        wallet.net_worth - price,
        "anime_collection",
        &format!("Zakup postaci {}", character.name),
        &idem,
        Some(&purchase_id),
        &json!({"characterId":character.character_id,"rarity":character.rarity}),
        now,
    ) {
        return CharacterPurchaseOutcome::Error(err.to_string());
    }
    let _ = tx.execute("INSERT INTO purchases(id,guild_id,user_id,product_id,amount,idempotency_key,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,'completed',?7)", params![purchase_id, guild, user, format!("character:{}", character.character_id), price, idem, now]);
    let _ = tx.execute("INSERT OR IGNORE INTO character_bonds(guild_id,user_id,character_id,bond_xp,last_bond_at) VALUES (?1,?2,?3,0,0)", params![guild, user, character.character_id]);
    let _ = tx.execute("INSERT INTO ownership_history(guild_id,character_id,user_id,from_user_id,action,created_at) VALUES (?1,?2,?3,NULL,'claimed',?4)", params![guild, roll.character_id, user, now]);
    let _ = tx.execute("INSERT INTO user_claim_limits(guild_id,user_id,last_claim_at,claims_total) VALUES (?1,?2,?3,1) ON CONFLICT(guild_id,user_id) DO UPDATE SET last_claim_at=?3, claims_total=claims_total+1", params![guild, user, now]);
    let _ = tx.execute(
        "UPDATE active_rolls SET status=?2, claimed_by=?3, claimed_at=?4 WHERE roll_id=?1 AND status=?5",
        params![roll_id, ROLL_STATUS_PURCHASED, user, now, ROLL_STATUS_ACTIVE],
    );
    // Wszystkie pozostałe aktywne oferty tej samej postaci tracą możliwość zakupu.
    let _ = tx.execute(
        "UPDATE active_rolls SET status=?3 WHERE guild_id=?1 AND character_id=?2 AND roll_id<>?4 AND status=?5",
        params![
            guild,
            roll.character_id,
            ROLL_STATUS_CANCELLED,
            roll_id,
            ROLL_STATUS_ACTIVE
        ],
    );
    let _ = outbox_tx(
        &tx,
        guild,
        "CharacterPurchased",
        &json!({"userId":user,"characterId":character.character_id,"price":price,"purchaseId":purchase_id}),
        now,
    );
    if tx.commit().is_err() {
        return CharacterPurchaseOutcome::Error("Nie udało się zatwierdzić zakupu.".into());
    }
    drop(guard);
    let _ = crate::storage::progression::record_event(
        guild,
        user,
        "CHARACTER_PURCHASES",
        1.0,
        &format!("character_purchase:{guild}:{user}:{roll_id}"),
        now,
    );
    CharacterPurchaseOutcome::Bought {
        character,
        price,
        balance_after: wallet.cash - price,
    }
}

pub fn sell_character_to_system(
    guild: &str,
    user: &str,
    character_id: i64,
    now: i64,
) -> Result<(String, i64), EconomyError> {
    let settings = get_settings(guild);
    if !settings.buyback_enabled {
        return Err(EconomyError::EconomyDisabled("odkup postaci".into()));
    }
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let row: Option<(String, i64)> = tx.query_row("SELECT c.name, c.value FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1 AND o.user_id=?2 AND o.character_id=?3", params![guild, user, character_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
    let Some((name, _value)) = row else {
        return Err(EconomyError::NotFound("posiadana postać".into()));
    };
    let Some(character) = crate::storage::collection::get_character_in_tx(&tx, character_id) else {
        return Err(EconomyError::NotFound("postać".into()));
    };
    let base = character_price(guild, &character).0;
    let payout = ((base as f64) * settings.buyback_percent / 100.0).floor() as i64;
    let payout = payout.max(1);
    tx.execute(
        "DELETE FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
        params![guild, user, character_id],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute("DELETE FROM marketplace_listings WHERE guild_id=?1 AND character_id=?2 AND status='active'", params![guild, character_id]).ok();
    tx.execute("INSERT INTO ownership_history(guild_id,character_id,user_id,from_user_id,action,created_at) VALUES (?1,?2,?3,?3,'sold_system',?4)", params![guild, character_id, user, now]).ok();
    let idem = format!("buyback:{guild}:{character_id}:{now}");
    credit_tx(
        &tx,
        guild,
        user,
        payout,
        KIND_SALE,
        "anime_collection",
        &format!("Odkup postaci {name}"),
        &idem,
        now,
    )?;
    let _ = outbox_tx(
        &tx,
        guild,
        "CharacterSold",
        &json!({"userId":user,"characterId":character_id,"amount":payout}),
        now,
    );
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok((name, payout))
}

pub fn get_daily_status(guild: &str, user: &str) -> (String, i64) {
    let Ok(conn) = conn() else {
        return (String::new(), 0);
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard.query_row("SELECT last_claim_day, streak FROM daily_reward_streaks WHERE guild_id=?1 AND user_id=?2", params![guild, user], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or((String::new(), 0))
}

pub fn claim_daily(guild: &str, user: &str, now: i64) -> Result<(i64, i64, bool), EconomyError> {
    let settings = get_settings(guild);
    if !settings.daily_enabled {
        return Err(EconomyError::EconomyDisabled("nagroda dzienna".into()));
    }
    let day = warsaw_day(now);
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let last: Option<(String, i64)> = tx.query_row("SELECT last_claim_day, streak FROM daily_reward_streaks WHERE guild_id=?1 AND user_id=?2", params![guild, user], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
    if let Some((last_day, _)) = &last {
        if last_day == &day {
            return Err(EconomyError::LimitExceeded(
                "dzisiejsza nagroda została już odebrana".into(),
            ));
        }
    }
    let streak = match &last {
        Some((last_day, streak))
            if previous_warsaw_day(&day).as_deref() == Some(last_day.as_str()) =>
        {
            (streak + 1).min(7)
        }
        _ => 1,
    };
    let idx = (streak - 1).clamp(0, settings.daily_rewards.len().saturating_sub(1) as i64) as usize;
    let reward = *settings.daily_rewards.get(idx).unwrap_or(&100);
    let wallet = wallet_tx(&tx, guild, user, now)?;
    if wallet.frozen {
        return Err(EconomyError::Frozen);
    }
    let after = wallet
        .cash
        .checked_add(reward)
        .ok_or(EconomyError::InvalidAmount)?;
    if after > settings.max_balance {
        return Err(EconomyError::LimitExceeded("maksymalne saldo".into()));
    }
    tx.execute("UPDATE economy_accounts SET cash=?3, total_earned=total_earned+?4, updated_at=?5 WHERE guild_id=?1 AND user_id=?2", params![guild, user, after, reward, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let idem = format!("daily:{guild}:{user}:{day}");
    insert_ledger_tx(
        &tx,
        guild,
        user,
        None,
        reward,
        KIND_DAILY,
        wallet.net_worth,
        wallet.net_worth + reward,
        "economy",
        &format!("Nagroda dzienna (streak {streak})"),
        &idem,
        None,
        &json!({"streak":streak}),
        now,
    )?;
    tx.execute("INSERT INTO daily_reward_streaks(guild_id,user_id,last_claim_day,streak) VALUES (?1,?2,?3,?4) ON CONFLICT(guild_id,user_id) DO UPDATE SET last_claim_day=?3, streak=?4", params![guild, user, day, streak]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let _ = outbox_tx(
        &tx,
        guild,
        "DailyRewardClaimed",
        &json!({"userId":user,"amount":reward,"streak":streak}),
        now,
    );
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    drop(guard);
    let _ = crate::storage::progression::record_event(
        guild,
        user,
        "DAILY_REWARD_CLAIMED",
        1.0,
        &format!("daily:{guild}:{user}:{day}"),
        now,
    );
    let max_streak = streak >= settings.daily_rewards.len() as i64;
    Ok((reward, streak, max_streak))
}

pub fn claim_daily_crystals_compat(
    guild: &str,
    user: &str,
    _settings: &crate::storage::collection::CollectionSettings,
    now: i64,
) -> Result<i64, String> {
    claim_daily(guild, user, now)
        .map(|(reward, _, _)| reward)
        .map_err(|err| err.to_string())
}

// ------------------------------------------------------------------ activity rewards

fn text_cache() -> &'static Mutex<HashMap<String, i64>> {
    static CACHE: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn try_text_reward(
    guild: &str,
    channel: &str,
    user: &str,
    content: &str,
    roles: &[String],
    now: i64,
) -> Option<i64> {
    let settings = get_settings(guild);
    let multiplier = crate::storage::progression::money_multiplier(guild, user);
    if !settings.text_enabled {
        return None;
    }
    if settings
        .excluded_channels
        .iter()
        .any(|c| c.trim() == channel)
    {
        return None;
    }
    if roles
        .iter()
        .any(|role| settings.excluded_roles.iter().any(|r| r.trim() == role))
    {
        return None;
    }
    let trimmed = content.trim();
    if trimmed.chars().count() < settings.text_min_length.max(1) as usize {
        return None;
    }
    let without_mentions = trimmed.replace('<', " ").replace('>', " ");
    let alnum: Vec<char> = trimmed.chars().filter(|c| c.is_alphanumeric()).collect();
    if alnum.is_empty() {
        return None;
    }
    let unique: std::collections::HashSet<char> = alnum.iter().copied().collect();
    if alnum.len() > 8 && unique.len() <= 2 {
        return None;
    }
    if without_mentions
        .split_whitespace()
        .all(|w| w.starts_with('@') || w.starts_with("<@"))
    {
        return None;
    }
    let cache_key = format!("{guild}:{user}");
    if let Ok(guard) = text_cache().lock() {
        if let Some(next) = guard.get(&cache_key)
            && *next > now
        {
            return None;
        }
    }
    let hash = format!("{:x}", {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(trimmed.as_bytes());
        h.finalize()
            .iter()
            .take(8)
            .fold(0u64, |acc, b| (acc << 8) | *b as u64)
    });
    let day = warsaw_day(now);
    let Ok(conn) = conn() else { return None };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .ok()?;
    let last: Option<(i64, String)> = tx.query_row("SELECT last_at, last_hash FROM reward_cooldowns WHERE guild_id=?1 AND user_id=?2 AND reward_type='text'", params![guild, user], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
    if let Some((last_at, last_hash)) = &last {
        if now - *last_at < settings.text_cooldown_seconds {
            let _ = tx.commit();
            return None;
        }
        if *last_hash == hash {
            let _ = tx.commit();
            return None;
        }
    }
    let total: i64 = tx.query_row("SELECT total FROM activity_reward_counters WHERE guild_id=?1 AND user_id=?2 AND kind='text' AND day_key=?3", params![guild, user, day], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
    if total >= settings.text_daily_cap {
        let _ = tx.commit();
        return None;
    }
    let mut reward = if settings.text_max > settings.text_min {
        rand::random_range(settings.text_min..=settings.text_max)
    } else {
        settings.text_min
    };
    reward = ((reward as f64) * multiplier).round() as i64;
    reward = reward.min(settings.text_daily_cap - total).max(0);
    if reward <= 0 {
        let _ = tx.commit();
        return None;
    }
    let idem = format!("text:{guild}:{user}:{now}");
    if credit_tx(
        &tx,
        guild,
        user,
        reward,
        KIND_TEXT,
        "activity",
        "Aktywność tekstowa",
        &idem,
        now,
    )
    .is_err()
    {
        let _ = tx.commit();
        return None;
    }
    tx.execute("INSERT INTO reward_cooldowns(guild_id,user_id,reward_type,last_at,last_hash) VALUES (?1,?2,'text',?3,?4) ON CONFLICT(guild_id,user_id,reward_type) DO UPDATE SET last_at=?3, last_hash=?4", params![guild, user, now, hash]).ok();
    tx.execute("INSERT INTO activity_reward_counters(guild_id,user_id,kind,day_key,total,progress) VALUES (?1,?2,'text',?3,?4,0) ON CONFLICT(guild_id,user_id,kind,day_key) DO UPDATE SET total=total+?4", params![guild, user, day, reward]).ok();
    if tx.commit().is_err() {
        return None;
    }
    if let Ok(mut cache) = text_cache().lock() {
        if cache.len() > 5000 {
            cache.retain(|_, v| *v > now);
        }
        cache.insert(cache_key, now + settings.text_cooldown_seconds);
    }
    Some(reward)
}

pub fn on_voice_minute(
    guild: &str,
    channel: &str,
    user: &str,
    roles: &[String],
    now: i64,
) -> Option<i64> {
    let settings = get_settings(guild);
    if !settings.voice_enabled {
        return None;
    }
    if settings
        .excluded_channels
        .iter()
        .any(|c| c.trim() == channel)
    {
        return None;
    }
    if roles
        .iter()
        .any(|role| settings.excluded_roles.iter().any(|r| r.trim() == role))
    {
        return None;
    }
    let day = warsaw_day(now);
    let multiplier = crate::storage::progression::money_multiplier(guild, user);
    let Ok(conn) = conn() else { return None };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .ok()?;
    let total: i64 = tx.query_row("SELECT total FROM activity_reward_counters WHERE guild_id=?1 AND user_id=?2 AND kind='voice' AND day_key=?3", params![guild, user, day], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
    if total >= settings.voice_daily_cap {
        let _ = tx.commit();
        return None;
    }
    let progress: i64 = tx.query_row("SELECT progress FROM activity_reward_counters WHERE guild_id=?1 AND user_id=?2 AND kind='voice' AND day_key=?3", params![guild, user, day], |r| r.get(0)).optional().ok().flatten().unwrap_or(0) + 1;
    let interval = settings.voice_interval_minutes.max(1);
    if progress < interval {
        tx.execute("INSERT INTO activity_reward_counters(guild_id,user_id,kind,day_key,total,progress) VALUES (?1,?2,'voice',?3,0,?4) ON CONFLICT(guild_id,user_id,kind,day_key) DO UPDATE SET progress=?4", params![guild, user, day, progress]).ok();
        let _ = tx.commit();
        return None;
    }
    let reward = (((settings.voice_reward as f64) * multiplier).round() as i64)
        .min(settings.voice_daily_cap - total)
        .max(0);
    if reward <= 0 {
        let _ = tx.commit();
        return None;
    }
    let idem = format!("voice:{guild}:{user}:{day}:{}", now / 60);
    if credit_tx(
        &tx,
        guild,
        user,
        reward,
        KIND_VOICE,
        "activity",
        "Aktywność głosowa",
        &idem,
        now,
    )
    .is_err()
    {
        let _ = tx.commit();
        return None;
    }
    tx.execute("INSERT INTO activity_reward_counters(guild_id,user_id,kind,day_key,total,progress) VALUES (?1,?2,'voice',?3,?4,0) ON CONFLICT(guild_id,user_id,kind,day_key) DO UPDATE SET total=total+?4, progress=0", params![guild, user, day, reward]).ok();
    tx.commit().ok()?;
    Some(reward)
}

pub fn reward_level_up(
    guild: &str,
    user: &str,
    old_level: i32,
    new_level: i32,
    source: &str,
    now: i64,
) -> i64 {
    let settings = get_settings(guild);
    if settings.level_base_reward <= 0 && settings.level_milestones.is_empty() {
        return 0;
    }
    let mut total = 0;
    for level in (old_level + 1)..=new_level {
        let mut amount = settings.level_base_reward;
        let bonus = match level {
            10 => 200,
            25 => 500,
            50 => 1000,
            100 => 2500,
            _ => 0,
        };
        if bonus > 0 && settings.level_milestones.contains(&(level as i64)) {
            amount += bonus;
        }
        if amount <= 0 {
            continue;
        }
        let idem = format!("level:{guild}:{user}:{level}");
        if deposit(
            guild,
            user,
            amount,
            KIND_LEVEL,
            "leveling",
            &format!("Poziom {level} ({source})"),
            &idem,
            json!({"level":level,"source":source}),
        )
        .is_ok()
        {
            total += amount;
        }
    }
    let _ = now;
    total
}

/// Grants level-up rewards inside an existing SQLite transaction.
pub(crate) fn reward_level_up_tx(
    tx: &Transaction<'_>,
    guild: &str,
    user: &str,
    old_level: i32,
    new_level: i32,
    source: &str,
    now: i64,
) -> i64 {
    let settings = get_settings_in_tx(tx, guild);
    if settings.level_base_reward <= 0 && settings.level_milestones.is_empty() {
        return 0;
    }
    let mut total = 0;
    for level in (old_level + 1)..=new_level {
        let mut amount = settings.level_base_reward;
        let bonus = match level {
            10 => 200,
            25 => 500,
            50 => 1000,
            100 => 2500,
            _ => 0,
        };
        if bonus > 0 && settings.level_milestones.contains(&(level as i64)) {
            amount += bonus;
        }
        if amount <= 0 {
            continue;
        }
        let idem = format!("level:{guild}:{user}:{level}");
        if credit_tx(
            tx,
            guild,
            user,
            amount,
            KIND_LEVEL,
            "leveling",
            &format!("Poziom {level} ({source})"),
            &idem,
            now,
        )
        .is_ok()
        {
            total += amount;
        }
    }
    total
}

// ------------------------------------------------------------------ marketplace

#[derive(Clone, Debug, Serialize)]
pub struct MarketListing {
    pub id: String,
    pub seller_id: String,
    pub character_id: i64,
    pub name: String,
    pub series: String,
    pub rarity: String,
    pub price: i64,
    pub fee: i64,
    pub created_at: i64,
}

pub fn market_listings(
    guild: &str,
    search: &str,
    rarity: &str,
    max_price: i64,
    page: usize,
    page_size: usize,
) -> Vec<MarketListing> {
    let Ok(conn) = conn() else { return Vec::new() };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let like = format!("%{}%", search.trim());
    let rarity = rarity.trim();
    let max_price = if max_price <= 0 { i64::MAX } else { max_price };
    let offset = (page.min(10_000) * page_size) as i64;
    let Ok(mut stmt) = guard.prepare(
        "SELECT l.id,l.seller_id,l.character_id,c.name,c.series,c.rarity,l.price,l.fee,l.created_at
         FROM marketplace_listings l JOIN characters c ON c.character_id=l.character_id
         WHERE l.guild_id=?1 AND l.status='active' AND (?2='' OR c.rarity=?2) AND l.price<=?3
           AND (c.name LIKE ?4 OR c.series LIKE ?4)
         ORDER BY l.price ASC, l.created_at DESC LIMIT ?5 OFFSET ?6",
    ) else {
        return Vec::new();
    };
    stmt.query_map(
        params![guild, rarity, max_price, like, page_size as i64, offset],
        |row| {
            Ok(MarketListing {
                id: row.get(0)?,
                seller_id: row.get(1)?,
                character_id: row.get(2)?,
                name: row.get(3)?,
                series: row.get(4)?,
                rarity: row.get(5)?,
                price: row.get(6)?,
                fee: row.get(7)?,
                created_at: row.get(8)?,
            })
        },
    )
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn market_list(
    guild: &str,
    seller: &str,
    character_id: i64,
    price: i64,
    now: i64,
) -> Result<MarketListing, EconomyError> {
    check_amount(price)?;
    let settings = get_settings(guild);
    if !settings.marketplace_enabled {
        return Err(EconomyError::EconomyDisabled("rynek postaci".into()));
    }
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let owns: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild, seller, character_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if owns == 0 {
        return Err(EconomyError::NotFound("posiadana postać".into()));
    }
    let existing: i64 = tx.query_row("SELECT COUNT(*) FROM marketplace_listings WHERE guild_id=?1 AND character_id=?2 AND status='active'", params![guild, character_id], |r| r.get(0)).unwrap_or(0);
    if existing > 0 {
        return Err(EconomyError::LimitExceeded(
            "ta postać jest już wystawiona".into(),
        ));
    }
    let (name, series, rarity): (String, String, String) = tx
        .query_row(
            "SELECT name, series, rarity FROM characters WHERE character_id=?1",
            params![character_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let id = new_id();
    let fee = ((price as f64) * settings.marketplace_fee_percent / 100.0).floor() as i64;
    tx.execute("INSERT INTO marketplace_listings(id,guild_id,seller_id,character_id,price,status,fee,created_at) VALUES (?1,?2,?3,?4,?5,'active',?6,?7)", params![id, guild, seller, character_id, price, fee, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(MarketListing {
        id,
        seller_id: seller.to_string(),
        character_id,
        name,
        series,
        rarity,
        price,
        fee,
        created_at: now,
    })
}

pub fn market_cancel(guild: &str, seller: &str, listing_id: &str) -> Result<(), EconomyError> {
    let conn = conn()?;
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let changed = guard.execute("UPDATE marketplace_listings SET status='cancelled' WHERE guild_id=?1 AND id=?2 AND seller_id=?3 AND status='active'", params![guild, listing_id, seller]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    if changed == 0 {
        Err(EconomyError::NotFound("aktywna oferta rynku".into()))
    } else {
        Ok(())
    }
}

pub fn market_buy(
    guild: &str,
    buyer: &str,
    listing_id: &str,
    now: i64,
) -> Result<(String, i64, i64), EconomyError> {
    let settings = get_settings(guild);
    if !settings.marketplace_enabled {
        return Err(EconomyError::EconomyDisabled("rynek postaci".into()));
    }
    let conn = conn()?;
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let tx = guard
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let listing: Option<(String, String, i64, String, i64, String)> = tx.query_row("SELECT seller_id, guild_id, character_id, status, price, '' FROM marketplace_listings WHERE guild_id=?1 AND id=?2", params![guild, listing_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).optional().ok().flatten();
    let Some((seller, g, character_id, status, price, _)) = listing else {
        return Err(EconomyError::NotFound("oferta".into()));
    };
    if g != guild || status != "active" {
        return Err(EconomyError::NotFound("aktywna oferta".into()));
    }
    if seller == buyer {
        return Err(EconomyError::LimitExceeded(
            "nie możesz kupić własnej oferty".into(),
        ));
    }
    let owns: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM ownership WHERE guild_id=?1 AND user_id=?2 AND character_id=?3",
            params![guild, seller, character_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if owns == 0 {
        return Err(EconomyError::StorageError(
            "sprzedający nie posiada już postaci".into(),
        ));
    }
    let buyer_wallet = wallet_tx(&tx, guild, buyer, now)?;
    if buyer_wallet.frozen {
        return Err(EconomyError::Frozen);
    }
    if buyer_wallet.cash < price {
        return Err(EconomyError::InsufficientFunds {
            balance: buyer_wallet.cash,
            required: price,
        });
    }
    let seller_wallet = wallet_tx(&tx, guild, &seller, now)?;
    let fee = ((price as f64) * settings.marketplace_fee_percent / 100.0).floor() as i64;
    let seller_amount = price - fee;
    let purchase_id = new_id();
    let idem = format!("market_buy:{listing_id}");
    tx.execute("UPDATE economy_accounts SET cash=cash-?3, total_spent=total_spent+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, buyer, price, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute("UPDATE economy_accounts SET cash=cash+?3, total_earned=total_earned+?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2", params![guild, seller, seller_amount, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    insert_ledger_tx(
        &tx,
        guild,
        buyer,
        Some(&seller),
        -price,
        KIND_PURCHASE,
        buyer_wallet.net_worth,
        buyer_wallet.net_worth - price,
        "marketplace",
        "Zakup postaci na rynku",
        &idem,
        Some(&purchase_id),
        &json!({"listingId":listing_id,"characterId":character_id,"sellerId":seller}),
        now,
    )?;
    insert_ledger_tx(
        &tx,
        guild,
        &seller,
        Some(buyer),
        seller_amount,
        KIND_SALE,
        seller_wallet.net_worth,
        seller_wallet.net_worth + seller_amount,
        "marketplace",
        "Sprzedaż postaci na rynku",
        &format!("{idem}:seller"),
        None,
        &json!({"listingId":listing_id,"characterId":character_id,"fee":fee,"buyerId":buyer}),
        now,
    )?;
    tx.execute(
        "DELETE FROM ownership WHERE guild_id=?1 AND character_id=?2",
        params![guild, character_id],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute("INSERT INTO ownership(guild_id,character_id,user_id,claimed_at,favorite,tradeable) VALUES (?1,?2,?3,?4,0,1)", params![guild, character_id, buyer, now]).map_err(|e| EconomyError::StorageError(e.to_string()))?;
    tx.execute("INSERT OR IGNORE INTO character_bonds(guild_id,user_id,character_id,bond_xp,last_bond_at) VALUES (?1,?2,?3,0,0)", params![guild, buyer, character_id]).ok();
    tx.execute("INSERT INTO ownership_history(guild_id,character_id,user_id,from_user_id,action,created_at) VALUES (?1,?2,?3,?4,'marketplace',?5)", params![guild, character_id, buyer, seller, now]).ok();
    tx.execute(
        "UPDATE marketplace_listings SET status='sold', sold_to=?2, sold_at=?3 WHERE id=?1",
        params![listing_id, buyer, now],
    )
    .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let _ = tx.execute("INSERT INTO purchases(id,guild_id,user_id,product_id,amount,idempotency_key,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,'completed',?7)", params![purchase_id, guild, buyer, format!("character:{character_id}"), price, idem, now]);
    let _ = outbox_tx(
        &tx,
        guild,
        "CharacterPurchased",
        &json!({"userId":buyer,"sellerId":seller,"characterId":character_id,"price":price,"fee":fee,"purchaseId":purchase_id}),
        now,
    );
    tx.commit()
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    drop(guard);
    let _ = crate::storage::progression::record_event(
        guild,
        buyer,
        "CHARACTER_PURCHASES",
        1.0,
        &format!("market_buy:{guild}:{listing_id}"),
        now,
    );
    let _ = crate::storage::progression::record_event(
        guild,
        &seller,
        "CHARACTER_SALES",
        1.0,
        &format!("market_sale:{guild}:{listing_id}"),
        now,
    );
    Ok((seller, price, seller_amount))
}

pub fn transaction_count(guild: &str, user: Option<&str>) -> i64 {
    let Ok(conn) = conn() else { return 0 };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    match user {
        Some(u) => guard
            .query_row(
                "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1 AND user_id=?2",
                params![guild, u],
                |r| r.get(0),
            )
            .unwrap_or(0),
        None => guard
            .query_row(
                "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1",
                params![guild],
                |r| r.get(0),
            )
            .unwrap_or(0),
    }
}

pub fn audit(
    guild: &str,
    actor: &str,
    action: &str,
    target: &str,
    reason: &str,
    detail: &str,
    now: i64,
) {
    if let Ok(conn) = conn() {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let _ = guard.execute("INSERT INTO economy_audit(guild_id,actor_id,action,target,reason,detail,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![guild, actor, action, target, reason, detail, now]);
    }
    crate::web::stores::audit_record(
        guild,
        actor,
        &format!("economy.{action}"),
        "economy",
        Some(target),
        None,
        Some(detail),
        Some("success"),
        Some(reason),
    );
}

pub fn admin_adjust(
    guild: &str,
    actor: &str,
    user: &str,
    amount: i64,
    reason: &str,
    now: i64,
) -> Result<TransactionRow, EconomyError> {
    let idem = format!("admin:{guild}:{user}:{}", new_id());
    let row = if amount >= 0 {
        deposit(
            guild,
            user,
            amount,
            KIND_ADMIN_GRANT,
            "economy_admin",
            reason,
            &idem,
            json!({"actor":actor}),
        )?
    } else {
        withdraw(
            guild,
            user,
            -amount,
            KIND_ADMIN_REMOVE,
            "economy_admin",
            reason,
            &idem,
            json!({"actor":actor}),
        )?
    };
    audit(
        guild,
        actor,
        if amount >= 0 { "grant" } else { "remove" },
        user,
        reason,
        &amount.to_string(),
        now,
    );
    Ok(row)
}

pub fn set_frozen(
    guild: &str,
    actor: &str,
    user: &str,
    frozen: bool,
    reason: &str,
    now: i64,
) -> Result<(), EconomyError> {
    let conn = conn()?;
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .execute(
            "UPDATE economy_accounts SET frozen=?3, updated_at=?4 WHERE guild_id=?1 AND user_id=?2",
            params![guild, user, frozen as i64, now],
        )
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    audit(
        guild,
        actor,
        if frozen { "freeze" } else { "unfreeze" },
        user,
        reason,
        "",
        now,
    );
    Ok(())
}

pub fn reset_reward_limits(guild: &str, actor: &str, user: &str, reason: &str, now: i64) {
    if let Ok(conn) = conn() {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        let _ = guard.execute(
            "DELETE FROM reward_cooldowns WHERE guild_id=?1 AND user_id=?2",
            params![guild, user],
        );
        let _ = guard.execute(
            "DELETE FROM activity_reward_counters WHERE guild_id=?1 AND user_id=?2",
            params![guild, user],
        );
        let _ = guard.execute(
            "DELETE FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild, user],
        );
    }
    audit(guild, actor, "reset_limits", user, reason, "", now);
}

pub fn cancel_all_listings(guild: &str, actor: &str, reason: &str, now: i64) -> usize {
    let cancelled = if let Ok(conn) = conn() {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        guard.execute("UPDATE marketplace_listings SET status='cancelled' WHERE guild_id=?1 AND status='active'", params![guild]).unwrap_or(0)
    } else {
        0
    };
    audit(
        guild,
        actor,
        "cancel_listings",
        "marketplace",
        reason,
        &cancelled.to_string(),
        now,
    );
    cancelled
}

pub fn leaderboard(guild: &str, period: &str) -> Vec<(String, i64)> {
    let Ok(conn) = conn() else { return Vec::new() };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let cutoff = match period {
        "weekly" => now_epoch() - 7 * 86400,
        "monthly" => now_epoch() - 30 * 86400,
        _ => 0,
    };
    let Ok(mut stmt) = guard.prepare("SELECT user_id, cash+bank+reserved AS worth FROM economy_accounts WHERE guild_id=?1 AND updated_at>=?2 ORDER BY worth DESC LIMIT 25") else { return Vec::new() };
    stmt.query_map(params![guild, cutoff], |r| Ok((r.get(0)?, r.get(1)?)))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

pub fn inventory_items(guild: &str, user: &str) -> Vec<(String, String, i64, i64, bool)> {
    let Ok(conn) = conn() else { return Vec::new() };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT product_id,item_type,quantity,expires_at,equipped FROM inventory_items WHERE guild_id=?1 AND user_id=?2 ORDER BY created_at DESC LIMIT 50") else { return Vec::new() };
    stmt.query_map(params![guild, user], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get::<_, i64>(4)? != 0,
        ))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn products_list() -> Vec<(String, String, String, i64, String, bool, i64)> {
    let Ok(conn) = conn() else { return Vec::new() };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT id, product_type, name, price, rarity, available, stock FROM products ORDER BY price ASC LIMIT 50") else { return Vec::new() };
    stmt.query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get::<_, i64>(5)? != 0,
            r.get(6)?,
        ))
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn audit_list(guild: &str, limit: usize) -> Vec<(String, String, String, String, String, i64)> {
    let Ok(conn) = conn() else { return Vec::new() };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut stmt) = guard.prepare("SELECT actor_id, action, target, reason, detail, created_at FROM economy_audit WHERE guild_id=?1 ORDER BY id DESC LIMIT ?2") else { return Vec::new() };
    stmt.query_map(params![guild, limit as i64], |r| {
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

pub fn export_json(guild: &str) -> Result<String, EconomyError> {
    let data = dashboard_data(guild);
    let text = serde_json::to_string_pretty(&data)
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    let dir = crate::storage::collection::data_dir_path()
        .unwrap_or_else(|| std::path::PathBuf::from("data"));
    let path = dir.join("economy-export.json");
    crate::storage::json::atomic_write(&path, text.as_bytes())
        .map_err(|e| EconomyError::StorageError(e.to_string()))?;
    Ok(path.display().to_string())
}

pub fn dashboard_data(guild: &str) -> Value {
    let settings = get_settings(guild);
    let Ok(conn) = conn() else { return Value::Null };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let mut accounts = Vec::new();
    let mut balances = Vec::new();
    let today_start = now_epoch() - 86400;
    if let Ok(mut stmt) = guard.prepare("SELECT user_id, cash, bank, reserved, cash+bank+reserved, total_earned, total_spent, frozen, updated_at FROM economy_accounts WHERE guild_id=?1 ORDER BY cash+bank+reserved DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"userId":r.get::<_,String>(0)?,"cash":r.get::<_,i64>(1)?,"bank":r.get::<_,i64>(2)?,"reserved":r.get::<_,i64>(3)?,"netWorth":r.get::<_,i64>(4)?,"totalEarned":r.get::<_,i64>(5)?,"totalSpent":r.get::<_,i64>(6)?,"frozen":r.get::<_,i64>(7)?!=0,"updatedAt":r.get::<_,i64>(8)?}))) {
            accounts.extend(rows.flatten());
            if let Ok(mut stmt2) = guard.prepare("SELECT cash+bank+reserved FROM economy_accounts WHERE guild_id=?1") {
                if let Ok(vals) = stmt2.query_map(params![guild], |r| r.get::<_, i64>(0)) { balances.extend(vals.flatten()); }
            }
        }
    }
    let total_supply: i64 = balances.iter().sum();
    let avg = if balances.is_empty() {
        0.0
    } else {
        total_supply as f64 / balances.len() as f64
    };
    let mut sorted = balances.clone();
    sorted.sort_unstable();
    let median = if sorted.is_empty() {
        0
    } else {
        sorted[sorted.len() / 2]
    };
    let scalar = |sql: &str, p: i64| -> i64 {
        guard
            .query_row(sql, params![guild, p], |r| r.get(0))
            .unwrap_or(0)
    };
    let generated_today = scalar(
        "SELECT COALESCE(SUM(amount),0) FROM economy_transactions WHERE guild_id=?1 AND amount>0 AND kind IN ('TEXT_REWARD','VOICE_REWARD','DAILY_REWARD','LEVEL_REWARD','ACHIEVEMENT_REWARD','ADMIN_GRANT','SALE') AND created_at>=?2",
        today_start,
    );
    let removed_today = scalar(
        "SELECT COALESCE(-SUM(amount),0) FROM economy_transactions WHERE guild_id=?1 AND amount<0 AND kind IN ('PURCHASE','ADMIN_REMOVE','WITHDRAWAL') AND created_at>=?2",
        today_start,
    );
    let tx_count: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM economy_transactions WHERE guild_id=?1",
            params![guild],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut sources = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT kind, COALESCE(SUM(amount),0) AS total FROM economy_transactions WHERE guild_id=?1 AND amount>0 GROUP BY kind ORDER BY total DESC LIMIT 10") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"kind":r.get::<_,String>(0)?,"amount":r.get::<_,i64>(1)?}))) { sources.extend(rows.flatten()); }
    }
    let mut spending = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT kind, COALESCE(SUM(-amount),0) AS total FROM economy_transactions WHERE guild_id=?1 AND amount<0 GROUP BY kind ORDER BY total DESC LIMIT 10") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"kind":r.get::<_,String>(0)?,"amount":r.get::<_,i64>(1)?}))) { spending.extend(rows.flatten()); }
    }
    let mut transactions = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT id,user_id,counterparty_id,amount,kind,balance_before,balance_after,module,reason,created_at FROM economy_transactions WHERE guild_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT 200") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,String>(0)?,"userId":r.get::<_,String>(1)?,"counterpartyId":r.get::<_,Option<String>>(2)?,"amount":r.get::<_,i64>(3)?,"kind":r.get::<_,String>(4)?,"before":r.get::<_,i64>(5)?,"after":r.get::<_,i64>(6)?,"module":r.get::<_,String>(7)?,"reason":r.get::<_,String>(8)?,"createdAt":r.get::<_,i64>(9)?}))) { transactions.extend(rows.flatten()); }
    }
    let mut listings = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT l.id,l.seller_id,l.character_id,c.name,c.rarity,l.price,l.fee,l.created_at FROM marketplace_listings l JOIN characters c ON c.character_id=l.character_id WHERE l.guild_id=?1 AND l.status='active' ORDER BY l.created_at DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,String>(0)?,"sellerId":r.get::<_,String>(1)?,"characterId":r.get::<_,i64>(2)?,"name":r.get::<_,String>(3)?,"rarity":r.get::<_,String>(4)?,"price":r.get::<_,i64>(5)?,"fee":r.get::<_,i64>(6)?,"createdAt":r.get::<_,i64>(7)?}))) { listings.extend(rows.flatten()); }
    }
    let market_value: i64 = guard.query_row("SELECT COALESCE(SUM(price),0) FROM marketplace_listings WHERE guild_id=?1 AND status='active'", params![guild], |r| r.get(0)).unwrap_or(0);
    let mut activity = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT kind, day_key, COALESCE(SUM(total),0) FROM activity_reward_counters WHERE guild_id=?1 GROUP BY kind, day_key ORDER BY day_key DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"kind":r.get::<_,String>(0)?,"day":r.get::<_,String>(1)?,"total":r.get::<_,i64>(2)?}))) { activity.extend(rows.flatten()); }
    }
    let mut daily = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT last_claim_day, COUNT(*), COALESCE(AVG(streak),0) FROM daily_reward_streaks WHERE guild_id=?1 GROUP BY last_claim_day ORDER BY last_claim_day DESC LIMIT 60") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"day":r.get::<_,String>(0)?,"claims":r.get::<_,i64>(1)?,"avgStreak":r.get::<_,f64>(2)?}))) { daily.extend(rows.flatten()); }
    }
    let mut products = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT id,product_type,name,description,price,rarity,available,module FROM products WHERE 1=1 LIMIT 100") {
        if let Ok(rows) = stmt.query_map([], |r| Ok(json!({"id":r.get::<_,String>(0)?,"type":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"description":r.get::<_,String>(3)?,"price":r.get::<_,i64>(4)?,"rarity":r.get::<_,String>(5)?,"available":r.get::<_,i64>(6)?!=0,"module":r.get::<_,String>(7)?}))) { products.extend(rows.flatten()); }
    }
    let mut multipliers = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT id,scope,target,multiplier,expires_at,module,reason FROM reward_multipliers WHERE guild_id=?1 ORDER BY expires_at DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,String>(0)?,"scope":r.get::<_,String>(1)?,"target":r.get::<_,String>(2)?,"multiplier":r.get::<_,f64>(3)?,"expiresAt":r.get::<_,i64>(4)?,"module":r.get::<_,String>(5)?,"reason":r.get::<_,String>(6)?}))) { multipliers.extend(rows.flatten()); }
    }
    let mut audit = Vec::new();
    if let Ok(mut stmt) = guard.prepare("SELECT id,actor_id,action,target,reason,detail,created_at FROM economy_audit WHERE guild_id=?1 ORDER BY id DESC LIMIT 100") {
        if let Ok(rows) = stmt.query_map(params![guild], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"actorId":r.get::<_,String>(1)?,"action":r.get::<_,String>(2)?,"target":r.get::<_,String>(3)?,"reason":r.get::<_,String>(4)?,"detail":r.get::<_,String>(5)?,"createdAt":r.get::<_,i64>(6)?}))) { audit.extend(rows.flatten()); }
    }
    json!({
        "stats": {
            "totalSupply": total_supply,
            "generatedToday": generated_today,
            "removedToday": removed_today,
            "averageBalance": avg,
            "medianBalance": median,
            "activeAccounts": balances.len(),
            "transactionCount": tx_count,
            "marketValue": market_value,
        },
        "accounts": accounts,
        "transactions": transactions,
        "topSources": sources,
        "topSpending": spending,
        "activity": activity,
        "daily": daily,
        "marketplace": listings,
        "products": products,
        "multipliers": multipliers,
        "settings": settings,
        "audit": audit,
    })
}
