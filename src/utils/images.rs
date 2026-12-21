use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use image::RgbaImage;
use serde_json::{Value, json};

const MAX_ENTRIES: usize = 128;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const FAILURE_TTL: Duration = Duration::from_secs(60);

struct Entry {
    image: Option<Arc<RgbaImage>>,
    expires_at: Instant,
    bytes: usize,
}

struct CacheInner {
    entries: HashMap<String, (Entry, u64)>,
    order: VecDeque<(String, u64)>,
    sequence: u64,
    bytes: usize,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl CacheInner {
    fn remove(&mut self, key: &str) {
        if let Some((entry, _)) = self.entries.remove(key) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
    }

    fn insert(&mut self, key: String, image: Option<Arc<RgbaImage>>, ttl: Duration) {
        let bytes = image
            .as_ref()
            .map(|image| image.as_raw().len())
            .unwrap_or(0);
        self.remove(&key);
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        self.bytes = self.bytes.saturating_add(bytes);
        self.entries.insert(
            key.clone(),
            (
                Entry {
                    image,
                    expires_at: Instant::now() + ttl,
                    bytes,
                },
                sequence,
            ),
        );
        self.order.push_back((key, sequence));
        let now = Instant::now();
        let expired: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, (entry, _))| entry.expires_at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired {
            self.remove(&key);
        }
        while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
            let Some((oldest, oldest_seq)) = self.order.pop_front() else {
                break;
            };
            let actual = self
                .entries
                .get(&oldest)
                .is_some_and(|(_, current)| *current == oldest_seq);
            if actual {
                self.remove(&oldest);
                self.evictions += 1;
            }
        }
        if self.order.len() > self.entries.len().saturating_mul(2) + 64 {
            let entries = &self.entries;
            self.order
                .retain(|(key, seq)| entries.get(key).is_some_and(|(_, current)| current == seq));
        }
    }
}

struct ImageCache {
    inner: Mutex<CacheInner>,
    inflight: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
}

fn cache() -> &'static ImageCache {
    static CACHE: OnceLock<ImageCache> = OnceLock::new();
    CACHE.get_or_init(|| ImageCache {
        inner: Mutex::new(CacheInner {
            entries: HashMap::new(),
            order: VecDeque::new(),
            sequence: 0,
            bytes: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }),
        inflight: Mutex::new(HashMap::new()),
    })
}

fn lookup(key: &str) -> Option<Option<Arc<RgbaImage>>> {
    let mut inner = cache().inner.lock().unwrap_or_else(|e| e.into_inner());
    let expired = inner
        .entries
        .get(key)
        .is_some_and(|(entry, _)| entry.expires_at <= Instant::now());
    if expired {
        inner.remove(key);
    }
    match inner.entries.get(key).map(|(entry, _)| entry.image.clone()) {
        Some(found) => {
            inner.hits = inner.hits.saturating_add(1);
            Some(found)
        }
        None => {
            inner.misses = inner.misses.saturating_add(1);
            None
        }
    }
}

fn store(key: String, image: Option<Arc<RgbaImage>>, ttl: Duration) {
    let mut inner = cache().inner.lock().unwrap_or_else(|e| e.into_inner());
    inner.insert(key, image, ttl);
}

pub fn cached(url: &str) -> Option<Arc<RgbaImage>> {
    lookup(url).flatten()
}

fn inflight_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = cache().inflight.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = map.get(key).and_then(Weak::upgrade) {
        return existing;
    }
    if map.len() > MAX_ENTRIES * 2 {
        map.retain(|_, weak| weak.strong_count() > 0);
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    map.insert(key.to_string(), Arc::downgrade(&lock));
    lock
}

pub async fn load(url: &str) -> Option<Arc<RgbaImage>> {
    load_with(
        url,
        url.to_string(),
        Duration::from_secs(6),
        crate::utils::http::MAX_IMAGE_BYTES,
    )
    .await
}

pub async fn load_avatar(url: &str) -> Option<Arc<RgbaImage>> {
    let normalized = normalize_avatar_url(url);
    load_with(
        &normalized,
        normalized.clone(),
        Duration::from_secs(3),
        2 * 1024 * 1024,
    )
    .await
}

async fn load_with(
    fetch_url: &str,
    key: String,
    timeout: Duration,
    max_bytes: usize,
) -> Option<Arc<RgbaImage>> {
    if fetch_url.trim().is_empty() {
        return None;
    }
    if let Some(found) = lookup(&key) {
        return found;
    }
    let lock = inflight_lock(&key);
    let _guard = lock.lock().await;
    if let Some(found) = lookup(&key) {
        return found;
    }
    let bytes = match crate::utils::http::get_bytes(fetch_url, timeout, max_bytes).await {
        Ok(bytes) => bytes,
        Err(_) => {
            store(key, None, FAILURE_TTL);
            return None;
        }
    };
    let decoded = tokio::task::spawn_blocking(move || decode_image(&bytes))
        .await
        .ok()
        .flatten()
        .map(Arc::new);
    if decoded.is_none() {
        store(key, None, FAILURE_TTL);
        return None;
    }
    store(key.clone(), decoded.clone(), CACHE_TTL);
    decoded
}

fn decode_image(bytes: &[u8]) -> Option<RgbaImage> {
    let image = image::load_from_memory(bytes).ok()?;
    if image.width() as u64 * image.height() as u64 > 16_000_000 {
        return None;
    }
    Some(image.to_rgba8())
}

fn normalize_avatar_url(url: &str) -> String {
    let without_query = url.split('?').next().unwrap_or(url);
    let base = match without_query.rfind('.') {
        Some(index) if index > without_query.rfind('/').unwrap_or(0) => &without_query[..index],
        _ => without_query,
    };
    format!("{base}.png?size=256")
}

pub fn clear() {
    let cache = cache();
    if let Ok(mut inner) = cache.inner.lock() {
        inner.entries.clear();
        inner.order.clear();
        inner.bytes = 0;
    }
    if let Ok(mut map) = cache.inflight.lock() {
        map.clear();
    }
}

pub fn status() -> Value {
    let inner = cache().inner.lock().unwrap_or_else(|e| e.into_inner());
    let pending = cache()
        .inflight
        .lock()
        .map(|map| map.values().filter(|weak| weak.strong_count() > 0).count())
        .unwrap_or(0);
    let total = inner.hits.saturating_add(inner.misses);
    let hit_rate = if total > 0 {
        ((inner.hits as f64 * 1000.0 / total as f64).round()) / 10.0
    } else {
        0.0
    };
    json!({
        "entries": inner.entries.len(),
        "maxEntries": MAX_ENTRIES,
        "bytes": inner.bytes,
        "maxBytes": MAX_BYTES,
        "hits": inner.hits,
        "misses": inner.misses,
        "hitRate": hit_rate,
        "evictions": inner.evictions,
        "pending": pending,
    })
}
