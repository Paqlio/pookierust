use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::json::JsonData;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnimeSettings {
    pub channel_id: String,
    pub hour: i32,
    pub minute: i32,
    pub timezone: String,
    pub auto_update: bool,
    pub update_minutes: i32,
    pub default_view: String,
    pub per_page: i32,
    pub accent_color: String,
    pub header_icon: String,
    pub show_covers: bool,
    pub show_genres: bool,
    pub show_scores: bool,
    pub show_platforms: bool,
    pub show_summary: bool,
    pub show_next_premiere: bool,
    pub show_footer: bool,
    pub schema_version: i32,
    pub allowed_formats: Vec<String>,
    pub allow_adult: bool,
    pub public_view_switching: bool,
    pub cache_schedule_seconds: i32,
    pub cache_week_seconds: i32,
    pub cache_list_seconds: i32,
    pub cache_media_seconds: i32,
    pub notifications_enabled: bool,
    pub notify_before_minutes: i32,
    pub notify_after_minutes: i32,
}

impl Default for AnimeSettings {
    fn default() -> Self {
        Self {
            channel_id: String::new(),
            hour: 9,
            minute: 0,
            timezone: "Europe/Warsaw".into(),
            auto_update: true,
            update_minutes: 30,
            default_view: "today".into(),
            per_page: 4,
            accent_color: "#EE266F".into(),
            header_icon: String::new(),
            show_covers: true,
            show_genres: true,
            show_scores: true,
            show_platforms: true,
            show_summary: true,
            show_next_premiere: true,
            show_footer: true,
            schema_version: 2,
            allowed_formats: vec![
                "TV".into(),
                "ONA".into(),
                "OVA".into(),
                "MOVIE".into(),
                "SPECIAL".into(),
            ],
            allow_adult: false,
            public_view_switching: false,
            cache_schedule_seconds: 300,
            cache_week_seconds: 900,
            cache_list_seconds: 3600,
            cache_media_seconds: 3600,
            notifications_enabled: true,
            notify_before_minutes: 60,
            notify_after_minutes: 15,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WatchEntry {
    pub media_id: i64,
    pub title: String,
    pub status: String,
    pub progress: i32,
    pub added_at: i64,
    pub updated_at: i64,
    pub cover: String,
    pub url: String,
    pub notify: bool,
}

impl Default for WatchEntry {
    fn default() -> Self {
        Self {
            media_id: 0,
            title: String::new(),
            status: "PLANNING".into(),
            progress: 0,
            added_at: 0,
            updated_at: 0,
            cover: String::new(),
            url: String::new(),
            notify: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rating {
    pub score: i32,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Subscription {
    pub media_id: i64,
    pub title: String,
    pub created_at: i64,
    pub before: bool,
    pub after: bool,
    pub last_episode: i64,
    pub last_notified_at: i64,
    pub before_episode: i64,
    pub after_episode: i64,
    pub last_error: String,
}

impl Default for Subscription {
    fn default() -> Self {
        Self {
            media_id: 0,
            title: String::new(),
            created_at: 0,
            before: true,
            after: true,
            last_episode: 0,
            last_notified_at: 0,
            before_episode: 0,
            after_episode: 0,
            last_error: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Recommendation {
    pub date: String,
    pub media_id: i64,
    pub title: String,
    pub cover: String,
    pub manual: bool,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecommendationSettings {
    pub min_score: i32,
    pub min_popularity: i32,
    pub max_popularity: i32,
    pub genres: Vec<String>,
    pub excluded_genres: Vec<String>,
    pub format: String,
    pub status: String,
    pub year_from: i32,
    pub year_to: i32,
    pub block_days: i32,
}

impl Default for RecommendationSettings {
    fn default() -> Self {
        Self {
            min_score: 75,
            min_popularity: 10000,
            max_popularity: 0,
            genres: Vec::new(),
            excluded_genres: Vec::new(),
            format: "TV".into(),
            status: "FINISHED".into(),
            year_from: 1990,
            year_to: 2100,
            block_days: 180,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Publication {
    pub id: String,
    pub guild_id: String,
    pub channel_id: String,
    pub message_id: String,
    pub schedule_date: String,
    pub published_at: i64,
    pub updated_at: i64,
    pub status: String,
    pub count: i32,
    pub error: String,
    pub content_hash: String,
    pub updated: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnimeState {
    pub settings: AnimeSettings,
    pub watchlists: HashMap<String, HashMap<String, WatchEntry>>,
    pub ratings: HashMap<String, HashMap<String, Rating>>,
    pub subscriptions: HashMap<String, HashMap<String, Subscription>>,
    pub recommendation: Option<Recommendation>,
    pub recommendation_history: Vec<Recommendation>,
    pub recommendation_queue: Vec<i64>,
    pub recommendation_settings: RecommendationSettings,
    pub publications: Vec<Publication>,
}

pub struct AnimeData {
    store: JsonData<AnimeState>,
}

impl AnimeData {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: JsonData::new(data_dir.join("anime-data.json")),
        }
    }

    pub fn load(&self) {
        self.store.load();
        self.store.write(|state| {
            state.settings.hour = state.settings.hour.clamp(0, 23);
            state.settings.minute = state.settings.minute.clamp(0, 59);
            state.settings.per_page = state.settings.per_page.clamp(1, 4);
            state.settings.update_minutes = state.settings.update_minutes.clamp(5, 1440);
            state.settings.notify_before_minutes =
                state.settings.notify_before_minutes.clamp(0, 1440);
            state.settings.notify_after_minutes =
                state.settings.notify_after_minutes.clamp(0, 1440);
            state.settings.cache_schedule_seconds =
                state.settings.cache_schedule_seconds.clamp(30, 86400);
            state.settings.cache_week_seconds = state.settings.cache_week_seconds.clamp(30, 86400);
            state.settings.cache_list_seconds = state.settings.cache_list_seconds.clamp(30, 86400);
            state.settings.cache_media_seconds =
                state.settings.cache_media_seconds.clamp(30, 86400);
            if state.settings.timezone.trim().is_empty() {
                state.settings.timezone = "Europe/Warsaw".into();
            }
            if state.settings.allowed_formats.is_empty() {
                state.settings.allowed_formats = vec![
                    "TV".into(),
                    "ONA".into(),
                    "OVA".into(),
                    "MOVIE".into(),
                    "SPECIAL".into(),
                ];
            }
            state
                .publications
                .sort_by_key(|a| std::cmp::Reverse(a.published_at));
            if state.publications.len() > 200 {
                state.publications.truncate(200);
            }
            if state.recommendation_history.len() > 365 {
                state.recommendation_history.truncate(365);
            }
        });
    }

    pub fn save(&self) {
        self.store.save();
    }

    pub fn read<R>(&self, f: impl FnOnce(&AnimeState) -> R) -> R {
        self.store.read(f)
    }

    pub fn write<R>(&self, f: impl FnOnce(&mut AnimeState) -> R) -> R {
        self.store.write(f)
    }

    pub fn settings(&self) -> AnimeSettings {
        self.store.read(|state| state.settings.clone())
    }

    pub fn update_settings(&self, settings: AnimeSettings) {
        self.store.write(|state| state.settings = settings);
    }

    pub fn watchlist(&self, user_id: &str) -> Vec<WatchEntry> {
        self.store.read(|state| {
            let mut list: Vec<WatchEntry> = state
                .watchlists
                .get(user_id)
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default();
            list.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
            list
        })
    }

    pub fn watch(&self, user_id: &str, media_id: i64) -> Option<WatchEntry> {
        self.store.read(|state| {
            state
                .watchlists
                .get(user_id)
                .and_then(|m| m.get(&media_id.to_string()).cloned())
        })
    }

    pub fn save_watch(&self, user_id: &str, mut entry: WatchEntry) {
        let now = epoch_seconds();
        entry.updated_at = now;
        if entry.added_at == 0 {
            entry.added_at = now;
        }
        self.store.write(|state| {
            state
                .watchlists
                .entry(user_id.to_string())
                .or_default()
                .insert(entry.media_id.to_string(), entry);
        });
    }

    pub fn unwatch(&self, user_id: &str, media_id: i64) -> bool {
        self.store.write(|state| {
            state
                .watchlists
                .get_mut(user_id)
                .map(|m| m.remove(&media_id.to_string()).is_some())
                .unwrap_or(false)
        })
    }

    pub fn subscriptions(&self, user_id: &str) -> Vec<Subscription> {
        self.store.read(|state| {
            state
                .subscriptions
                .get(user_id)
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default()
        })
    }

    pub fn subscribe(&self, user_id: &str, mut sub: Subscription) {
        if sub.created_at == 0 {
            sub.created_at = epoch_seconds();
        }
        self.store.write(|state| {
            state
                .subscriptions
                .entry(user_id.to_string())
                .or_default()
                .insert(sub.media_id.to_string(), sub);
        });
    }

    /// Odpowiednik `AnimeData.subscribe(userId, mediaId, title)` z Javy:
    /// zwraca istniejąca subskrypcje albo tworzy nowa z domyslnymi flagami.
    pub fn ensure_subscription(&self, user_id: &str, media_id: i64, title: &str) -> Subscription {
        self.store.write(|state| {
            let map = state.subscriptions.entry(user_id.to_string()).or_default();
            let entry = map
                .entry(media_id.to_string())
                .or_insert_with(|| Subscription {
                    media_id,
                    title: title.to_string(),
                    created_at: epoch_seconds(),
                    before: true,
                    after: true,
                    last_episode: 0,
                    last_notified_at: 0,
                    before_episode: 0,
                    after_episode: 0,
                    last_error: String::new(),
                });
            (*entry).clone()
        })
    }

    pub fn subscription(&self, user_id: &str, media_id: i64) -> Option<Subscription> {
        self.store.read(|state| {
            state
                .subscriptions
                .get(user_id)
                .and_then(|m| m.get(&media_id.to_string()))
                .cloned()
        })
    }

    pub fn unsubscribe(&self, user_id: &str, media_id: i64) -> bool {
        self.store.write(|state| {
            state
                .subscriptions
                .get_mut(user_id)
                .map(|m| m.remove(&media_id.to_string()).is_some())
                .unwrap_or(false)
        })
    }

    pub fn rate(&self, user_id: &str, media_id: i64, score: i32) {
        self.store.write(|state| {
            state
                .ratings
                .entry(media_id.to_string())
                .or_default()
                .insert(
                    user_id.to_string(),
                    Rating {
                        score: score.clamp(1, 10),
                        updated_at: epoch_seconds(),
                    },
                );
        });
    }

    pub fn remove_rating(&self, user_id: &str, media_id: i64) -> bool {
        self.store.write(|state| {
            state
                .ratings
                .get_mut(&media_id.to_string())
                .map(|m| m.remove(user_id).is_some())
                .unwrap_or(false)
        })
    }

    pub fn ratings(&self, media_id: i64) -> HashMap<String, Rating> {
        self.store.read(|state| {
            state
                .ratings
                .get(&media_id.to_string())
                .cloned()
                .unwrap_or_default()
        })
    }
}

pub fn epoch_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
