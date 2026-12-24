//! Lokalna pula postaci Anime Collection synchronizowana z AniList w tle.
//!
//! Synchronizacja stron jest sekwencyjna z niewielkim odstępem, aby respektować
//! limity AniList API; losowanie nigdy nie pobiera całej puli, jeśli lokalna
//! baza ma już kandydatów.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::storage::collection::{self, CharacterRow, CollectionSettings};
use crate::utils::anilist;

static SYNCING: AtomicBool = AtomicBool::new(false);
static BACKGROUND_STARTED: AtomicBool = AtomicBool::new(false);

/// Maksymalna liczba stron AniList pobieranych w jednej synchronizacji (50 postaci/strona).
pub const MAX_PAGES: usize = 40;
const PER_PAGE: usize = 50;
const PAGE_DELAY_MS: u64 = 1000;
const PAGE_RETRIES: u32 = 3;

pub fn is_syncing() -> bool {
    SYNCING.load(Ordering::SeqCst)
}

const CHARACTER_QUERY: &str = r#"
query ($page: Int, $perPage: Int) {
  Page(page: $page, perPage: $perPage) {
    characters(sort: FAVOURITES_DESC) {
      id
      name { full native }
      image { large }
      description(asHtml: false)
      favourites
      gender
      siteUrl
      media(perPage: 10, sort: POPULARITY_DESC) {
        nodes { type isAdult title { english romaji native } }
      }
    }
  }
}
"#;

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string()
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_anilist_character(
    item: &Value,
    settings: &CollectionSettings,
    now: i64,
) -> Option<CharacterRow> {
    let id = item.get("id")?.as_i64()?;
    let names = item.get("name")?;
    let name = clean_text(&text_of(names, "full"));
    let name = if name.is_empty() {
        clean_text(&text_of(names, "native"))
    } else {
        name
    };
    if name.is_empty() {
        return None;
    }
    let image = text_of(item.get("image")?, "large");
    if image.is_empty() {
        return None;
    }
    let nodes = item.get("media")?.get("nodes")?.as_array()?;
    let mut has_anime = false;
    let mut has_manga = false;
    let mut series = Vec::new();
    for node in nodes {
        if node
            .get("isAdult")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
        if kind == "ANIME" {
            has_anime = true;
        } else if kind == "MANGA" {
            has_manga = true;
        } else {
            continue;
        }
        if let Some(title) = node.get("title") {
            let title = [
                text_of(title, "english"),
                text_of(title, "romaji"),
                text_of(title, "native"),
            ]
            .into_iter()
            .find(|value| !value.is_empty());
            if let Some(title) = title.map(|value| clean_text(&value))
                && !series.contains(&title)
            {
                series.push(title);
            }
        }
    }
    if !has_anime && !has_manga {
        return None;
    }
    let favourites = item.get("favourites").and_then(Value::as_i64).unwrap_or(0);
    let rarity = settings.rarity_for(favourites).to_string();
    let value = settings.value_for(&rarity, favourites);
    let primary_series = series.first().cloned().unwrap_or_else(|| "Nieznana seria".into());
    let description = clean_text(&text_of(item, "description"));
    let site_url = {
        let raw = text_of(item, "siteUrl");
        if raw.is_empty() {
            format!("https://anilist.co/character/{id}")
        } else {
            raw
        }
    };
    Some(CharacterRow {
        character_id: id,
        name,
        native_name: clean_text(&text_of(names, "native")),
        image,
        site_url,
        description: description.chars().take(1200).collect(),
        favourites,
        gender: clean_text(&text_of(item, "gender")),
        has_anime,
        has_manga,
        series: primary_series,
        series_json: series.into_iter().take(6).collect(),
        rarity,
        value,
        updated_at: now,
        blocked: false,
    })
}

fn target_pages(settings: &CollectionSettings) -> usize {
    let target = settings.pool_target_size.clamp(100, 2000) as usize;
    target.div_ceil(PER_PAGE).clamp(2, MAX_PAGES)
}

async fn fetch_pages(
    settings: &CollectionSettings,
    max_pages: usize,
) -> (Vec<CharacterRow>, Option<String>) {
    let pages = target_pages(settings).min(max_pages.max(1));
    let mut chars = Vec::new();
    let mut last_error = None;
    for page in 1..=pages {
        if page > 1 {
            tokio::time::sleep(Duration::from_millis(PAGE_DELAY_MS)).await;
        }
        let mut data = None;
        for attempt in 1..=PAGE_RETRIES {
            data = anilist::query(
                CHARACTER_QUERY,
                json!({ "page": page, "perPage": PER_PAGE }),
                1800,
            )
            .await;
            if data.is_some() {
                break;
            }
            if attempt < PAGE_RETRIES {
                tokio::time::sleep(Duration::from_millis(1500 * u64::from(attempt))).await;
            }
        }
        let Some(data) = data else {
            last_error = Some(format!(
                "AniList nie zwrócił danych dla strony {page} po {PAGE_RETRIES} próbach (limit API lub błąd sieci)."
            ));
            break;
        };
        let Some(items) = data
            .get("Page")
            .and_then(|page| page.get("characters"))
            .and_then(Value::as_array)
        else {
            last_error = Some(format!("Brak listy postaci na stronie {page}."));
            break;
        };
        let count = items.len();
        if count == 0 {
            break;
        }
        let now = collection::now_epoch();
        chars.extend(
            items
                .iter()
                .filter_map(|item| parse_anilist_character(item, settings, now)),
        );
        if count < PER_PAGE {
            break;
        }
        if chars.len() >= settings.pool_target_size.clamp(100, 2000) as usize {
            break;
        }
    }
    (chars, last_error)
}

/// Pełna (lub ograniczona do `max_pages`) synchronizacja puli z AniList.
/// Aktualizuje `pool_meta` niezależnie od wyniku.
pub async fn sync_pool(
    settings: &CollectionSettings,
    max_pages: Option<usize>,
    reason: &str,
) -> Result<usize, String> {
    if SYNCING.swap(true, Ordering::SeqCst) {
        return Err("Synchronizacja puli postaci już trwa.".into());
    }
    let started = Instant::now();
    let pages = max_pages.unwrap_or_else(|| target_pages(settings));
    let (chars, fetch_error) = fetch_pages(settings, pages).await;
    let result = if chars.is_empty() {
        Err(fetch_error.clone().unwrap_or_else(|| {
            "AniList nie zwrócił żadnych postaci. Spróbuj ponownie za chwilę.".to_string()
        }))
    } else {
        collection::upsert_characters(&chars).map(|_| chars.len())
    };
    let duration_ms = started.elapsed().as_millis() as i64;
    let now = collection::now_epoch();
    collection::set_pool_meta("last_sync_at", &now.to_string());
    collection::set_pool_meta("last_sync_duration_ms", &duration_ms.to_string());
    collection::set_pool_meta("last_sync_reason", reason);
    collection::set_pool_meta(
        "last_sync_pages",
        &pages.min(target_pages(settings)).to_string(),
    );
    match &result {
        Ok(count) => {
            collection::set_pool_meta("last_sync_count", &count.to_string());
            collection::set_pool_meta("last_sync_status", "success");
            collection::set_pool_meta("last_sync_error", "");
            if let Some(warning) = fetch_error {
                collection::set_pool_meta("last_sync_warning", &warning);
            } else {
                collection::set_pool_meta("last_sync_warning", "");
            }
        }
        Err(err) => {
            collection::set_pool_meta("last_sync_status", "error");
            collection::set_pool_meta("last_sync_error", err);
        }
    }
    SYNCING.store(false, Ordering::SeqCst);
    result
}

pub async fn sync_pool_now(settings: &CollectionSettings) -> Result<usize, String> {
    sync_pool(settings, None, "manual").await
}

pub fn spawn_background_sync(settings: CollectionSettings) {
    if SYNCING.load(Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async move {
        let _ = sync_pool(&settings, None, "background").await;
    });
}

/// Wywoływane przy losowaniu: nie pobiera puli, jeśli lokalna baza ma już
/// kandydatów — co najwyżej uruchamia synchronizację w tle. Foreground tylko
/// przy całkowicie pustej bazie (bootstrap ograniczony do 4 stron).
pub async fn ensure_pool(settings: &CollectionSettings) -> Result<(), String> {
    let count = collection::character_count();
    let now = collection::now_epoch();
    let last = collection::pool_last_refresh();
    let refresh_secs = settings.pool_refresh_hours.clamp(1, 168) * 3600;
    if count <= 0 {
        if SYNCING.load(Ordering::SeqCst) {
            let started = Instant::now();
            while SYNCING.load(Ordering::SeqCst) && started.elapsed().as_secs() < 12 {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            if collection::character_count() > 0 {
                return Ok(());
            }
        }
        let bootstrap_pages = target_pages(settings).min(4);
        match sync_pool(settings, Some(bootstrap_pages), "bootstrap").await {
            Ok(_) => {
                if target_pages(settings) > bootstrap_pages {
                    spawn_background_sync(settings.clone());
                }
                return Ok(());
            }
            Err(err) => {
                return if collection::character_count() > 0 {
                    Ok(())
                } else {
                    Err(err)
                };
            }
        }
    }
    let stale = now.saturating_sub(last) >= refresh_secs;
    let below_target = count < settings.pool_target_size.clamp(100, 2000);
    let below_min = count < settings.pool_min_candidates.clamp(1, 2000);
    if (stale || below_target || below_min) && !is_syncing() {
        spawn_background_sync(settings.clone());
    }
    Ok(())
}

fn guild_keys() -> Vec<String> {
    let mut keys: Vec<String> = crate::runtime::context()
        .map(|ctx| {
            ctx.cache
                .guilds()
                .iter()
                .map(|id| id.get().to_string())
                .collect()
        })
        .unwrap_or_default();
    if keys.is_empty() {
        keys = crate::config_snapshot().web_allowed_guilds.clone();
    }
    if keys.is_empty() {
        keys.push("default".to_string());
    }
    keys.sort();
    keys.dedup();
    keys.truncate(5);
    keys
}

/// Zadanie schedulera: odświeża przestarzałe lub niepełne pule dla skonfigurowanych serwerów.
pub async fn pool_sync_task() -> Result<(), String> {
    let now = collection::now_epoch();
    let mut last_error: Option<String> = None;
    for guild in guild_keys() {
        let settings = collection::get_settings(&guild);
        let count = collection::character_count();
        let last = collection::pool_last_refresh();
        let refresh_secs = settings.pool_refresh_hours.clamp(1, 168) * 3600;
        let stale = now.saturating_sub(last) >= refresh_secs;
        let below_target = count < settings.pool_target_size.clamp(100, 2000);
        let below_min = count < settings.pool_min_candidates.clamp(1, 2000);
        if (count == 0 || stale || below_target || below_min)
            && let Err(err) = sync_pool(&settings, None, "scheduler").await
        {
            last_error = Some(err);
        }
    }
    match last_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

pub fn start_background() {
    if BACKGROUND_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let mut ticker = tokio::time::interval(Duration::from_secs(300));
        loop {
            ticker.tick().await;
            let _ = crate::systems::scheduler::run("anime_pool_sync", "schedule", pool_sync_task())
                .await;
        }
    });
}
