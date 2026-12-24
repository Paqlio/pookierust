use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Offset, Utc};
use chrono_tz::{Europe::Warsaw, Tz};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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

pub const ROLL_STATUS_ACTIVE: &str = "ACTIVE";
pub const ROLL_STATUS_PURCHASED: &str = "PURCHASED";
pub const ROLL_STATUS_EXPIRED: &str = "EXPIRED";
pub const ROLL_STATUS_CANCELLED: &str = "CANCELLED";

fn hex_from_u32(value: u32) -> String {
    format!("#{:06X}", value & 0x00FF_FFFF)
}

fn valid_hex(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

fn normalize_hex(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if valid_hex(trimmed) {
        trimmed.to_ascii_uppercase()
    } else {
        fallback.to_ascii_uppercase()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct RarityStyle {
    /// Kolor akcentu (pill rzadkości, gwiazdki, obramowanie portretu).
    pub accent: String,
    /// Kolor obramowania karty; pusty = użyj akcentu.
    pub border: String,
    /// Opcjonalny nadpisany gradient tła karty; pusty = tło ogólne.
    pub background_top: String,
    pub background_bottom: String,
}

impl RarityStyle {
    fn for_rarity(rarity: &str) -> Self {
        let accent = hex_from_u32(rarity_color(rarity));
        Self {
            border: String::new(),
            accent,
            background_top: String::new(),
            background_bottom: String::new(),
        }
    }
}

impl Default for RarityStyle {
    fn default() -> Self {
        Self::for_rarity("common")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct CardStyle {
    pub width: u32,
    pub height: u32,
    pub background_top: String,
    pub background_bottom: String,
    pub surface_color: String,
    pub border_color: String,
    pub text_color: String,
    pub muted_color: String,
    pub accent_color: String,
    pub font_scale: f64,
    pub title_scale: f64,
    pub body_scale: f64,
    /// "portrait_left" albo "portrait_right".
    pub layout: String,
    /// Szerokość portretu jako ułamek szerokości karty (0.22 - 0.45).
    pub portrait_ratio: f64,
    pub corner_radius: u32,
    pub show_rarity: bool,
    pub show_stars: bool,
    pub show_series: bool,
    pub show_native_name: bool,
    pub show_favourites: bool,
    pub show_value: bool,
    pub show_id: bool,
    pub show_status: bool,
    pub show_owner: bool,
    pub show_branding: bool,
    pub rarity_styles: HashMap<String, RarityStyle>,
}

impl Default for CardStyle {
    fn default() -> Self {
        let mut rarity_styles = HashMap::new();
        for rarity in RARITIES {
            rarity_styles.insert(rarity.to_string(), RarityStyle::for_rarity(rarity));
        }
        Self {
            width: 1000,
            height: 600,
            background_top: "#241A2B".into(),
            background_bottom: "#16141D".into(),
            surface_color: "#1E1F22".into(),
            border_color: String::new(),
            text_color: "#FFFFFF".into(),
            muted_color: "#C9CCD3".into(),
            accent_color: String::new(),
            font_scale: 1.0,
            title_scale: 1.0,
            body_scale: 1.0,
            layout: "portrait_left".into(),
            portrait_ratio: 0.336,
            corner_radius: 22,
            show_rarity: true,
            show_stars: true,
            show_series: true,
            show_native_name: true,
            show_favourites: true,
            show_value: true,
            show_id: true,
            show_status: true,
            show_owner: true,
            show_branding: true,
            rarity_styles,
        }
    }
}

impl CardStyle {
    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        if !(640..=2000).contains(&self.width) {
            issues.push("Szerokość karty musi mieścić się w zakresie 640-2000 px".into());
        }
        if !(360..=1400).contains(&self.height) {
            issues.push("Wysokość karty musi mieścić się w zakresie 360-1400 px".into());
        }
        if !matches!(self.layout.as_str(), "portrait_left" | "portrait_right") {
            issues.push("Układ karty musi być portrait_left lub portrait_right".into());
        }
        if !(0.20..=0.48).contains(&self.portrait_ratio) {
            issues.push("Proporcja portretu musi mieścić się w zakresie 0.20-0.48".into());
        }
        if !(0.7..=1.5).contains(&self.font_scale)
            || !(0.7..=1.5).contains(&self.title_scale)
            || !(0.7..=1.5).contains(&self.body_scale)
        {
            issues.push("Skale typografii muszą mieścić się w zakresie 0.70-1.50".into());
        }
        if self.corner_radius > 64 {
            issues.push("Promień zaokrąglenia karty może wynosić maksymalnie 64 px".into());
        }
        for (name, value) in [
            ("backgroundTop", &self.background_top),
            ("backgroundBottom", &self.background_bottom),
            ("surfaceColor", &self.surface_color),
            ("textColor", &self.text_color),
            ("mutedColor", &self.muted_color),
        ] {
            if !valid_hex(value) {
                issues.push(format!("Kolor {name} musi być w formacie HEX #RRGGBB"));
            }
        }
        for (name, value) in [
            ("borderColor", &self.border_color),
            ("accentColor", &self.accent_color),
        ] {
            if !value.trim().is_empty() && !valid_hex(value) {
                issues.push(format!(
                    "Kolor {name} musi być pusty lub w formacie HEX #RRGGBB"
                ));
            }
        }
        for (rarity, style) in &self.rarity_styles {
            if !RARITIES.contains(&rarity.as_str()) {
                issues.push(format!("Nieznana rzadkość w stylach karty: {rarity}"));
                continue;
            }
            if !valid_hex(&style.accent) {
                issues.push(format!("Akcent rzadkości {rarity} musi być w formacie HEX"));
            }
            for (name, value) in [
                ("border", &style.border),
                ("backgroundTop", &style.background_top),
                ("backgroundBottom", &style.background_bottom),
            ] {
                if !value.trim().is_empty() && !valid_hex(value) {
                    issues.push(format!(
                        "Pole {name} rzadkości {rarity} musi być puste lub w formacie HEX"
                    ));
                }
            }
        }
        issues
    }

    pub fn sanitized(&self) -> Self {
        let default = Self::default();
        let mut style = self.clone();
        style.width = style.width.clamp(640, 2000);
        style.height = style.height.clamp(360, 1400);
        style.background_top = normalize_hex(&style.background_top, &default.background_top);
        style.background_bottom =
            normalize_hex(&style.background_bottom, &default.background_bottom);
        style.surface_color = normalize_hex(&style.surface_color, &default.surface_color);
        style.text_color = normalize_hex(&style.text_color, &default.text_color);
        style.muted_color = normalize_hex(&style.muted_color, &default.muted_color);
        style.border_color = if style.border_color.trim().is_empty() {
            String::new()
        } else {
            normalize_hex(&style.border_color, "")
        };
        style.accent_color = if style.accent_color.trim().is_empty() {
            String::new()
        } else {
            normalize_hex(&style.accent_color, "")
        };
        style.font_scale = (style.font_scale.clamp(0.7, 1.5) * 100.0).round() / 100.0;
        style.title_scale = (style.title_scale.clamp(0.7, 1.5) * 100.0).round() / 100.0;
        style.body_scale = (style.body_scale.clamp(0.7, 1.5) * 100.0).round() / 100.0;
        style.portrait_ratio = (style.portrait_ratio.clamp(0.20, 0.48) * 1000.0).round() / 1000.0;
        style.corner_radius = style.corner_radius.min(64);
        if !matches!(style.layout.as_str(), "portrait_left" | "portrait_right") {
            style.layout = default.layout.clone();
        }
        for rarity in RARITIES {
            let fallback = RarityStyle::for_rarity(rarity);
            let entry = style
                .rarity_styles
                .entry(rarity.to_string())
                .or_insert_with(|| fallback.clone());
            entry.accent = normalize_hex(&entry.accent, &fallback.accent);
            entry.border = if entry.border.trim().is_empty() {
                String::new()
            } else {
                normalize_hex(&entry.border, "")
            };
            entry.background_top = if entry.background_top.trim().is_empty() {
                String::new()
            } else {
                normalize_hex(&entry.background_top, "")
            };
            entry.background_bottom = if entry.background_bottom.trim().is_empty() {
                String::new()
            } else {
                normalize_hex(&entry.background_bottom, "")
            };
        }
        style
    }

    pub fn rarity(&self, rarity: &str) -> RarityStyle {
        self.rarity_styles
            .get(rarity)
            .cloned()
            .unwrap_or_else(|| RarityStyle::for_rarity(rarity))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CollectionSettings {
    pub rolls_per_hour: i64,
    pub roll_limit_period_minutes: i64,
    pub roll_reset_timezone: String,
    pub roll_cooldown_seconds: i64,
    pub card_ttl_seconds: i64,
    pub max_active_rolls_enabled: bool,
    pub max_active_rolls: i64,
    pub reroll_behavior: String,
    pub ephemeral_errors: bool,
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
    pub pool_target_size: i64,
    pub pool_min_candidates: i64,
    pub anti_repeat_enabled: bool,
    pub anti_repeat_history_size: i64,
    pub anti_repeat_exclude_history: bool,
    pub anti_repeat_exclude_active_rolls: bool,
    pub anti_repeat_exclude_own_characters: bool,
    pub anti_repeat_exclude_owned_by_others: bool,
    pub anti_repeat_fallback: String,
    pub rarity_fallback: String,
    pub allowed_categories: Vec<String>,
    pub card_style: CardStyle,
}

impl Default for CollectionSettings {
    fn default() -> Self {
        Self {
            rolls_per_hour: 10,
            roll_limit_period_minutes: 60,
            roll_reset_timezone: "Europe/Warsaw".into(),
            roll_cooldown_seconds: 3,
            card_ttl_seconds: 60,
            max_active_rolls_enabled: true,
            max_active_rolls: 10,
            reroll_behavior: "new_card".into(),
            ephemeral_errors: true,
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
            pool_target_size: 1000,
            pool_min_candidates: 50,
            anti_repeat_enabled: true,
            anti_repeat_history_size: 20,
            anti_repeat_exclude_history: true,
            anti_repeat_exclude_active_rolls: true,
            anti_repeat_exclude_own_characters: false,
            anti_repeat_exclude_owned_by_others: false,
            anti_repeat_fallback: "gradual_history".into(),
            rarity_fallback: "weighted_other".into(),
            allowed_categories: Vec::new(),
            card_style: CardStyle::default(),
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
        if self.roll_cooldown_seconds < 0 || self.roll_cooldown_seconds > 3600 {
            issues.push("rollCooldownSeconds musi być w zakresie 0-3600".into());
        }
        if !(1..=10080).contains(&self.roll_limit_period_minutes) {
            issues.push("rollLimitPeriodMinutes musi być w zakresie 1-10080".into());
        }
        if self.card_ttl_seconds < 5 {
            issues.push("cardTtlSeconds musi być >= 5".into());
        }
        if self.max_active_rolls_enabled && !(1..=100).contains(&self.max_active_rolls) {
            issues.push("maxActiveRolls musi być w zakresie 1-100 (lub wyłącz limit)".into());
        }
        if !matches!(self.reroll_behavior.as_str(), "new_card" | "ephemeral_card") {
            issues.push("rerollBehavior musi być new_card lub ephemeral_card".into());
        }
        if !(0..=720).contains(&self.claim_limit_hours) {
            issues.push("claimLimitHours musi być w zakresie 0-720".into());
        }
        if !(1..=168).contains(&self.pool_refresh_hours) {
            issues.push("poolRefreshHours musi być w zakresie 1-168".into());
        }
        if !(100..=2000).contains(&self.pool_target_size) {
            issues.push("poolTargetSize musi być w zakresie 100-2000".into());
        }
        if self.pool_min_candidates < 1 || self.pool_min_candidates > 2000 {
            issues.push("poolMinCandidates musi być w zakresie 1-2000".into());
        } else if self.pool_min_candidates > self.pool_target_size {
            issues.push("poolMinCandidates nie może przekraczać poolTargetSize".into());
        }
        if !(0..=100).contains(&self.anti_repeat_history_size) {
            issues.push("antiRepeatHistorySize musi być w zakresie 0-100".into());
        }
        if !matches!(
            self.anti_repeat_fallback.as_str(),
            "strict" | "gradual_history" | "relax_optional"
        ) {
            issues.push(
                "antiRepeatFallback musi być strict, gradual_history lub relax_optional".into(),
            );
        }
        if !matches!(
            self.rarity_fallback.as_str(),
            "error" | "weighted_other" | "any"
        ) {
            issues.push("rarityFallback musi być error, weighted_other lub any".into());
        }
        for (name, value) in [
            ("chanceCommon", self.chance_common),
            ("chanceUncommon", self.chance_uncommon),
            ("chanceRare", self.chance_rare),
            ("chanceEpic", self.chance_epic),
            ("chanceLegendary", self.chance_legendary),
        ] {
            if !value.is_finite() || !(0.0..=1000.0).contains(&value) {
                issues.push(format!("{name} musi być liczbą w zakresie 0-1000"));
            }
        }
        if self
            .weights()
            .iter()
            .map(|(_, weight)| *weight)
            .sum::<f64>()
            <= 0.0
        {
            issues.push("Suma wag rzadkości musi być większa od 0".into());
        }
        for category in &self.allowed_categories {
            let normalized = category.trim().to_ascii_lowercase();
            if !normalized.is_empty()
                && !matches!(
                    normalized.as_str(),
                    "all" | "waifu" | "husbando" | "anime" | "manga"
                )
            {
                issues.push(format!(
                    "allowedCategories zawiera nieznaną kategorię: {category}"
                ));
            }
        }
        issues.extend(self.card_style.validate());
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
    pub price: i64,
    pub price_version: i64,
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
CREATE TABLE IF NOT EXISTS roll_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    character_id INTEGER NOT NULL,
    roll_id TEXT NOT NULL,
    rarity TEXT NOT NULL,
    filter_type TEXT NOT NULL DEFAULT 'all',
    fallback TEXT NOT NULL DEFAULT '',
    rarity_fallback TEXT NOT NULL DEFAULT '',
    history_window INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_roll_history_user ON roll_history(guild_id, user_id, id DESC);
CREATE INDEX IF NOT EXISTS idx_roll_history_guild ON roll_history(guild_id, character_id);
CREATE TABLE IF NOT EXISTS pool_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

fn db() -> Option<&'static CollectionDb> {
    DB.get()
}

pub fn shared_connection() -> Option<&'static Mutex<Connection>> {
    db().map(|db| &db.connection)
}

pub fn data_dir_path() -> Option<PathBuf> {
    db().map(|db| db.data_dir.clone())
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
    for sql in [
        "ALTER TABLE active_rolls ADD COLUMN price INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE active_rolls ADD COLUMN price_version INTEGER NOT NULL DEFAULT 1",
        "CREATE INDEX IF NOT EXISTS idx_active_rolls_char ON active_rolls(guild_id, character_id, status)",
        "CREATE INDEX IF NOT EXISTS idx_active_rolls_expiry ON active_rolls(status, expires_at)",
    ] {
        let _ = connection.execute(sql, []);
    }
    // Migracja historycznych statusów losowań na kanoniczne wartości.
    let _ = connection.execute(
        "UPDATE active_rolls SET status = CASE status
            WHEN 'open' THEN 'ACTIVE'
            WHEN 'claimed' THEN 'PURCHASED'
            WHEN 'expired' THEN 'EXPIRED'
            WHEN 'cancelled' THEN 'CANCELLED'
            WHEN 'ACTIVE' THEN 'ACTIVE'
            WHEN 'PURCHASED' THEN 'PURCHASED'
            WHEN 'EXPIRED' THEN 'EXPIRED'
            WHEN 'CANCELLED' THEN 'CANCELLED'
            ELSE UPPER(status) END",
        [],
    );
    // Po restarcie karty, którym minął expires_at, od razu przechodzą w EXPIRED.
    let _ = connection.execute(
        "UPDATE active_rolls SET status='EXPIRED' WHERE status='ACTIVE' AND expires_at<=?1",
        params![now_epoch()],
    );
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

/// Scala częściowy payload z dashboardu z istniejącymi ustawieniami, waliduje
/// i nakłada bezpieczne zakresy. Nowe pola nie są resetowane przez starsze payloady.
pub fn merge_settings(
    existing: &CollectionSettings,
    incoming: &Value,
) -> Result<CollectionSettings, String> {
    let Some(object) = incoming.as_object() else {
        return Err("Oczekiwano obiektu ustawien Anime Collection.".into());
    };
    let mut merged = serde_json::to_value(existing).map_err(|err| err.to_string())?;
    if let Some(map) = merged.as_object_mut() {
        for (key, value) in object {
            map.insert(key.clone(), value.clone());
        }
        let has_style = map.contains_key("cardStyle") || map.contains_key("card_style");
        if !has_style && let Ok(style) = serde_json::to_value(existing.card_style.sanitized()) {
            map.insert("cardStyle".to_string(), style);
        }
    }
    let mut settings: CollectionSettings = serde_json::from_value(merged)
        .map_err(|err| format!("Nieprawidłowa konfiguracja: {err}"))?;
    let issues = settings.validate();
    if !issues.is_empty() {
        return Err(issues.join(" "));
    }
    settings.rolls_per_hour = settings.rolls_per_hour.clamp(1, 1000);
    settings.roll_limit_period_minutes = settings.roll_limit_period_minutes.clamp(1, 10080);
    settings.roll_cooldown_seconds = settings.roll_cooldown_seconds.clamp(0, 3600);
    settings.card_ttl_seconds = settings.card_ttl_seconds.clamp(5, 86400);
    settings.max_active_rolls = settings.max_active_rolls.clamp(1, 100);
    settings.claim_limit_hours = settings.claim_limit_hours.clamp(0, 720);
    settings.claim_priority_seconds = settings.claim_priority_seconds.clamp(0, 300);
    settings.wishlist_limit = settings.wishlist_limit.clamp(0, 100);
    settings.pool_target_size = settings.pool_target_size.clamp(100, 2000);
    settings.pool_min_candidates = settings
        .pool_min_candidates
        .clamp(1, settings.pool_target_size);
    settings.pool_refresh_hours = settings.pool_refresh_hours.clamp(1, 168);
    settings.anti_repeat_history_size = settings.anti_repeat_history_size.clamp(0, 100);
    settings.card_style = settings.card_style.sanitized();
    Ok(settings)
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

// ------------------------------------------------------------------ randomization core
//
// Wspólny algorytm dla produkcji, symulatora i testów. Produkcja używa
// wątkowego `rand::rng()` (ChaCha12 z OS entropy), testy mogą podać `StdRng`
// z deterministycznym seedem. Twarde filtry (blocked, typ, kategorie,
// excludedCharacters, excludedSeries) nigdy nie są zdejmowane przez fallback.

pub const RARITY_LIST: [&str; 5] = RARITIES;

#[derive(Clone, Default, Debug)]
pub struct ExclusionSets {
    /// Historia użytkownika od najnowszej postaci.
    pub history: Vec<i64>,
    pub active: HashSet<i64>,
    pub own: HashSet<i64>,
    pub others: HashSet<i64>,
}

#[derive(Clone, Debug)]
pub struct SelectionPool {
    pub by_rarity: HashMap<&'static str, Vec<CharacterRow>>,
    pub all: Vec<CharacterRow>,
}

impl SelectionPool {
    pub fn available_counts(&self) -> HashMap<&'static str, usize> {
        RARITIES
            .iter()
            .map(|rarity| {
                (
                    *rarity,
                    self.by_rarity.get(rarity).map(Vec::len).unwrap_or(0),
                )
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionMetrics {
    pub initial_pool: usize,
    pub filtered_pool: usize,
    pub excluded_history: usize,
    pub excluded_active: usize,
    pub excluded_own: usize,
    pub excluded_others: usize,
    pub history_window: i64,
    pub fallback: Option<String>,
    pub rarity_fallback: Option<String>,
    pub original_rarity: Option<String>,
    pub db_read_us: u64,
    pub selection_us: u64,
    pub rarity_pool_sizes: HashMap<String, usize>,
    pub rarity_eligible_sizes: HashMap<String, usize>,
}

#[derive(Clone, Debug)]
pub struct RollSelection {
    pub character: CharacterRow,
    pub rarity: &'static str,
    pub metrics: SelectionMetrics,
}

fn canonical_rarity(rarity: &str) -> &'static str {
    RARITIES
        .iter()
        .find(|value| **value == rarity)
        .copied()
        .unwrap_or("common")
}

pub fn character_matches_category(ch: &CharacterRow, category: &str) -> bool {
    match category.trim().to_ascii_lowercase().as_str() {
        "waifu" => ch.gender.eq_ignore_ascii_case("female"),
        "husbando" => ch.gender.eq_ignore_ascii_case("male"),
        "anime" => ch.has_anime,
        "manga" => ch.has_manga,
        "all" | "" => true,
        _ => false,
    }
}

pub fn character_passes_hard_filters(
    ch: &CharacterRow,
    filter_type: &str,
    settings: &CollectionSettings,
) -> bool {
    if ch.blocked {
        return false;
    }
    let matches_filter = match filter_type {
        "waifu" => ch.gender.eq_ignore_ascii_case("female"),
        "husbando" => ch.gender.eq_ignore_ascii_case("male"),
        "anime" => ch.has_anime,
        "manga" => ch.has_manga,
        _ => true,
    };
    if !matches_filter {
        return false;
    }
    let categories: Vec<String> = settings
        .allowed_categories
        .iter()
        .map(|category| category.trim().to_ascii_lowercase())
        .filter(|category| !category.is_empty() && category != "all")
        .collect();
    if !categories.is_empty()
        && !categories
            .iter()
            .any(|category| character_matches_category(ch, category))
    {
        return false;
    }
    if settings.excluded_characters.contains(&ch.character_id) {
        return false;
    }
    let series_excluded = settings.excluded_series.iter().any(|series| {
        let series = series.trim();
        if series.is_empty() {
            return false;
        }
        ch.series.eq_ignore_ascii_case(series)
            || ch
                .series_json
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(series))
    });
    !series_excluded
}

pub fn build_selection_pool(
    rows: impl IntoIterator<Item = CharacterRow>,
    filter_type: &str,
    settings: &CollectionSettings,
) -> SelectionPool {
    let mut by_rarity: HashMap<&'static str, Vec<CharacterRow>> = HashMap::new();
    let mut all = Vec::new();
    for row in rows {
        if !character_passes_hard_filters(&row, filter_type, settings) {
            continue;
        }
        let rarity = canonical_rarity(&row.rarity);
        by_rarity.entry(rarity).or_default().push(row.clone());
        all.push(row);
    }
    SelectionPool { by_rarity, all }
}

pub fn load_all_characters_with_conn(conn: &Connection) -> Vec<CharacterRow> {
    let mut rows = Vec::new();
    if let Ok(mut stmt) = conn.prepare(&format!("SELECT {CHAR_COLS} FROM characters"))
        && let Ok(items) = stmt.query_map([], row_to_character)
    {
        rows.extend(items.flatten());
    }
    rows
}

fn load_exclusions_with_conn(
    conn: &Connection,
    guild_id: &str,
    user_id: &str,
    settings: &CollectionSettings,
    now: i64,
) -> ExclusionSets {
    let mut sets = ExclusionSets::default();
    if settings.anti_repeat_enabled && settings.anti_repeat_exclude_history {
        let limit = settings.anti_repeat_history_size.clamp(0, 100);
        if limit > 0
            && let Ok(mut stmt) = conn.prepare(
                "SELECT character_id FROM roll_history WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT ?3",
            )
            && let Ok(rows) = stmt.query_map(params![guild_id, user_id, limit], |row| {
                row.get::<_, i64>(0)
            })
        {
            sets.history.extend(rows.flatten());
        }
    }
    if settings.anti_repeat_exclude_active_rolls
        && let Ok(mut stmt) = conn.prepare(
            "SELECT character_id FROM active_rolls WHERE guild_id=?1 AND user_id=?2 AND status=?3 AND expires_at>?4",
        )
        && let Ok(rows) = stmt.query_map(
            params![guild_id, user_id, ROLL_STATUS_ACTIVE, now],
            |row| row.get::<_, i64>(0),
        )
    {
        sets.active.extend(rows.flatten());
    }
    if settings.anti_repeat_exclude_own_characters
        && let Ok(mut stmt) =
            conn.prepare("SELECT character_id FROM ownership WHERE guild_id=?1 AND user_id=?2")
        && let Ok(rows) = stmt.query_map(params![guild_id, user_id], |row| row.get::<_, i64>(0))
    {
        sets.own.extend(rows.flatten());
    }
    if settings.anti_repeat_exclude_owned_by_others
        && let Ok(mut stmt) =
            conn.prepare("SELECT character_id FROM ownership WHERE guild_id=?1 AND user_id<>?2")
        && let Ok(rows) = stmt.query_map(params![guild_id, user_id], |row| row.get::<_, i64>(0))
    {
        sets.others.extend(rows.flatten());
    }
    sets
}

#[derive(Clone)]
struct Stage {
    history_window: usize,
    active: bool,
    own: bool,
    others: bool,
    label: Option<String>,
}

fn stage_variants(settings: &CollectionSettings) -> Vec<Stage> {
    let base_history = if settings.anti_repeat_enabled && settings.anti_repeat_exclude_history {
        settings.anti_repeat_history_size.clamp(0, 100) as usize
    } else {
        0
    };
    let base = Stage {
        history_window: base_history,
        active: settings.anti_repeat_exclude_active_rolls,
        own: settings.anti_repeat_exclude_own_characters,
        others: settings.anti_repeat_exclude_owned_by_others,
        label: None,
    };
    let mut stages = vec![base.clone()];
    if settings.anti_repeat_fallback == "strict" {
        return stages;
    }
    let push = |stage: Stage, stages: &mut Vec<Stage>| {
        if let Some(last) = stages.last()
            && last.history_window == stage.history_window
            && last.active == stage.active
            && last.own == stage.own
            && last.others == stage.others
        {
            return;
        }
        stages.push(stage);
    };
    if settings.anti_repeat_fallback == "relax_optional" {
        if base.active || base.own || base.others || base.history_window > 0 {
            push(
                Stage {
                    history_window: 0,
                    active: false,
                    own: false,
                    others: false,
                    label: Some("relax_optional".into()),
                },
                &mut stages,
            );
        }
        return stages;
    }
    // gradual_history
    let mut window = base.history_window;
    while window > 0 {
        window /= 2;
        push(
            Stage {
                history_window: window,
                active: base.active,
                own: base.own,
                others: base.others,
                label: Some(format!("history:{window}")),
            },
            &mut stages,
        );
    }
    if base.others {
        push(
            Stage {
                history_window: 0,
                active: base.active,
                own: base.own,
                others: false,
                label: Some("relax_others_owned".into()),
            },
            &mut stages,
        );
    }
    if base.own {
        push(
            Stage {
                history_window: 0,
                active: base.active,
                own: false,
                others: false,
                label: Some("relax_own_characters".into()),
            },
            &mut stages,
        );
    }
    if base.active {
        push(
            Stage {
                history_window: 0,
                active: false,
                own: false,
                others: false,
                label: Some("relax_active_rolls".into()),
            },
            &mut stages,
        );
    }
    stages
}

fn excluded_by_stage(character_id: i64, exclusions: &ExclusionSets, stage: &Stage) -> bool {
    if stage.history_window > 0
        && exclusions
            .history
            .iter()
            .take(stage.history_window)
            .any(|id| *id == character_id)
    {
        return true;
    }
    if stage.active && exclusions.active.contains(&character_id) {
        return true;
    }
    if stage.own && exclusions.own.contains(&character_id) {
        return true;
    }
    if stage.others && exclusions.others.contains(&character_id) {
        return true;
    }
    false
}

fn exclusion_counts(
    candidates: &[CharacterRow],
    exclusions: &ExclusionSets,
    base: &Stage,
) -> (usize, usize, usize, usize) {
    let mut history = 0usize;
    let mut active = 0usize;
    let mut own = 0usize;
    let mut others = 0usize;
    for ch in candidates {
        let id = ch.character_id;
        if base.history_window > 0
            && exclusions
                .history
                .iter()
                .take(base.history_window)
                .any(|value| *value == id)
        {
            history += 1;
        }
        if base.active && exclusions.active.contains(&id) {
            active += 1;
        }
        if base.own && exclusions.own.contains(&id) {
            own += 1;
        }
        if base.others && exclusions.others.contains(&id) {
            others += 1;
        }
    }
    (history, active, own, others)
}

fn choose_from_rarity<R: rand::RngExt + ?Sized>(
    rarity: &'static str,
    candidates: &[CharacterRow],
    exclusions: &ExclusionSets,
    stages: &[Stage],
    rng: &mut R,
) -> Option<(CharacterRow, usize, usize, Option<String>, SelectionMetrics)> {
    if candidates.is_empty() {
        return None;
    }
    let base = &stages[0];
    let (excluded_history, excluded_active, excluded_own, excluded_others) =
        exclusion_counts(candidates, exclusions, base);
    for stage in stages {
        let mut eligible: Vec<&CharacterRow> = Vec::new();
        for ch in candidates {
            if !excluded_by_stage(ch.character_id, exclusions, stage) {
                eligible.push(ch);
            }
        }
        if eligible.is_empty() {
            continue;
        }
        let index = rng.random_range(0..eligible.len());
        let chosen = eligible[index].clone();
        let metrics = SelectionMetrics {
            initial_pool: candidates.len(),
            filtered_pool: eligible.len(),
            excluded_history,
            excluded_active,
            excluded_own,
            excluded_others,
            history_window: stage.history_window as i64,
            fallback: stage.label.clone(),
            rarity_fallback: None,
            original_rarity: Some(rarity.to_string()),
            ..Default::default()
        };
        return Some((
            chosen,
            candidates.len(),
            eligible.len(),
            stage.label.clone(),
            metrics,
        ));
    }
    None
}

/// Wybór rzadkości z wag (z pity), z opcjonalnym wykluczeniem rzadkości.
/// Wagi `chance_*` są wagami względnymi liczącymi się tylko dla rzadkości,
/// które mają co najmniej jednego kandydata.
pub fn pick_rarity_with<R: rand::RngExt + ?Sized>(
    rng: &mut R,
    settings: &CollectionSettings,
    epic_counter: i64,
    legendary_counter: i64,
    available: &HashMap<&'static str, usize>,
    excluded: &HashSet<&'static str>,
) -> Option<&'static str> {
    let is_available = |rarity: &'static str| -> bool {
        available.get(rarity).copied().unwrap_or(0) > 0 && !excluded.contains(rarity)
    };
    if settings.pity_legendary > 0
        && legendary_counter >= settings.pity_legendary - 1
        && is_available("legendary")
    {
        return Some("legendary");
    }
    if settings.pity_epic > 0 && epic_counter >= settings.pity_epic - 1 {
        for rarity in ["legendary", "epic"] {
            if is_available(rarity) {
                return Some(rarity);
            }
        }
    }
    let weights = settings.weights();
    let total: f64 = weights
        .iter()
        .filter(|(rarity, _)| is_available(rarity))
        .map(|(_, weight)| *weight)
        .sum();
    if total <= 0.0 {
        // Wszystkie wagi zero -> równomierny wybór wśród dostępnych rzadkości.
        let pool: Vec<&'static str> = RARITIES
            .iter()
            .copied()
            .filter(|rarity| is_available(rarity))
            .collect();
        if pool.is_empty() {
            return None;
        }
        let index = rng.random_range(0..pool.len());
        return Some(pool[index]);
    }
    let mut roll = rng.random_range(0.0..total);
    for (rarity, weight) in weights {
        if !is_available(rarity) || weight <= 0.0 {
            continue;
        }
        if roll < weight {
            return Some(rarity);
        }
        roll -= weight;
    }
    RARITIES.iter().copied().find(|rarity| is_available(rarity))
}

/// Główny algorytm wyboru postaci z gotowej puli i zbiorów wykluczeń.
pub fn select_from_pool<R: rand::RngExt + ?Sized>(
    pool: &SelectionPool,
    exclusions: &ExclusionSets,
    settings: &CollectionSettings,
    epic_counter: i64,
    legendary_counter: i64,
    rng: &mut R,
) -> Option<RollSelection> {
    let available = pool.available_counts();
    let stages = stage_variants(settings);
    let none_excluded: HashSet<&'static str> = HashSet::new();
    let primary = pick_rarity_with(
        rng,
        settings,
        epic_counter,
        legendary_counter,
        &available,
        &none_excluded,
    );
    let primary = match primary {
        Some(rarity) => rarity,
        None => {
            // Pusta pula twarda (albo wszystkie rzadkości puste).
            return None;
        }
    };
    let rarity_pool_sizes: HashMap<String, usize> = available
        .iter()
        .map(|(rarity, count)| ((*rarity).to_string(), *count))
        .collect();
    let try_rarity =
        |rarity: &'static str,
         rng: &mut R|
         -> Option<(CharacterRow, usize, usize, Option<String>, SelectionMetrics)> {
            let candidates = pool.by_rarity.get(rarity).map(Vec::as_slice).unwrap_or(&[]);
            choose_from_rarity(rarity, candidates, exclusions, &stages, rng)
        };
    if let Some((character, _initial, _filtered, _fallback, mut metrics)) = try_rarity(primary, rng)
    {
        metrics.rarity_pool_sizes = rarity_pool_sizes;
        metrics.rarity_eligible_sizes = available
            .iter()
            .map(|(rarity, count)| ((*rarity).to_string(), *count))
            .collect();
        return Some(RollSelection {
            character,
            rarity: primary,
            metrics,
        });
    }
    if settings.rarity_fallback == "error" {
        return None;
    }
    // Fallback rzadkości: nigdy nie wracamy do tej samej rzadkości, więc pętla
    // ma co najwyżej 4 iteracje (tyle ile pozostałych rzadkości).
    let mut remaining = available.clone();
    remaining.insert(primary, 0);
    let mut failed: HashSet<&'static str> = HashSet::new();
    failed.insert(primary);
    for _ in 0..RARITIES.len().saturating_sub(1) {
        let next = if settings.rarity_fallback == "any" {
            // Deterministyczna kolejność: największa pula, potem kolejność RARITIES.
            RARITIES
                .iter()
                .copied()
                .filter(|rarity| {
                    !failed.contains(rarity) && remaining.get(rarity).copied().unwrap_or(0) > 0
                })
                .max_by_key(|rarity| {
                    (
                        remaining.get(rarity).copied().unwrap_or(0),
                        std::cmp::Reverse(RARITIES.iter().position(|r| r == rarity).unwrap_or(0)),
                    )
                })
        } else {
            pick_rarity_with(rng, settings, -1, -1, &remaining, &failed)
        };
        let Some(rarity) = next else {
            break;
        };
        if let Some((character, _initial, _filtered, _fallback, mut metrics)) =
            try_rarity(rarity, rng)
        {
            metrics.rarity_fallback = Some(format!("{primary}->{rarity}"));
            metrics.original_rarity = Some(primary.to_string());
            metrics.rarity_pool_sizes = rarity_pool_sizes.clone();
            metrics.rarity_eligible_sizes = available
                .iter()
                .map(|(rarity, count)| ((*rarity).to_string(), *count))
                .collect();
            return Some(RollSelection {
                character,
                rarity,
                metrics,
            });
        }
        failed.insert(rarity);
        remaining.insert(rarity, 0);
    }
    None
}

/// Produkcyjny wybór postaci: ładuje pulę i wykluczenia z SQLite, potem
/// uruchamia wspólny algorytm z `select_from_pool`.
#[allow(clippy::too_many_arguments)]
pub fn select_roll_character<R: rand::RngExt + ?Sized>(
    guild_id: &str,
    user_id: &str,
    filter_type: &str,
    settings: &CollectionSettings,
    epic_counter: i64,
    legendary_counter: i64,
    now: i64,
    rng: &mut R,
) -> Option<RollSelection> {
    let db = db()?;
    let (pool, exclusions, db_read_us) = {
        let started = Instant::now();
        let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
        let rows = load_all_characters_with_conn(&conn);
        let pool = build_selection_pool(rows, filter_type, settings);
        let exclusions = load_exclusions_with_conn(&conn, guild_id, user_id, settings, now);
        (pool, exclusions, started.elapsed().as_micros() as u64)
    };
    let started = Instant::now();
    let mut selection = select_from_pool(
        &pool,
        &exclusions,
        settings,
        epic_counter,
        legendary_counter,
        rng,
    )?;
    selection.metrics.db_read_us = db_read_us;
    selection.metrics.selection_us = started.elapsed().as_micros() as u64;
    Some(selection)
}

pub fn pick_rarity(
    settings: &CollectionSettings,
    epic_counter: i64,
    legendary_counter: i64,
    available: &HashMap<&'static str, usize>,
) -> Option<&'static str> {
    let mut rng = rand::rng();
    pick_rarity_with(
        &mut rng,
        settings,
        epic_counter,
        legendary_counter,
        available,
        &HashSet::new(),
    )
}

fn parse_tz(name: &str) -> Tz {
    name.trim().parse::<Tz>().unwrap_or(Warsaw)
}

/// Wylicza okno limitu losowań w UTC. Strefa czasowa służy wyłącznie do
/// wyrównania granic okresu (np. pełna godzina / północ w Europe/Warsaw),
/// a wszystkie przechowywane i porównywane timestampy pozostają w UTC.
pub fn roll_window(now: i64, period_minutes: i64, timezone: &str) -> (String, i64) {
    let period = (period_minutes.max(1) * 60).max(60);
    let tz = parse_tz(timezone);
    let dt = chrono::DateTime::from_timestamp(now, 0).unwrap_or_else(Utc::now);
    let offset = dt.with_timezone(&tz).offset().fix().local_minus_utc() as i64;
    let local = now.saturating_add(offset);
    let start_local = local.div_euclid(period) * period;
    let start_utc = start_local.saturating_sub(offset);
    let reset_at = start_utc.saturating_add(period);
    (format!("roll:{start_utc}:{period}"), reset_at)
}

pub fn warsaw_day(now: i64) -> String {
    let dt = chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&Warsaw);
    format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day())
}

/// Jedyne źródło prawdy dla cooldownu losowania. Zwraca znacznik UTC, od
/// którego operacja jest dozwolona (0 = brak aktywnego cooldownu).
pub fn next_available_at(last_roll_at: i64, cooldown_until: i64, cooldown_seconds: i64) -> i64 {
    if cooldown_seconds <= 0 {
        return 0;
    }
    let from_last = if last_roll_at > 0 {
        last_roll_at.saturating_add(cooldown_seconds)
    } else {
        0
    };
    from_last.max(cooldown_until)
}

/// Cooldown blokuje wyłącznie wtedy, gdy `now < next_available_at`.
pub fn cooldown_remaining_seconds(now: i64, next_available_at: i64) -> i64 {
    if now < next_available_at {
        next_available_at - now
    } else {
        0
    }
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
    let (window_key, reset_at) = roll_window(
        now,
        settings.roll_limit_period_minutes,
        &settings.roll_reset_timezone,
    );
    let (used, bonus, last_roll, cooldown_until) = conn
        .query_row(
            "SELECT hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until FROM user_roll_limits WHERE guild_id=?1 AND user_id=?2",
            params![guild_id, user_id],
            |row| {
                let key: String = row.get(0)?;
                let used: i64 = if key == window_key { row.get(1)? } else { 0 };
                Ok((
                    used,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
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
    let claim_next_raw = if claim_last > 0 && settings.claim_limit_hours > 0 {
        claim_last.saturating_add(settings.claim_limit_hours * 3600)
    } else {
        0
    };
    let claim_next_at = if claim_next_raw > now {
        claim_next_raw
    } else {
        0
    };
    let next = next_available_at(last_roll, cooldown_until, settings.roll_cooldown_seconds);
    // Wygasły cooldown nie jest już zwracany jako aktywny - dzięki temu żaden
    // komunikat ani dashboard nie pokaże daty z przeszłości jako blokady.
    let cooldown_until = if now < next { next } else { 0 };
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

pub fn active_roll_count(guild_id: &str, user_id: &str, now: i64) -> i64 {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND user_id=?2 AND status=?3 AND expires_at>?4",
        params![guild_id, user_id, ROLL_STATUS_ACTIVE, now],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

pub fn active_roll_count_guild(guild_id: &str, now: i64) -> i64 {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status=?2 AND expires_at>?3",
        params![guild_id, ROLL_STATUS_ACTIVE, now],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// Oznacza karty, którym minął expires_at, jako EXPIRED. Zwraca liczbę zmian.
pub fn expire_stale_rolls(guild_id: Option<&str>, now: i64) -> usize {
    let Some(db) = db() else { return 0 };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    match guild_id {
        Some(guild) => conn
            .execute(
                "UPDATE active_rolls SET status=?1 WHERE guild_id=?2 AND status=?3 AND expires_at<=?4",
                params![ROLL_STATUS_EXPIRED, guild, ROLL_STATUS_ACTIVE, now],
            )
            .unwrap_or(0),
        None => conn
            .execute(
                "UPDATE active_rolls SET status=?1 WHERE status=?2 AND expires_at<=?3",
                params![ROLL_STATUS_EXPIRED, ROLL_STATUS_ACTIVE, now],
            )
            .unwrap_or(0),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RollError {
    Blocked,
    Cooldown {
        next_at: i64,
        remaining_seconds: i64,
    },
    LimitReached {
        used: i64,
        max: i64,
        reset_at: i64,
    },
    ActiveLimit {
        current: i64,
        max: i64,
    },
    Database(String),
}

impl std::fmt::Display for RollError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blocked => write!(f, "Użytkownik jest zablokowany w systemie kolekcjonerskim."),
            Self::Cooldown {
                next_at,
                remaining_seconds,
            } => write!(
                f,
                "Poczekaj chwilę — następne losowanie za {remaining_seconds} s (<t:{next_at}:R>)."
            ),
            Self::LimitReached {
                used,
                max,
                reset_at,
            } => write!(
                f,
                "Wykorzystano limit losowań ({used}/{max}). Odnowienie <t:{reset_at}:R>."
            ),
            Self::ActiveLimit { current, max } => write!(
                f,
                "Osiągnięto limit aktywnych kart ({current}/{max}). Poczekaj, aż karta wygaśnie, albo kup jedną z postaci."
            ),
            Self::Database(err) => write!(f, "Błąd bazy kolekcji: {err}"),
        }
    }
}

impl std::error::Error for RollError {}

/// Lekka weryfikacja przed deferowaniem interakcji /losuj. Autorytatywna
/// weryfikacja odbywa się ponownie w transakcji `create_roll`.
pub fn check_roll_eligibility(
    guild_id: &str,
    user_id: &str,
    settings: &CollectionSettings,
    now: i64,
) -> Result<LimitsInfo, RollError> {
    let limits = limits_info(guild_id, user_id, settings, now);
    if limits.used >= limits.max {
        return Err(RollError::LimitReached {
            used: limits.used,
            max: limits.max,
            reset_at: limits.reset_at,
        });
    }
    let remaining = cooldown_remaining_seconds(now, limits.cooldown_until);
    if remaining > 0 {
        return Err(RollError::Cooldown {
            next_at: limits.cooldown_until,
            remaining_seconds: remaining,
        });
    }
    if settings.max_active_rolls_enabled && settings.max_active_rolls > 0 {
        let active = active_roll_count(guild_id, user_id, now);
        if active >= settings.max_active_rolls {
            return Err(RollError::ActiveLimit {
                current: active,
                max: settings.max_active_rolls,
            });
        }
    }
    Ok(limits)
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
    pub price: i64,
    pub price_version: i64,
    pub fallback: &'a str,
    pub rarity_fallback: &'a str,
    pub history_window: i64,
}

pub fn create_roll(req: CreateRollRequest<'_>, now: i64) -> Result<LimitsInfo, RollError> {
    let Some(db) = db() else {
        return Err(RollError::Database(
            "Baza kolekcji nie jest zainicjalizowana.".into(),
        ));
    };
    let mut conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| RollError::Database(err.to_string()))?;
    let blocked: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM blocked_users WHERE guild_id=?1 AND user_id=?2",
            params![req.guild_id, req.user_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if blocked > 0 {
        return Err(RollError::Blocked);
    }
    // Nowe losowanie NIE unieważnia poprzednich kart. Wygasłe karty są
    // oznaczane, ale karty ACTIVE z expires_at > now pozostają aktywne.
    tx.execute(
        "UPDATE active_rolls SET status=?1 WHERE guild_id=?2 AND user_id=?3 AND status=?4 AND expires_at<=?5",
        params![
            ROLL_STATUS_EXPIRED,
            req.guild_id,
            req.user_id,
            ROLL_STATUS_ACTIVE,
            now
        ],
    )
    .ok();
    if req.settings.max_active_rolls_enabled && req.settings.max_active_rolls > 0 {
        let active: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND user_id=?2 AND status=?3 AND expires_at>?4",
                params![req.guild_id, req.user_id, ROLL_STATUS_ACTIVE, now],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if active >= req.settings.max_active_rolls {
            return Err(RollError::ActiveLimit {
                current: active,
                max: req.settings.max_active_rolls,
            });
        }
    }
    let (window_key, reset_at) = roll_window(
        now,
        req.settings.roll_limit_period_minutes,
        &req.settings.roll_reset_timezone,
    );
    tx.execute(
        "INSERT OR IGNORE INTO user_roll_limits(guild_id, user_id, hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until) VALUES (?1,?2,?3,0,0,0,0)",
        params![req.guild_id, req.user_id, window_key],
    )
    .map_err(|err| RollError::Database(err.to_string()))?;
    let (stored_key, used, bonus, last_roll, cooldown): (String, i64, i64, i64, i64) = tx
        .query_row(
            "SELECT hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until FROM user_roll_limits WHERE guild_id=?1 AND user_id=?2",
            params![req.guild_id, req.user_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .map_err(|err| RollError::Database(err.to_string()))?;
    let used = if stored_key == window_key { used } else { 0 };
    let max = req.settings.rolls_per_hour + bonus;
    if used >= max {
        return Err(RollError::LimitReached {
            used,
            max,
            reset_at,
        });
    }
    let next_allowed = next_available_at(last_roll, cooldown, req.settings.roll_cooldown_seconds);
    if now < next_allowed {
        return Err(RollError::Cooldown {
            next_at: next_allowed,
            remaining_seconds: next_allowed - now,
        });
    }
    let using_bonus = used >= req.settings.rolls_per_hour && bonus > 0;
    let remaining_bonus = if using_bonus { bonus - 1 } else { bonus };
    let cooldown_until = if req.settings.roll_cooldown_seconds > 0 {
        now.saturating_add(req.settings.roll_cooldown_seconds)
    } else {
        0
    };
    tx.execute(
        "UPDATE user_roll_limits SET hour_key=?3, rolls_used=?4, last_roll_at=?5, cooldown_until=?6, bonus_rolls=?7 WHERE guild_id=?1 AND user_id=?2",
        params![
            req.guild_id,
            req.user_id,
            window_key,
            used + 1,
            now,
            cooldown_until,
            remaining_bonus
        ],
    )
    .map_err(|err| RollError::Database(err.to_string()))?;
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
    .map_err(|err| RollError::Database(err.to_string()))?;
    let expires_at = now.saturating_add(req.settings.card_ttl_seconds);
    let priority_until = if req.settings.claim_mode == "priority" {
        now.saturating_add(req.settings.claim_priority_seconds)
    } else {
        0
    };
    tx.execute(
        "INSERT INTO active_rolls(roll_id, guild_id, channel_id, user_id, character_id, rarity, filter_type, created_at, expires_at, priority_until, status, price, price_version)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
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
            priority_until,
            ROLL_STATUS_ACTIVE,
            req.price,
            req.price_version
        ],
    )
    .map_err(|err| RollError::Database(err.to_string()))?;
    tx.execute(
        "INSERT INTO roll_history(guild_id, user_id, character_id, roll_id, rarity, filter_type, fallback, rarity_fallback, history_window, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            req.guild_id,
            req.user_id,
            req.character_id,
            req.roll_id,
            req.rarity,
            req.filter_type,
            req.fallback,
            req.rarity_fallback,
            req.history_window,
            now
        ],
    )
    .map_err(|err| RollError::Database(err.to_string()))?;
    tx.execute(
        "DELETE FROM roll_history WHERE guild_id=?1 AND user_id=?2 AND id NOT IN (
            SELECT id FROM roll_history WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT 200
        )",
        params![req.guild_id, req.user_id],
    )
    .ok();
    tx.commit()
        .map_err(|err| RollError::Database(err.to_string()))?;
    Ok(LimitsInfo {
        used: used + 1,
        max,
        remaining: (max - used - 1).max(0),
        reset_at,
        cooldown_until,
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
        price: row.get(14).unwrap_or(0),
        price_version: row.get(15).unwrap_or(1),
    })
}

pub(crate) fn get_active_roll_in_tx(
    tx: &rusqlite::Transaction<'_>,
    roll_id: &str,
) -> Option<ActiveRoll> {
    tx.query_row(
        "SELECT roll_id,guild_id,channel_id,user_id,character_id,rarity,filter_type,created_at,expires_at,priority_until,status,claimed_by,claimed_at,message_id,price,price_version FROM active_rolls WHERE roll_id=?1",
        params![roll_id],
        row_to_active_roll,
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) fn get_character_in_tx(
    tx: &rusqlite::Transaction<'_>,
    character_id: i64,
) -> Option<CharacterRow> {
    tx.query_row(
        &format!("SELECT {CHAR_COLS} FROM characters WHERE character_id=?1"),
        params![character_id],
        row_to_character,
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) fn get_settings_in_tx(
    tx: &rusqlite::Transaction<'_>,
    guild_id: &str,
) -> CollectionSettings {
    tx.query_row(
        "SELECT value_json FROM collection_settings WHERE guild_id=?1",
        params![guild_id],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|text| serde_json::from_str(&text).ok())
    .unwrap_or_default()
}

pub fn get_active_roll(roll_id: &str) -> Option<ActiveRoll> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT roll_id,guild_id,channel_id,user_id,character_id,rarity,filter_type,created_at,expires_at,priority_until,status,claimed_by,claimed_at,message_id,price,price_version FROM active_rolls WHERE roll_id=?1",
        params![roll_id],
        row_to_active_roll,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn set_roll_message(roll_id: &str, message_id: &str) -> bool {
    let Some(db) = db() else { return false };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "UPDATE active_rolls SET message_id=?2 WHERE roll_id=?1",
        params![roll_id, message_id],
    )
    .map(|rows| rows > 0)
    .unwrap_or(false)
}

#[derive(Clone, Debug, Serialize)]
pub struct RollErrorEntry {
    pub timestamp: i64,
    pub guild_id: String,
    pub user_id: String,
    pub kind: String,
    pub message: String,
}

fn roll_errors() -> &'static Mutex<std::collections::VecDeque<RollErrorEntry>> {
    static ERRORS: OnceLock<Mutex<std::collections::VecDeque<RollErrorEntry>>> = OnceLock::new();
    ERRORS.get_or_init(|| Mutex::new(std::collections::VecDeque::with_capacity(120)))
}

pub fn record_roll_error(guild_id: &str, user_id: &str, kind: &str, message: &str) {
    let mut guard = roll_errors().lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 120 {
        guard.pop_front();
    }
    guard.push_back(RollErrorEntry {
        timestamp: now_epoch(),
        guild_id: guild_id.to_string(),
        user_id: user_id.to_string(),
        kind: kind.to_string(),
        message: message.to_string(),
    });
}

pub fn recent_roll_errors(guild_id: &str, limit: usize) -> Vec<RollErrorEntry> {
    let guard = roll_errors().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .iter()
        .rev()
        .filter(|entry| entry.guild_id == guild_id)
        .take(limit)
        .cloned()
        .collect()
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
            "SELECT roll_id,guild_id,channel_id,user_id,character_id,rarity,filter_type,created_at,expires_at,priority_until,status,claimed_by,claimed_at,message_id,price,price_version FROM active_rolls WHERE roll_id=?1",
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
    if matches!(
        roll.status.as_str(),
        ROLL_STATUS_PURCHASED | ROLL_STATUS_CANCELLED
    ) {
        return ClaimOutcome::RollAlreadyClaimed;
    }
    if roll.status != ROLL_STATUS_ACTIVE || roll.expires_at <= now {
        let _ = tx.execute(
            "UPDATE active_rolls SET status=?2 WHERE roll_id=?1 AND status=?3",
            params![roll_id, ROLL_STATUS_EXPIRED, ROLL_STATUS_ACTIVE],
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
    let next_at = if settings.claim_limit_hours > 0 {
        last_claim.saturating_add(settings.claim_limit_hours * 3600)
    } else {
        0
    };
    if settings.claim_limit_hours > 0 && last_claim > 0 && next_at > now {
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
        "UPDATE active_rolls SET status=?2, claimed_by=?3, claimed_at=?4 WHERE roll_id=?1",
        params![roll_id, ROLL_STATUS_PURCHASED, user_id, now],
    );
    // Pozostałe aktywne oferty tej samej postaci nie mogą pozwolić na ponowny zakup.
    let _ = tx.execute(
        "UPDATE active_rolls SET status=?2 WHERE guild_id=?3 AND character_id=?4 AND roll_id<>?1 AND status=?5",
        params![
            roll_id,
            ROLL_STATUS_CANCELLED,
            guild_id,
            roll.character_id,
            ROLL_STATUS_ACTIVE
        ],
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
    crate::storage::economy::get_balance(guild_id, user_id)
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
    let _ = settings;
    crate::storage::economy::claim_daily_crystals_compat(guild_id, user_id, settings, now)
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
    let rewarded = crate::storage::economy::credit_tx(
        &tx,
        guild_id,
        user_id,
        settings.release_crystals.max(0),
        crate::storage::economy::KIND_SALE,
        "anime_collection",
        &format!("Wypuszczenie postaci #{character_id}"),
        &format!("release:{guild_id}:{user_id}:{character_id}"),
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
            let _ = crate::storage::economy::credit_tx(
                &tx,
                guild_id,
                user_id,
                *reward,
                crate::storage::economy::KIND_ACHIEVEMENT,
                "anime_collection",
                &format!("Osiągnięcie: {label}"),
                &format!("achievement:{guild_id}:{user_id}:{key}"),
                now,
            );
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
        crate::storage::economy::transfer_tx(
            &tx,
            &trade.guild_id,
            &trade.from_user_id,
            &trade.to_user_id,
            trade.offered_crystals,
            "anime_collection",
            &format!("Wymiana {trade_id}: monety oferującego"),
            &format!("trade:{trade_id}:offer"),
            now,
        )
        .map_err(|err| err.to_string())?;
    }
    if trade.requested_crystals > 0 {
        crate::storage::economy::transfer_tx(
            &tx,
            &trade.guild_id,
            &trade.to_user_id,
            &trade.from_user_id,
            trade.requested_crystals,
            "anime_collection",
            &format!("Wymiana {trade_id}: monety odbiorcy"),
            &format!("trade:{trade_id}:request"),
            now,
        )
        .map_err(|err| err.to_string())?;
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
        "activeRolls": scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='ACTIVE' AND expires_at>strftime('%s','now')"),
        "expiredRolls": scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='EXPIRED'"),
        "purchasedRolls": scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='PURCHASED'"),
        "cancelledRolls": scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='CANCELLED'"),
        "totalRolls": conn.query_row("SELECT COALESCE(SUM(total_rolls),0) FROM pity_counters WHERE guild_id=?1", params![guild_id], |r| r.get::<_, i64>(0)).unwrap_or(0),
        "activeTrades": scalar("SELECT COUNT(*) FROM trades WHERE guild_id=?1 AND status IN ('draft','pending','target_accepted')"),
        "completedTrades": scalar("SELECT COUNT(*) FROM trades WHERE guild_id=?1 AND status='completed'"),
        "blockedUsers": scalar("SELECT COUNT(*) FROM blocked_users WHERE guild_id=?1"),
        "migrationConflicts": scalar("SELECT COUNT(*) FROM migration_conflicts WHERE guild_id=?1"),
        "totalCrystals": conn.query_row("SELECT COALESCE(SUM(cash+bank+reserved),0) FROM economy_accounts WHERE guild_id=?1", params![guild_id], |r| r.get::<_, i64>(0)).unwrap_or(0),
    })
}

pub fn admin_reset_limits(guild_id: &str, user_id: &str, _now: i64) -> bool {
    let Some(db) = db() else { return false };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let mut changed = false;
    if let Ok(rows) = conn.execute(
        "DELETE FROM user_roll_limits WHERE guild_id=?1 AND user_id=?2",
        params![guild_id, user_id],
    ) {
        changed |= rows > 0;
    }
    if let Ok(rows) = conn.execute(
        "DELETE FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
        params![guild_id, user_id],
    ) {
        changed |= rows > 0;
    }
    changed
}

pub fn admin_reset_cooldown(guild_id: &str, user_id: &str) -> bool {
    let Some(db) = db() else { return false };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "UPDATE user_roll_limits SET last_roll_at=0, cooldown_until=0 WHERE guild_id=?1 AND user_id=?2",
        params![guild_id, user_id],
    )
    .map(|rows| rows > 0)
    .unwrap_or(false)
}

pub fn admin_cancel_roll(guild_id: &str, roll_id: &str, _now: i64) -> bool {
    let Some(db) = db() else { return false };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.execute(
        "UPDATE active_rolls SET status=?3 WHERE guild_id=?1 AND roll_id=?2 AND status=?4",
        params![guild_id, roll_id, ROLL_STATUS_CANCELLED, ROLL_STATUS_ACTIVE],
    )
    .map(|rows| rows > 0)
    .unwrap_or(false)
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

// ------------------------------------------------------------------ randomizacja: historia, meta puli, timingi, statystyki, symulator

pub fn roll_history_for_user(guild_id: &str, user_id: &str, limit: usize) -> Vec<i64> {
    let Some(db) = db() else { return Vec::new() };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT character_id FROM roll_history WHERE guild_id=?1 AND user_id=?2 ORDER BY id DESC LIMIT ?3",
    ) && let Ok(rows) = stmt.query_map(params![guild_id, user_id, limit.max(1) as i64], |row| {
        row.get::<_, i64>(0)
    }) {
        out.extend(rows.flatten());
    }
    out
}

pub fn set_pool_meta(key: &str, value: &str) {
    let Some(db) = db() else { return };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let _ = conn.execute(
        "INSERT INTO pool_meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    );
}

pub fn get_pool_meta(key: &str) -> Option<String> {
    let db = db()?;
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(
        "SELECT value FROM pool_meta WHERE key=?1",
        params![key],
        |row| row.get(0),
    )
    .ok()
}

fn pool_meta_with_conn(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM pool_meta WHERE key=?1",
        params![key],
        |row| row.get(0),
    )
    .ok()
}

fn pool_sync_meta_with_conn(conn: &Connection) -> Value {
    let last_sync_at = pool_meta_with_conn(conn, "last_sync_at")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let last_sync_count = pool_meta_with_conn(conn, "last_sync_count")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let last_sync_duration_ms = pool_meta_with_conn(conn, "last_sync_duration_ms")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let last_refresh_at: i64 = conn
        .query_row("SELECT MAX(updated_at) FROM characters", [], |row| {
            row.get::<_, Option<i64>>(0)
        })
        .ok()
        .flatten()
        .unwrap_or(0);
    json!({
        "lastSyncAt": if last_sync_at > 0 { Value::from(last_sync_at) } else { Value::Null },
        "lastSyncCount": last_sync_count,
        "lastSyncDurationMs": last_sync_duration_ms,
        "lastSyncStatus": pool_meta_with_conn(conn, "last_sync_status").unwrap_or_else(|| "never".into()),
        "lastSyncError": pool_meta_with_conn(conn, "last_sync_error").unwrap_or_default(),
        "lastSyncReason": pool_meta_with_conn(conn, "last_sync_reason").unwrap_or_default(),
        "lastSyncWarning": pool_meta_with_conn(conn, "last_sync_warning").unwrap_or_default(),
        "lastRefreshAt": last_refresh_at,
        "running": crate::systems::anime_pool::is_syncing(),
    })
}

pub fn pool_sync_meta() -> Value {
    let Some(db) = db() else {
        return json!({
            "lastSyncAt": Value::Null,
            "lastSyncCount": 0,
            "lastSyncDurationMs": 0,
            "lastSyncStatus": "no_database",
            "lastSyncError": "",
            "lastSyncReason": "",
            "lastSyncWarning": "",
            "lastRefreshAt": 0,
            "running": false,
        });
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    pool_sync_meta_with_conn(&conn)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollTimingEntry {
    pub at: i64,
    pub guild_id: String,
    pub user_id: String,
    pub interaction_id: u64,
    pub roll_id: String,
    pub character_id: i64,
    pub rarity: String,
    pub ack_ms: u64,
    pub eligibility_ms: u64,
    pub db_read_ms: u64,
    pub selection_ms: u64,
    pub image_ms: u64,
    pub render_ms: u64,
    pub response_ms: u64,
    pub total_ms: u64,
    pub cache_hit: bool,
    pub pool_initial: usize,
    pub pool_filtered: usize,
    pub excluded_history: usize,
    pub excluded_active: usize,
    pub excluded_own: usize,
    pub excluded_others: usize,
    pub fallback: Option<String>,
    pub rarity_fallback: Option<String>,
    pub history_window: i64,
}

fn roll_timings() -> &'static Mutex<VecDeque<RollTimingEntry>> {
    static TIMINGS: OnceLock<Mutex<VecDeque<RollTimingEntry>>> = OnceLock::new();
    TIMINGS.get_or_init(|| Mutex::new(VecDeque::with_capacity(200)))
}

pub fn record_roll_timing(entry: RollTimingEntry) {
    let mut guard = roll_timings().lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 200 {
        guard.pop_front();
    }
    guard.push_back(entry);
}

pub fn recent_roll_timings(guild_id: Option<&str>, limit: usize) -> Vec<RollTimingEntry> {
    let guard = roll_timings().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .iter()
        .rev()
        .filter(|entry| guild_id.is_none_or(|guild| entry.guild_id == guild))
        .take(limit)
        .cloned()
        .collect()
}

fn timing_summary(guild_id: &str) -> Value {
    let entries = recent_roll_timings(Some(guild_id), 200);
    let count = entries.len();
    if count == 0 {
        return json!({
            "count": 0,
            "avgAckMs": null,
            "avgEligibilityMs": null,
            "avgDbReadMs": null,
            "avgSelectionMs": null,
            "avgImageMs": null,
            "avgRenderMs": null,
            "avgResponseMs": null,
            "avgTotalMs": null,
            "maxTotalMs": null,
            "cacheHits": 0,
            "cacheMisses": 0,
        });
    }
    let avg = |pick: fn(&RollTimingEntry) -> u64| -> f64 {
        ((entries.iter().map(pick).sum::<u64>() as f64 / count as f64) * 10.0).round() / 10.0
    };
    let cache_hits = entries.iter().filter(|entry| entry.cache_hit).count();
    let max_total = entries
        .iter()
        .map(|entry| entry.total_ms)
        .max()
        .unwrap_or(0);
    json!({
        "count": count,
        "avgAckMs": avg(|entry| entry.ack_ms),
        "avgEligibilityMs": avg(|entry| entry.eligibility_ms),
        "avgDbReadMs": avg(|entry| entry.db_read_ms),
        "avgSelectionMs": avg(|entry| entry.selection_ms),
        "avgImageMs": avg(|entry| entry.image_ms),
        "avgRenderMs": avg(|entry| entry.render_ms),
        "avgResponseMs": avg(|entry| entry.response_ms),
        "avgTotalMs": avg(|entry| entry.total_ms),
        "maxTotalMs": max_total,
        "cacheHits": cache_hits,
        "cacheMisses": count - cache_hits,
    })
}

fn roll_stats_with_conn(conn: &Connection, guild_id: &str) -> Value {
    let (total, distinct): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COUNT(DISTINCT character_id) FROM roll_history WHERE guild_id=?1",
            params![guild_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap_or((0, 0));
    let repeats = (total - distinct).max(0);
    let repeat_rate = if total > 0 {
        ((repeats as f64 / total as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let fallbacks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM roll_history WHERE guild_id=?1 AND (fallback<>'' OR rarity_fallback<>'')",
            params![guild_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let rarity_fallbacks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM roll_history WHERE guild_id=?1 AND rarity_fallback<>''",
            params![guild_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let mut rarity_counts = serde_json::Map::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT rarity, COUNT(*) FROM roll_history WHERE guild_id=?1 GROUP BY rarity")
        && let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
    {
        for (rarity, count) in rows.flatten() {
            rarity_counts.insert(rarity, json!(count));
        }
    }
    let mut top_characters = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT h.character_id, COALESCE(c.name,''), COUNT(*) AS cnt
         FROM roll_history h LEFT JOIN characters c ON c.character_id=h.character_id
         WHERE h.guild_id=?1 GROUP BY h.character_id ORDER BY cnt DESC LIMIT 10",
    ) && let Ok(rows) = stmt.query_map(params![guild_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
        ))
    }) {
        for (character_id, name, count) in rows.flatten() {
            top_characters.push(json!({
                "characterId": character_id,
                "name": name,
                "count": count,
            }));
        }
    }
    let empty_pool_errors = recent_roll_errors(guild_id, 120)
        .into_iter()
        .filter(|entry| entry.kind == "pool_unavailable")
        .count();
    json!({
        "totalRolls": total,
        "uniqueCharacters": distinct,
        "repeatCount": repeats,
        "repeatRatePercent": repeat_rate,
        "fallbacksApplied": fallbacks,
        "rarityFallbacksApplied": rarity_fallbacks,
        "emptyPoolErrors": empty_pool_errors,
        "rarityDistribution": Value::Object(rarity_counts),
        "topCharacters": top_characters,
        "timings": timing_summary(guild_id),
    })
}

fn pool_inspector_with_conn(
    conn: &Connection,
    guild_id: &str,
    settings: &CollectionSettings,
) -> Value {
    let rows = load_all_characters_with_conn(conn);
    let total = rows.len();
    let unique: HashSet<i64> = rows.iter().map(|row| row.character_id).collect();
    let mut all_by_rarity: HashMap<&'static str, usize> =
        RARITIES.iter().map(|rarity| (*rarity, 0usize)).collect();
    let mut missing_image = 0usize;
    for row in &rows {
        *all_by_rarity
            .entry(canonical_rarity(&row.rarity))
            .or_insert(0) += 1;
        if row.image.trim().is_empty() {
            missing_image += 1;
        }
    }
    let pool = build_selection_pool(rows.clone(), "all", settings);
    let available_by_rarity = pool.available_counts();
    let empty_rarities: Vec<&str> = RARITIES
        .iter()
        .copied()
        .filter(|rarity| available_by_rarity.get(rarity).copied().unwrap_or(0) == 0)
        .collect();
    let owned: HashSet<i64> = {
        let mut set = HashSet::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT o.character_id FROM ownership o JOIN characters c ON c.character_id=o.character_id WHERE o.guild_id=?1",
        ) && let Ok(items) = stmt.query_map(params![guild_id], |row| row.get::<_, i64>(0)) {
            set.extend(items.flatten());
        }
        set
    };
    let owned_available = pool
        .all
        .iter()
        .filter(|row| owned.contains(&row.character_id))
        .count();
    let blocked: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM characters WHERE blocked=1",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let configured_excluded: HashSet<i64> = settings.excluded_characters.iter().copied().collect();
    let hard_excluded = rows
        .iter()
        .filter(|row| !character_passes_hard_filters(row, "all", settings))
        .count();
    let sync = pool_sync_meta_with_conn(conn);
    json!({
        "guildId": guild_id,
        "totalCharacters": total,
        "uniqueCharacterIds": unique.len(),
        "availableToRoll": pool.all.len(),
        "availableByRarity": available_by_rarity,
        "allByRarity": all_by_rarity,
        "emptyRarities": empty_rarities,
        "emptyRarityCount": empty_rarities.len(),
        "blockedCharacters": blocked,
        "configuredExcludedCharacters": configured_excluded.len(),
        "hardExcludedCharacters": hard_excluded,
        "ownedCharacters": owned.len(),
        "ownedAvailable": owned_available,
        "unownedAvailable": pool.all.len().saturating_sub(owned_available),
        "missingImage": missing_image,
        "lowPool": pool.all.len() < settings.pool_min_candidates.max(1) as usize,
        "poolMinCandidates": settings.pool_min_candidates,
        "poolTargetSize": settings.pool_target_size,
        "poolRefreshHours": settings.pool_refresh_hours,
        "lastSyncAt": sync.get("lastSyncAt").cloned().unwrap_or(Value::Null),
        "sync": sync,
        "cache": {
            "anilist": crate::utils::anilist::status(),
            "images": crate::utils::images::status(),
        },
        "rollStats": roll_stats_with_conn(conn, guild_id),
        "randomization": {
            "antiRepeatEnabled": settings.anti_repeat_enabled,
            "historySize": settings.anti_repeat_history_size,
            "excludeHistory": settings.anti_repeat_exclude_history,
            "excludeActiveRolls": settings.anti_repeat_exclude_active_rolls,
            "excludeOwnCharacters": settings.anti_repeat_exclude_own_characters,
            "excludeOwnedByOthers": settings.anti_repeat_exclude_owned_by_others,
            "antiRepeatFallback": settings.anti_repeat_fallback,
            "rarityFallback": settings.rarity_fallback,
            "allowedCategories": settings.allowed_categories,
        },
    })
}

pub fn pool_inspector(guild_id: &str) -> Value {
    let settings = get_settings(guild_id);
    let Some(db) = db() else {
        return json!({
            "guildId": guild_id,
            "totalCharacters": 0,
            "uniqueCharacterIds": 0,
            "availableToRoll": 0,
            "availableByRarity": {},
            "allByRarity": {},
            "emptyRarities": RARITIES,
            "emptyRarityCount": RARITIES.len(),
            "blockedCharacters": 0,
            "configuredExcludedCharacters": settings.excluded_characters.len(),
            "hardExcludedCharacters": 0,
            "ownedCharacters": 0,
            "ownedAvailable": 0,
            "unownedAvailable": 0,
            "missingImage": 0,
            "lowPool": true,
            "poolMinCandidates": settings.pool_min_candidates,
            "poolTargetSize": settings.pool_target_size,
            "poolRefreshHours": settings.pool_refresh_hours,
            "lastSyncAt": Value::Null,
            "sync": { "lastSyncStatus": "no_database" },
            "cache": {},
            "rollStats": {},
            "randomization": {},
        });
    };
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    pool_inspector_with_conn(&conn, guild_id, &settings)
}

pub(crate) fn simulate_with_rng<R: rand::RngExt + ?Sized>(
    pool: &SelectionPool,
    mut exclusions: ExclusionSets,
    settings: &CollectionSettings,
    count: usize,
    mut epic_counter: i64,
    mut legendary_counter: i64,
    rng: &mut R,
) -> Value {
    let started = Instant::now();
    let available = pool.available_counts();
    let weights = settings.weights();
    let total_weight: f64 = weights
        .iter()
        .filter(|(rarity, _)| available.get(rarity).copied().unwrap_or(0) > 0)
        .map(|(_, weight)| *weight)
        .sum();
    let mut rarity_counts: HashMap<&'static str, usize> =
        RARITIES.iter().map(|rarity| (*rarity, 0usize)).collect();
    let mut character_counts: HashMap<i64, (String, usize)> = HashMap::new();
    let mut sim_history: Vec<i64> = exclusions.history.clone();
    let history_size = if settings.anti_repeat_enabled && settings.anti_repeat_exclude_history {
        settings.anti_repeat_history_size.clamp(0, 100) as usize
    } else {
        0
    };
    let mut completed = 0usize;
    let mut failures = 0usize;
    let mut fallbacks = 0usize;
    let mut rarity_fallbacks = 0usize;
    for _ in 0..count {
        exclusions.history = sim_history.clone();
        let selection = select_from_pool(
            pool,
            &exclusions,
            settings,
            epic_counter,
            legendary_counter,
            rng,
        );
        let Some(selection) = selection else {
            failures = count - completed;
            break;
        };
        completed += 1;
        *rarity_counts.entry(selection.rarity).or_insert(0) += 1;
        let entry = character_counts
            .entry(selection.character.character_id)
            .or_insert_with(|| (selection.character.name.clone(), 0));
        entry.1 += 1;
        if selection.metrics.fallback.is_some() {
            fallbacks += 1;
        }
        if selection.metrics.rarity_fallback.is_some() {
            rarity_fallbacks += 1;
        }
        if history_size > 0 {
            sim_history.insert(0, selection.character.character_id);
            sim_history.truncate(history_size);
        }
        if matches!(selection.rarity, "epic" | "legendary") {
            epic_counter = 0;
        } else {
            epic_counter = epic_counter.saturating_add(1);
        }
        if selection.rarity == "legendary" {
            legendary_counter = 0;
        } else {
            legendary_counter = legendary_counter.saturating_add(1);
        }
    }
    let unique = character_counts.len();
    let repeats = completed.saturating_sub(unique);
    let repeat_rate = if completed > 0 {
        ((repeats as f64 / completed as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let mut rarity_json = serde_json::Map::new();
    for rarity in RARITIES {
        let count = rarity_counts.get(rarity).copied().unwrap_or(0);
        let expected = if total_weight > 0.0 {
            let weight = weights
                .iter()
                .find(|(name, _)| *name == rarity)
                .map(|(_, weight)| *weight)
                .unwrap_or(0.0);
            if available.get(rarity).copied().unwrap_or(0) > 0 {
                ((weight / total_weight) * 1000.0).round() / 10.0
            } else {
                0.0
            }
        } else {
            0.0
        };
        let actual = if completed > 0 {
            ((count as f64 / completed as f64) * 1000.0).round() / 10.0
        } else {
            0.0
        };
        rarity_json.insert(
            rarity.to_string(),
            json!({
                "expectedPercent": expected,
                "actualPercent": actual,
                "count": count,
                "poolSize": available.get(rarity).copied().unwrap_or(0),
            }),
        );
    }
    let mut top: Vec<(&i64, &(String, usize))> = character_counts.iter().collect();
    top.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
    let top_characters: Vec<Value> = top
        .into_iter()
        .take(10)
        .map(|(character_id, (name, count))| {
            json!({
                "characterId": character_id,
                "name": name,
                "count": count,
                "percent": if completed > 0 { ((*count as f64 / completed as f64) * 1000.0).round() / 10.0 } else { 0.0 },
            })
        })
        .collect();
    json!({
        "rollCount": count,
        "completed": completed,
        "emptyPoolFailures": failures,
        "poolSize": pool.all.len(),
        "uniqueCharacters": unique,
        "repeatCount": repeats,
        "repeatRatePercent": repeat_rate,
        "rarity": Value::Object(rarity_json),
        "topCharacters": top_characters,
        "fallbacksApplied": fallbacks,
        "rarityFallbacksApplied": rarity_fallbacks,
        "historyWindow": history_size,
        "durationMs": started.elapsed().as_millis() as u64,
    })
}

/// Symulacja używa dokładnie tego samego algorytmu co produkcja, ale nie
/// zapisuje niczego do bazy: historia jest lokalna w pamięci, brak zapisu
/// ofert, sald, limitów i własności.
pub fn simulate_rolls(
    guild_id: &str,
    user_id: Option<&str>,
    filter_type: &str,
    count: usize,
    seed: Option<u64>,
) -> Result<Value, String> {
    let settings = get_settings(guild_id);
    let Some(db) = db() else {
        return Err("Baza kolekcji nie jest zainicjalizowana.".into());
    };
    let now = now_epoch();
    let sim_user = user_id.unwrap_or("simulation");
    let (epic, legendary, _) = if user_id.is_some() {
        pity_state(guild_id, sim_user)
    } else {
        (0, 0, 0)
    };
    let (pool, exclusions, pool_meta_info) = {
        let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
        let rows = load_all_characters_with_conn(&conn);
        let pool = build_selection_pool(rows, filter_type, &settings);
        let exclusions = if user_id.is_some() {
            load_exclusions_with_conn(&conn, guild_id, sim_user, &settings, now)
        } else {
            ExclusionSets::default()
        };
        let meta = pool_sync_meta_with_conn(&conn);
        (pool, exclusions, meta)
    };
    let started = Instant::now();
    let mut result = match seed {
        Some(seed) => {
            use rand::{SeedableRng, rngs::StdRng};
            let mut rng = StdRng::seed_from_u64(seed);
            simulate_with_rng(
                &pool, exclusions, &settings, count, epic, legendary, &mut rng,
            )
        }
        None => {
            let mut rng = rand::rng();
            simulate_with_rng(
                &pool, exclusions, &settings, count, epic, legendary, &mut rng,
            )
        }
    };
    if let Some(object) = result.as_object_mut() {
        object.insert("ok".into(), json!(true));
        object.insert("guildId".into(), json!(guild_id));
        object.insert("filterType".into(), json!(filter_type));
        object.insert("userId".into(), json!(user_id));
        object.insert("seed".into(), json!(seed));
        object.insert(
            "totalDurationMs".into(),
            json!(started.elapsed().as_millis() as u64),
        );
        object.insert("poolMeta".into(), pool_meta_info);
        object.insert(
            "configuredWeights".into(),
            json!({
                "common": settings.chance_common,
                "uncommon": settings.chance_uncommon,
                "rare": settings.chance_rare,
                "epic": settings.chance_epic,
                "legendary": settings.chance_legendary,
                "pityEpic": settings.pity_epic,
                "pityLegendary": settings.pity_legendary,
            }),
        );
    }
    Ok(result)
}

#[allow(clippy::collapsible_if)]
fn diagnostics_with_conn(
    conn: &Connection,
    guild_id: &str,
    settings: &CollectionSettings,
    now: i64,
) -> Value {
    let _ = conn.execute(
        "UPDATE active_rolls SET status=?1 WHERE guild_id=?2 AND status=?3 AND expires_at<=?4",
        params![ROLL_STATUS_EXPIRED, guild_id, ROLL_STATUS_ACTIVE, now],
    );
    let scalar = |sql: &str| -> i64 {
        conn.query_row(sql, params![guild_id], |row| row.get(0))
            .unwrap_or(0)
    };
    let active = scalar(
        "SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='ACTIVE' AND expires_at>strftime('%s','now')",
    );
    let expired =
        scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='EXPIRED'");
    let purchased =
        scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='PURCHASED'");
    let cancelled =
        scalar("SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND status='CANCELLED'");
    let total = active + expired + purchased + cancelled;
    let (window_key, reset_at) = roll_window(
        now,
        settings.roll_limit_period_minutes,
        &settings.roll_reset_timezone,
    );
    let mut user_limits = Vec::new();
    let mut cooldowns = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT user_id, hour_key, rolls_used, bonus_rolls, last_roll_at, cooldown_until
         FROM user_roll_limits WHERE guild_id=?1 ORDER BY cooldown_until DESC, user_id ASC LIMIT 250",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        }) {
            for row in rows.flatten() {
                let (user_id, key, used, bonus, last_roll, stored_cooldown) = row;
                let used = if key == window_key { used } else { 0 };
                let max = settings.rolls_per_hour + bonus;
                let next = next_available_at(
                    last_roll,
                    stored_cooldown,
                    settings.roll_cooldown_seconds,
                );
                let remaining = cooldown_remaining_seconds(now, next);
                let cooldown_until = if remaining > 0 { next } else { 0 };
                let active_for_user: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM active_rolls WHERE guild_id=?1 AND user_id=?2 AND status=?3 AND expires_at>?4",
                        params![guild_id, user_id, ROLL_STATUS_ACTIVE, now],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let claim_last: i64 = conn
                    .query_row(
                        "SELECT last_claim_at FROM user_claim_limits WHERE guild_id=?1 AND user_id=?2",
                        params![guild_id, user_id],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let claim_next_raw = if claim_last > 0 && settings.claim_limit_hours > 0 {
                    claim_last.saturating_add(settings.claim_limit_hours * 3600)
                } else {
                    0
                };
                let claim_next = if claim_next_raw > now { claim_next_raw } else { 0 };
                let entry = serde_json::json!({
                    "userId": user_id,
                    "used": used,
                    "max": max,
                    "remaining": (max - used).max(0),
                    "resetAt": reset_at,
                    "lastRollAt": last_roll,
                    "cooldownUntil": cooldown_until,
                    "cooldownRemaining": remaining,
                    "activeRolls": active_for_user,
                    "claimLastAt": claim_last,
                    "claimNextAt": claim_next,
                });
                if cooldown_until > 0 {
                    cooldowns.push(entry.clone());
                }
                user_limits.push(entry);
            }
        }
    }
    let recent_errors: Vec<Value> = recent_roll_errors(guild_id, 30)
        .into_iter()
        .map(|entry| serde_json::to_value(entry).unwrap_or(Value::Null))
        .collect();
    let metrics = crate::metrics::metrics();
    let autocomplete = metrics.autocomplete.snapshot();
    serde_json::json!({
        "now": now,
        "activeRolls": active,
        "expiredRolls": expired,
        "purchasedRolls": purchased,
        "cancelledRolls": cancelled,
        "totalRolls": total,
        "maxActiveRollsEnabled": settings.max_active_rolls_enabled,
        "maxActiveRolls": settings.max_active_rolls,
        "userLimits": user_limits,
        "cooldowns": cooldowns,
        "recentRollErrors": recent_errors,
        "interaction": crate::utils::responder::interaction_diagnostics(),
        "autocomplete": autocomplete,
        "discord40060": metrics.interaction_40060.load(std::sync::atomic::Ordering::Relaxed),
        "discord40060Total": metrics.interaction_40060.load(std::sync::atomic::Ordering::Relaxed),
        "rollLimitPeriodMinutes": settings.roll_limit_period_minutes,
        "rollCooldownSeconds": settings.roll_cooldown_seconds,
        "cardTtlSeconds": settings.card_ttl_seconds,
        "claimLimitHours": settings.claim_limit_hours,
    })
}

pub fn diagnostics(guild_id: &str) -> Value {
    let Some(db) = db() else {
        return serde_json::json!({});
    };
    let settings = get_settings(guild_id);
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    diagnostics_with_conn(&conn, guild_id, &settings, now_epoch())
}

#[allow(clippy::collapsible_if)]
pub fn dashboard_data(guild_id: &str) -> Value {
    let Some(db) = db() else {
        return Value::Null;
    };
    let settings_snapshot = get_settings(guild_id);
    let conn = db.connection.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_epoch();
    let _ = conn.execute(
        "UPDATE active_rolls SET status=?1 WHERE guild_id=?2 AND status=?3 AND expires_at<=?4",
        params![ROLL_STATUS_EXPIRED, guild_id, ROLL_STATUS_ACTIVE, now],
    );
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
        "SELECT roll_id,user_id,character_id,rarity,filter_type,created_at,expires_at,status,claimed_by,
                channel_id,message_id,price,price_version,priority_until,claimed_at,guild_id
         FROM active_rolls WHERE guild_id=?1 ORDER BY created_at DESC LIMIT 200",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id], |row| {
            Ok(serde_json::json!({
                "rollId": row.get::<_, String>(0)?,
                "guildId": row.get::<_, String>(15)?,
                "userId": row.get::<_, String>(1)?,
                "characterId": row.get::<_, i64>(2)?,
                "rarity": row.get::<_, String>(3)?,
                "filterType": row.get::<_, String>(4)?,
                "createdAt": row.get::<_, i64>(5)?,
                "expiresAt": row.get::<_, i64>(6)?,
                "status": row.get::<_, String>(7)?,
                "claimedBy": row.get::<_, Option<String>>(8)?,
                "channelId": row.get::<_, String>(9)?,
                "messageId": row.get::<_, Option<String>>(10)?,
                "price": row.get::<_, i64>(11)?,
                "priceVersion": row.get::<_, i64>(12)?,
                "priorityUntil": row.get::<_, i64>(13)?,
                "claimedAt": row.get::<_, Option<i64>>(14)?,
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
    let diagnostics = diagnostics_with_conn(&conn, guild_id, &settings_snapshot, now);
    // Zwolnij blokadę połączenia przed wywołaniem funkcji, które same ją pobierają.
    drop(conn);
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
        "settings": settings_snapshot,
        "diagnostics": diagnostics,
        "now": now,
        "cardStyleDefaults": CardStyle::default(),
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
